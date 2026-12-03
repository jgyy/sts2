//! Out-of-combat decisions: map, rewards, shop, rest sites, events, selections. Every handler returns an ordered list of
//! candidate actions; the main loop takes the first one that the game accepts, so a handler can list fallbacks.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use indexmap::IndexMap;
use serde_json::{json, Value};

use crate::base::{self, JsonExt};
use crate::cards::{_card_key, is_basic, is_junk, kind as _kind, parse as _parse};
use crate::fight::bosses::afflictions;
use crate::fight::handpick;
use crate::learn::CardStats;
use crate::learn::{knob, model_shift};
use crate::logging::{Level, Logger};
use crate::run::decks::BIG_DECK;
pub use crate::run::decks::{_blocks, _hitters, deck_fit}; // (what a card is worth in this deck: its own module)
pub use crate::run::events::{_event_option_value, event}; // (events live in their own module)
use crate::run::modes;
use crate::run::potions::{boss_floors, boss_worth, saving};
use crate::run::relicworth::worth as relic_worth;
pub(crate) use crate::run::sphere::crystal_sphere;
use crate::Action;

mod map;
mod menu;
mod rooms;
mod select;
pub use self::{map::*, menu::*, rooms::*, select::*};

static LOG: Logger = Logger::new("sts2bot.strategy");

/// How much more a potion on offer must be worth at a boss than the least of a full belt to take its place.
const POTION_SWAP: f64 = 6.0;

crate::tunables! {
    /// Share of Max HP under which an elite is never chosen while there is another way on.
    pub ELITE_FLOOR: f64 = 0.35;
    /// Elites at a low ascension in Slay the Spire 2 (FIGHT_COST and `elite_worth` are from Ascension 7-9). At Ascension 0 an act 1 elite
    /// takes a fifth of Max HP and kills 1 time in 100, an act 2 one a quarter and 3-5 in 100; model runs won more the more they fought
    /// (2026-12-01, 6,000 an arm: 25.5% at 0.25 elites a run, 29.0% at 1.9 with these, 30.4% at 2.8), act 3's apart. Fades to none at EASE_BELOW.
    /// This one: an act 1-2 elite's HP cost on the route, as a share of FIGHT_COST's.
    pub(crate) ELITE_COST: f64 = 0.6;
    /// Added to what an act 1-2 elite is worth on the route (the `elite_worth` setting).
    pub(crate) ELITE_MORE: f64 = 12.0;
    /// The ascension from which elites are costed as recorded.
    EASE_BELOW: i64 = 5;
    /// How much the trial upgrade table (`UPG_TABLE`) weighs in an upgrade's rank.
    UPG_W: f64 = 1000.0;
    /// The first game's Emerald Key (user, 2026-11-28: "focus even more to get key"; 0: all of this off): from EMERALD_HOLD of
    /// Max HP up the route keeps the burning elite in reach, whatever the path values say, taking the best way through it, and
    /// steps into it from EMERALD_GO; below that the values decide. In act 3 (the last chance) from EMERALD_LAST_HOLD and
    /// EMERALD_LAST. Met from 85% up it had killed 2 of 71 in act 1 and 1 of 15 in act 2, yet the values left it behind from
    /// full HP: they count a death again at every fight that follows one. EMERALD_GO 0.8 -> 0.6 (user 2026-11-28 16:00, "focus
    /// more on getting keys"): 4 of the 5 runs that beat the act 3 boss without all three keys lacked the Emerald, mostly
    /// after passing a burning elite next on 60-79% (none of 8 met in act 1 on 50-69% died; a decline got it later 5 times in 9).
    pub EMERALD_HOLD: f64 = 0.5;
    /// See EMERALD_HOLD.
    pub EMERALD_GO: f64 = 0.6;
    /// See EMERALD_HOLD.
    EMERALD_LAST_HOLD: f64 = 0.4;
    /// See EMERALD_HOLD.
    EMERALD_LAST: f64 = 0.5;
    /// ... a rest site with the burning elite next heals under this share
    EMERALD_REST: f64 = 0.9;
    /// ... and from this share up one Recalls (the Ruby Key) rather than rest, unless the boss or the burning elite is next
    /// (0: Recall only over an upgrade)
    RUBY_NOW: f64 = 0.7;
}

/// `_where(state)`: (the act, the floor) as the state gives them (None for one that is missing).
pub type Where = (Option<i64>, Option<i64>);

/// `Memory.upgrade_gain`: callable(card) -> what its upgrade adds, or None if unknown.
pub type UpgradeGain = Rc<dyn Fn(&Value) -> Option<f64>>;

crate::defaults! {
    /// The few things the game state does not tell us.
    #[derive(Clone)]
    pub struct Memory {
        /// Cards in our deck, as last counted.
        pub deck_size: i64 = 10,
        /// Our cards as last seen at the start of a fight, plus picks since.
        pub deck: Vec<Value>,
        /// Energy a turn, as the last fight began with.
        pub max_energy: i64 = 3,
        /// (floor, card name) for every card reward taken this run.
        pub picks: Vec<(i64, String)>,
        /// How cards have done in our own runs (the bot's own, shared).
        pub card_stats: Option<Rc<RefCell<CardStats>>>,
        /// (act, floor) -> card rewards skipped there.
        pub card_skips: HashMap<Where, i64>,
        /// The selection screen being worked on (where, kind, prompt, how many cards): a new one empties `selected`.
        pub select_key: String,
        /// The "choose a card" screen last written to the log.
        pub logged_select: String,
        /// The shop shelf last written to the log.
        pub logged_shop: String,
        /// The cards (by index) already clicked on that selection screen.
        pub selected: BTreeSet<i64>,
        /// Runs finished since the bot started: seeds the character drawn and the turn in "cycle".
        pub runs_finished: i64,
        /// A character has been clicked on the character select screen this run (the next step sets the ascension and embarks).
        pub character_selected: bool,
        /// The room we are walking into leads straight to the boss.
        pub boss_next: bool,
        /// The event on screen (its id), to tell one event from the next.
        pub event_id: String,
        /// Our HP when that event began: what it has cost us so far.
        pub event_hp0: i64,
        /// The act's map as last seen: (col, row) -> node.
        pub map_nodes: IndexMap<(i64, i64), Value>,
        /// The node we walked to (None: none yet).
        pub map_at: Option<(i64, i64)>,
        /// What a card's upgrade adds, or None if unknown.
        pub upgrade_gain: Option<UpgradeGain>,
        /// Looks at an end-of-run summary that is still animating.
        pub over_waits: i64,
        /// Character id -> highest unlocked ascension.
        pub max_ascension: IndexMap<String, i64>,
        /// `--ascension`: every run is a standard one at this level, the characters in turn.
        pub pin_ascension: Option<i64>,
        /// Times we held off embarking for the ascension level to show.
        pub ascension_waits: i64,
        /// Epoch id -> state, from the game's profile.
        pub epochs: IndexMap<String, String>,
        /// "win" or "loss": how the run on the end screen went (set when it is recorded).
        pub last_result: String,
        /// The characters of the last standard runs, oldest first (for the rotation).
        pub recent: Vec<String>,
        /// Blitz and Dread: which mode and character are next (modes.rs).
        pub modes: modes::Record,
        /// The Timeline has nothing more to reveal this visit.
        pub timeline_done: bool,
        /// Epochs the Timeline could not reveal (not retried).
        pub timeline_stuck: BTreeSet<String>,
        /// The shop Lord's Parasol is emptying, and how often we have looked at it: (act, floor, looks).
        pub parasol: Option<(Option<i64>, Option<i64>, i64)>,
        /// (act, floor) -> potions poured away there for a better one.
        pub potion_swaps: HashMap<Where, i64>,
    }
}

impl Memory {
    /// A fresh memory, as the bot starts with.
    pub fn new() -> Self {
        Memory::default()
    }

    /// Forget what belonged to the run just ended (the deck, the map, picks and skips); keep what spans runs.
    pub fn reset_run(&mut self) {
        (self.deck_size, self.deck, self.max_energy, self.picks, self.map_nodes, self.map_at, self.over_waits) = (10, Vec::new(), 3, Vec::new(), IndexMap::new(), None, 0);
        (self.select_key, self.character_selected, self.ascension_waits) = (String::new(), false, 0);
        self.card_skips.clear();
        self.potion_swaps.clear();
        self.selected.clear();
    }
}

// ------------------------------------------------------------- test hooks
thread_local! {
    static DECK_VALUE: RefCell<Option<Rc<dyn Fn(&Value) -> f64>>> = const { RefCell::new(None) };
    static REWARD_BAR: RefCell<Option<Rc<dyn Fn(i64, Option<i64>) -> f64>>> = const { RefCell::new(None) };
    static CARD_SELECT: RefCell<Option<Rc<dyn Fn(&Value, &mut Memory) -> Vec<Action>>>> = const { RefCell::new(None) };
    static UNKNOWN_COST_NOW: RefCell<Option<IndexMap<i64, f64>>> = const { RefCell::new(None) };
    static SESSION: Cell<Option<i64>> = const { Cell::new(None) };
    static EASE: Cell<f64> = const { Cell::new(0.0) };
}

/// How much of ELITE_COST and ELITE_MORE applies (1 at Ascension 0; 0 from EASE_BELOW, in the first game, and with no ascension on screen); set by the screens that walk the map.
fn note_ease(state: &Value) {
    let asc = as_int(&state["run"]["ascension"]).filter(|_| crate::games::active() == "sts2");
    EASE.with(|e| e.set(asc.map_or(0.0, |asc| (1.0 - asc as f64 / EASE_BELOW.get().max(1) as f64).clamp(0.0, 1.0))));
}

/// Puts the earlier `deck_value` back when dropped.
#[must_use = "the override ends when this is dropped"]
pub struct DeckValueGuard(Option<Rc<dyn Fn(&Value) -> f64>>);

impl Drop for DeckValueGuard {
    fn drop(&mut self) {
        DECK_VALUE.with(|h| *h.borrow_mut() = self.0.take());
    }
}

/// `mock.patch.object(strategy, "deck_value", f)`: `f` rates every card this module asks about (not those decks.rs or the events
/// ask about), on this thread, until the guard is dropped.
pub fn with_deck_value_hook(f: impl Fn(&Value) -> f64 + 'static) -> DeckValueGuard {
    DeckValueGuard(DECK_VALUE.with(|h| h.borrow_mut().replace(Rc::new(f))))
}

/// `cards::deck_value`, as this module reads it (see [`with_deck_value_hook`]).
fn deck_value(card: &Value) -> f64 {
    match DECK_VALUE.with(|h| h.borrow().clone()) {
        Some(f) => f(card),
        None => crate::cards::deck_value(card),
    }
}

/// Puts the earlier `reward_bar` back when dropped.
#[must_use = "the override ends when this is dropped"]
pub struct RewardBarGuard(Option<Rc<dyn Fn(i64, Option<i64>) -> f64>>);

impl Drop for RewardBarGuard {
    fn drop(&mut self) {
        REWARD_BAR.with(|h| *h.borrow_mut() = self.0.take());
    }
}

/// `mock.patch.object(strategy, "reward_bar", f)`: on this thread, until the guard is dropped.
pub fn with_reward_bar_hook(f: impl Fn(i64, Option<i64>) -> f64 + 'static) -> RewardBarGuard {
    RewardBarGuard(REWARD_BAR.with(|h| h.borrow_mut().replace(Rc::new(f))))
}

/// `decks::reward_bar`, as this module reads it (see [`with_reward_bar_hook`]).
pub fn reward_bar(deck_size: i64, act: Option<i64>) -> f64 {
    match REWARD_BAR.with(|h| h.borrow().clone()) {
        Some(f) => f(deck_size, act),
        None => crate::run::decks::reward_bar(deck_size, act),
    }
}

/// Puts the earlier `card_select` back when dropped.
#[must_use = "the override ends when this is dropped"]
pub struct CardSelectGuard(Option<Rc<dyn Fn(&Value, &mut Memory) -> Vec<Action>>>);

impl Drop for CardSelectGuard {
    fn drop(&mut self) {
        CARD_SELECT.with(|h| *h.borrow_mut() = self.0.take());
    }
}

/// `mock.patch.object(strategy, "card_select", f)`: `f` answers every `strategy::card_select` on this thread until the guard is
/// dropped (`strategy::_card_select` is the handler itself).
pub fn with_card_select_hook(f: impl Fn(&Value, &mut Memory) -> Vec<Action> + 'static) -> CardSelectGuard {
    CardSelectGuard(CARD_SELECT.with(|h| h.borrow_mut().replace(Rc::new(f))))
}

/// Puts the earlier `UNKNOWN_COST` back when dropped.
#[must_use = "the override ends when this is dropped"]
pub struct UnknownCostGuard(Option<IndexMap<i64, f64>>);

impl Drop for UnknownCostGuard {
    fn drop(&mut self) {
        UNKNOWN_COST_NOW.with(|h| *h.borrow_mut() = self.0.take());
    }
}

/// `mock.patch.object(strategy, "UNKNOWN_COST", table)`: on this thread, until the guard is dropped.
pub fn with_unknown_cost(table: IndexMap<i64, f64>) -> UnknownCostGuard {
    UnknownCostGuard(UNKNOWN_COST_NOW.with(|h| h.borrow_mut().replace(table)))
}

/// `UNKNOWN_COST.get(act, 0.0)`, from the table in force.
fn unknown_cost(act: i64) -> f64 {
    UNKNOWN_COST_NOW.with(|h| match &*h.borrow() {
        Some(table) => table.get(&act).copied().unwrap_or(0.0),
        None => UNKNOWN_COST.get(&act).copied().unwrap_or(0.0),
    })
}

// ------------------------------------------------------------ small helpers
fn act_(name: &str, params: Value) -> Action {
    (name.to_string(), params)
}

/// `isinstance(x, int)` (a bool is one), and the int.
fn as_int(v: &Value) -> Option<i64> {
    match v {
        Value::Bool(b) => Some(*b as i64),
        other if other.is_int() => other.as_i64(),
        _ => None,
    }
}

/// `d.get(key, True)`, as a truth value.
fn get_or_true(d: &Value, key: &str) -> bool {
    d.get(key).is_none_or(|x| x.truthy())
}

/// `int(c.get("index", 0))`.
fn index_of(c: &Value) -> i64 {
    c["index"].int()
}

/// `(d.get("col"), d.get("row"))` where both are ints (the only keys a map's nodes have).
fn col_row(d: &Value) -> Option<(i64, i64)> {
    Some((d["col"].as_i64()?, d["row"].as_i64()?))
}

/// `tuple(c)` for a child `[col, row]`.
fn pair(c: &Value) -> Option<(i64, i64)> {
    match c.list() {
        [col, row] => Some((col.as_i64()?, row.as_i64()?)),
        _ => None,
    }
}

/// `a == b` for two JSON values as the original compares what they stand for (1 == 1.0).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

/// `sorted(items, key=key)` / `sorted(items, key=key, reverse=True)`: the key asked once for each item, in order; stable.
fn sorted_by<K: PartialOrd>(items: impl IntoIterator<Item = Value>, mut key: impl FnMut(&Value) -> K, reverse: bool) -> Vec<Value> {
    let mut keyed: Vec<(K, Value)> = items.into_iter().map(|c| (key(&c), c)).collect();
    let cmp = |a: &K, b: &K| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal);
    if reverse {
        keyed.sort_by(|a, b| cmp(&b.0, &a.0));
    } else {
        keyed.sort_by(|a, b| cmp(&a.0, &b.0));
    }
    keyed.into_iter().map(|t| t.1).collect()
}

/// `f"{_where(state)}"`: the tuple as the original prints it.
fn where_repr(state: &Value) -> String {
    let run = &state["run"];
    format!("({}, {})", base::repr_of(&run["act"]), base::repr_of(&run["floor"]))
}

/// (the act, the floor) the state is on.
pub(crate) fn _where(state: &Value) -> Where {
    let run = &state["run"];
    (run["act"].as_i64(), run["floor"].as_i64())
}

/// (the player, HP, Max HP).
fn _vitals(state: &Value) -> (&Value, i64, i64) {
    let p = &state["player"];
    (p, p["hp"].int(), 1.max(if p["max_hp"].truthy() { p["max_hp"].int() } else { 1 }))
}

/// The names of the menu options that can be chosen (they come either as strings or as {name, enabled} objects).
pub(crate) fn _option_names(options: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for o in options.list() {
        if let Value::String(s) = o {
            out.push(s.clone());
        } else if o.is_object() && get_or_true(o, "enabled") && o["name"].truthy() {
            out.push(base::str_of(&o["name"]));
        }
    }
    out
}

#[cfg(test)]
mod tests;

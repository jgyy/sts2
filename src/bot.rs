//! Main loop: read state, decide, act, repeat. One Bot plays run after run.
//!
//! The loop itself is here; what the bot tracks through a fight is in `fight`, what it notes of each state and each finished
//! run in `notes`.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use indexmap::IndexMap;
use serde_json::{json, Value};
use sha1::{Digest, Sha1};

use crate::base::{self, JsonExt};
use crate::cards;
use crate::client::{Game, GameUnavailable};
use crate::fight::bossfight::BossWatch;
use crate::fightrecord::FightWatch;
use crate::learn;
use crate::logging::Logger;
use crate::proc::{self, KeyboardInterrupt};
use crate::run::strategy::{self, Memory, Where};
use crate::run::{events, modes, relics};
use crate::Action;

mod fight;
mod notes;

static LOG: Logger = Logger::new("sts2bot");

const COMBAT_STATES: [&str; 3] = ["monster", "elite", "boss"];
const RECENT_RUNS: usize = 40; // runs whose characters the rotation looks back over (strategy.choose_character)
const MAX_STRIKES: i64 = 2; // failed attempts before an action is shelved for the current state
                            // A room that is still opening (x16 on the game's clock: "Rest site room is not open", "Event room is not open") refuses its
                            // choices for a moment. That is no verdict on the action: shelving the best option after two tries made the bot take the
                            // next best (2026-12-13: Smith at 21/71 HP before the last boss, with Rest ranked first). It waits this many tries instead.
const NOT_OPEN_WAITS: i64 = 80;
// The same action accepted this often on one floor outside a fight is a loop between two screens (2026-12-02: a boss chest
// opened, its relics skipped, the chest shown shut again, 100 times in 40 s): shelved there for good.
const REPEAT_LIMIT: i64 = 30;
const FRESH: f64 = 0.05; // a state the wait for the last action fetched this recently is the next step's (one request less a play)
const PACE_STEPS: i64 = 1000; // steps between pace lines in the log
const ROOM_PAUSE: f64 = 0.1; // after leaving a room or buying; between looks while a room loads (StS2)
const ROOM_POLL: f64 = 0.06;
const FIGHT_POLL: f64 = 0.08; // seconds between looks in a fight when there is nothing to send (2026-11-25: the 0.2 s poll held up every turn's start and end)
const MAX_PLAYS_PER_TURN: i64 = 40;
const _VOLATILE: [&str; 2] = ["is_hovered", "is_highlighted"];
/// Cards a relic or an enemy shuffles in when a fight starts (the piles do not say what type a card is).
const NOT_OURS: [&str; 11] = ["Dazed", "Wound", "Burn", "Slimed", "Soot", "Debris", "Infection", "Toxic", "Void", "Wither", "Frantic Escape"];

/// Nothing the bot tries changes the game any more: for how long, and on what screen.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("{0}")]
pub struct Stuck(pub String);

/// What ends a `step` or a `run` early: the original's exceptions out of the loop (the supervisor tells them apart).
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum BotError {
    /// Nothing the bot tries changes the game any more.
    #[error(transparent)]
    Stuck(#[from] Stuck),
    /// The game (or the bridge mod inside it) is not answering.
    #[error(transparent)]
    GameUnavailable(#[from] GameUnavailable),
    /// Ctrl+C, or SIGTERM from systemd (the original's KeyboardInterrupt: `proc::stopped()`).
    #[error(transparent)]
    Interrupted(#[from] KeyboardInterrupt),
    /// The machine failed us: a program that could not be run, started or stopped (`ps`, `pkill`, the game itself).
    #[error("{0}")]
    System(String),
}

impl From<anyhow::Error> for BotError {
    fn from(e: anyhow::Error) -> Self {
        BotError::System(format!("{e:#}"))
    }
}

/// `{k: _scrub(v) for k, v in obj.items() if k not in _VOLATILE}`, all the way down.
fn _scrub(obj: &Value) -> Value {
    match obj {
        Value::Object(m) => Value::Object(m.iter().filter(|(k, _)| !_VOLATILE.contains(&k.as_str())).map(|(k, v)| (k.clone(), _scrub(v))).collect()),
        Value::Array(a) => Value::Array(a.iter().map(_scrub).collect()),
        other => other.clone(),
    }
}

/// `json.dumps(x, sort_keys=True)`.
fn dumps_sorted(v: &Value) -> String {
    base::Dumps { sort_keys: true, ..Default::default() }.dumps(v)
}

/// The state's SHA-1, hover marks left out: equal for two states that show the same.
fn fingerprint(state: &Value) -> String {
    let raw = dumps_sorted(&_scrub(state));
    Sha1::digest(raw.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// the original's `a == b` for two values out of the game's JSON: numbers (and bools) by what they count, the rest as they are.
fn _eq(a: &Value, b: &Value) -> bool {
    let num = |v: &Value| match v {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(*b as i64 as f64),
        _ => None,
    };
    match (num(a), num(b)) {
        (Some(x), Some(y)) => x == y,
        (None, None) => a == b,
        _ => false,
    }
}

/// `state.get("state_type") in COMBAT_STATES`.
fn in_combat(kind: &Value) -> bool {
    kind.as_str().is_some_and(|k| COMBAT_STATES.contains(&k))
}

/// The game the bot plays through: the bridge mod's client, or a test's fake game. Shared: the supervisor
/// pings and configures the same game, and a test reads what its fake game was asked (`Rc::new(RefCell::new(FakeGame::new()))`).
pub type SharedGame = Rc<RefCell<dyn Game>>;

/// (act, floor, round): a turn of a fight. (the original's `()` before the first one: None.)
type TurnKey = (Where, Value);

/// (act, floor, action, its parameters as JSON): a request, where it was made.
pub type Sent = (Value, Value, String, String);

/// What an enemy has done in this fight: (damage it has aimed at us, rounds seen).
pub type Threat = (i64, i64);

/// `Bot.progress()`: (runs finished, act, floor) — without the act and floor before the first room is seen. Prints as the original's tuple.
#[derive(Clone, Debug, PartialEq)]
pub struct Progress(pub i64, pub Option<Where>);

impl std::fmt::Display for Progress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let none = |x: Option<i64>| x.map_or("None".to_string(), |n| n.to_string());
        match self.1 {
            Some((act, floor)) => write!(f, "({}, {}, {})", self.0, none(act), none(floor)),
            None => write!(f, "({},)", self.0),
        }
    }
}

/// The keyword arguments of `Bot(client, ...)`, with the original's defaults.
pub struct BotArgs {
    /// who plays: a character's name, or "auto" (the rotation)
    pub character: String,
    /// every run a standard one at this ascension, the characters in turn (None: climb, as `character` says)
    pub ascension: Option<i64>,
    /// where runs.jsonl, fights.jsonl and the learned tables are kept (None: nowhere)
    pub log_dir: Option<PathBuf>,
    /// seconds between looks when there is nothing to send (and the longest any look waits)
    pub poll: f64,
    /// seconds to wait for an action to show
    pub settle: f64,
    /// seconds without any change before the bot gives up (`Stuck`)
    pub stuck_timeout: f64,
    /// try different settings from run to run and learn which work (learn.Knobs)
    pub tune: bool,
    /// (None: `time.monotonic`)
    pub clock: Option<Box<dyn Fn() -> f64>>,
    /// (None: `time.sleep`, cut short when the process is told to stop)
    pub sleep: Option<Box<dyn Fn(f64)>>,
}

impl Default for BotArgs {
    fn default() -> Self {
        BotArgs { character: "auto".to_string(), ascension: None, log_dir: None, poll: 0.4, settle: 3.0, stuck_timeout: 300.0, tune: false, clock: None, sleep: None }
    }
}

/// The bot: plays the game it is given, run after run, and remembers what it needs to (see `BotArgs` for the settings).
pub struct Bot {
    client: SharedGame,
    /// who plays: a character's name, or "auto"
    pub character: String,
    /// where its records are kept (None: nowhere)
    pub log_dir: Option<PathBuf>,
    /// seconds between looks when there is nothing to send (and the longest any look waits)
    pub poll: f64,
    // Pauses after leaving a room or buying, and between looks while a room loads: faster crashed StS2.
    // 0.4 and 0.15 until 2026-11-26 (user: "reduce the delay to select the next floor"): the map shows 0.25 s after a proceed and
    // a floor took 2.3 s, a quarter of it between the rewards and the next room; the mod has guarded its scene walks since.
    /// seconds of pause after leaving a room, buying or embarking
    pub room_pause: f64,
    /// seconds between looks while a room loads
    pub room_poll: f64,
    /// seconds between looks in a fight when there is nothing to send
    pub fight_poll: f64,
    /// seconds between looks for what an action did (0.03 until 2026-12-01: half of every step at a fast clock)
    pub change_poll: f64,
    _seen: (f64, Option<Value>), // (when, state) the last wait for an action to show ended on
    settle: f64,
    travel_settle: f64,
    /// seconds to wait for an action that may change nothing (ticking a grid card)
    pub quiet_settle: f64,
    choose_settle: f64,
    /// after two crashes in one place (a `progress()`): act slowly there until then (on the bot's clock)
    pub careful_until: f64,
    /// ... the place (None: anywhere)
    pub careful_at: Option<Progress>,
    _crashed: Vec<Sent>, // (act, floor, action, params) asked last before a crash: the game reloads that room, so avoid it there (a set)
    /// the last request outside a fight since the game was (re)started (what a crash is blamed on)
    pub _last_sent: Option<Sent>,
    /// the game clock's speed-up (0: none), re-sent every few seconds: boss fights reset it
    pub time_scale: f64,
    _scale_at: f64,
    /// seconds without any change before a step gives up (`Stuck`)
    pub stuck_timeout: f64,
    clock: Box<dyn Fn() -> f64>,
    sleep: Box<dyn Fn(f64)>,
    _pace: IndexMap<&'static str, f64>, // wall seconds by kind of work since the last pace line (`run`): where a run's time goes

    /// what the run's choices go by: the deck, the picks, the characters' ascensions ...
    pub mem: Memory,
    card_stats: Rc<RefCell<learn::CardStats>>,
    _upgrades: Rc<RefCell<HashMap<String, Option<f64>>>>, // card id -> what its upgrade adds (None: the game could not say)
    knobs: learn::Knobs,
    _knobs_whole_run: bool,                      // the settings in force were there from the run's first floor
    _blitz_saved: Option<IndexMap<String, f64>>, // the settings modes::BLITZ_KNOBS replaced for this Blitz run
    /// try different settings from run to run and learn which work
    pub tune: bool,
    max_runs: Option<i64>,
    /// set by the supervisor to drop a run that keeps hanging
    pub abandon_next: bool,
    /// runs finished since the bot started
    pub runs_finished: i64,
    /// ... and how many of them were won
    pub wins: i64,
    /// failed attempts by (action, params as JSON) in the current state: shelved at `MAX_STRIKES`
    pub _strikes: HashMap<(String, String), i64>,
    /// refusals of an action by a room that is not open yet, by (action, params as JSON) in the current state (`NOT_OPEN_WAITS`)
    _not_open: HashMap<(String, String), i64>,
    _dead_buys: HashMap<(String, String, String), i64>,       // purchases accepted that changed nothing, by (act, floor, item): never forgiven
    _repeats: HashMap<(String, String, String, String), i64>, // actions accepted outside fights, by (act, floor, action, params): a loop past REPEAT_LIMIT
    _last_fp: String,
    _last_change: f64,
    _last_retry: f64,
    /// the end of the last run is recorded (its end screen still up)
    pub _over_logged: bool,
    _prev_kind: Value, // (the state before this one: a run that ends straight out of a fight was lost)
    _boss_watch: BossWatch,
    _fight_watch: FightWatch, // (every fight, kept past the logs)
    // This turn: its key, plays, cards played (a potion is not one of the "3 cards each turn") and their names (the Fool's Melodies).
    _turn_key: Option<TurnKey>,
    _turn_plays: i64,
    _turn_cards: i64,
    _turn_names: Vec<String>,
    _stuck: BTreeSet<String>, // enemies holding a Fool's Arrow, and whether one came out this turn (Yah!'s energy is spent then)
    /// a Fool's Arrow has come out of an enemy this turn
    pub _dislodged: bool,
    _fight_state: Option<Value>, // the combat state as the planner last saw it (for a potion's offer of cards)
    _turn_energy: i64,           // energy when we last looked at this turn
    /// (cards played, energy left) for each turn ended in this fight
    pub _turns: Vec<(i64, i64)>,
    /// (act, floor) of the last room seen
    pub _last_where: Option<Where>,
    _seen_powers: HashSet<String>,
    _wins_seen: Option<i64>, // the game's win counter when we last looked
    _wins_asked: bool,       // asked once for a run already under way
    _timeline_idle: i64,     // Timeline clicks in a row that changed nothing
    _facing: Value,          // enemy we last aimed at, in this fight
    _facing_fight: Option<Where>,
    /// enemy id -> what it has done in this fight
    pub _threat: IndexMap<String, Threat>,
    _threat_fight: Option<Where>,
    _revive_fight: Option<Where>,                    // the fight in which the enemy last seen revives when beaten
    _end_check: Option<(TurnKey, i64, Vec<String>)>, // the hand we last thought of ending the turn on
    /// the hand we last played a card from (`Bot::_hand_sig`; null: none)
    pub _played_from: Value,
    _fight_kind: String, // monster, elite or boss: the fight we were last in
    _played_at: f64,
}

impl Bot {
    /// `Bot(client, character="auto", log_dir=None, poll=0.4, settle=3.0, stuck_timeout=300.0, tune=False, clock=time.monotonic, sleep=time.sleep)`.
    pub fn new(client: SharedGame, args: BotArgs) -> Bot {
        let BotArgs { character, ascension, log_dir, poll, settle, stuck_timeout, tune, clock, sleep } = args;
        let clock: Box<dyn Fn() -> f64> = clock.unwrap_or_else(|| Box::new(proc::monotonic));
        let sleep: Box<dyn Fn(f64)> = sleep.unwrap_or_else(|| {
            Box::new(|seconds| {
                let _ = proc::sleep(seconds); // (left early when we are told to stop: the loop then sees `proc::stopped()`)
            })
        });

        let runs = log_dir.as_ref().map(|d| d.join("runs.jsonl"));
        let mut mem = Memory::new();
        mem.pin_ascension = ascension;
        let card_stats = Rc::new(RefCell::new(learn::CardStats::new(log_dir.as_ref().map(|d| d.join("card_stats.json")))));
        mem.card_stats = Some(card_stats.clone());
        if let Some(runs) = &runs {
            learn::seed_from_history(&mut card_stats.borrow_mut(), Some(runs));
            let mut recent = Vec::new(); // (the rotations go on across restarts)
            for r in learn::history(Some(runs)) {
                mem.modes.note(&r);
                if modes::standard(&r) {
                    recent.push(r["character"].text());
                }
            }
            mem.recent = recent[recent.len().saturating_sub(RECENT_RUNS)..].to_vec();
        }
        relics::load(runs.as_deref(), events::_ANCIENT.keys()); // what the Ancients' relics did in our runs
        let _upgrades: Rc<RefCell<HashMap<String, Option<f64>>>> = Rc::new(RefCell::new(HashMap::new()));
        {
            let (client, upgrades) = (client.clone(), _upgrades.clone());
            mem.upgrade_gain = Some(Rc::new(move |card: &Value| _upgrade_gain(&client, &upgrades, card)));
        }
        let mut knobs = learn::Knobs::new(log_dir.as_ref().map(|d| d.join("tuning.json")), None);
        if tune {
            knobs.draw();
        }
        let (_last_change, _last_retry) = (clock(), clock());
        let _fight_watch = FightWatch::new(log_dir.as_ref().map(|d| d.join("fights.jsonl")));
        Bot {
            client,
            character,
            log_dir,
            poll,
            room_pause: ROOM_PAUSE,
            room_poll: ROOM_POLL,
            fight_poll: FIGHT_POLL,
            change_poll: 0.03,
            _seen: (0.0, None),
            settle,
            travel_settle: 8.0,
            quiet_settle: 0.3,
            choose_settle: 0.5,
            careful_until: 0.0,
            careful_at: None,
            _crashed: Vec::new(),
            _last_sent: None,
            time_scale: 0.0,
            _scale_at: 0.0,
            stuck_timeout,
            clock,
            sleep,
            _pace: IndexMap::new(),
            mem,
            card_stats,
            _upgrades,
            knobs,
            _knobs_whole_run: false,
            _blitz_saved: None,
            tune,
            max_runs: None,
            abandon_next: false,
            runs_finished: 0,
            wins: 0,
            _strikes: HashMap::new(),
            _not_open: HashMap::new(),
            _dead_buys: HashMap::new(),
            _repeats: HashMap::new(),
            _last_fp: String::new(),
            _last_change,
            _last_retry,
            _over_logged: false,
            _prev_kind: Value::Null,
            _boss_watch: BossWatch::new(),
            _fight_watch,
            _turn_key: None,
            _turn_plays: 0,
            _turn_cards: 0,
            _turn_names: Vec::new(),
            _stuck: BTreeSet::new(),
            _dislodged: false,
            _fight_state: None,
            _turn_energy: 0,
            _turns: Vec::new(),
            _last_where: None,
            _seen_powers: HashSet::new(),
            _wins_seen: None,
            _wins_asked: false,
            _timeline_idle: 0,
            _facing: Value::Null,
            _facing_fight: None,
            _threat: IndexMap::new(),
            _threat_fight: None,
            _revive_fight: None,
            _end_check: None,
            _played_from: Value::Null,
            _fight_kind: "monster".to_string(),
            _played_at: 0.0,
        }
    }

    /// Seconds on the bot's clock (`BotArgs::clock`).
    pub fn clock(&self) -> f64 {
        (self.clock)()
    }

    /// Wait on the bot's clock (`BotArgs::sleep`).
    fn sleep(&self, seconds: f64) {
        (self.sleep)(seconds)
    }

    /// Changes whenever the bot gets somewhere new (used to spot repeat hangs).
    pub fn progress(&self) -> Progress {
        Progress(self.runs_finished, self._last_where)
    }

    /// Acting slowly here, after crashes in this place (see `careful_until`).
    pub fn _careful(&self) -> bool {
        self.clock() < self.careful_until && (self.careful_at.is_none() || self.careful_at == Some(self.progress()))
    }

    /// The game just died: never ask its last request again in that room. True if that is something new to avoid.
    pub fn note_crash(&mut self) -> bool {
        let Some(sent) = self._last_sent.take() else { return false };
        if self.crashed_on(&sent.0, &sent.1, &sent.2, &sent.3) {
            return false;
        }
        crate::log_warning!(LOG, "the game died after {} {} at act {} floor {}: that will not be tried there again", sent.2, sent.3, base::str_of(&sent.0), base::str_of(&sent.1));
        self._crashed.push(sent);
        true
    }

    /// `(act, floor, action, params) in self._crashed`.
    fn crashed_on(&self, act: &Value, floor: &Value, action: &str, params: &str) -> bool {
        self._crashed.iter().any(|c| _eq(&c.0, act) && _eq(&c.1, floor) && c.2 == action && c.3 == params)
    }

    /// What to do in this state, the best first (the game is offered them in turn until one is accepted).
    pub fn candidates(&mut self, state: &Value) -> Vec<Action> {
        let kind = &state["state_type"];
        if kind == "menu" {
            let blitz_offered = || state["menu_screen"] == "singleplayer" && strategy::_option_names(&state["options"]).iter().any(|o| o == "blitz");
            if (state["menu_screen"] == "character_select" && !self.mem.character_selected) || blitz_offered() {
                self._refresh_ascensions(); // (the choice of a mode goes by the ascensions too)
            }
            if self.abandon_next && (!state["menu_screen"].truthy() || state["menu_screen"] == "main") {
                let names: Vec<&Value> = state["options"].list().iter().map(|o| if o.is_string() { o } else { &o["name"] }).collect();
                if names.iter().any(|n| *n == "abandon_run") {
                    return vec![("menu_select".to_string(), json!({"option": "abandon_run"}))];
                }
                // No run to abandon only once the menu offers a new one (just after a launch it lists neither for a moment).
                if !names.iter().any(|n| *n == "singleplayer") {
                    return vec![];
                }
                self.abandon_next = false;
            }
            return strategy::menu(state, &mut self.mem, &self.character);
        }
        if in_combat(kind) {
            return self._combat(state);
        }
        if kind == "fake_merchant" {
            return strategy::shop(state, &mut self.mem, "fake_merchant");
        }
        let mut own: Option<Value> = None; // (the state with what the bot adds to it)
        if kind == "hand_select" {
            let mut s = state.clone();
            s["_fight"] = json!(self._fight_kind); // the screen does not say what kind of fight it is in
            own = Some(s);
        }
        let in_fight = kind == "card_select" || (kind == "card_reward" && state["card_reward"]["in_combat"].truthy());
        if in_fight && self._turn_key.as_ref().map(|k| k.0) == Some(strategy::_where(state)) {
            let mut s = own.take().unwrap_or_else(|| state.clone());
            let mut turns: Vec<Value> = self._turns.iter().map(|t| json!([t.0, t.1])).collect();
            turns.push(json!([self._turn_cards, self._turn_energy]));
            s["_turns"] = Value::Array(turns); // ... nor how the fight has gone
            s["_fight_state"] = self._fight_state.clone().unwrap_or(Value::Null); // ... nor the enemies, the hand or the energy (a potion's offer is for this turn)
            own = Some(s);
        }
        let state = own.as_ref().unwrap_or(state);
        let mem = &mut self.mem;
        match kind.as_str().unwrap_or("") {
            "hand_select" => strategy::hand_select(state, mem),
            "rewards" => strategy::rewards(state, mem),
            "card_reward" => strategy::card_reward(state, mem),
            "map" => strategy::map_screen(state, mem),
            "event" => strategy::event(state, mem),
            "rest_site" => strategy::rest_site(state, mem),
            "shop" => strategy::shop(state, mem, "shop"),
            "treasure" => strategy::treasure(state, mem),
            "card_select" => strategy::card_select(state, mem),
            "bundle_select" => strategy::bundle_select(state, mem),
            "relic_select" => strategy::relic_select(state, mem),
            "crystal_sphere" => strategy::crystal_sphere(state),
            "game_over" => strategy::game_over(state, mem),
            "overlay" => strategy::overlay(state, mem),
            _ => vec![],
        }
    }

    /// Actions that work without the state changing (ticking a grid card, picking the highlighted character): no settle wait.
    fn _is_quiet(state: &Value, action: &str, params: &Value) -> bool {
        if action == "select_card" {
            return state["card_select"]["screen_type"] != "choose";
        }
        if action == "menu_select" && state["menu_screen"] == "character_select" {
            return !["confirm", "embark"].contains(&base::str_of(&params["option"]).as_str());
        }
        if action == "menu_select" && state["menu_screen"] == "timeline" {
            return true; // the Timeline animates between clicks; the state says nothing about it
        }
        false
    }

    /// Picking one card on a "choose 1 of 3" screen: ignored while the screen slides in, so re-sent after a short wait.
    fn _is_choose(state: &Value, action: &str) -> bool {
        action == "select_card" && state["card_select"]["screen_type"] == "choose"
    }

    /// Wait for the action to show; true if the state changed. With `leave`, until that screen is gone (the map answers during travel).
    /// (the original's defaults: `leave` None, `quiet` false, `settle` None, `slow` false.)
    fn _wait_for_change(&mut self, fp: &str, leave: Option<&str>, quiet: bool, settle: Option<f64>, slow: bool) -> Result<bool, BotError> {
        let deadline = self.clock()
            + match settle {
                Some(settle) => settle,
                None if leave.is_some() => self.travel_settle,
                None if quiet => self.quiet_settle,
                None => self.settle,
            };
        let mut changed = false;
        // Ask less often while a room loads (a state request walks the scene being rebuilt; rapid polling crashed the game).
        let mut pause = (if leave.is_some() || slow { self.room_poll } else { self.change_poll }).min(self.poll);
        if self._careful() {
            pause = pause.max(0.5);
        }
        while self.clock() < deadline {
            if proc::stopped() {
                return Err(KeyboardInterrupt.into());
            }
            let t = Instant::now();
            self.sleep(pause);
            self._timed("wait", t);
            let t = Instant::now();
            let state = self.client.borrow_mut().state();
            self._timed("look", t);
            let state = state?;
            changed = changed || fingerprint(&state) != fp;
            let gone = leave.is_some_and(|leave| state["state_type"] != leave);
            self._seen = (self.clock(), Some(state)); // (the next step starts from it: asking again a moment later only costs the game a state)
            if leave.is_some() {
                if gone {
                    return Ok(true);
                }
            } else if changed {
                return Ok(true);
            }
        }
        Ok(changed)
    }

    /// One read-decide-act cycle. Returns true if an action was sent.
    pub fn step(&mut self) -> Result<bool, BotError> {
        let now = self.clock();
        if self.time_scale != 0.0 && now - self._scale_at > 3.0 {
            self._scale_at = now;
            self.client.borrow_mut().act("set_time_scale", &json!({"scale": self.time_scale}))?;
        }
        let (seen_at, seen) = std::mem::replace(&mut self._seen, (0.0, None));
        let t = Instant::now();
        let state = match seen {
            Some(seen) if now - seen_at <= FRESH => Ok(seen),
            _ => self.client.borrow_mut().state(),
        };
        self._timed("look", t);
        let state = state?;
        let fp = fingerprint(&state);
        if fp != self._last_fp {
            (self._last_fp, self._last_change, self._last_retry) = (fp.clone(), now, now);
            self._strikes.clear();
            self._not_open.clear();
        } else if now - self._last_change > self.stuck_timeout {
            return Err(Stuck(format!("no change for {:.0}s in state {}", self.stuck_timeout, base::repr_of(&state["state_type"]))).into());
        } else if now - self._last_retry > 8.0 {
            // clicks sent mid-animation are ignored; try again soon
            self._last_retry = now;
            self._strikes.clear(); // give shelved actions another go
            self.client.borrow_mut().refresh()?; // (and the state is asked for anew)
        }

        self._note_state(&state);
        if self._done() {
            return Ok(false);
        }
        let t = Instant::now();
        let mut todo = self.candidates(&state);
        self._timed("plan", t);
        let run = &state["run"];
        let (act, floor) = (&run["act"], &run["floor"]);
        if !self._crashed.is_empty() {
            let suspect = |a: &Action| self.crashed_on(act, floor, &a.0, &dumps_sorted(&a.1));
            if todo.iter().any(|a| !suspect(a)) {
                todo = todo.iter().filter(|a| !suspect(a)).cloned().collect(); // (when it is all there is to do, it is done again)
            }
        }
        for (action, params) in todo {
            let key = (action.clone(), dumps_sorted(&params));
            if self._strikes.get(&key).copied().unwrap_or(0) >= MAX_STRIKES {
                continue;
            }
            let buy = (action == "shop_purchase").then(|| (base::json_dumps(act), base::json_dumps(floor), key.1.clone()));
            if buy.as_ref().is_some_and(|buy| self._dead_buys.get(buy).copied().unwrap_or(0) >= MAX_STRIKES) {
                continue;
            }
            // (a fight's own screens repeat for as long as it lasts: Well-Laid Plans' Retain or Nilry's Codex every turn)
            let fight_screen = state["state_type"] == "hand_select" || state["card_reward"]["in_combat"].truthy() || action.starts_with("combat_");
            let counted = floor.as_i64().is_some_and(|f| f > 0) && !in_combat(&state["state_type"]) && !fight_screen && !["menu_select", "choose_map_node"].contains(&action.as_str());
            let repeat = counted.then(|| (base::json_dumps(act), base::json_dumps(floor), key.0.clone(), key.1.clone()));
            if repeat.as_ref().is_some_and(|r| self._repeats.get(r).copied().unwrap_or(0) >= REPEAT_LIMIT) {
                continue;
            }
            if action != "menu_select" {
                // (a request made in a fight clears the record: a crash there must not be blamed on an earlier request, such as a hand-select confirm)
                self._last_sent = (!in_combat(&state["state_type"])).then(|| (act.clone(), floor.clone(), key.0.clone(), key.1.clone()));
            }
            let t = Instant::now();
            let result = self.client.borrow_mut().act(&action, &params);
            self._timed("act", t);
            let result = result?;
            if result["status"] == "error" || result.has("error") {
                let error = base::str_of(&result["error"]);
                let waits = if error.contains("is not open") { Some(self._not_open.entry(key.clone()).or_insert(0)) } else { None };
                let waiting = waits.is_some_and(|w| {
                    *w += 1;
                    *w <= NOT_OPEN_WAITS
                });
                if !waiting {
                    *self._strikes.entry(key).or_insert(0) += 1;
                }
                crate::log_debug!(LOG, "{} {} rejected: {}", action, base::repr_of(&params), error);
                self.sleep(self.poll.min(0.15));
                return Ok(true);
            }
            crate::log_debug!(LOG, "{} {} -> {}", action, base::repr_of(&params), base::str_of(&result["message"]));
            if let Some(r) = repeat {
                let n = self._repeats.entry(r).or_insert(0);
                *n += 1;
                if *n == REPEAT_LIMIT {
                    crate::log_warning!(LOG, "{} {} sent {} times on this floor: a loop, not tried here again", action, base::repr_of(&params), REPEAT_LIMIT);
                }
            }
            self._after_success(&state, &action, &params);
            if action == "menu_select" && state["menu_screen"] == "timeline" {
                self._after_timeline_click(&params, &result);
            }
            let (quiet, choose) = (Bot::_is_quiet(&state, &action, &params), Bot::_is_choose(&state, &action));
            // Leaving a room, buying and embarking rebuild the scene (rapid polling or clicks then crashed the game): pause, then poll less.
            let fragile = action == "proceed" || action == "shop_purchase";
            let embarking = action == "menu_select" && state["menu_screen"] == "character_select" && ["confirm", "embark"].contains(&base::str_of(&params["option"]).as_str());
            if (fragile || embarking) && self.room_pause != 0.0 {
                self.sleep(self.room_pause);
            }
            if self._careful() {
                self.sleep(1.0);
            }
            let leave = if action == "choose_map_node" {
                Some("map")
            } else if embarking {
                Some("menu")
            } else {
                None
            };
            let changed = self._wait_for_change(&fp, leave, quiet, choose.then_some(self.choose_settle), fragile)?;
            if !quiet && !choose && !changed {
                *self._strikes.entry(key).or_insert(0) += 1; // accepted, but nothing happened
                if let Some(buy) = buy {
                    *self._dead_buys.entry(buy).or_insert(0) += 1;
                }
            }
            return Ok(true);
        }
        // Nothing to send: in a fight that is the enemy's turn or a look again for late draws, and the next look comes sooner
        // (after every card the bot already asks every 0.03 s; only a room being rebuilt needs the slow pace, see _wait_for_change).
        let fight = in_combat(&state["state_type"]) && state["battle"].truthy();
        let t = Instant::now();
        self.sleep(if fight { self.poll.min(self.fight_poll) } else { self.poll });
        self._timed("idle", t);
        Ok(false)
    }

    /// `with self._timed(kind):` — the wall time since `since` goes to that kind of work.
    fn _timed(&mut self, kind: &'static str, since: Instant) {
        *self._pace.entry(kind).or_insert(0.0) += since.elapsed().as_secs_f64();
    }

    /// Where the time went (2026-11-26: x16 on the game's clock left a floor at 2.3 s, as x6 had: the bot's own loop sets the pace).
    fn _pace_line(&mut self, steps: i64, since: Instant) {
        let wall = since.elapsed().as_secs_f64().max(1e-9);
        let mut kinds: Vec<(&'static str, f64)> = self._pace.iter().map(|(k, v)| (*k, *v)).collect();
        base::sort_by_key(&mut kinds, |kv| -kv.1);
        let parts = kinds.iter().map(|(k, v)| format!("{} {:.0}%", k, 100.0 * v / wall)).collect::<Vec<_>>().join(", ");
        crate::log_info!(LOG, "pace: {} steps in {:.0} s ({:.0} ms a step): {}", steps, wall, 1000.0 * wall / steps.max(1) as f64, parts);
        self._pace.clear();
    }

    /// Ask the game afresh at the next step (after the game was restarted or reconnected to under the bot).
    pub fn forget(&mut self) {
        self._seen = (0.0, None);
    }

    /// True once the requested number of runs is over and its end screen is dismissed.
    fn _done(&self) -> bool {
        self.max_runs.is_some_and(|max_runs| self.runs_finished >= max_runs) && !self._over_logged
    }

    /// Play until `max_runs` runs have finished (forever if None). Told to stop (Ctrl+C: `proc::stopped()`),
    /// it leaves between two steps with `BotError::Interrupted`, where the original's KeyboardInterrupt came out of the loop.
    pub fn run(&mut self, max_runs: Option<i64>) -> Result<(), BotError> {
        self.max_runs = max_runs;
        self._last_change = self.clock();
        self.forget();
        let (mut steps, mut since) = (0, Instant::now());
        while !self._done() {
            if proc::stopped() {
                return Err(KeyboardInterrupt.into());
            }
            self.step()?;
            steps += 1;
            if steps >= PACE_STEPS {
                self._pace_line(steps, since);
                (steps, since) = (0, Instant::now());
            }
        }
        Ok(())
    }
}

/// What upgrading this card adds, from the game's own text for both versions (`Bot._upgrade_gain`; also `Memory.upgrade_gain`,
/// which outlives any one borrow of the bot: hence the shared game and table).
fn _upgrade_gain(client: &SharedGame, upgrades: &Rc<RefCell<HashMap<String, Option<f64>>>>, card: &Value) -> Option<f64> {
    let cid = card["id"].text();
    if cid.is_empty() {
        return None;
    }
    if let Some(gain) = upgrades.borrow().get(&cid) {
        return *gain;
    }
    let entry = match client.borrow_mut().card(&cid) {
        Ok(entry) => entry,
        Err(e) => {
            // a hiccup must not hold up the choice
            crate::log_debug!(LOG, "could not look up {}: {}", cid, e);
            return None;
        }
    };
    let gain = entry.filter(|e| e.truthy() && e["base"].truthy() && e["upgraded"].truthy()).map(|e| cards::upgrade_gain(&e["base"], &e["upgraded"]));
    upgrades.borrow_mut().insert(cid, gain);
    gain
}

#[cfg(test)]
mod tests;

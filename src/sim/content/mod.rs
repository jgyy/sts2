//! # The game's content, as the engine and the run hold it
//!
//! In the original the game's content is a MODULE handed around as `game` (`run.game.CHARACTERS`, `game.make(key)`,
//! `game.DAMAGE[key](f, c)`, `game.relic_text(r)` ...). Here it is one [`Content`], built once per thread
//! ([`content`]`() -> Rc<Content>`) by `sts2::content()`, which keeps its tables (`CARDS()`, `pool(character)` ...) in
//! thread-locals of its own and fills the struct with:
//!
//! - **plain data**: `KEY`, `ACTS`, `SHORT_REASON`, `KEEP_POTIONS`, `UNKNOWN_ODDS`, `CHARACTERS`, `CARDS`, `COMMON`, `UNCOMMON`;
//! - **the card handlers** effects.rs asks for, keyed by card key (`HashMap<String, Rc<dyn Fn>>`: they are only
//!   looked up, never iterated): `DAMAGE`, `PRE`, `AFTER`, `POWER`, `PLAYABLE`;
//! - **functions** as `fn` pointers (`common::event` and `common::potion_card` are put in the struct as they are).
//!
//! A handler is called as `(g.encounter)(run, kind)`: copy the pointer (or clone the `Rc<Content>`) out of the
//! run or the fight first, `let g = f.game.clone();`, since the call borrows the run or the fight whole.
//!
//! ## How the handlers see a fight (the original's object graph, in Rust)
//!
//! - The fight OWNS the run while it lasts (`f.run`: `Run::fight` moves itself in and takes itself back), and
//!   the one random generator is the run's: the original's `f.rng` is `f.run.rng`.
//! - Enemies are indices into `f.foes` (the list only grows): `Option<usize>` for the original's `foe` or None.
//! - A card is a value in exactly one pile (`f.hand`, `f.draw`, `f.discard`, `f.exhausted`) and is told apart by
//!   its `uid`. The card BEING PLAYED is in no pile (as in the original between `hand.pop` and `put_away`): `PRE`,
//!   `AFTER`, `POWER` and `EXTRA` get it as `&mut Card` next to `&mut Fight`. `DAMAGE` and `PLAYABLE` only read:
//!   `(&Fight, &Card)`.
//! - `f.hand_pick` and `f.pile_pick` return CLONES of the cards picked (same `uid`): take the real one out of
//!   its pile with `f.take_from(Pile::Hand, uid)` or change it through `f.card_mut(uid)`.
//! - What the original hung on the objects' `__dict__` are fields: `f.nightmares`, `f.foregone`, `run.fights_in_act`,
//!   `run.act_id`, `run.bosses` (act -> the names drawn for its boss).

pub(crate) mod common;
pub(crate) mod fool;
pub mod sts2;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::cards::CardInfo;
use crate::sim::cards::{Card, CardDef};
use crate::sim::engine::{Fight, Foe};
use crate::sim::run::{Potion, Run};

/// `DAMAGE[key](f, c) -> base`: damage the text does not print.
pub type DamageRule = Rc<dyn Fn(&Fight, &Card) -> i64>;
/// `PRE[key](fight, card, foe, info) -> info`: adjusts what is read before it is done (None: nothing is done).
pub type PreRule = Rc<dyn Fn(&mut Fight, &mut Card, Option<usize>, Rc<CardInfo>) -> Option<Rc<CardInfo>>>;
/// `AFTER[key](fight, card, foe, x, dealt)`: the rest of what the card does.
pub type AfterRule = Rc<dyn Fn(&mut Fight, &mut Card, Option<usize>, i64, i64)>;
/// `POWER[key](fight, card)`: a Power played.
pub type PowerRule = Rc<dyn Fn(&mut Fight, &mut Card)>;
/// `PLAYABLE[key](fight, card)`: "Can only be played if ...".
pub type PlayableRule = Rc<dyn Fn(&Fight, &Card) -> bool>;

/// A character's start (`CHARACTERS[key]`; Slay the Spire 2's as its data has them).
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Character {
    /// "The Ironclad".
    pub title: String,
    /// Max HP.
    pub hp: i64,
    /// The starting deck's card keys.
    pub deck: Vec<String>,
    /// The starting relics.
    pub relics: Vec<String>,
    /// Orb slots (`start.get("orbs", 0)`).
    #[serde(default)]
    pub orbs: i64,
}

/// A card reward's odds by fight kind: `{"monster": [("Rare", 0.03), ...], "elite": [...]}`.
pub type Odds = IndexMap<String, Vec<(String, f64)>>;

/// An act's map as the bot reads it: (col, row) -> {col, row, type, children}.
pub type Nodes = IndexMap<(i64, i64), Value>;

/// One thing on a shop's shelf: the dict the bot is shown (`v`: index, category, price, cost, card_* ...) and
/// what the original kept beside it under `_card`, `_relic`, `_potion`.
#[derive(Clone, Debug, Default)]
pub struct Item {
    /// What the bot is shown.
    pub v: Map<String, Value>,
    /// The card for sale, if a card.
    pub card: Option<Card>,
    /// The relic's key, if a relic.
    pub relic: Option<String>,
    /// The potion, if a potion.
    pub potion: Option<Potion>,
}

impl Item {
    /// `it["price"]`.
    pub fn price(&self) -> i64 {
        self.v.get("price").and_then(|p| p.as_i64()).unwrap_or(0)
    }

    /// `it["category"]`.
    pub fn category(&self) -> &str {
        self.v.get("category").and_then(|c| c.as_str()).unwrap_or("")
    }
}

/// An option of an event the model makes up: (title, description, what it does to (run, act)).
pub type Choice = (String, String, Option<Rc<dyn Fn(&mut Run, i64)>>);

/// The game as the engine and the run hold it (the original's content module): its data and its rules.
#[allow(non_snake_case)]
pub struct Content {
    /// "sts2": what the lines of a run file say the game was.
    pub(crate) KEY: &'static str,
    /// The run's acts (the last one's boss beaten, the run is won).
    pub(crate) ACTS: i64,
    /// Whether a card too dear for the energy left is shown with the reason "EnergyCostTooHigh" (as the client gives it).
    pub(crate) SHORT_REASON: bool,
    /// Potions shown as not to be drunk in a fight (Fairy in a Bottle: it works by itself).
    pub(crate) KEEP_POTIONS: HashSet<String>,
    /// An Unknown room's starting odds of being a fight, a shop or a chest.
    pub(crate) UNKNOWN_ODDS: IndexMap<String, f64>,
    pub(crate) CHARACTERS: IndexMap<String, Character>,
    /// The card table: key -> definition.
    pub CARDS: Rc<IndexMap<String, Rc<CardDef>>>,
    /// The Common relics' keys (a shop prices them lowest).
    pub(crate) COMMON: Vec<String>,
    /// The Uncommon ones.
    pub(crate) UNCOMMON: Vec<String>,
    pub(crate) DAMAGE: HashMap<String, DamageRule>,
    pub(crate) PRE: HashMap<String, PreRule>,
    pub(crate) AFTER: HashMap<String, AfterRule>,
    pub(crate) POWER: HashMap<String, PowerRule>,
    pub(crate) PLAYABLE: HashMap<String, PlayableRule>,
    // the engine's hooks
    /// The game's own resources (Stars, Osty, Doom, Souls, Forge): `EXTRA(f, c, foe, i, xs)`.
    pub(crate) EXTRA: fn(&mut Fight, &mut Card, Option<usize>, &CardInfo, i64),
    /// As a fight starts.
    pub(crate) START: fn(&mut Fight),
    /// As our turn starts, before its draw.
    pub(crate) TURN_START: fn(&mut Fight),
    /// After the turn's draw: the cards Powers add to the hand.
    pub(crate) TURN_CARDS: fn(&mut Fight),
    /// As our turn ends, before the hand goes.
    pub(crate) TURN_END: fn(&mut Fight),
    /// After the enemies' turn.
    pub(crate) ROUND_END: fn(&mut Fight),
    /// A potion that gives a card.
    pub(crate) POTION_CARD: fn(&mut Fight, &Potion),
    /// `ON(f, what, card)`: the engine's events ("play", "exhaust", "block", "stars"), for Powers read from their
    /// text (the original's `getattr(game, "ON", None)`).
    pub(crate) ON: Option<fn(&mut Fight, &str, Option<&Card>)>,
    // cards, relics, potions
    /// `make(key, up)`: a new card of the table.
    pub(crate) make: fn(&str, bool) -> Card,
    /// A character's cards rewards and shops offer.
    pub(crate) pool: fn(&str) -> Rc<Vec<Rc<CardDef>>>,
    /// The Colorless cards shops and some cards offer.
    pub(crate) colorless: fn() -> Rc<Vec<Rc<CardDef>>>,
    pub(crate) relic_text: fn(&str) -> String,
    /// What a relic does as it is picked up (Max HP, gold, cards, other relics...).
    pub(crate) relic_pickup: fn(&mut Run, &str),
    /// `random_relic(run, chest=False)`.
    pub(crate) random_relic: fn(&mut Run, bool) -> String,
    pub(crate) random_curse: fn(&mut Run) -> Card,
    pub(crate) random_potion: fn(&mut Run) -> Potion,
    // the run
    /// The Ascension's changes to the start (fewer potion slots, a curse).
    pub(crate) setup_run: fn(&mut Run),
    /// `max_hp_penalty(asc, character)`: Max HP the Ascension takes off.
    pub(crate) max_hp_penalty: fn(i64, &str) -> i64,
    /// The HP a run starts with.
    pub(crate) start_hp: fn(&Run) -> i64,
    /// The share of missing HP healed after an act's boss.
    pub boss_heal: fn(&Run) -> f64,
    /// Neow's choice.
    pub(crate) run_start: fn(&mut Run),
    pub(crate) act_start: fn(&mut Run),
    pub(crate) make_map: fn(&mut Run) -> Nodes,
    /// `encounter(run, kind)`: the monsters of the next fight of this kind ("monster", "elite", "boss").
    pub(crate) encounter: fn(&mut Run, &str) -> Vec<Foe>,
    /// `spawn(key, f, minion=False, hp=None)`.
    pub(crate) spawn: fn(&str, &mut Fight, bool, Option<i64>) -> Foe,
    /// What a fight won gives at once (Burning Blood's heal...).
    pub(crate) fight_won: fn(&mut Run, &Fight),
    /// What an act's boss beaten gives (a boss relic, a Rare card reward).
    pub(crate) boss_won: fn(&mut Run),
    /// `fight_gold(run, kind)`.
    pub(crate) fight_gold: fn(&mut Run, &str) -> i64,
    /// `card_choices(run, kind)`: a card reward.
    pub(crate) card_choices: fn(&mut Run, &str) -> Vec<Card>,
    /// A rest site's options as the bot is shown them.
    pub(crate) rest_options: fn(&mut Run) -> Vec<Value>,
    pub(crate) shop_stock: fn(&mut Run) -> Vec<Item>,
    /// An Unknown room that is an event.
    pub(crate) event: fn(&mut Run),
}

thread_local! {
    static CONTENT: Rc<Content> = Rc::new(sts2::content());
}

/// The game's content, built once per thread: the original's `importlib.import_module("sim.content.sts2")`.
pub fn content() -> Rc<Content> {
    CONTENT.with(Rc::clone)
}

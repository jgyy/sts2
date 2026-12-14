//! Slay the Spire 2 (v0.111.1), as the simulator plays it: cards, monsters, potions and relic names from sts2_data.json.
//!
//! Powers are read from their own text: "At the start of your turn, X", "At the end of your turn, X", "Whenever you
//! play a card/an Attack/a Skill/a Power, X", "Whenever a card is Exhausted, X", "Whenever you gain Block, X", "Gain
//! \[E\] at the start of each turn", and what they do at once; X is done as a card with that text would do it.
//!
//! The parts: `cards` (what cards do beyond what the engine's generic part reads),
//! `powers` (Powers read from their text, and the engine's hooks), `foes` (the monsters, built from the data) and `run`
//! (relics, potions, the Ancients, the map, the encounters, the rewards). This file keeps the data, the card table and
//! the characters, and builds the [`Content`].
//!
//! (the original module's tables are functions here, built once per thread: `DATA()`, `CARDS()`, `COMMON()` ...; see
//! sim/content/mod.rs for how a game's content is held.)

#![allow(non_snake_case)]

mod cards;
mod foes;
mod powers;
mod run;
#[cfg(test)]
mod tests;

pub use run::{_new, boss_names, boss_of, encounter_named};

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use indexmap::IndexMap;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::sim::cards::{Card, CardDef};
use crate::sim::content::{common, fool, Character, Content, Odds};

const KEY: &str = "sts2";
const ACTS: i64 = 3;
const SHORT_REASON: bool = true; // (the mod says why a card cannot be played: "EnergyCostTooHigh")
const KEEP_POTIONS: &[&str] = &["FAIRY_IN_A_BOTTLE"];

/// An Unknown room's odds of being a fight, a shop or a chest at the start of an act (else an event; each grows by
/// this much every time the room turns out to be something else).
fn UNKNOWN_ODDS() -> IndexMap<String, f64> {
    [("Monster", 0.1), ("Shop", 0.03), ("Treasure", 0.02)].into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

/// A card reward's rarity odds by fight kind (a boss's reward is all Rare).
pub fn CARD_ODDS() -> Odds {
    let row = |odds: &[(&str, f64)]| odds.iter().map(|(r, p)| (r.to_string(), *p)).collect::<Vec<_>>();
    IndexMap::from([("monster".to_string(), row(&[("Rare", 0.03), ("Uncommon", 0.37), ("Common", 0.60)])), ("elite".to_string(), row(&[("Rare", 0.10), ("Uncommon", 0.40), ("Common", 0.50)]))])
}

/// The characters a model run may play ("Main" is not one: the data's name for the shared cards).
const PLAYED: &[&str] = &["Main", "IRONCLAD", "SILENT", "DEFECT", "NECROBINDER", "REGENT", "FOOL"];

/// The game's data as the file has it (the original reads sts2_data.json next to the module; here it is built in).
const DATA_TEXT: &str = include_str!("sts2_data.json");

/// A7's card odds: half the rare chance, the other half to commons.
fn _scarce(odds: &[(String, f64)]) -> Vec<(String, f64)> {
    let rare = odds.iter().rev().find(|(r, _)| r == "Rare").map_or(0.0, |(_, p)| *p);
    odds.iter()
        .map(|(r, p)| {
            (
                r.clone(),
                if r == "Rare" {
                    p / 2.0
                } else if r == "Common" {
                    p + rare / 2.0
                } else {
                    *p
                },
            )
        })
        .collect()
}

/// The card odds from Ascension 7: half the Rare chance, the other half moved to Common.
pub fn SCARCE_ODDS() -> Odds {
    CARD_ODDS().iter().map(|(k, v)| (k.clone(), _scarce(v))).collect()
}

/// A card of the data: name, character, type, cost, upgraded cost, rarity, target, text, upgraded text, keywords,
/// upgraded keywords, Star cost and upgraded Star cost (None: no Stars).
#[derive(Deserialize)]
struct CardRow(String, String, String, i64, i64, String, String, String, String, Vec<String>, Vec<String>, Option<i64>, Option<i64>);

/// An act of the data: its map's rows, how many weak fights open it, and its encounters by pool.
#[derive(Deserialize)]
struct Act {
    id: String,
    map_rooms: i64,
    weak_fights: i64,
    weak: Vec<String>,
    normal: Vec<String>,
    elite: Vec<String>,
    boss: Vec<String>,
}

impl Act {
    /// The encounters of a pool ("weak", "normal", "elite", "boss").
    fn pool(&self, name: &str) -> &[String] {
        match name {
            "weak" => &self.weak,
            "normal" => &self.normal,
            "elite" => &self.elite,
            "boss" => &self.boss,
            other => panic!("KeyError: {other}"),
        }
    }
}

/// An encounter of the data: its monsters and, for a randomized one, the monsters each may be drawn from.
#[derive(Deserialize)]
struct Encounter {
    monsters: Vec<String>,
    options: Vec<String>,
    randomized: bool,
}

/// sts2_data.json (its "meta" left out); the tables that are drawn from keep the file's order.
#[derive(Deserialize)]
struct Data {
    cards: IndexMap<String, CardRow>,
    characters: IndexMap<String, Character>,
    /// key -> (name, rarity, text).
    relics: HashMap<String, (String, String, String)>,
    /// key -> (name, rarity, text).
    potions: IndexMap<String, (String, String, String)>,
    acts: Vec<Act>,
    encounters: HashMap<String, Encounter>,
    /// key -> the monster as the data has it: moves, powers and the state machine `foes` reads.
    monsters: Map<String, Value>,
}

/// The data, parsed on a thread's first use.
#[allow(clippy::expect_used, reason = "the file is built into the binary and every Slay the Spire 2 test reads it: one that does not parse is a broken build input")]
fn parse() -> Data {
    serde_json::from_str(DATA_TEXT).expect("sts2_data.json")
}

/// The card table: every card of the data but the quests.
fn _defs() -> IndexMap<String, Rc<CardDef>> {
    let data = DATA();
    let stars = |n: &Option<i64>| n.filter(|n| *n != 0);
    let mut out = IndexMap::new();
    for (key, CardRow(name, char, ctype, cost, cost_up, rarity, target, text, text_up, kws, kws_up, star, star_up)) in &data.cards {
        if ctype == "Quest" {
            continue;
        }
        out.insert(
            key.clone(),
            Rc::new(CardDef {
                key: key.clone(),
                name: name.clone(),
                r#type: ctype.clone(),
                cost: *cost,
                rarity: rarity.clone(),
                targeted: target == "AnyEnemy",
                text: text.clone(),
                text_up: text_up.clone(),
                cost_up: *cost_up,
                color: char.clone(),
                star_cost: stars(star),
                star_cost_up: stars(star_up),
                keywords: kws.clone(),
                keywords_up: kws_up.clone(),
            }),
        );
    }
    out
}

type Pool = Rc<Vec<Rc<CardDef>>>;

thread_local! {
    static DATA_TABLE: Rc<Data> = Rc::new(parse());
    static CARD_TABLE: Rc<IndexMap<String, Rc<CardDef>>> = Rc::new(_defs());
    static POOLS: RefCell<HashMap<String, Pool>> = RefCell::new(HashMap::new());
    static COLORLESS: Pool = Rc::new(CARDS().values().filter(|d| d.color == "COLORLESS" && matches!(d.rarity.as_str(), "Uncommon" | "Rare")).cloned().collect());
}

fn DATA() -> Rc<Data> {
    DATA_TABLE.with(|d| d.clone())
}

fn CARDS() -> Rc<IndexMap<String, Rc<CardDef>>> {
    CARD_TABLE.with(|c| c.clone())
}

fn CHARACTERS() -> IndexMap<String, Character> {
    DATA().characters.iter().filter(|(k, _)| PLAYED.contains(&k.as_str())).map(|(k, c)| (k.clone(), c.clone())).collect()
}

/// A new card of the table (`up`: upgraded; the model's "ASCENDER_S_BANE" is read as the data's "ASCENDERS_BANE"); a key it lacks
/// is a bug.
pub(crate) fn make(key: &str, up: bool) -> Card {
    let key = if key == "ASCENDER_S_BANE" { "ASCENDERS_BANE" } else { key };
    CARD_TABLE.with(|c| Card::new(c.get(key).unwrap_or_else(|| panic!("KeyError: {key}")), up))
}

/// A character's cards that rewards and shops offer (Common, Uncommon and Rare; the Fool's that are not modelled left out).
fn pool(character: &str) -> Pool {
    if let Some(p) = POOLS.with(|p| p.borrow().get(character).cloned()) {
        return p;
    }
    let made: Pool = Rc::new(CARDS().values().filter(|d| d.color == character && matches!(d.rarity.as_str(), "Common" | "Uncommon" | "Rare") && !fool::LEFT_OUT.contains(&d.key.as_str())).cloned().collect());
    POOLS.with(|p| p.borrow_mut().insert(character.to_string(), made.clone()));
    made
}

/// The Uncommon and Rare Colorless cards.
fn colorless() -> Pool {
    COLORLESS.with(|c| c.clone())
}

/// The game as the engine and the run hold it (the original's module `sim.content.sts2`).
pub(crate) fn content() -> Content {
    Content {
        KEY,
        ACTS,
        SHORT_REASON,
        KEEP_POTIONS: KEEP_POTIONS.iter().map(|k| k.to_string()).collect(),
        UNKNOWN_ODDS: UNKNOWN_ODDS(),
        CHARACTERS: CHARACTERS(),
        CARDS: CARDS(),
        COMMON: run::COMMON(),
        UNCOMMON: run::UNCOMMON(),
        DAMAGE: cards::DAMAGE(),
        PRE: cards::PRE(),
        AFTER: cards::AFTER(),
        POWER: powers::POWER(),
        PLAYABLE: cards::PLAYABLE(),
        EXTRA: cards::EXTRA,
        START: powers::START,
        TURN_START: powers::TURN_START,
        TURN_CARDS: powers::TURN_CARDS,
        TURN_END: powers::TURN_END,
        ROUND_END: powers::ROUND_END,
        POTION_CARD: common::potion_card,
        ON: Some(powers::ON),
        make,
        pool,
        colorless,
        relic_text: run::relic_text,
        relic_pickup: run::relic_pickup,
        random_relic: run::random_relic,
        random_curse: run::random_curse,
        random_potion: run::random_potion,
        setup_run: run::setup_run,
        max_hp_penalty: run::max_hp_penalty,
        start_hp: run::start_hp,
        boss_heal: run::boss_heal,
        run_start: run::run_start,
        act_start: run::act_start,
        make_map: run::make_map,
        encounter: run::encounter,
        spawn: run::spawn,
        fight_won: run::fight_won,
        boss_won: run::boss_won,
        fight_gold: run::fight_gold,
        card_choices: run::card_choices,
        rest_options: run::rest_options,
        shop_stock: run::shop_stock,
        event: common::event,
    }
}

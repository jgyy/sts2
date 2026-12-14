//! Slay the Spire 2's run around the fights: relics, potions, Neow and the Ancients, the map, the encounters, the rewards
//! and shops (A0 values, and what the Ascensions change).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use indexmap::IndexMap;
use serde_json::{json, Value};

use super::{foes, make, pool, Act, Data, ACTS, CARDS, CARD_ODDS, DATA, SCARCE_ODDS, UNKNOWN_ODDS};
use crate::base;
use crate::run::strategy;
use crate::sim::cards::Card;
use crate::sim::content::{common, Choice, Item, Nodes};
use crate::sim::effects::Powers;
use crate::sim::engine::{Fight, Foe, Spec};
use crate::sim::run::{Potion, Run};

thread_local! {
    static SPECS: RefCell<HashMap<(String, i64), Rc<Spec>>> = RefCell::new(HashMap::new());
    static RELIC_TIERS: Rc<[Vec<String>; 3]> = Rc::new(_relic_tiers());
    static POTION_TABLE: Rc<IndexMap<String, (String, String, String)>> = Rc::new(_potions());
}

/// A map room's odds by type.
fn ROOM_WEIGHTS() -> IndexMap<String, f64> {
    [("Monster", 0.42), ("Unknown", 0.30), ("RestSite", 0.12), ("Shop", 0.05), ("Elite", 0.07)].into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

// ------------------------------------------------------------------ relics and potions

/// Relics the model runs draw from, by the tier the first version of the model put them in (the data's rarity decides which tier a
/// relic is in: `_relic_tiers`).
const SHARED_COMMON: &[&str] = &[
    "ANCHOR",
    "BAG_OF_MARBLES",
    "BAG_OF_PREPARATION",
    "BLOOD_VIAL",
    "BRONZE_SCALES",
    "HAPPY_FLOWER",
    "LANTERN",
    "MEAL_TICKET",
    "NUNCHAKU",
    "ODDLY_SMOOTH_STONE",
    "ORICHALCUM",
    "PEN_NIB",
    "POTION_BELT",
    "PRESERVED_INSECT",
    "REGAL_PILLOW",
    "STRAWBERRY",
    "THE_BOOT",
    "TOY_ORNITHOPTER",
    "VAJRA",
    "WAR_PAINT",
    "WHETSTONE",
    "DREAM_CATCHER",
    "CERAMIC_FISH",
    "SMILING_MASK",
    "MAW_BANK",
];

const SHARED_UNCOMMON: &[&str] = &[
    "KUNAI",
    "SHURIKEN",
    "ORNAMENTAL_FAN",
    "LETTER_OPENER",
    "MEAT_ON_THE_BONE",
    "MERCURY_HOURGLASS",
    "HORN_CLEAT",
    "PEAR",
    "GREMLIN_HORN",
    "PAPER_PHROG",
    "MOLTEN_EGG",
    "TOXIC_EGG",
    "FROZEN_EGG",
    "INK_BOTTLE",
    "QUESTION_CARD",
    "STRIKE_DUMMY",
    "ETERNAL_FEATHER",
    "SINGING_BOWL",
];

const SHARED_RARE: &[&str] = &[
    "DEAD_BRANCH",
    "GINGER",
    "GIRYA",
    "INCENSE_BURNER",
    "LIZARD_TAIL",
    "MANGO",
    "OLD_COIN",
    "PEACE_PIPE",
    "PRAYER_WHEEL",
    "SHOVEL",
    "STONE_CALENDAR",
    "THREAD_AND_NEEDLE",
    "TORII",
    "TUNGSTEN_ROD",
    "TURNIP",
    "CALIPERS",
    "CAPTAIN_S_WHEEL",
    "FOSSILIZED_HELIX",
    "CHARON_S_ASHES",
    "BIRD_FACED_URN",
    "MAGIC_FLOWER",
];

/// `SHARED_COMMON + SHARED_UNCOMMON + SHARED_RARE`.
fn SHARED() -> Vec<&'static str> {
    SHARED_COMMON.iter().chain(SHARED_UNCOMMON).chain(SHARED_RARE).copied().collect()
}

/// `_RELIC.get(key)`: (name, rarity, text).
fn relic_row(data: &Data, key: &str) -> Option<(String, String, String)> {
    data.relics.get(key).cloned()
}

fn _relic_tiers() -> [Vec<String>; 3] {
    let data = DATA();
    let rarity = |r: &str| relic_row(&data, _data_key(r)).map_or(String::new(), |row| row.1); // (by the data's key: the model's CHARON_S_ASHES is its CHARONS_ASHES)
    let tier = |wanted: &[&str]| SHARED().into_iter().filter(|r| wanted.contains(&rarity(r).as_str())).map(|r| r.to_string()).collect::<Vec<_>>();
    [tier(&["Common"]), tier(&["Uncommon"]), tier(&["Rare", "Shop"])]
}

/// The shared relics the data calls Common, in the model's own order.
pub(crate) fn COMMON() -> Vec<String> {
    RELIC_TIERS.with(|t| t[0].clone())
}

/// The Uncommon ones.
pub(crate) fn UNCOMMON() -> Vec<String> {
    RELIC_TIERS.with(|t| t[1].clone())
}

/// The Rare and Shop ones.
#[cfg(test)]
pub(crate) fn RARE() -> Vec<String> {
    RELIC_TIERS.with(|t| t[2].clone())
}

/// The relics an Ancient offers from act 2 on (three of them).
const ANCIENT: &[&str] = &["SOZU", "VELVET_CHOKER", "PHILOSOPHER_S_STONE", "ECTOPLASM", "SNECKO_EYE", "RUNIC_PYRAMID", "BLACK_STAR", "ASTROLABE", "CALLING_BELL", "EMPTY_CAGE", "PANDORA_S_BOX", "ORRERY", "WHITE_BEAST_STATUE"];

/// The relic's key in the game's data (the model keeps older ids, "PHILOSOPHER_S_STONE").
fn _data_key(rid: &str) -> &str {
    match rid {
        "PHILOSOPHER_S_STONE" => "PHILOSOPHERS_STONE",
        "PANDORA_S_BOX" => "PANDORAS_BOX",
        "CAPTAIN_S_WHEEL" => "CAPTAINS_WHEEL",
        "CHARON_S_ASHES" => "CHARONS_ASHES",
        _ => rid,
    }
}

pub(crate) fn relic_text(rid: &str) -> String {
    relic_row(&DATA(), _data_key(rid)).map_or(String::new(), |row| row.2)
}

/// As the game prints it ("Philosopher's Stone"): what the bot's tables key an offered relic by (events._ANCIENT).
pub(crate) fn relic_name(rid: &str) -> String {
    match relic_row(&DATA(), _data_key(rid)) {
        Some((name, _, _)) if !name.is_empty() => name,
        _ => base::title(&rid.replace('_', " ")),
    }
}

pub(crate) fn max_hp_penalty(_asc: i64, _character: &str) -> i64 {
    0
}

/// (no damaged start: StS2's A6 prices removal instead)
pub(crate) fn start_hp(run: &Run) -> i64 {
    run.max_hp
}

/// (no heal after a boss: the next act's Ancient heals, act_start)
pub(crate) fn boss_heal(_run: &Run) -> f64 {
    0.0
}

/// The character whose relic it is (None: anyone's), as the game's character pages list them (v0.115.0): each character
/// has one Common, two Uncommon, three Rare and one Shop relic that no other character is offered.
pub(crate) fn _OWN_RELIC(key: &str) -> Option<&'static str> {
    Some(match _data_key(key) {
        "RED_SKULL" | "PAPER_PHROG" | "SELF_FORMING_CLAY" | "CHARONS_ASHES" | "DEMON_TONGUE" | "RUINED_HELMET" | "BRIMSTONE" => "IRONCLAD",
        "SNECKO_SKULL" | "TINGSHA" | "TWISTED_FUNNEL" | "HELICAL_DART" | "PAPER_KRANE" | "TOUGH_BANDAGES" | "NINJA_SCROLL" => "SILENT",
        "FENCING_MANUAL" | "GALACTIC_DUST" | "REGALITE" | "LUNAR_PASTRY" | "MINI_REGENT" | "ORANGE_DOUGH" | "VITRUVIAN_MINION" => "REGENT",
        "BONE_FLUTE" | "BOOK_REPAIR_KNIFE" | "FUNERARY_MASK" | "BIG_HAT" | "BOOKMARK" | "IVORY_TILE" | "UNDYING_SIGIL" => "NECROBINDER",
        "DATA_DISK" | "GOLD_PLATED_CABLES" | "SYMBIOTIC_VIRUS" | "EMOTION_CHIP" | "METRONOME" | "POWER_CELL" | "RUNIC_CAPACITOR" => "DEFECT",
        "EXERCISE_MAT" | "OCARINA" | "WHITTLING_KNIFE" | "CONDUCTORS_BATON" | "FERTILIZER" | "TWINE" | "BIZARRE_LAMP" => "FOOL",
        _ => return None,
    })
}

/// A relic this run's character can be offered: not one it holds, not another character's own.
fn _offered(run: &Run, rid: &str) -> bool {
    !run.has(rid) && _OWN_RELIC(rid).is_none_or(|who| who == run.character)
}

/// `random_relic(run, chest=False)`.
pub(crate) fn random_relic(run: &mut Run, _chest: bool) -> String {
    let r = run.rng.random();
    let tiers = RELIC_TIERS.with(|t| t.clone());
    let tier = if r < 0.5 {
        &tiers[0]
    } else if r < 0.83 {
        &tiers[1]
    } else {
        &tiers[2]
    };
    let mut left: Vec<&str> = tier.iter().filter(|x| _offered(run, x)).map(|x| x.as_str()).collect();
    if left.is_empty() {
        left = tiers.iter().flatten().filter(|x| _offered(run, x)).map(|x| x.as_str()).collect();
    }
    if left.is_empty() {
        left = vec!["ANCHOR"];
    }
    run.rng.choice(&left).to_string()
}

pub(crate) fn random_curse(run: &mut Run) -> Card {
    if CARDS().contains_key("REGRET") {
        let key = *run.rng.choice(&["REGRET", "DOUBT", "SHAME", "INJURY", "CLUMSY", "DECAY", "WRITHE"]);
        make(key, false)
    } else {
        make("WOUND", false)
    }
}

/// Potions the model leaves out (what they do is not modelled).
const _NO_POTION: &[&str] = &[
    "ENTROPIC_BREW",
    "ASHWATER",
    "GAMBLERS_BREW",
    "DROPLET_OF_PRECOGNITION",
    "LIQUID_MEMORIES",
    "SNECKO_OIL",
    "TOUCH_OF_INSANITY",
    "STABLE_SERUM",
    "SOLDIERS_STEW",
    "BOTTLED_POTENTIAL",
    "COSMIC_CONCOCTION",
    "OROBIC_ACID",
    "GLOWWATER_POTION",
    "FOUL_POTION",
    "POTION_SHAPED_ROCK",
    "AMBERGRIS",
];

fn _potions() -> IndexMap<String, (String, String, String)> {
    DATA().potions.iter().filter(|(k, _)| !_NO_POTION.contains(&k.as_str())).map(|(k, row)| (k.clone(), row.clone())).collect()
}

/// key -> (name, rarity, text).
pub(crate) fn _POTIONS() -> Rc<IndexMap<String, (String, String, String)>> {
    POTION_TABLE.with(|p| p.clone())
}

/// The character whose potion it is (None: anyone's), as the game's character pages list them (v0.115.0): a Common, an
/// Uncommon and a Rare one each.
fn _OWN_POTION(key: &str) -> Option<&'static str> {
    Some(match key {
        "BLOOD_POTION" | "ASHWATER" | "SOLDIERS_STEW" => "IRONCLAD",
        "POISON_POTION" | "CUNNING_POTION" | "GHOST_IN_A_JAR" => "SILENT",
        "STAR_POTION" | "KINGS_COURAGE" | "COSMIC_CONCOCTION" => "REGENT",
        "POTION_OF_DOOM" | "BONE_BREW" | "POT_OF_GHOULS" => "NECROBINDER",
        "FOCUS_POTION" | "POTION_OF_CAPACITY" | "ESSENCE_OF_DARKNESS" => "DEFECT",
        "PRECISION_POTION" | "BOTTLED_SONG" | "CRYSTALLINE_EUPHORIA" => "FOOL",
        _ => return None,
    })
}

pub(crate) fn random_potion(run: &mut Run) -> Potion {
    let r = run.rng.random();
    let want = if r < 0.65 {
        "Common"
    } else if r < 0.9 {
        "Uncommon"
    } else {
        "Rare"
    };
    let potions = _POTIONS();
    let keys: Vec<&String> = potions.iter().filter(|(k, (_n, rar, _t))| rar == want && _OWN_POTION(k).unwrap_or(&run.character) == run.character).map(|(k, _)| k).collect();
    let key = *run.rng.choice(&keys);
    let (name, _rar, text) = &potions[key];
    Potion::new(key, name, text, want)
}

// ------------------------------------------------------------------ the run

fn _relic_options(rids: &[String]) -> Vec<Choice> {
    rids.iter()
        .map(|rid| {
            let name = relic_name(rid);
            let rid = rid.clone();
            let text = format!("Obtain {name}. {}", relic_text(&rid));
            (name, text, Some(Rc::new(move |r: &mut Run, _a: i64| r.gain_relic(&rid)) as Rc<dyn Fn(&mut Run, i64)>))
        })
        .collect()
}

/// Neow: two relics or a card removed, the bot's event handler choosing.
pub(crate) fn run_start(run: &mut Run) {
    let left: Vec<String> = COMMON().into_iter().chain(UNCOMMON()).filter(|r| _offered(run, r)).collect();
    let mut options = _relic_options(&run.rng.sample(&left, 2));
    options.push((
        "Remove".to_string(),
        "Remove a card from your Deck.".to_string(),
        Some(Rc::new(|r: &mut Run, _a: i64| {
            r.remove_one();
        })),
    ));
    _choose(run, options);
}

/// A new act: its id (act 1 drawn), and from act 2 the Ancient's heal and its choice of three relics.
pub(crate) fn act_start(run: &mut Run) {
    run.fights_in_act = 0;
    run.unknown_odds = UNKNOWN_ODDS();
    if run.act == 1 {
        run.act_id = run.rng.choice(&["OVERGROWTH", "UNDERDOCKS"]).to_string();
        return;
    }
    run.act_id = match run.act {
        2 => "HIVE",
        3 => "GLORY",
        other => panic!("KeyError: {other}"),
    }
    .to_string();
    let heal = (run.max_hp - run.hp) as f64 * if run.asc < 2 { 1.0 } else { 0.8 };
    run.hp = run.max_hp.min(run.hp + base::trunc(heal));
    let left: Vec<String> = ANCIENT.iter().filter(|r| !run.has(r)).map(|r| r.to_string()).collect();
    let options = _relic_options(&run.rng.sample(&left, 3));
    _choose(run, options);
}

/// The act's row of the data (`next(a for a in DATA["acts"] if a["id"] == run.act_id)`).
#[allow(clippy::expect_used, reason = "act_start only sets the ids of the data's four acts")]
fn _act<'a>(data: &'a Data, run: &Run) -> &'a Act {
    data.acts.iter().find(|a| a.id == run.act_id).expect("StopIteration: the run's act")
}

pub(crate) fn make_map(run: &mut Run) -> Nodes {
    let rows = _act(&DATA(), run).map_rooms;
    let mut weights = ROOM_WEIGHTS();
    if run.asc >= 1 {
        weights["Elite"] *= 1.6;
    }
    common::make_map(&mut run.rng, &weights, 6, rows - 6, rows)
}

pub(crate) fn encounter(run: &mut Run, kind: &str) -> Vec<Foe> {
    let data = DATA();
    let act = _act(&data, run);
    let pool_name = if kind == "monster" {
        run.fights_in_act += 1;
        if run.fights_in_act <= if run.blitz { 1 } else { act.weak_fights } {
            "weak"
        } else {
            "normal"
        }
    } else {
        kind
    };
    let options = act.pool(pool_name);
    let name = if kind == "boss" {
        if !run.bosses.contains_key(&run.act) {
            let drawn = run.rng.sample(options, if run.act == 3 && run.asc >= 10 { 2 } else { 1 });
            run.bosses.insert(run.act, drawn);
        }
        run.bosses[&run.act][0].clone()
    } else {
        let recent = &run.recent[run.recent.len().saturating_sub(2)..];
        let mut fresh: Vec<&String> = options.iter().filter(|e| !recent.contains(e)).collect();
        if fresh.is_empty() {
            fresh = options.iter().collect();
        }
        (*run.rng.choice(&fresh)).clone()
    };
    run.recent.push(name.clone());
    let Some(enc) = data.encounters.get(&name) else { return Vec::new() }; // (one the data lacks has no monsters)
    let mut keys = enc.monsters.clone();
    if enc.randomized {
        let alts = if enc.options.is_empty() { keys.clone() } else { enc.options.clone() };
        let tail = |k: &str| k.rsplit('_').next().unwrap_or("").to_string();
        let mut drawn = Vec::with_capacity(keys.len());
        for k in &keys {
            let mut like: Vec<&String> = alts.iter().filter(|a| tail(a) == tail(k)).collect();
            if like.is_empty() {
                like = vec![k];
            }
            drawn.push((*run.rng.choice(&like)).clone());
        }
        keys = drawn;
    }
    // (slot: how many of its kind came before)
    (0..keys.len()).map(|n| _new(&keys[n], n as i64, run, keys[..n].iter().filter(|k| **k == keys[n]).count() as i64, keys.len() == 1, None)).collect()
}

/// The boss encounters of act `act` (act 1: of the run's own first act, or of both while none is drawn).
pub fn boss_names(act_id: &str, act: i64) -> Vec<String> {
    let data = DATA();
    let ids: Vec<&str> = match act {
        1 if act_id == "OVERGROWTH" || act_id == "UNDERDOCKS" => vec![act_id],
        1 => vec!["OVERGROWTH", "UNDERDOCKS"],
        2 => vec!["HIVE"],
        _ => vec!["GLORY"],
    };
    data.acts.iter().filter(|a| ids.contains(&a.id.as_str())).flat_map(|a| a.boss.iter().cloned()).collect()
}

/// The boss of the run's act, drawn now if it has not been yet (as `encounter` draws it).
pub fn boss_of(run: &mut Run) -> String {
    if !run.bosses.contains_key(&run.act) {
        let data = DATA();
        let options = _act(&data, run).pool("boss").to_vec();
        let drawn = run.rng.sample(&options, if run.act == 3 && run.asc >= 10 { 2 } else { 1 });
        run.bosses.insert(run.act, drawn);
    }
    run.bosses[&run.act][0].clone()
}

/// The monsters of the encounter called `name` as a fight meets them (only their HP is drawn): for a trial fight.
pub fn encounter_named(run: &mut Run, name: &str) -> Vec<Foe> {
    let data = DATA();
    let Some(enc) = data.encounters.get(name) else { return Vec::new() };
    let keys = enc.monsters.clone();
    (0..keys.len()).map(|n| _new(&keys[n], n as i64, run, keys[..n].iter().filter(|k| **k == keys[n]).count() as i64, keys.len() == 1, None)).collect()
}

fn _spec(key: &str, asc: i64) -> Rc<Spec> {
    if let Some(spec) = SPECS.with(|m| m.borrow().get(&(key.to_string(), asc)).cloned()) {
        return spec;
    }
    let data = DATA();
    let m = data.monsters.get(key).unwrap_or_else(|| panic!("KeyError: {key}"));
    let spec = Rc::new(foes::spec_of(key, m, asc));
    SPECS.with(|m| m.borrow_mut().insert((key.to_string(), asc), spec.clone()));
    spec
}

/// A monster of the data for the run's fight: `n` its place among the foes, `slot` how many of its kind came before it
/// and `alone` whether it is the only one (the data's openers read both), `hp` set or else drawn from its range. A Blitz
/// run meets its monsters at the Ascension `blitz::foe_asc` gives.
pub fn _new(key: &str, n: i64, run: &mut Run, slot: i64, alone: bool, hp: Option<i64>) -> Foe {
    let spec = _spec(key, if run.blitz { crate::sim::blitz::foe_asc(run.asc) } else { run.asc });
    let hp = match hp {
        Some(hp) => hp,
        None => run.rng.randint(spec.hp.0, spec.hp.1),
    };
    foes::new_foe(&spec, n, hp, slot, alone)
}

/// `spawn(key, f, minion=False, hp=None)`: a monster called into the fight.
pub(crate) fn spawn(key: &str, f: &mut Fight, minion: bool, hp: Option<i64>) -> Foe {
    let slot = f.foes.iter().filter(|x| x.key == key).count() as i64;
    let mut foe = _new(key, f.foes.len() as i64, &mut f.run, slot, false, hp);
    foe.minion = minion || foe.minion;
    foe.mem.set("fight", 1);
    foe
}

pub(crate) fn boss_won(run: &mut Run) {
    if run.act >= ACTS {
        return;
    }
    let offered = card_choices(run, "boss");
    run.card_reward(offered, true);
}

pub(crate) fn fight_gold(run: &mut Run, kind: &str) -> i64 {
    if run.has("ECTOPLASM") {
        return 0;
    }
    // (the original builds the dict whole: both are drawn)
    let (monster, elite) = (run.rng.randint(10, 20), run.rng.randint(35, 45));
    let g = match kind {
        "monster" => monster,
        "elite" => elite,
        "boss" => 100,
        other => panic!("KeyError: {other}"),
    };
    base::trunc(g as f64 * if run.asc >= 3 { 0.75 } else { 1.0 })
}

pub(crate) fn card_choices(run: &mut Run, kind: &str) -> Vec<Card> {
    let n = 3 + run.has("QUESTION_CARD") as i64 - 2 * run.has("BUSTED_CROWN") as i64;
    let up = match run.act {
        1 => 0.0,
        2 => 0.25,
        _ => 0.5,
    } * if run.asc >= 7 { 0.5 } else { 1.0 };
    let odds = if run.asc >= 7 { SCARCE_ODDS() } else { CARD_ODDS() }; // (A7: rares half as common)
    let kind = if CARD_ODDS().contains_key(kind) || kind == "boss" { kind } else { "monster" };
    let own = pool(&run.character);
    common::offer(run, &own, n.max(1), &odds, kind, up)
}

pub(crate) fn shop_stock(run: &mut Run) -> Vec<Item> {
    let mut items = common::shop_stock(run, &[("Common", 50), ("Uncommon", 75), ("Rare", 150)], 1.2);
    for it in items.iter_mut() {
        if it.category() == "card_removal" && run.asc >= 6 {
            let n = run.counters.val("removals");
            it.v.insert("price".to_string(), json!(100 + 50 * n));
            it.v.insert("cost".to_string(), json!(100 + 50 * n));
        }
        if it.category() == "relic" {
            let price = base::trunc(it.price() as f64 * 0.85);
            it.v.insert("price".to_string(), json!(price));
            it.v.insert("cost".to_string(), json!(price));
        }
    }
    items
}

const ENERGY: &[&str] = &["ECTOPLASM", "FUSION_HAMMER", "PHILOSOPHER_S_STONE", "SOZU", "VELVET_CHOKER", "BUSTED_CROWN", "MARK_OF_PAIN", "NUCLEAR_BATTERY"];

/// The starting relic a boss relic takes the place of.
fn REPLACES(rid: &str) -> Option<&'static str> {
    Some(match rid {
        "BLACK_BLOOD" => "BURNING_BLOOD",
        "RING_OF_THE_SERPENT" => "RING_OF_THE_SNAKE",
        "FROZEN_CORE" => "CRACKED_CORE",
        "HOLY_WATER" => "PURE_WATER",
        _ => return None,
    })
}

pub(crate) fn relic_pickup(run: &mut Run, rid: &str) {
    let g = run.game.clone();
    if ENERGY.contains(&rid) {
        run.energy += 1;
    }
    if let Some(old) = REPLACES(rid) {
        if let Some(at) = run.relics.iter().position(|r| r == old) {
            run.relics.remove(at);
        }
    }
    let bump = match rid {
        "STRAWBERRY" => 7,
        "PEAR" => 10,
        "MANGO" => 14,
        "TINY_HOUSE" => 5,
        _ => 0,
    };
    run.max_hp += bump;
    run.hp += bump;
    match rid {
        "POTION_BELT" => run.potions.extend([None, None]),
        "OLD_COIN" => run.gold += 300,
        "WAR_PAINT" | "WHETSTONE" => {
            let want = if rid == "WAR_PAINT" { "Skill" } else { "Attack" };
            common::upgrade_random(run, |c| c.r#type() == want, 2);
        }
        "EMPTY_CAGE" => {
            run.remove_one();
            run.remove_one();
        }
        "PANDORA_S_BOX" => {
            let basics: Vec<Card> = run.deck.iter().filter(|c| c.d.rarity == "Basic" && matches!(c.name().trim_end_matches('+'), "Strike" | "Defend")).cloned().collect();
            let own = (g.pool)(&run.character);
            for c in basics {
                run.take_card(&c);
                let d = run.rng.choice(&own).clone();
                run.deck.push(Card::new(&d, false));
            }
        }
        "ASTROLABE" => {
            let own = (g.pool)(&run.character);
            for _ in 0..3 {
                if let Some(c) = run.choose_from_deck("transform", "Choose a card to Transform.", None) {
                    run.take_card(&c);
                    let d = run.rng.choice(&own).clone();
                    run.deck.push(Card::new(&d, true));
                }
            }
        }
        "CALLING_BELL" => {
            let curse = if g.CARDS.contains_key("CURSE_OF_THE_BELL") { (g.make)("CURSE_OF_THE_BELL", false) } else { (g.random_curse)(run) };
            run.deck.push(curse);
            for _ in 0..3 {
                let rid = (g.random_relic)(run, false);
                run.gain_relic(&rid);
            }
        }
        "TINY_HOUSE" => {
            run.gold += 50;
            run.upgrade_one();
            let p = (g.random_potion)(run);
            run.add_potion(p);
            let offered = (g.card_choices)(run, "monster");
            run.card_reward(offered, true);
        }
        "ORRERY" => {
            for _ in 0..5 {
                let offered = (g.card_choices)(run, "monster");
                run.card_reward(offered, true);
            }
        }
        _ => {}
    }
}

/// The bot's pick among Neow's (or an Ancient's) options, done (the first when it names none).
pub(crate) fn _choose(run: &mut Run, options: Vec<Choice>) {
    let state = common::event_state(run, "NEOW", "Neow", &options, false);
    let mut pick = 0;
    for (action, params) in strategy::event(&state, &mut run.mem) {
        if let ("choose_event_option", Some(at)) = (action.as_str(), params["index"].as_i64()) {
            pick = at as usize;
            break;
        }
    }
    run.digest.push(format!("N{}", options[pick].0.chars().take(2).collect::<String>()));
    if let Some(effect) = &options[pick].2 {
        effect(run, 0);
    }
}

pub(crate) fn fight_won(run: &mut Run, f: &Fight) {
    let mut heal = 6 * run.has("BURNING_BLOOD") as i64 + 12 * run.has("BLACK_BLOOD") as i64 + f.pw.val("SELF_REPAIR");
    if run.has("MEAT_ON_THE_BONE") && run.hp <= run.max_hp / 2 {
        heal += 12;
    }
    run.hp = run.max_hp.min(run.hp + heal);
    if run.has("MAW_BANK") {
        run.gold += 12;
    }
}

pub(crate) fn rest_options(run: &mut Run) -> Vec<Value> {
    let mut opts: Vec<&str> = Vec::new();
    opts.push("rest");
    if !run.has("FUSION_HAMMER") {
        opts.push("smith");
    }
    if run.has("GIRYA") && run.counters.val("GIRYA") < 3 {
        opts.push("lift");
    }
    if run.has("PEACE_PIPE") {
        opts.push("toke");
    }
    if run.has("SHOVEL") {
        opts.push("dig");
    }
    if run.has("ETERNAL_FEATHER") {
        run.hp = run.max_hp.min(run.hp + 3 * (run.deck.len() as i64 / 5));
    }
    opts.iter().enumerate().map(|(i, o)| json!({"index": i, "id": o, "name": base::title(o), "is_enabled": true})).collect()
}

pub(crate) fn setup_run(run: &mut Run) {
    if run.asc >= 4 {
        run.potions.truncate(2);
    }
    if run.asc >= 5 {
        run.deck.push(make("ASCENDERS_BANE", false));
    }
}

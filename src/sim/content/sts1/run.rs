//! The first game's run around the fights: relics, potions, Neow, the map, the encounters, the rewards, rest sites and
//! shops (Ascension 0 values, and what the Ascensions up to 14 change).

use std::rc::Rc;

use indexmap::IndexMap;
use serde_json::{json, Value};

use super::{foes, make, pool, ACTS, CARD_ODDS};
use crate::base;
use crate::games::sts1::text;
use crate::games::sts1::text::potions as potion_tables;
use crate::run::strategy;
use crate::sim::cards::Card;
use crate::sim::content::{common, Choice, Item, Nodes};
use crate::sim::effects::{add, Powers};
use crate::sim::engine::{Fight, Foe};
use crate::sim::run::{Potion, Run};

/// A map room's odds by type.
fn ROOM_WEIGHTS() -> IndexMap<String, f64> {
    [("Monster", 0.53), ("Unknown", 0.22), ("RestSite", 0.12), ("Shop", 0.05), ("Elite", 0.08)].into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

// ------------------------------------------------------------------ relics

/// Common relics (chests, shops, events).
pub(crate) const COMMON: &[&str] = &[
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
/// Uncommon relics.
pub(crate) const UNCOMMON: &[&str] = &[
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
/// Rare relics.
pub(crate) const RARE: &[&str] = &[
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
/// The relics a boss offers, besides the character's own (`OWN_BOSS`).
const BOSS: &[&str] = &[
    "COFFEE_DRIPPER",
    "CURSED_KEY",
    "ECTOPLASM",
    "FUSION_HAMMER",
    "PHILOSOPHER_S_STONE",
    "RUNIC_DOME",
    "SLAVER_S_COLLAR",
    "SOZU",
    "VELVET_CHOKER",
    "BUSTED_CROWN",
    "SNECKO_EYE",
    "RUNIC_PYRAMID",
    "SACRED_BARK",
    "BLACK_STAR",
    "WHITE_BEAST_STATUE",
    "TINY_HOUSE",
    "ASTROLABE",
    "PANDORA_S_BOX",
    "CALLING_BELL",
    "EMPTY_CAGE",
    "ORRERY",
];

fn OWN_BOSS(character: &str) -> &'static [&'static str] {
    match character {
        "IRONCLAD" => &["BLACK_BLOOD", "MARK_OF_PAIN"],
        "THE_SILENT" => &["RING_OF_THE_SERPENT"],
        "DEFECT" => &["FROZEN_CORE", "NUCLEAR_BATTERY", "INSERTER"],
        "WATCHER" => &["HOLY_WATER", "VIOLET_LOTUS"],
        _ => panic!("KeyError: {character}"),
    }
}

/// The relics that give an energy a turn.
const ENERGY: &[&str] = &["COFFEE_DRIPPER", "CURSED_KEY", "ECTOPLASM", "FUSION_HAMMER", "PHILOSOPHER_S_STONE", "RUNIC_DOME", "SOZU", "VELVET_CHOKER", "BUSTED_CROWN", "MARK_OF_PAIN", "NUCLEAR_BATTERY"];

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

fn TEXT(rid: &str) -> Option<&'static str> {
    Some(match rid {
        "VELVET_CHOKER" => "Gain 1 Energy at the start of each turn. You cannot play more than 6 cards per turn.",
        "COFFEE_DRIPPER" => "Gain 1 Energy at the start of each turn. You can no longer Rest at Rest Sites.",
        "FUSION_HAMMER" => "Gain 1 Energy at the start of each turn. You can no longer Smith at Rest Sites.",
        "ECTOPLASM" => "Gain 1 Energy at the start of each turn. You can no longer gain Gold.",
        _ => return potion_tables::RELICS().get(rid).copied(),
    })
}

pub(crate) fn relic_text(rid: &str) -> String {
    TEXT(rid).unwrap_or("").to_string()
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

/// `random_relic(run, chest=False)`.
pub(crate) fn random_relic(run: &mut Run, chest: bool) -> String {
    let r = run.rng.random();
    let tier: &[&str] = if chest {
        let size = run.rng.random();
        if size < 0.5 {
            if r < 0.75 {
                COMMON
            } else {
                UNCOMMON
            }
        } else if size < 0.83 {
            if r < 0.35 {
                COMMON
            } else if r < 0.85 {
                UNCOMMON
            } else {
                RARE
            }
        } else if r < 0.75 {
            UNCOMMON
        } else {
            RARE
        }
    } else if r < 0.5 {
        COMMON
    } else if r < 0.83 {
        UNCOMMON
    } else {
        RARE
    };
    let mut left: Vec<&str> = tier.iter().filter(|x| !run.has(x)).copied().collect();
    if left.is_empty() {
        left = COMMON.iter().chain(UNCOMMON).chain(RARE).filter(|x| !run.has(x)).copied().collect();
    }
    if left.is_empty() {
        left = vec!["CIRCLET"];
    }
    run.rng.choice(&left).to_string()
}

pub(crate) fn random_curse(run: &mut Run) -> Card {
    make(run.rng.choice(&["REGRET", "DOUBT", "SHAME", "INJURY", "CLUMSY", "DECAY", "WRITHE"]), false)
}

pub(crate) fn random_potion(run: &mut Run) -> Potion {
    const NOT: [&str; 14] =
        ["FAIRY_IN_A_BOTTLE", "SMOKE_BOMB", "ENTROPIC_BREW", "ELIXIR", "GAMBLER_S_BREW", "LIQUID_MEMORIES", "SNECKO_OIL", "STANCE_POTION", "AMBROSIA", "BOTTLED_MIRACLE", "ESSENCE_OF_DARKNESS", "POTION_OF_CAPACITY", "FOCUS_POTION", "CUNNING_POTION"];
    let mut names: Vec<&str> = potion_tables::POTIONS().keys().filter(|k| !NOT.contains(k)).copied().collect();
    let own: &[&str] = match run.character.as_str() {
        "IRONCLAD" => &[],
        "THE_SILENT" => &["CUNNING_POTION"],
        "DEFECT" => &["FOCUS_POTION", "ESSENCE_OF_DARKNESS", "POTION_OF_CAPACITY"],
        "WATCHER" => &["AMBROSIA", "BOTTLED_MIRACLE", "STANCE_POTION"],
        other => panic!("KeyError: {other}"),
    };
    names.extend(own);
    names.push("FAIRY_IN_A_BOTTLE");
    let key = *run.rng.choice(&names);
    Potion::new(key, &base::title(&key.replace("_S_", "'s ").replace('_', " ")), &text::potion_text(key, key), "Common")
}

// ------------------------------------------------------------------ the run

fn choice(title: &str, text: &str, effect: impl Fn(&mut Run, i64) + 'static) -> Choice {
    (title.to_string(), text.to_string(), Some(Rc::new(effect)))
}

/// Neow: three blessings, one of each kind, chosen by the bot's event handler.
pub(crate) fn run_start(run: &mut Run) {
    let first = match run.rng.choice_index(3) {
        0 => choice("Remove", "Remove a card from your Deck.", |r, _a| {
            r.remove_one();
        }),
        1 => choice("Upgrade", "Upgrade a card.", |r, _a| {
            r.upgrade_one();
        }),
        _ => choice("Learn", "Choose a card to add to your Deck.", |r, _a| {
            let offered = card_choices(r, "monster");
            r.card_reward(offered, false);
        }),
    };
    let second = match run.rng.choice_index(3) {
        0 => choice("Relic", "Obtain a random common Relic.", |r, _a| {
            let left: Vec<&str> = COMMON.iter().filter(|x| !r.has(x)).copied().collect();
            let rid = *r.rng.choice(&left);
            r.gain_relic(rid);
        }),
        1 => choice("Gold", "Gain 100 Gold.", |r, _a| r.gold += 100),
        _ => choice("Grow", &format!("Gain {} Max HP.", run.max_hp / 10), |r, _a| {
            r.max_hp += r.max_hp / 10;
            r.hp += r.max_hp / 11;
        }),
    };
    let third = match run.rng.choice_index(2) {
        0 => choice("Rare", "Lose all Gold. Choose a Rare card to add to your Deck.", |r, _a| {
            r.gold = 0;
            let offered = card_choices(r, "boss");
            r.card_reward(offered, false);
        }),
        _ => choice("Brew", "Obtain 3 random potions.", |r, _a| {
            for _ in 0..3 {
                let p = random_potion(r);
                r.add_potion(p);
            }
        }),
    };
    _choose(run, vec![first, second, third]);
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

pub(crate) fn act_start(run: &mut Run) {
    run.fights_in_act = 0;
}

pub(crate) fn make_map(run: &mut Run) -> Nodes {
    let mut weights = ROOM_WEIGHTS();
    if run.asc >= 1 {
        weights["Elite"] *= 1.6;
    }
    let mut nodes = common::make_map(&mut run.rng, &weights, 6, 9, common::ROWS);
    // Act 4 is open (live since 2026-11-25): while the Emerald Key is missing, one elite of each act's map burns and holds it.
    let elites: Vec<(i64, i64)> = nodes.iter().filter(|(_, n)| n["type"] == "Elite").map(|(k, _)| *k).collect();
    if run.counters.val("EMERALD") == 0 && !elites.is_empty() {
        let at = *run.rng.choice(&elites);
        nodes[&at]["type"] = json!("EmeraldElite");
    }
    nodes
}

/// The burning elite's buff, one of four for the whole group (the game's MonsterRoomElite.applyEmeraldEliteBuff; seen live as
/// Strength 2, REGEN 3, METALLICIZE +4 and 25% more HP in act 1).
fn burn(run: &mut Run, foes: &mut [Foe]) {
    let act = run.act;
    let pick = run.rng.randint(0, 3);
    for foe in foes.iter_mut() {
        match pick {
            0 => _ = add(&mut foe.powers, "STRENGTH", act + 1),
            1 => (foe.max_hp, foe.hp) = (foe.max_hp + foe.max_hp / 4, foe.hp + foe.max_hp / 4),
            2 => _ = add(&mut foe.powers, "METALLICIZE", 2 * act + 2),
            _ => _ = add(&mut foe.powers, "REGEN", 2 * act + 1),
        }
    }
}

pub(crate) fn encounter(run: &mut Run, kind: &str) -> Vec<Foe> {
    let act = run.act;
    let pool_name = if kind == "monster" {
        run.fights_in_act += 1;
        if run.fights_in_act <= foes::WEAK_FIGHTS(act) {
            "weak"
        } else {
            "strong"
        }
    } else {
        kind
    };
    let table = foes::ENCOUNTERS();
    let options = &table[&act][pool_name];
    let recent = &run.recent[run.recent.len().saturating_sub(2)..];
    let mut fresh: Vec<&foes::Encounter> = options.iter().filter(|e| !recent.contains(&_name(e))).collect();
    if fresh.is_empty() {
        fresh = options.iter().collect();
    }
    let choice: foes::Encounter = if kind == "boss" {
        // (drawn once an act; a name the act's bosses lack is drawn again)
        match run.bosses.get(&act).and_then(|names| names.first()).and_then(|name| options.iter().find(|e| _name(e) == *name)) {
            Some(known) => known.clone(),
            None => {
                let drawn = run.rng.choice(options).clone();
                run.bosses.insert(act, vec![_name(&drawn)]);
                drawn
            }
        }
    } else {
        (*run.rng.choice(&fresh)).clone()
    };
    run.recent.push(_name(&choice));
    let keys: Vec<String> = match &choice {
        foes::Encounter::Keys(keys) => keys.iter().map(|k| k.to_string()).collect(),
        foes::Encounter::Drawn(_, rule) => rule(&mut run.rng),
    };
    let mut foes: Vec<Foe> = keys.iter().enumerate().map(|(n, key)| _new(key, n as i64, run, kind, None)).collect();
    if foes::MINIONS(&keys[0]).is_some() {
        for foe in foes.iter_mut().skip(1) {
            foe.minion = true;
        }
    }
    if run.counters.val("BURNING") != 0 {
        run.counters.put("BURNING", 0);
        burn(run, &mut foes);
    }
    foes
}

/// An encounter's name for the "not the last two again" rule (its id for a drawn one).
fn _name(e: &foes::Encounter) -> String {
    match e {
        foes::Encounter::Keys(keys) => keys.join("+"),
        foes::Encounter::Drawn(name, _) => name.clone(),
    }
}

/// The Ascension 7-9 bonus to a monster's HP by fight kind.
fn _hp_mult(run: &Run, kind: &str) -> f64 {
    let a = run.asc;
    1.0 + 0.08 * ((kind == "monster" && a >= 7) as i64 + (kind == "elite" && a >= 8) as i64 + (kind == "boss" && a >= 9) as i64) as f64
}

/// A monster of the table for a fight of this kind (`n`: its place among the foes; `hp`: set, else drawn from its range
/// with the Ascension bonus of the kind).
pub fn _new(key: &str, n: i64, run: &mut Run, kind: &str, hp: Option<i64>) -> Foe {
    let specs = foes::S();
    let spec = specs.get(key).unwrap_or_else(|| panic!("KeyError: {key}"));
    match hp {
        Some(hp) => Foe::new(spec, n, hp, 1.0),
        None => {
            let hp = run.rng.randint(spec.hp.0, spec.hp.1);
            Foe::new(spec, n, hp, _hp_mult(run, kind))
        }
    }
}

/// `spawn(key, f, minion=False, hp=None)`: a monster called into the fight ("GREMLIN": one of the Gremlins at random).
pub(crate) fn spawn(key: &str, f: &mut Fight, minion: bool, hp: Option<i64>) -> Foe {
    let key = if key == "GREMLIN" { *f.run.rng.choice(&foes::GREMLINS) } else { key };
    let kind = f.kind.clone();
    let mut foe = _new(key, f.foes.len() as i64, &mut f.run, &kind, hp);
    foe.minion = minion || foe.minion;
    foe.mem.set("fight", 1);
    if let Some(hp) = hp {
        foe.max_hp = foe.max_hp.max(hp);
    }
    foe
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

pub(crate) fn boss_won(run: &mut Run) {
    if run.act >= ACTS {
        return;
    }
    let left: Vec<&str> = BOSS.iter().chain(OWN_BOSS(&run.character)).filter(|b| !run.has(b)).copied().collect();
    let mut offered = run.rng.sample(&left, 3);
    base::sort_by_key(&mut offered, |r| text::boss_relic_rank(&json!({"id": r, "name": r})));
    let first = offered[0];
    run.gain_relic(first);
    run.digest.push(format!("b{first}"));
    let offered = card_choices(run, "boss");
    run.card_reward(offered, true);
}

pub(crate) fn fight_gold(run: &mut Run, kind: &str) -> i64 {
    if run.has("ECTOPLASM") {
        return 0;
    }
    // (the original builds the dict whole: all three are drawn)
    let (monster, elite, boss) = (run.rng.randint(10, 20), run.rng.randint(25, 35), run.rng.randint(95, 105));
    match kind {
        "monster" => monster,
        "elite" => elite,
        "boss" => boss,
        other => panic!("KeyError: {other}"),
    }
}

pub(crate) fn card_choices(run: &mut Run, kind: &str) -> Vec<Card> {
    let n = 3 + run.has("QUESTION_CARD") as i64 - 2 * run.has("BUSTED_CROWN") as i64;
    let up = match run.act {
        1 => 0.0,
        2 => 0.25,
        _ => 0.5,
    } * if run.asc >= 12 { 0.5 } else { 1.0 };
    let odds = CARD_ODDS();
    let kind = if odds.contains_key(kind) || kind == "boss" { kind } else { "monster" };
    let own = pool(&run.character);
    common::offer(run, &own, n.max(1), &odds, kind, up)
}

pub(crate) fn rest_options(run: &mut Run) -> Vec<Value> {
    let mut opts: Vec<&str> = Vec::new();
    if !run.has("COFFEE_DRIPPER") {
        opts.push("rest");
    }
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

pub(crate) fn shop_stock(run: &mut Run) -> Vec<Item> {
    common::shop_stock(run, &[("Common", 50), ("Uncommon", 75), ("Rare", 150)], 1.2)
}

pub(crate) fn start_hp(run: &Run) -> i64 {
    if run.asc < 6 {
        run.max_hp
    } else {
        base::trunc(run.max_hp as f64 * 0.9) // (A6: start each run damaged)
    }
}

/// The share of missing HP healed on the way to the next act (A5: 75%).
pub(crate) fn boss_heal(run: &Run) -> f64 {
    if run.asc < 5 {
        1.0
    } else {
        0.75
    }
}

pub(crate) fn max_hp_penalty(asc: i64, character: &str) -> i64 {
    if asc >= 14 {
        if character == "IRONCLAD" {
            5
        } else {
            4
        }
    } else {
        0
    }
}

pub(crate) fn setup_run(run: &mut Run) {
    if run.asc >= 10 {
        run.deck.push(make("ASCENDER_S_BANE", false));
    }
    if run.asc >= 11 {
        run.potions.truncate(2);
    }
}

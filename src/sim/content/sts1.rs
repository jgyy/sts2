//! The first Slay the Spire, as the simulator plays it: cards from the bot's own text tables (and META below for what
//! they leave out), monsters from `foes`, and the run's rewards, shops, relics and potions at Ascension 0 values.
//!
//! The parts: `cards` (what the cards do beyond the text the planner's parser reads; Slay the Spire 2 takes some of its
//! rules), `foes` (the monsters, their patterns and the encounters) and `run` (relics, potions, Neow, the map, the
//! rewards); this file keeps the card table, the characters and the engine's hooks, and builds the [`Content`].

#![allow(non_snake_case)]

pub(crate) mod cards;
mod foes;
pub(crate) mod run;

pub use run::_new;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use indexmap::IndexMap;

use crate::base;
use crate::cards::CardInfo;
use crate::games::sts1::text;
use crate::games::sts1::text::potions as potion_tables;
use crate::sim::cards::{Card, CardDef};
use crate::sim::content::{common, Character, Content, Odds};
use crate::sim::effects::{add, Powers};
use crate::sim::engine::Fight;

const KEY: &str = "sts1";
const ACTS: i64 = 3;
const SHORT_REASON: bool = true; // (CommunicationMod only marks a card it cannot pay for unplayable; the client says why, `screens::SHORT_OF_ENERGY`)

/// An Unknown room's odds of being a fight, a shop or a chest at the start of an act (else an event; each grows by
/// this much every time the room turns out to be something else).
pub(crate) fn UNKNOWN_ODDS() -> IndexMap<String, f64> {
    [("Monster", 0.1), ("Shop", 0.03), ("Treasure", 0.02)].into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

/// A card reward's rarity odds by fight kind (a boss's reward is all Rare).
pub(crate) fn CARD_ODDS() -> Odds {
    let row = |odds: &[(&str, f64)]| odds.iter().map(|(r, p)| (r.to_string(), *p)).collect::<Vec<_>>();
    IndexMap::from([("monster".to_string(), row(&[("Rare", 0.03), ("Uncommon", 0.37), ("Common", 0.60)])), ("elite".to_string(), row(&[("Rare", 0.10), ("Uncommon", 0.40), ("Common", 0.50)]))])
}

fn CHARACTERS() -> IndexMap<String, Character> {
    let deck = |parts: &[(&str, usize)]| parts.iter().flat_map(|(k, n)| std::iter::repeat_n(k.to_string(), *n)).collect::<Vec<_>>();
    let who = |title: &str, hp: i64, deck: Vec<String>, relic: &str, orbs: i64| Character { title: title.to_string(), hp, deck, relics: vec![relic.to_string()], orbs };
    IndexMap::from([
        ("IRONCLAD".to_string(), who("The Ironclad", 80, deck(&[("STRIKE_R", 5), ("DEFEND_R", 4), ("BASH", 1)]), "BURNING_BLOOD", 0)),
        ("THE_SILENT".to_string(), who("The Silent", 70, deck(&[("STRIKE_G", 5), ("DEFEND_G", 5), ("NEUTRALIZE", 1), ("SURVIVOR", 1)]), "RING_OF_THE_SNAKE", 0)),
        ("DEFECT".to_string(), who("The Defect", 75, deck(&[("STRIKE_B", 4), ("DEFEND_B", 4), ("ZAP", 1), ("DUALCAST", 1)]), "CRACKED_CORE", 3)),
        ("WATCHER".to_string(), who("The Watcher", 72, deck(&[("STRIKE_P", 4), ("DEFEND_P", 4), ("ERUPTION", 1), ("VIGILANCE", 1)]), "PURE_WATER", 0)),
    ])
}

/// card key -> the character whose card it is.
pub(crate) fn COLORS() -> HashMap<&'static str, &'static str> {
    let mut out = HashMap::new();
    for (who, cards) in [("IRONCLAD", text::ironclad::CARDS()), ("THE_SILENT", text::silent::CARDS()), ("DEFECT", text::defect::CARDS()), ("WATCHER", text::watcher::CARDS())] {
        for k in cards.keys() {
            out.insert(*k, who);
        }
    }
    out
}

// key  type cost rarity [t]   (type: A S P St Cu; cost: number, X, U = unplayable; rarity: B C U R S = basic, common, uncommon, rare, special)
const META: &str = "
STRIKE_R A1Bt DEFEND_R S1B BASH A2Bt
ANGER A0Ct ARMAMENTS S1C BODY_SLAM A1Ct CLASH A0Ct CLEAVE A1C CLOTHESLINE A2Ct FLEX S0C HAVOC S1C HEADBUTT A1Ct HEAVY_BLADE A2Ct
IRON_WAVE A1Ct PERFECTED_STRIKE A2Ct POMMEL_STRIKE A1Ct SHRUG_IT_OFF S1C SWORD_BOOMERANG A1C THUNDERCLAP A1C TRUE_GRIT S1C TWIN_STRIKE A1Ct
WARCRY S0C WILD_STRIKE A1Ct
BATTLE_TRANCE S0U BLOOD_FOR_BLOOD A4Ut BLOODLETTING S0U BURNING_PACT S1U CARNAGE A2Ut COMBUST P1U DARK_EMBRACE P2U DISARM S1Ut DROPKICK A1Ut
DUAL_WIELD S1U ENTRENCH S2U EVOLVE P1U FEEL_NO_PAIN P1U FIRE_BREATHING P1U FLAME_BARRIER S2U GHOSTLY_ARMOR S1U HEMOKINESIS A1Ut
INFERNAL_BLADE S1U INFLAME P1U INTIMIDATE S0U METALLICIZE P1U POWER_THROUGH S1U PUMMEL A1Ut RAGE S0U RAMPAGE A1Ut RECKLESS_CHARGE A0Ut
RUPTURE P1U SEARING_BLOW A2Ut SECOND_WIND S1U SEEING_RED S1U SENTINEL S1U SEVER_SOUL A2Ut SHOCKWAVE S2U SPOT_WEAKNESS S1Ut UPPERCUT A2Ut
WHIRLWIND AXU
BARRICADE P3R BERSERK P0R BLUDGEON A3Rt BRUTALITY P0R CORRUPTION P3R DEMON_FORM P3R DOUBLE_TAP S1R EXHUME S1R FEED A1Rt FIEND_FIRE A2Rt
IMMOLATE A2R IMPERVIOUS S2R JUGGERNAUT P2R LIMIT_BREAK S1R OFFERING S0R REAPER A2R
STRIKE_G A1Bt DEFEND_G S1B NEUTRALIZE A0Bt SURVIVOR S1B
ACROBATICS S1C BACKFLIP S1C BANE A1Ct BLADE_DANCE S1C CLOAK_AND_DAGGER S1C DAGGER_SPRAY A1C DAGGER_THROW A1Ct DEADLY_POISON S1Ct
DEFLECT S0C DODGE_AND_ROLL S1C FLYING_KNEE A1Ct OUTMANEUVER S1C PIERCING_WAIL S1C POISONED_STAB A1Ct PREPARED S0C QUICK_SLASH A1Ct
SLICE A0Ct SNEAKY_STRIKE A2Ct SUCKER_PUNCH A1Ct
ACCURACY P1U ALL_OUT_ATTACK A1U BACKSTAB A0Ut BLUR S1U BOUNCING_FLASK S2U CALCULATED_GAMBLE S0U CALTROPS P1U CATALYST S1Ut CHOKE A2Ut
CONCENTRATE S0U CRIPPLING_CLOUD S2U DASH A2Ut DISTRACTION S1U ENDLESS_AGONY A0Ut ESCAPE_PLAN S0U EVISCERATE A3Ut EXPERTISE S1U
FINISHER A1Ut FLECHETTES A1Ut FOOTWORK P1U HEEL_HOOK A1Ut INFINITE_BLADES P1U LEG_SWEEP S2Ut MASTERFUL_STAB A0Ut NOXIOUS_FUMES P1U
PREDATOR A2Ut REFLEX SUU RIDDLE_WITH_HOLES A2Ut SETUP S1U SKEWER AXUt TACTICIAN SUU TERROR S1Ut WELL_LAID_PLANS P1U
A_THOUSAND_CUTS P2R ADRENALINE S0R AFTER_IMAGE P1R ALCHEMIZE S1R BULLET_TIME S3R BURST S1R CORPSE_EXPLOSION S2Rt DIE_DIE_DIE A1R
DOPPELGANGER SXR ENVENOM P2R GLASS_KNIFE A1Rt GRAND_FINALE A0R MALAISE SXRt NIGHTMARE S3R PHANTASMAL_KILLER S1R STORM_OF_STEEL S1R
TOOLS_OF_THE_TRADE P1R UNLOAD A1Rt WRAITH_FORM P3R
STRIKE_B A1Bt DEFEND_B S1B ZAP S1B DUALCAST S1B
BALL_LIGHTNING A1Ct BARRAGE A1Ct BEAM_CELL A0Ct CHARGE_BATTERY S1C CLAW A0Ct COLD_SNAP A1Ct COMPILE_DRIVER A1Ct COOLHEADED S1C
GO_FOR_THE_EYES A0Ct HOLOGRAM S1C LEAP S1C REBOUND A1Ct RECURSION S1C STACK S1C STEAM_BARRIER S0C STREAMLINE A2Ct SWEEPING_BEAM A1C TURBO S0C
AGGREGATE S1U AUTO_SHIELDS S1U BLIZZARD A1U BOOT_SEQUENCE S0U BULLSEYE A1Ut CAPACITOR P1U CHAOS S1U CHILL S0U CONSUME S2U DARKNESS S1U
DEFRAGMENT P1U DOOM_AND_GLOOM A2U DOUBLE_ENERGY S1U EQUILIBRIUM S2U FORCE_FIELD S4U FTL A0Ut FUSION S2U GENETIC_ALGORITHM S1U GLACIER S2U
HEATSINKS P1U HELLO_WORLD P1U LOOP P1U MELTER A1Ut OVERCLOCK S0U RECYCLE S1U REINFORCED_BODY SXU REPROGRAM S1U RIP_AND_TEAR A1U
SCRAPE A1Ut SELF_REPAIR P1U SKIM S1U STATIC_DISCHARGE P1U STORM P1U SUNDER A3Ut TEMPEST SXU WHITE_NOISE S1U
ALL_FOR_ONE A2Rt AMPLIFY S1R BIASED_COGNITION P1R BUFFER P2R CORE_SURGE A1Rt CREATIVE_AI P3R ECHO_FORM P3R ELECTRODYNAMICS P2R FISSION S0R
HYPERBEAM A2R MACHINE_LEARNING P1R METEOR_STRIKE A5Rt MULTI_CAST SXR RAINBOW S2R REBOOT S0R SEEK S0R THUNDER_STRIKE A3R
STRIKE_P A1Bt DEFEND_P S1B ERUPTION A2Bt VIGILANCE S2B
BOWLING_BASH A1Ct CONSECRATE A0C CRESCENDO S1C CRUSH_JOINTS A1Ct CUT_THROUGH_FATE A1Ct EMPTY_BODY S1C EMPTY_FIST A1Ct EVALUATE S1C
FLURRY_OF_BLOWS A0Ct FLYING_SLEEVES A1Ct FOLLOW_UP A1Ct HALT S0C JUST_LUCKY A0Ct PRESSURE_POINTS S1Ct PROSTRATE S0C PROTECT S2C SASH_WHIP A1Ct
TRANQUILITY S1C THIRD_EYE S1C
BATTLE_HYMN P1U CARVE_REALITY A1Ut COLLECT SXU CONCLUDE A1U DECEIVE_REALITY S1U EMPTY_MIND S1U FASTING P2U FEAR_NO_EVIL A1Ut
FOREIGN_INFLUENCE S0U FORESIGHT P1U INDIGNATION S1U INNER_PEACE S1U LIKE_WATER P1U MEDITATE S1U MENTAL_FORTRESS P1U NIRVANA P1U
PERSEVERANCE S1U PRAY S1U REACH_HEAVEN A2Ut RUSHDOWN P1U SANCTITY S1U SANDS_OF_TIME A4Ut SIGNATURE_MOVE A2Ut SIMMERING_FURY S1U STUDY P2U
SWIVEL S2U TALK_TO_THE_HAND A1Ut TANTRUM A1Ut WALLOP A2Ut WAVE_OF_THE_HAND S1U WEAVE A0Ut WHEEL_KICK A2Ut WINDMILL_STRIKE A2Ut WORSHIP S2U
WREATH_OF_FLAME S1U
ALPHA S1R BLASPHEMY S1R BRILLIANCE A1Rt CONJURE_BLADE SXR DEUS_EX_MACHINA SUR DEVA_FORM P3R DEVOTION P1R ESTABLISHMENT P1R JUDGMENT S1Rt
LESSON_LEARNED A2Rt MASTER_REALITY P1R OMNISCIENCE S4R RAGNAROK A3R SCRAWL S1R SPIRIT_SHIELD S2R VAULT S3R WISH S3R
BANDAGE_UP S0U BLIND S0Ut DARK_SHACKLES S0Ut DEEP_BREATH S0U DISCOVERY S1U DRAMATIC_ENTRANCE A0U ENLIGHTENMENT S0U FINESSE S0U
FLASH_OF_STEEL A0Ut FORETHOUGHT S0U GOOD_INSTINCTS S0U IMPATIENCE S0U JACK_OF_ALL_TRADES S0U MADNESS S1U MIND_BLAST A2Ut PANACEA S0U
PANIC_BUTTON S0U PURITY S0U SWIFT_STRIKE A0Ut TRIP S0Ut
APOTHEOSIS S2R CHRYSALIS S2R HAND_OF_GREED A2Rt MAGNETISM P2R MASTER_OF_STRATEGY S0R MAYHEM P2R METAMORPHOSIS S2R PANACHE P0R
SADISTIC_NATURE P0R SECRET_TECHNIQUE S0R SECRET_WEAPON S0R THE_BOMB S2R THINKING_AHEAD S0R TRANSMUTATION SXR VIOLENCE S0R
SHIV A0St MIRACLE S0S SMITE A1St INSIGHT S0S SAFETY S1S THROUGH_VIOLENCE A0St BETA S2S OMEGA P3S EXPUNGER A1St APPARITION S1S
BITE A1St J_A_X S0S RITUAL_DAGGER A1St
BURN StUS DAZED StUS SLIMED St1S VOID StUS WOUND StUS
ASCENDER_S_BANE CuUS CLUMSY CuUS CURSE_OF_THE_BELL CuUS DECAY CuUS DOUBT CuUS INJURY CuUS NECRONOMICURSE CuUS NORMALITY CuUS PAIN CuUS
PARASITE CuUS PRIDE Cu1S REGRET CuUS SHAME CuUS WRITHE CuUS
";

fn TYPES(kind: &str) -> &'static str {
    match kind {
        "A" => "Attack",
        "S" => "Skill",
        "P" => "Power",
        "St" => "Status",
        "Cu" => "Curse",
        _ => panic!("KeyError: {kind}"),
    }
}

fn RARITIES(rarity: &str) -> &'static str {
    match rarity {
        "B" => "Basic",
        "C" => "Common",
        "U" => "Uncommon",
        "R" => "Rare",
        "S" => "Event",
        _ => panic!("KeyError: {rarity}"),
    }
}

/// The names `base::title` would get wrong.
fn NAMES(key: &str) -> Option<&'static str> {
    Some(match key {
        "STRIKE_R" | "STRIKE_G" | "STRIKE_B" | "STRIKE_P" => "Strike",
        "DEFEND_R" | "DEFEND_G" | "DEFEND_B" | "DEFEND_P" => "Defend",
        "J_A_X" => "J.A.X.",
        "ASCENDER_S_BANE" => "Ascender's Bane",
        "A_THOUSAND_CUTS" => "A Thousand Cuts",
        "FTL" => "FTL",
        "DIE_DIE_DIE" => "Die Die Die",
        _ => return None,
    })
}

/// A META cost: its digit, -1 for X, -2 for Unplayable.
#[allow(clippy::expect_used, reason = "META is written above and its pattern lets only a digit, X or U through")]
fn meta_cost(code: &str) -> i64 {
    match code {
        "X" => -1,
        "U" => -2,
        n => n.parse().expect("a cost"),
    }
}

/// The card table: every card of META with its text from the bot's tables.
fn _defs() -> IndexMap<String, Rc<CardDef>> {
    let colors = COLORS();
    let mut out = IndexMap::new();
    for m in crate::re!(r"([A-Z_]+) (St|Cu|[ASP])(\d|X|U)([BCURS])(t?)").captures_iter(META) {
        let (key, kind, cost, rarity, aimed) = (&m[1], &m[2], &m[3], &m[4], &m[5]);
        let cost_n = meta_cost(cost);
        let (base, up) = text::UPGRADE_COST().get(key).copied().unwrap_or((cost_n, cost_n));
        let name = match NAMES(key) {
            Some(name) => name.to_string(),
            None => base::title(&key.replace('_', " ")),
        };
        let ctype = TYPES(kind);
        let color = match colors.get(key) {
            Some(who) => who,
            None => match ctype {
                "Status" => "STATUS",
                "Curse" => "CURSE",
                _ => "COLORLESS",
            },
        };
        let rar = match ctype {
            "Status" => "Status",
            "Curse" => "Curse",
            _ => RARITIES(rarity),
        };
        out.insert(
            key.to_string(),
            Rc::new(CardDef {
                key: key.to_string(),
                name: name.clone(),
                r#type: ctype.to_string(),
                cost: base,
                rarity: rar.to_string(),
                targeted: !aimed.is_empty(),
                text: text::card_text(key, name.as_str(), false),
                text_up: text::card_text(key, name.as_str(), true),
                cost_up: up,
                color: color.to_string(),
                ..CardDef::default()
            }),
        );
    }
    out
}

type Pool = Rc<Vec<Rc<CardDef>>>;

thread_local! {
    static CARD_TABLE: Rc<IndexMap<String, Rc<CardDef>>> = Rc::new(_defs());
    static POOLS: RefCell<HashMap<String, Pool>> = RefCell::new(HashMap::new());
    static COLORLESS: Pool = Rc::new(CARDS().values().filter(|d| d.color == "COLORLESS" && matches!(d.rarity.as_str(), "Uncommon" | "Rare") && !_NO_SHOP.contains(&d.key.as_str())).cloned().collect());
}

fn CARDS() -> Rc<IndexMap<String, Rc<CardDef>>> {
    CARD_TABLE.with(|c| c.clone())
}

/// A new card of the table (`up`: upgraded); a key it lacks is a bug.
fn make(key: &str, up: bool) -> Card {
    CARD_TABLE.with(|c| Card::new(c.get(key).unwrap_or_else(|| panic!("KeyError: {key}")), up))
}

/// A character's cards that rewards and shops offer (Common, Uncommon and Rare).
fn pool(character: &str) -> Pool {
    if let Some(p) = POOLS.with(|p| p.borrow().get(character).cloned()) {
        return p;
    }
    let made: Pool = Rc::new(CARDS().values().filter(|d| d.color == character && matches!(d.rarity.as_str(), "Common" | "Uncommon" | "Rare")).cloned().collect());
    POOLS.with(|p| p.borrow_mut().insert(character.to_string(), made.clone()));
    made
}

/// The Colorless cards a shop sells.
fn colorless() -> Pool {
    COLORLESS.with(|c| c.clone())
}

/// Colorless cards no shop sells.
const _NO_SHOP: &[&str] =
    &["DISCOVERY", "JACK_OF_ALL_TRADES", "CHRYSALIS", "METAMORPHOSIS", "TRANSMUTATION", "MAGNETISM", "MAYHEM", "THE_BOMB", "VIOLENCE", "SECRET_TECHNIQUE", "SECRET_WEAPON", "MASTER_OF_STRATEGY", "PURITY", "FORETHOUGHT", "IMPATIENCE"];

// ------------------------------------------------------------------ hooks the engine asks for

/// The orbs a card Channels, counted for the cards that read them (Blizzard, Thunder Strike).
fn EXTRA(f: &mut Fight, _c: &mut Card, _foe: Option<usize>, i: &CardInfo, xs: i64) {
    for _ in 0..xs {
        for kind in &i.channel {
            add(&mut f.pw, &format!("{kind}_CHANNELED"), 1);
        }
    }
}

fn START(f: &mut Fight) {
    if f.run.has("CRACKED_CORE") {
        f.channel("LIGHTNING");
    }
    let miracles = f.run.has("PURE_WATER") as i64 + 3 * f.run.has("HOLY_WATER") as i64;
    f.add_new("MIRACLE", miracles, "hand", false);
    if f.run.has("SNECKO_EYE") {
        f.pw.put("CONFUSED", 1);
    }
    if f.run.has("SLAVER_S_COLLAR") && f.kind != "monster" {
        f.pw.entry("ENERGY_NEXT_TURN".to_string()).or_insert(0);
    }
    for foe in f.foes.iter_mut() {
        if foe.key == "DARKLING" {
            foe.powers.put("REATTACH", foe.max_hp / 2);
        }
    }
}

fn TURN_START(f: &mut Fight) {
    if f.run.has("SLAVER_S_COLLAR") && f.kind != "monster" {
        f.energy += 1;
    }
    if f.run.has("INSERTER") && f.round % 2 == 0 {
        f.orb_slots += 1;
    }
}

/// Creative AI, Hello World and Mayhem: their cards as the turn's draw is done.
fn TURN_CARDS(f: &mut Fight) {
    let own = pool(&f.run.character);
    for _ in 0..f.pw.val("CREATIVE_AI") {
        let choices: Vec<Rc<CardDef>> = own.iter().filter(|d| d.r#type == "Power").cloned().collect();
        let c = Card::new(f.run.rng.choice(&choices), false);
        f.add_card(c, "hand");
    }
    for _ in 0..f.pw.val("HELLO_WORLD") {
        let choices: Vec<Rc<CardDef>> = own.iter().filter(|d| d.rarity == "Common").cloned().collect();
        let c = Card::new(f.run.rng.choice(&choices), false);
        f.add_card(c, "hand");
    }
    for _ in 0..f.pw.val("MAYHEM") {
        let at = f.alive().first().copied();
        cards::_havoc(f, at);
    }
}

fn TURN_END(_f: &mut Fight) {}

/// The game as the engine and the run hold it (the original's module `sim.content.sts1`).
pub(crate) fn content() -> Content {
    Content {
        KEY,
        ACTS,
        SHORT_REASON,
        KEEP_POTIONS: potion_tables::KEEP.iter().map(|k| k.to_string()).collect(),
        UNKNOWN_ODDS: UNKNOWN_ODDS(),
        CHARACTERS: CHARACTERS(),
        CARDS: CARDS(),
        COMMON: run::COMMON.iter().map(|r| r.to_string()).collect(),
        UNCOMMON: run::UNCOMMON.iter().map(|r| r.to_string()).collect(),
        DAMAGE: cards::DAMAGE(),
        PRE: cards::PRE(),
        AFTER: cards::AFTER(),
        POWER: cards::POWER(),
        PLAYABLE: cards::PLAYABLE(),
        DRAWN: cards::DRAWN(),
        RETAINED: cards::RETAINED(),
        X_PLUS: cards::X_PLUS(),
        EXTRA,
        START,
        TURN_START,
        TURN_CARDS,
        TURN_END,
        ROUND_END: foes::revive_round,
        POTION_CARD: common::potion_card,
        ON: None,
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

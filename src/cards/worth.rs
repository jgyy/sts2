//! What a card is worth in the deck: the ratings by hand, the crowd's, and the estimate from its text.

use std::collections::HashSet;
use std::sync::LazyLock;

use indexmap::IndexMap;
use serde_json::{json, Value};

use super::{_card_key, is_basic, key_of, parse, CardInfo};
use crate::base::{self, fmax, fmin, JsonExt};
use crate::games;
use crate::run::crowd::rating as crowd_rating;

/// A nudge, on the deck_value scale (+1 is about one rarity step), for cards _TIER does not rate whose text understates or overstates them.
#[rustfmt::skip]
static _KNOWN: LazyLock<IndexMap<&'static str, f64>> = LazyLock::new(|| IndexMap::from([
    ("IMMOLATE", 3.0), ("DISARM", 2.0), ("REAPER", 2.0), ("CARNAGE", 1.5), ("SPOT_WEAKNESS", 1.5), ("METALLICIZE", 1.5), ("CLEAVE", 1.0), ("POWER_THROUGH", 1.0), ("GHOSTLY_ARMOR", 1.0), ("SEEING_RED", 1.0), ("INTIMIDATE", 1.0), ("COMBUST", 0.5), ("DOUBLE_TAP", 0.5),
    ("ENTRENCH", -1.5), ("CLASH", -1.0), ("SEARING_BLOW", -1.0), ("RECKLESS_CHARGE", -1.0), ("FIRE_BREATHING", -1.0), ("EVOLVE", -1.0), ("BERSERK", -0.5), ("WARCRY", -0.5), ("WILD_STRIKE", -0.5), ("DUAL_WIELD", -0.5), ("LIMIT_BREAK", -0.5),]));

/// `_KNOWN`'s nudge for this card (none in the first game).
pub(super) fn _known_nudge(card: &Value) -> f64 {
    if !games::uses_sts2_tables() {
        return 0.0;
    }
    [key_of(&card["id"].text()), key_of(&card["name"].text())].iter().find_map(|k| _KNOWN.get(k.as_str()).copied()).unwrap_or(0.0)
}

/// What each card we have met is worth in the deck on the deck_value scale (3 = fine early, 5 = good, 7+ = always), judged by how the
/// bot plays it (one turn at a time: build-around cards rate low). Cards not listed fall back to the text estimate in deck_value.
#[rustfmt::skip]
static _TIER: LazyLock<IndexMap<&'static str, f64>> = LazyLock::new(|| IndexMap::from([
    // commons
    ("SHRUG_IT_OFF", 5.5), ("POMMEL_STRIKE", 5.0), ("BREAKTHROUGH", 5.0), ("THUNDERCLAP", 4.5), ("TWIN_STRIKE", 4.0), ("ARMAMENTS", 3.0), ("BLOOD_WALL", 4.0), ("HEADBUTT", 3.5), ("IRON_WAVE", 3.5), ("CINDER", 4.0), ("TRUE_GRIT", 3.5), ("TAUNT", 3.5), ("ANGER", 3.0),
    ("SETUP_STRIKE", 3.0), ("SWORD_BOOMERANG", 3.0), ("TREMBLE", 2.5), ("PERFECTED_STRIKE", 2.5), ("BODY_SLAM", 1.5), ("HAVOC", 1.0),
    // uncommons
    ("SHOCKWAVE", 7.5), ("UPPERCUT", 6.0), ("FLAME_BARRIER", 6.0), ("INFLAME", 6.5), ("HEMOKINESIS", 6.0), ("BATTLE_TRANCE", 5.5), ("WHIRLWIND", 5.0), ("ULTIMATE_STRIKE", 5.0), ("ULTIMATE_DEFEND", 5.0), ("THRUMMING_HATCHET", 5.0), ("STONE_ARMOR", 5.0),
    ("DRAMATIC_ENTRANCE", 5.0), ("THE_BOMB", 5.0), ("BLUDGEON", 5.5), ("FIGHT_ME", 4.5), ("OMNISLICE", 4.5), ("DISMANTLE", 4.0), ("RAMPAGE", 4.0), ("FLASH_OF_STEEL", 4.0), ("FINESSE", 4.0), ("SALVO", 4.0), ("SEEKER_STRIKE", 4.0), ("SPITE", 3.5),
    ("UNRELENTING", 3.5), ("EVIL_EYE", 3.5), ("BURNING_PACT", 3.5), ("EQUILIBRIUM", 3.5), ("DARK_SHACKLES", 3.5), ("STOMP", 2.5), ("HOWL_FROM_BEYOND", 3.5), ("FISTICUFFS", 3.5), ("VOLLEY", 3.5), ("BULLY", 3.0), ("COLOSSUS", 3.0), ("FASTEN", 3.0),
    ("BLOODLETTING", 3.0), ("PRODUCTION", 3.0), ("PILLAGE", 3.0), ("VICIOUS", 2.5), ("PANACHE", 2.5), ("RAGE", 2.5), ("INFERNAL_BLADE", 2.5), ("FORGOTTEN_RITUAL", 2.5), ("DISCOVERY", 2.5), ("THINKING_AHEAD", 2.5), ("PANIC_BUTTON", 2.5), ("ASHEN_STRIKE", 2.5),
    ("MIND_BLAST", 2.5), ("SECOND_WIND", 2.5), ("FEEL_NO_PAIN", 2.0), ("JUGGLING", 2.0), ("STRATAGEM", 2.0), ("STAMPEDE", 2.0), ("EXPECT_A_FIGHT", 2.0), ("JACK_OF_ALL_TRADES", 2.0), ("IMPATIENCE", 2.0), ("RUPTURE", 1.5), ("RESTLESSNESS", 1.5), ("PURITY", 1.5),
    ("PROLONG", 1.0),
    // rares and event cards
    ("IMPERVIOUS", 8.0), ("OFFERING", 7.5), ("DEMON_FORM", 8.0), ("PYRE", 7.0), ("EXTERMINATE", 7.0), ("FEED", 6.5), ("CRIMSON_MANTLE", 6.0), ("ROLLING_BOULDER", 6.0), ("GIANT_ROCK", 6.0), ("CONFLAGRATION", 5.5), ("HAND_OF_GREED", 5.5),
    ("MASTER_OF_STRATEGY", 5.0), ("MANGLE", 4.5), ("AGGRESSION", 4.5), ("MAYHEM", 4.5), ("NOT_YET", 4.5), ("BOLAS", 4.5), ("UNMOVABLE", 4.0), ("BRAND", 4.0), ("FIEND_FIRE", 4.0), ("JUGGERNAUT", 3.5), ("HELLRAISER", 3.5), ("ONE_TWO_PUNCH", 3.5), ("THRASH", 3.5),
    ("BARRICADE", 3.0), ("DARK_EMBRACE", 3.0), ("CASCADE", 3.0), ("SECRET_WEAPON", 3.0), ("SECRET_TECHNIQUE", 3.0), ("HIDDEN_GEM", 2.5), ("GOLD_AXE", 2.5), ("METAMORPHOSIS", 2.5), ("PRIMAL_FORCE", 2.0), ("STOKE", 2.0), ("THE_GAMBIT", -6.0),
    // --- The Silent
    ("ADRENALINE", 7.0), ("NOXIOUS_FUMES", 7.5), ("FOOTWORK", 6.0), ("AFTERIMAGE", 6.0), ("LEG_SWEEP", 6.0), ("BACKFLIP", 5.5), ("DASH", 5.5), ("SERPENT_FORM", 5.5), ("ASSASSINATE", 5.5), ("DEADLY_POISON", 5.5), ("BOUNCING_FLASK", 5.5), ("ACROBATICS", 5.0),
    ("DAGGER_SPRAY", 5.0), ("BLADE_DANCE", 5.5), ("PIERCING_WAIL", 5.0), ("MALAISE", 5.0), ("ECHOING_SLASH", 5.0), ("NEUTRALIZE", 4.0), ("SURVIVOR", 3.5), ("POISONED_STAB", 4.5), ("HAZE", 4.5), ("DAGGER_THROW", 4.5), ("SUCKER_PUNCH", 4.5),
    ("CLOAK_AND_DAGGER", 4.5), ("DODGE_AND_ROLL", 4.5), ("PREDATOR", 4.5), ("BACKSTAB", 4.5), ("BLUR", 4.5), ("SKEWER", 4.5), ("FLICK_FLACK", 4.5), ("WELL_LAID_PLANS", 4.5), ("FAN_OF_KNIVES", 4.5), ("ACCURACY", 5.5), ("INFINITE_BLADES", 5.5),
    ("TOOLS_OF_THE_TRADE", 4.0), ("ENVENOM", 4.0), ("ABRASIVE", 4.0), ("SNAKEBITE", 4.0), ("OUTBREAK", 4.0), ("DEFLECT", 4.0), ("THE_HUNT", 4.0), ("POUNCE", 4.0), ("UP_MY_SLEEVE", 4.0), ("EXPOSE", 4.0), ("SPEEDSTER", 3.5), ("BUBBLE_BUBBLE", 3.5),
    ("ESCAPE_PLAN", 3.5), ("EXPERTISE", 3.5), ("BURST", 3.5), ("PRECISE_CUT", 3.5), ("STRANGLE", 3.5), ("RICOCHET", 3.5), ("LEADING_STRIKE", 3.5), ("ACCELERANT", 3.0), ("TRACKING", 3.0), ("SLICE", 3.0), ("FINISHER", 3.0), ("BULLET_TIME", 3.0),
    ("STORM_OF_STEEL", 3.0), ("MEMENTO_MORI", 3.0), ("PINPOINT", 3.0), ("UNTOUCHABLE", 3.0), ("SHADOWMELD", 3.0), ("CORROSIVE_WAVE", 3.0), ("ANTICIPATE", 3.0), ("PREPARED", 2.5), ("CALCULATED_GAMBLE", 2.5), ("FLECHETTES", 2.5), ("NIGHTMARE", 2.5), ("MURDER", 2.5),
    ("MIRAGE", 2.5), ("SIDESTEP", 2.5), ("TACTICIAN", 2.0), ("SHADOW_STEP", 2.0), ("GRAND_FINALE", 1.0),
    // --- The Regent
    ("COMET", 6.0), ("GAMMA_BLAST", 5.5), ("DYING_STAR", 5.5), ("ASTRAL_PULSE", 5.0), ("CRUSH_UNDER", 5.0), ("GATHER_LIGHT", 5.0), ("PROPHESIZE", 5.0), ("PARTICLE_WALL", 5.0), ("FALLING_STAR", 4.5), ("VENERATE", 3.5), ("SOLAR_STRIKE", 4.5),
    ("CELESTIAL_MIGHT", 4.5), ("PHOTON_CUT", 4.5), ("HEGEMONY", 4.5), ("HEIRLOOM_HAMMER", 4.5), ("GLOW", 4.5), ("CLOAK_OF_STARS", 4.5), ("SPOILS_OF_BATTLE", 4.5), ("GLITTERSTREAM", 4.5), ("GLIMMER", 4.5), ("SEEKING_EDGE", 4.5), ("WROUGHT_IN_WAR", 4.0),
    ("KNOCKOUT_BLOW", 4.0), ("KINGLY_PUNCH", 4.0), ("SHINING_STRIKE", 4.0), ("BOMBARDMENT", 4.0), ("HIDDEN_CACHE", 4.0), ("KNOW_THY_PLACE", 4.0), ("REFINE_BLADE", 4.0), ("CHILD_OF_THE_STARS", 4.0), ("PARRY", 4.0), ("KINGLY_KICK", 3.5), ("STARDUST", 3.5),
    ("MAKE_IT_SO", 3.5), ("BEAT_INTO_SHAPE", 3.5), ("COSMIC_INDIFFERENCE", 3.5), ("TERRAFORMING", 3.5), ("SUMMON_FORTH", 3.5), ("DECISIONS_DECISIONS", 3.5), ("TYRANNY", 3.5), ("ORBIT", 3.5), ("MONOLOGUE", 3.0), ("ROYAL_GAMBLE", 3.0), ("ROYALTIES", 3.0),
    ("CRASH_LANDING", 4.5), ("SEVEN_STARS", 5.5), ("PILLAR_OF_CREATION", 3.0), ("SPECTRUM_SHIFT", 3.0), ("PALE_BLUE_DOT", 3.0),
    // --- The Necrobinder
    ("SOW", 5.0), ("DEBILITATE", 5.0), ("GRAVE_WARDEN", 6.0), ("PUTREFY", 5.0), ("DRAIN_POWER", 4.5), ("DEFILE", 5.0), ("BLIGHT_STRIKE", 4.5), ("REAVE", 4.5), ("BURY", 3.5), ("DEFY", 4.5), ("NEGATIVE_PULSE", 4.0), ("PARSE", 3.5), ("END_OF_DAYS", 5.5),
    ("BODYGUARD", 3.5), ("UNLEASH", 3.5), ("FEAR", 4.0), ("REAP", 3.0), ("FLATTEN", 4.5), ("PULL_AGGRO", 3.5), ("UNDEATH", 4.0), ("ENFEEBLING_TOUCH", 4.0), ("CAPTURE_SPIRIT", 5.0), ("DEATHS_DOOR", 4.0), ("NO_ESCAPE", 4.0), ("REANIMATE", 4.0), ("SNAP", 3.0),
    ("POKE", 4.0), ("RATTLE", 3.5), ("HANG", 3.5), ("INVOKE", 3.5), ("WISP", 3.5), ("DIRGE", 5.0), ("LETHALITY", 3.5), ("SHROUD", 3.5), ("HAUNT", 3.5), ("CALL_OF_THE_VOID", 3.5), ("ERADICATE", 5.5), ("MISERY", 5.0), ("NECRO_MASTERY", 5.5), ("DEATHBRINGER", 5.5),
    ("SEVERANCE", 4.5), ("SLEIGHT_OF_FLESH", 5.0), ("HIGH_FIVE", 4.5), ("SIC_EM", 3.5), ("GRAVEBLAST", 3.0), ("DEATH_MARCH", 3.0), ("PULL_FROM_BELOW", 2.5), ("BORROWED_TIME", 2.5), ("SEANCE", 2.5),
    // --- The Defect
    ("COOLHEADED", 5.5), ("COLD_SNAP", 5.0), ("BALL_LIGHTNING", 5.0), ("SWEEPING_BEAM", 5.0), ("BOOT_SEQUENCE", 5.0), ("SHADOW_SHIELD", 5.0), ("ZAP", 4.0), ("DUALCAST", 3.5), ("SUNDER", 4.5), ("CHARGE_BATTERY", 4.5), ("LIGHTNING_ROD", 4.5), ("FUSION", 4.5),
    ("GLASSWORK", 4.5), ("HAILSTORM", 4.5), ("BULK_UP", 4.5), ("CAPACITOR", 5.5), ("CREATIVE_AI", 4.5), ("ICE_LANCE", 4.5), ("FIGHT_THROUGH", 4.0), ("GO_FOR_THE_EYES", 4.0), ("FOCUSED_STRIKE", 4.0), ("BEAM_CELL", 4.0), ("MOMENTUM_STRIKE", 4.0),
    ("COMPILE_DRIVER", 4.0), ("FTL", 4.0), ("BOOST_AWAY", 4.0), ("DARKNESS", 4.0), ("MODDED", 4.0), ("GUNK_UP", 3.5), ("UPROAR", 3.5), ("COLLISION_COURSE", 3.5), ("TESLA_COIL", 3.5), ("METEOR_STRIKE", 3.5), ("HOLOGRAM", 3.5), ("OVERCLOCK", 3.5), ("COMPACT", 3.5),
    ("WHITE_NOISE", 3.5), ("DOUBLE_ENERGY", 3.5), ("STORM", 3.5), ("THUNDER", 3.5), ("SCRAPE", 3.0), ("ALL_FOR_ONE", 3.0), ("HOTFIX", 3.0), ("VOLTAIC", 3.0), ("FERAL", 3.0), ("TRASH_TO_TREASURE", 3.0), ("ITERATION", 2.5),
    // --- more, all characters
    ("MACHINE_LEARNING", 6.5), ("DEFRAGMENT", 7.5), ("GLACIER", 6.0), ("FRIENDSHIP", 4.5), ("GENESIS", 5.5), ("ECHO_FORM", 6.5), ("HYPERBEAM", 5.5), ("DEVASTATE", 5.0), ("SKIM", 5.0), ("COOLANT", 5.0), ("BUFFER", 5.0), ("SPINNER", 5.0), ("QUADCAST", 5.0),
    ("GUIDING_STAR", 4.5), ("ADAPTIVE_STRIKE", 4.5), ("BONE_SHARDS", 4.5), ("NULL", 4.5), ("LOOP", 4.5), ("SENTRY_MODE", 4.5), ("CHILL", 4.0), ("TEMPEST", 4.0), ("NEUROSURGE", 1.0), ("BLACK_HOLE", 4.0), ("LEAP", 3.5), ("DELAY", 3.5), ("CHAOS", 3.5),
    ("SOUL_STORM", 3.5), ("REFRACT", 3.5), ("FETCH", 3.5), ("REBOOT", 3.0), ("ALIGNMENT", 3.0), ("CRESCENT_SPEAR", 3.0), ("CONQUEROR", 3.0), ("SYNTHESIS", 3.0), ("RIGHT_HAND_HAND", 3.0), ("SPUR", 3.0), ("CLEANSE", 3.0), ("TIMES_UP", 3.0), ("SHARED_FATE", 3.0),
    ("DANSE_MACABRE", 3.0), ("CLAW", 2.5), ("MELANCHOLY", 2.5), ("SUBROUTINE", 2.0), ("PAGESTORM", 2.0), ("SYNCHRONIZE", 2.0), ("CHARGE", 1.5), ("GUARDS", 1.0),]));
/// The boss afflictions we may have to keep for a fight, worst last.
static _AFFLICTION: LazyLock<IndexMap<&'static str, f64>> = LazyLock::new(|| IndexMap::from([("SLOTH", -6.5), ("MIND_ROT", -7.5), ("WASTE_AWAY", -8.5), ("DISINTEGRATION", -9.5)]));

/// True if the card is one we have rated by hand.
pub fn is_known(card: &Value) -> bool {
    games::uses_sts2_tables() && _TIER.contains_key(_card_key(card).as_str())
}

/// A card's rarity as a starting point for the text estimate.
static _RARITY: LazyLock<IndexMap<&'static str, f64>> = LazyLock::new(|| IndexMap::from([("Basic", 0.0), ("Common", 1.0), ("Uncommon", 2.2), ("Rare", 3.5), ("Ancient", 4.5), ("Event", 2.0)]));
/// What the crowd's numbers make a card of each rarity worth on average: mixed in for a card with none of its own (every Fool card).
pub static _RARITY_CROWD: LazyLock<IndexMap<&'static str, f64>> = LazyLock::new(|| IndexMap::from([("Common", 3.69), ("Uncommon", 4.85), ("Rare", 6.26)]));
/// Share of what a card that needs an Impaled enemy does that counts at rewards (see deck_value).
const IMPALED_SHARE: f64 = 0.5;
/// ... and of what a card that "can only be played if" something holds does.
const CONDITIONAL_SHARE: f64 = 0.3;
/// Cards the crowd is not asked about: what makes them good in other hands is what this bot cannot do (The Gambit can end the run).
static _OWN_VIEW: LazyLock<HashSet<&'static str>> = LazyLock::new(|| HashSet::from(["THE_GAMBIT", "STOKE", "GUARDS", "BANSHEES_CRY", "BANSHEE_S_CRY", "KNIFE_TRAP"]));

/// The crowd's share of a card's rating (the `crowd` setting).
fn _crowd_share() -> f64 {
    use crate::learn::knob; // (learn.rs reads this module for its card keys)
    knob("crowd")
}

/// How much we want this card in the deck (higher is better): card rewards, shop buys, upgrade and removal picks.
pub fn deck_value(card: &Value) -> f64 {
    let ctype = card["type"].text();
    if ctype == "Curse" {
        return -10.0;
    }
    if ctype == "Status" {
        // Some bosses make us keep one of these for the fight: the one that hurts least (Disintegration lost boss fights on its own).
        return _AFFLICTION.get(_card_key(card).as_str()).copied().unwrap_or(-8.0);
    }
    let key = _card_key(card);
    let key = key.as_str();
    let upgraded = if card["is_upgraded"].truthy() { 0.7 } else { 0.0 };
    // Our own rating and the crowd's, mixed (a setting under test, see learn.CHOICES).
    let mut crowd = if _OWN_VIEW.contains(key) { None } else { crowd_rating(key) };
    let mut share = if crowd.is_some() { _crowd_share() } else { 0.0 };
    let tier = if games::uses_sts2_tables() { _TIER.get(key).copied() } else { None };
    if let Some(tier) = tier {
        return (1.0 - share) * tier + share * crowd.unwrap_or(0.0) + upgraded;
    }
    let info = parse(card);
    let rarity = card["rarity"].or(&card["card_rarity"]).text();
    if crowd.is_none() && !_OWN_VIEW.contains(key) && (info.known || ctype == "Power") {
        crowd = _RARITY_CROWD.get(rarity.as_str()).copied();
        if crowd.is_some_and(|c| c != 0.0) {
            share = _crowd_share(); // (the Fool's cards: on the bare text rating they skipped 29% of rewards)
        }
    }
    if info.deadly {
        return -6.0; // e.g. "If you take unblocked attack damage this combat, die."
    }
    let cost = if !info.is_x() { info.cost.max(1) } else { 2 };
    let base = _RARITY.get(rarity.as_str()).copied().unwrap_or(1.0);
    let mut score = base;
    let dmg = info.total_damage() as f64 * if info.aoe { 1.6 } else { 1.0 };
    score += fmin(4.0, fmax(0.0, dmg / cost as f64 - 6.0) * 0.45); // (capped: uncapped, Crash Landing and Seven Stars beat every card rated by hand)
    score += fmax(0.0, info.block as f64 / cost as f64 - 5.0) * 0.45;
    score += info.strength.min(4) as f64 * if info.strength_lasts { 1.0 } else { 0.4 };
    score += info.draw as f64 * 0.8 + info.energy_gain as f64 * 1.2;
    score += info.poison as f64 * if info.poison_needs { 0.15 } else { 0.3 } + info.doom as f64 * 0.12 + info.shivs as f64 * 0.7 + info.star_gain as f64 * 0.6 + info.forge as f64 * 0.12;
    score += info.summon as f64 * 0.15 + info.channel.len() as f64 * 1.3 + info.evoke as f64 * 0.8 + info.souls as f64 * 0.6;
    score += info.dexterity as f64 * if info.dexterity_lasts { 1.5 } else { 0.4 };
    // (Energy next turn: a hand spends about 2 more, whatever comes.)
    score += info.next_energy.min(2) as f64 * 0.8 + (info.next_energy - 2).max(0) as f64 * 0.2 + info.next_draw as f64 * 0.5 + info.next_block as f64 * 0.08 + info.enemy_hp_loss as f64 * 0.15;
    score += info.vulnerable.min(3) as f64 * 0.6 + info.weak.min(3) as f64 * 0.4;
    if info.impaled_only {
        // only with our Arrow in the enemy: about half the turns
        score = base + (score - base) * IMPALED_SHARE;
    }
    if found!(r"can\s+only\s+be\s+played\s+if", &card["description"].text()) {
        score = base + (score - base) * CONDITIONAL_SHARE; // (Clash, Grand Finale, Signature Move: dead most turns)
    }
    if info.cost == 0 && info.known {
        score += 0.5;
    }
    if ctype == "Power" {
        // Powers we cannot read are a gamble; they also cost a turn of tempo.
        score += if info.known { 1.5 } else { -0.5 };
    } else if !info.known {
        score -= 1.0; // the planner cannot use what it cannot read
    }
    if info.cost >= 3 {
        score -= 0.8;
    }
    score -= 0.9 * (if info.star_cost < 0 { 2 } else { info.star_cost }) as f64; // Stars are a second price
    if info.block_lock {
        score -= 3.0;
    }
    score -= info.hp_loss as f64 * 0.1;
    if is_basic(card) {
        score -= 2.5;
    }
    score += _known_nudge(card);
    let value = (1.0 - share) * score + share * crowd.unwrap_or(0.0) + upgraded;
    // Encore: "You can only play 1 more card this turn", at best a cantrip played last.
    if info.play_limit >= 0 {
        fmin(value, 2.0 + upgraded)
    } else {
        value
    }
}

/// What upgrading a card adds, in the planner's points per play, read from the two versions of its text (not from its rating).
pub fn upgrade_gain(base: &Value, upgraded: &Value) -> f64 {
    let aimed = |card: &Value| {
        let mut card = if card.is_object() { card.clone() } else { json!({}) };
        card["target_type"] = json!("AnyEnemy");
        parse(&card)
    };
    let (a, b) = (aimed(base), aimed(upgraded));

    fn worth(i: &CardInfo) -> f64 {
        let channels = if i.r#type != "Power" { i.channel.len() as i64 } else { 0 };
        i.total_damage() as f64 * if i.aoe { 1.6 } else { 1.0 }
            + i.block as f64
            + i.draw as f64 * 3.0
            + i.energy_gain as f64 * 5.0
            + i.vulnerable.min(4) as f64 * 2.5
            + i.weak.min(4) as f64 * 2.0
            + i.strength as f64 * if i.strength_lasts { 4.0 } else { 1.5 }
            + i.dexterity as f64 * if i.dexterity_lasts { 4.0 } else { 1.5 }
            + i.poison as f64 * if i.poison_needs { 1.0 } else { 2.0 }
            + i.doom as f64 * 0.6
            + i.shivs as f64 * 4.0
            + i.star_gain as f64 * 2.5
            + i.forge as f64 * 0.6
            + i.summon as f64
            + channels as f64 * 4.0
            + i.evoke as f64 * 3.0
            + i.enemy_strength_loss as f64 * 1.5
            + i.next_energy as f64 * 4.0
            + i.next_draw as f64 * 1.5
            + i.next_block as f64 * 0.7
            + i.enemy_hp_loss as f64
            + i.souls as f64 * 3.0
    }

    let cost = |i: &CardInfo| if i.is_x() { 3 } else { i.cost };
    let mut gain = worth(&b) - worth(&a) + 6.0 * (cost(&a) - cost(&b)) as f64 + 2.5 * (a.star_cost.max(0) - b.star_cost.max(0)) as f64;
    if gain <= 0.0 {
        // Nothing we can read changed (a Power's numbers, an added keyword): still worth something.
        gain = if base::str_of(&base["description"]) != base::str_of(&upgraded["description"]) { 3.0 } else { 0.5 };
    }
    gain
}

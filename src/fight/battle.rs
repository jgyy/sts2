//! What a combat state says: the enemies, their intents and powers, and what our own hand will cost us (for combat.rs's planner).

use std::borrow::Borrow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, LazyLock};

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::base::{self, fmax, fmin, JsonExt};
use crate::cards::{parse, CardInfo};
use crate::run::crowd::rating as crowd_rating;
use crate::Action;

mod hits;
mod read;
mod turn;

pub use hits::*;
pub use read::*;
pub use turn::*;

crate::tunables! {
    /// what a line that kills us costs, in points
    pub LETHAL_PENALTY: f64 = 1_000_000.0;
    /// what a line that wins the fight is worth, in points
    pub WIN_BONUS: f64 = 10_000.0;
    /// HP no enemy really has: the game's way of saying it cannot be hurt any more
    pub BEYOND_REACH: i64 = 100_000;
    /// Decimillipede: HP the other segments may have left for a kill to be the start of the end (they have two turns)
    pub REATTACH_REACH: i64 = 40;
    /// Crab Rage: Block a crab gains for each ally that dies (gone again when its next turn starts)
    pub RAGE_BLOCK: i64 = 99;
    /// ... and what the 6 Strength it keeps costs, in points for each HP it still has
    pub RAGE_COST: f64 = 0.3;
    /// what taking one Slippery stack off is worth, in damage: the hit it lets through later
    pub SLIP_WORTH: f64 = 7.0;
    /// energy next turn, in damage: while the next hand has cards to spend it on (next_room)
    pub NEXT_ENERGY: f64 = 6.0;
    /// ... and beyond that
    pub SPARE_ENERGY: f64 = 1.0;
    /// The Writhing Mass draws a new intent whenever an Attack hits it: a little over the mean (its base damage, before Strength) ...
    pub REACTIVE_HIT: i64 = 20;
    /// ... or its worst when that could be the end of us
    pub REACTIVE_WORST: i64 = 32;
    /// ... which is under this much HP of ours
    pub REACTIVE_SAFE_HP: i64 = 40;
    /// Painful Stabs (the Test Subject's second form): what each Wound from a hit that gets through costs, in points
    pub STAB_SCAR: f64 = 8.0;
    /// a Power that takes an energy away every turn (Fasting), in POWER_VALUE's units, per energy and per copy already in play
    pub ENERGY_DRAIN: f64 = 20.0;
    /// damage a turn every enemy is taken to do at least, in that order (as combat.THREAT_FLOOR)
    pub FOCUS_FLOOR: f64 = 6.0;
    /// the round an Aeonglass fight is over by when it is won
    pub WITHER_FIGHT: i64 = 11;
    /// damage a turn every enemy is taken to do at least, when choosing whom to hit first
    pub THREAT_FLOOR: f64 = 6.0;
    /// the first game's Transient read as it plays (off: a 999 HP enemy like any other, as before 2026-11-28)
    pub SHIFTING: bool = true;
    /// the Fool's cards read as they play: Dislike You's mark on Shots, Cho Chorus's free Wah and Ki cards, the Melodies
    /// that make Cho Limbs and Coda cheaper (off: as before 2026-11-28)
    pub FOOL_READS: bool = true;
    /// the first game's Champ under half HP wipes every debuff off him and gains Strength for good: a turn that takes him under
    /// by little costs this less what it takes him under by, in points of damage (2026-11-28, model runs: 1,536 against 1,505
    /// of 2,723 fights met at the same HP; 100 was worse; 0: off)
    pub CHAMP_HOLD: f64 = 40.0;
    /// a card that makes us Vulnerable (the first game's Berserk), or a Fungi Beast's death (Spore Cloud), puts half again on this
    /// turn's blows when we are not already (2026-11-28: an Ironclad on 48 HP played Berserk into the reborn Awakened One's 44 and
    /// died to 66; 2026-11-29: Fungi Beasts killed by Poison or a Lightning orb, 6 expected and 9 lost; off: as before)
    pub SELF_VULN: bool = true;
    /// the first game's Barricade (Spheric Guardian) is not Burrowed: its Block stays, but breaking it Stuns nothing (2026-11-28: a
    /// Defect with 4 Defends and 3 Lightning orbs took 12x2 for nothing, the orbs read as Stunning it; off: read as Burrowed, as before)
    pub BARRICADE_HOLDS: bool = true;
    /// Intangible a played card gives us (the first game's Wraith Form, Apparition, Ghost in a Jar) makes every hit 1 HP (2026-11-29: a
    /// Silent on 6 HP held Wraith Form against a Snecko's 27 and ended the turn; off: read as nothing, as before)
    pub INTANGIBLE: bool = true;
    /// Enrage (the first game's Gremlin Nob; Curiosity too): the Strength a Skill gives is in this turn's blow at once (2026-11-29:
    /// three Defends against a Nob on 24 took it to 33, and each had counted for its whole 5; off: only ENRAGE_PRICE, as before)
    pub ENRAGE_NOW: bool = true;
    /// the first game's Guardian: HP taken off it down to the end of its Mode Shift closes it up at once, its blow gone and 20
    /// Block on (2026-11-29: in the logs "Attack10x4" to "Buff"; the planner did not know; off: as before)
    pub MODE_SHIFTS: bool = true;
    /// the first game's large slimes and Slime Boss: down to half HP, the blow shown is gone at once, a Split in its place
    /// (2026-11-29: in the logs "Attack38" to "Unknown"; off: as before)
    pub SPLITS: bool = true;
    /// Ravenous (the Corpse Slug): a death among them Stuns the others for the turn and feeds them Strength (2026-11-29: 304
    /// kills in the logs, every other slug's intent "Stun"; the planner did not know; off: as before)
    pub RAVENS: bool = true;
    /// Suck (the Fossil Stalker): points for each hit of its that gets through, 3 Strength for good (0: as before 2026-11-29)
    pub SUCK_SCAR: f64 = 10.0;
}

/// what the first game's Exploder goes off for (every ascension; 2026-11-29: "expecting to lose 0", lost 29)
const EXPLOSION: i64 = 30;
/// the Block the Guardian puts on when it closes up
const CLOSE_UP_BLOCK: i64 = 20;
/// whose Debuff leaves us Ringing ("You can only play 1 card this turn") next turn
const RINGERS: [&str; 1] = ["CEREMONIAL_BEAST"];

/// What the Writhing Mass's turn comes to once an Attack has hit it: a new intent drawn in place of the one shown, `mean` on the
/// whole. Under REACTIVE_SAFE_HP (`worst` set) its worst, but only on a quiet turn: when the one shown is an attack anyway, a new
/// draw is no worse on the whole, and pricing every hit at the worst stopped the attacks for good (2026-11-26: 11 rounds on 21 HP,
/// the Mass 160 -> 120, then dead; 5 of 19 fights lost).
pub fn reacted(incoming: i64, mean: i64, worst: i64) -> i64 {
    if worst != 0 && incoming < mean {
        incoming.max(worst)
    } else {
        mean
    }
}

/// The value for a fight of this kind (its state type): `[boss, elite, any other]`.
pub(crate) fn by_fight<T>(fight: &str, [boss, elite, other]: [T; 3]) -> T {
    match fight {
        "boss" => boss,
        "elite" => elite,
        _ => other,
    }
}

/// a new orb: (each turn, when evoked), before Focus
pub static ORB_VALUES: LazyLock<IndexMap<&'static str, (i64, i64)>> = LazyLock::new(|| IndexMap::from([("LIGHTNING", (3, 8)), ("FROST", (2, 5)), ("DARK", (6, 6)), ("PLASMA", (0, 0)), ("GLASS", (4, 8))]));

/// What playing each Power is worth in an ordinary fight, in points of damage (more for elites and bosses); unlisted ones: a guess from the cost.
#[rustfmt::skip]
pub static POWER_VALUE: LazyLock<IndexMap<&'static str, f64>> = LazyLock::new(|| {
    IndexMap::from([
        ("DEMON_FORM", 24.0), ("ROLLING_BOULDER", 18.0), ("PYRE", 16.0), ("CRIMSON_MANTLE", 12.0), ("MAYHEM", 9.0), ("STONE_ARMOR", 8.0), ("AGGRESSION", 8.0), ("UNMOVABLE", 7.0), ("FASTEN", 6.0),
        ("JUGGERNAUT", 6.0), ("HELLRAISER", 6.0), ("STAMPEDE", 5.0), ("PANACHE", 4.0), ("JUGGLING", 4.0), ("VICIOUS", 4.0), ("DARK_EMBRACE", 4.0), ("STRATAGEM", 4.0), ("BARRICADE", 4.0),
        ("FEEL_NO_PAIN", 3.0), ("RUPTURE", 3.0), ("SERPENT_FORM", 16.0), ("NOXIOUS_FUMES", 14.0), ("AFTERIMAGE", 10.0), ("CREATIVE_AI", 12.0), ("ABRASIVE", 9.0), ("HAILSTORM", 9.0),
        ("INFINITE_BLADES", 8.0), ("ENVENOM", 8.0), ("FAN_OF_KNIVES", 8.0), ("SEEKING_EDGE", 8.0), ("CAPACITOR", 7.0), ("LETHALITY", 7.0), ("ACCURACY", 6.0), ("TOOLS_OF_THE_TRADE", 6.0),
        ("SPEEDSTER", 6.0), ("PARRY", 6.0), ("CHILD_OF_THE_STARS", 6.0), ("CALL_OF_THE_VOID", 6.0), ("TYRANNY", 6.0), ("SPECTRUM_SHIFT", 6.0), ("WELL_LAID_PLANS", 5.0), ("TRACKING", 5.0),
        ("SHROUD", 5.0), ("HAUNT", 5.0), ("ORBIT", 5.0), ("STORM", 5.0), ("THUNDER", 5.0), ("ACCELERANT", 4.0), ("PILLAR_OF_CREATION", 4.0), ("PALE_BLUE_DOT", 4.0), ("FERAL", 4.0),
        ("ITERATION", 3.0), ("TRASH_TO_TREASURE", 3.0), ("ROYALTIES", 2.0), ("ECHO_FORM", 22.0), ("FRIENDSHIP", 12.0), ("MACHINE_LEARNING", 10.0), ("DEFRAGMENT", 10.0), ("GENESIS", 9.0),
        ("DEMESNE", 20.0), ("FURNACE", 10.0), ("COUNTDOWN", 8.0), ("REAPER_FORM", 20.0), ("VOID_FORM", 16.0), ("SWORD_SAGE", 10.0), ("ARSENAL", 8.0), ("CRUELTY", 8.0), ("MONARCHS_GAZE", 8.0),
        ("AUTOMATION", 7.0), ("DEVOUR_LIFE", 6.0), ("SPIRIT_OF_ASH", 6.0), ("COOLANT", 8.0), ("SPINNER", 8.0), ("BUFFER", 8.0), ("SENTRY_MODE", 8.0), ("NECRO_MASTERY", 8.0), ("LOOP", 7.0),
        ("BLACK_HOLE", 7.0), ("SLEIGHT_OF_FLESH", 6.0), ("NEUROSURGE", 6.0), ("DANSE_MACABRE", 4.0), ("SUBROUTINE", 3.0), ("PAGESTORM", 2.0),
    ])
});

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

crate::defaults! {
    /// An enemy as a plan sees it. A plain value: a plan copies the enemies thousands of times (`clone`); the id is shared, not copied.
    /// As JSON: every field by name in this order, as `dataclasses.asdict` gave them, but the five newer than the records
    /// (barricade, spores, fuse, closes, ravenous) only when set; a field the JSON leaves out takes its default.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct Enemy {
        /// the game's id for it: its kind and its place in the row
        pub entity_id: Arc<str> = Arc::from(""),
        /// HP it has left
        pub hp: i64,
        /// Block it has now
        pub block: i64,
        /// Vulnerable (any turns of it)
        pub vulnerable: bool,
        /// Weak (any turns of it)
        pub weak: bool,
        /// damage this enemy intends to deal this turn
        pub incoming: i64,
        /// the next N hits only remove 1 HP each
        pub slippery: i64,
        /// e.g. Flutter: 50% less damage from attacks
        pub damage_mult: f64 = 1.0,
        /// damage we take back per hit
        pub thorns: i64,
        /// Illusion: comes back next turn at full HP
        pub revives: bool,
        /// Plow, Shriek (the Terror Eel): Stunned once HP drops to this, and its move this turn is gone
        pub stun_at: i64,
        /// Slow: % extra attack damage taken so far this turn, +10 per card we play (-1: none)
        pub slow: i64 = -1,
        /// leaves the fight when its leader dies
        pub minion: bool,
        /// how many separate hits make up `incoming`
        pub incoming_hits: i64,
        /// Burrowed: its Block stays until we break it, which Stuns it
        pub keeps_block: bool,
        /// Barricade (BARRICADE_HOLDS): its Block stays too, and breaking it Stuns nothing
        #[serde(skip_serializing_if = "is_false")]
        pub barricade: bool,
        /// Block our attacks have removed so far in this plan
        pub chipped: i64,
        /// ... and Slippery stacks our hits have taken off
        pub stripped: i64,
        /// the next N debuffs we apply do nothing
        pub artifact: i64,
        /// Hard to Kill: no single hit removes more HP than this
        pub hit_cap: i64,
        /// Strength it gains whenever we play a Skill
        pub enrage: i64,
        /// ... a Power (Curiosity: the first game's Awakened One)
        pub curious: i64,
        /// turns of Vulnerable it has left
        pub vuln_turns: i64,
        /// ... and of Weak
        pub weak_turns: i64,
        /// turns of Vulnerable this plan added
        pub vuln_added: i64,
        /// ... and of Weak
        pub weak_added: i64,
        /// Poison on it: loses that much HP at the start of its turn, before it acts
        pub poison: i64,
        /// Doom on it: dies at the end of its turn once Doom covers its HP
        pub doom: i64,
        /// Back Attack: hits 50% harder from behind us
        pub flanker: bool,
        /// ... and is behind us right now (its intent already shows the bonus)
        pub behind: bool,
        /// what Vulnerable multiplies our attacks by (Debilitate doubles its effect)
        pub vuln_mult: f64 = 1.5,
        /// what Weak multiplies its attacks by
        pub weak_cut: f64 = 0.75,
        /// Tracking: our attacks hit a Weak enemy this much harder
        pub weak_mult: f64 = 1.0,
        /// Crab Rage: gains 6 Strength and 99 Block when an ally dies
        pub rage: bool,
        /// extra cost of each of its hits that gets through (Paper Cuts: Max HP; Painful Stabs: a Wound)
        pub scar: f64,
        /// a minion that is doing the real damage and is quicker to kill than its leader
        pub main_threat: bool,
        /// Stock: when killed it is summoned again in its place, at full HP, this many more times
        pub respawns: i64,
        /// its full HP (what a Stock summon comes back with)
        pub max_hp: i64,
        /// already beaten and out of reach: only its last blow is still to come
        pub spent: bool,
        /// Adaptable (the Test Subject): killed, it is gone for the turn and back, stronger, the next
        pub adapts: bool,
        /// ... and this plan has done that
        pub adapted: bool,
        /// Asleep: turns until it wakes by itself (losing HP wakes it at once)
        pub asleep: i64,
        /// Imbalanced (Bowlbug Rock): Stunned next turn if its attack is blocked whole
        pub imbalanced: bool,
        /// Reactive (the first game's Writhing Mass): an Attack that hits it draws a new intent; what to expect of that
        pub reacts: i64,
        /// ... and its worst, when that could be the end of us (`reacted`)
        pub reacts_worst: i64,
        /// Skittish: Block it gains the first time it is hit this turn (0 once that has happened)
        pub skittish: i64,
        /// Hang: what the Hang cards' damage on it is multiplied by (2, 4, 8 ...; 0: none played yet)
        pub hang: i64,
        /// damage a turn it has been doing in this fight (ordinary fights only; 0: not known)
        pub threat: f64,
        /// Strength it gains a turn (Ritual, Territorial, or what its Strength so far comes to)
        pub grows: f64,
        /// Reattach (a Decimillipede segment): killed while another segment lives, it is back two turns later on this much HP
        pub reattach: i64,
        /// Personal Hive (the Entomancer): Dazed put into our draw pile for every Attack that hits it
        pub hive: i64,
        /// Flutter (the Thieving Hopper): Attack hits still to land before it is Stunned and takes full damage again
        pub flutter: i64,
        /// Swipe: it holds a card of ours, which comes back if it dies and is gone for good if it gets away
        pub thief: bool,
        /// Hardened Shell (the Skulking Colony): HP it can still lose this turn (-1: no limit)
        pub shell: i64 = -1,
        /// what a point of damage on it is worth next to one on the enemy to kill first (KNOWN_THREAT fights only)
        pub focus: f64 = 1.0,
        /// Impaled: our Arrow stands in it until this many more hits land (or it dies); 0: none
        pub impaled: i64,
        /// Dislike You: Shots deal this percent more on it this turn
        pub marked: i64,
        /// Beat of Death (the first game's Heart): damage we take for every card we play, once it has resolved (Block takes it)
        pub beat: i64,
        /// Malleable (the first game's Snake Plant, Writhing Mass): Block after each hit that hurts it, 1 more each time this turn
        pub malleable: i64,
        /// ... that Block, still to come: it lands once the card being played has done its hits
        pub soft: i64,
        /// Steam Eruption (the Waterfall Giant): killed, it deals this much at the end of our next turn (eruption.rs)
        pub blast: i64,
        /// Serrated Arrows: what an Attack's hit on it does, times this, while our Arrow stands in it
        pub serrated: f64 = 1.0,
        /// Shifting (the first game's Transient): each HP it loses comes off its blow this turn, times this (0: no such power)
        pub shifting: f64,
        /// Fading: it leaves by itself in a few turns, long before its HP runs out (`_progress`)
        pub fading: bool,
        /// Spore Cloud (the first game's Fungi Beast): its death makes us Vulnerable before the others hit (SELF_VULN)
        #[serde(skip_serializing_if = "is_false")]
        pub spores: bool,
        /// Explosive (the first game's Exploder, last turn): damage it deals if it still stands when its turn comes. Not an attack,
        /// so Weak and stances leave it alone; either way it is gone after, so wearing it down is worth nothing (`_progress`)
        #[serde(skip_serializing_if = "is_zero")]
        pub fuse: i64,
        /// Mode Shift (the Guardian): Block it gains when `stun_at` is reached
        #[serde(skip_serializing_if = "is_zero")]
        pub closes: i64,
        /// Ravenous: the Strength it eats from each death beside it, which Stuns it for that turn
        #[serde(skip_serializing_if = "is_zero")]
        pub ravenous: i64,
    }
}

impl Enemy {
    /// How much damaging this enemy brings the fight closer to its end.
    #[inline]
    pub fn worth(&self) -> f64 {
        if let Some(value) = _MINION_WORTH.with(|w| w.get()) {
            return if self.minion { value } else { 1.0 };
        }
        if self.revives || self.spent {
            return 0.0;
        }
        if self.minion {
            return if self.main_threat { 1.0 } else { 0.4 };
        }
        if self.thief {
            1.3
        } else {
            1.0
        }
    }

    /// Still standing (HP above 0).
    #[inline]
    pub fn alive(&self) -> bool {
        self.hp > 0
    }

    /// Shifting: HP it has just lost comes off its blow this turn (as Strength: Weak cuts that too).
    #[inline]
    pub fn shift(&mut self, lost: i64) {
        if self.shifting != 0.0 {
            self.incoming = 0.max(self.incoming - base::trunc(lost as f64 * self.shifting * (if self.weak { self.weak_cut } else { 1.0 })) * 1.max(self.incoming_hits));
        }
    }
}

thread_local! {
    // scripts/bosses/queenfight.rs's MW=X: `worth` is X for a minion and 1.0 for anyone else while this is set
    // (the script's `mock.patch.object(battle.Enemy, "worth", property(lambda e: value if e.minion else 1.0))`)
    static _MINION_WORTH: Cell<Option<f64>> = const { Cell::new(None) };
}

/// Another `Enemy::worth` on this thread from now on: `value` for a minion, 1.0 for any other enemy (None: the rule as written).
pub fn set_minion_worth(value: Option<f64>) -> Option<f64> {
    _MINION_WORTH.with(|w| w.replace(value))
}

/// `dataclasses.replace` for an Enemy at a third of the cost: a plan copies the enemies thousands of times.
/// (Changes go in with the struct update syntax: `Enemy { chipped: 0, ..clone(e) }`.)
#[inline]
pub fn clone(e: &Enemy) -> Enemy {
    e.clone()
}

/// What the tests of the fight modules share: the states of tests/golden/fight, and the original's objects read back from JSON.
#[cfg(test)]
pub(crate) mod testing;

#[cfg(test)]
mod tests;

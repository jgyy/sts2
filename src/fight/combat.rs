//! Combat decisions: pick the best set of cards for this turn, play one, re-plan.
//!
//! Each call scores every affordable subset of the hand with a small simulation (damage, kills, Block against the intents)
//! and returns the first card of the winning line; re-planning after every card picks up draws and other surprises.

use std::borrow::{Borrow, Cow};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use indexmap::IndexMap;
use serde_json::{json, Value};

// (also the names other modules and the tests reach through here)
use crate::base::{self, fmax, fmin, JsonExt};
use crate::cards::{order_key, parse, CardInfo};
use crate::fight::battle::{self, _pick_target_among, by_fight};
pub use crate::fight::battle::{
    _angers, _bare_block, _draw_worth, _escape_odds, _fated, _has_power, _hit, _hit_count, _is_attack, _next_wither, _pick_target, _poison_total, _power_worth, _progress, _rage_blocks, _resists, _respawns, _sandpit, _set_up, _wither_bill,
    _would_kill, cards_left_this_turn, clone, constrict, deck_count, end_of_turn_block, end_of_turn_loss, expected_loss, free_plays, hand_burns, intent_damage, intent_hits, junk_cost, kill_reach, loss_cap, next_energy_worth, osty_hp, power_amount,
    reacted, read_enemies, Enemy, BEYOND_REACH, ENERGY_DRAIN, LETHAL_PENALTY, ORB_VALUES, POWER_VALUE, RAGE_BLOCK, RAGE_COST, REATTACH_REACH, SLIP_WORTH, THREAT_FLOOR, WIN_BONUS,
};
use crate::fight::bosses::{closing, eruption, sandpit as pit};
use crate::fight::fool::sadness as sad_hand;
use crate::fight::fool::turn::{arrows_owned, concerns, fool_powers, impaled_pool, played_melodies, FoolTurn, Powers};
use crate::fight::{artifact, triggers};
use crate::games::sts1::stance::{carry_cost, read as read_stance, stuck_odds, Stance, CALM_EXIT, CALM_LATER, MANTRA_DIVINITY, MANTRA_LATER, TAKEN};
use crate::learn::knob;
use crate::logging::{Level, Logger};
pub use crate::run::potions::{describe, escape, fortifier, potion_actions};
pub use crate::Action;

mod own {
    crate::tunables! {
        /// the most playable cards the search tries lines of (the ones that do most)
        pub MAX_SEARCH_CARDS: i64 = 11;
        /// what a point of our HP costs a line, in damage: at full health ...
        pub HP_BASE: f64 = 1.5;
        /// ... more as it runs out (this much more at none left) ...
        pub HP_SLOPE: f64 = 2.5;
        /// ... and more for a turn that takes it all
        pub HP_BITE: f64 = 3.0;
        /// Personal Hive: what a Dazed in our draw pile costs once the hand has no card to spare, in points
        pub HIVE_COST: f64 = 9.0;
        /// ... and the damage a round the Entomancer is taken to lose, for how long the fight still is
        pub HIVE_PACE: f64 = 22.0;
        /// turns of a debuff beyond this are too far off to count
        pub DEBUFF_CAP: i64 = 4;
        /// the Test Subject: what beating one of its forms is worth, in points (that much of the fight is done)
        pub FORM_WORTH: f64 = 40.0;
        /// Enrage: points a Skill costs for each Strength it gives, per hit coming and per 35 HP the enemy has left
        pub ENRAGE_PRICE: f64 = 2.0;
    }
}
pub use own::{DEBUFF_CAP, ENRAGE_PRICE, FORM_WORTH, HIVE_COST, HIVE_PACE, HP_BASE, HP_BITE, HP_SLOPE, MAX_SEARCH_CARDS, TUNABLES};

/// Give the constant called `name` another value on this thread from now on: one of this module's, or one of battle.rs's
/// (in the original `combat.RAGE_COST` was the planner's own binding of it; here there is one). False if neither has it.
pub fn set_tunable(name: &str, value: f64) -> bool {
    own::set_tunable(name, value) || battle::set_tunable(name, value)
}

/// What an orb's damage is worth, taken off the enemies it lands on: Glass hits everyone, Dark the weakest, Lightning one at random.
fn _orb_damage(kind: &str, amount: i64, foes: &mut [Enemy], chip_rate: f64, dmg_value: f64) -> f64 {
    let alive: Vec<usize> = (0..foes.len()).filter(|&i| foes[i].alive()).collect();
    if amount <= 0 || alive.is_empty() {
        return 0.0;
    }
    let dark;
    let targets: &[usize] = if kind == "GLASS" {
        &alive
    } else if kind == "DARK" {
        dark = base::min_by_key(alive.iter().copied(), |&i| foes[i].hp);
        dark.as_slice()
    } else if alive.len() == 1 {
        &alive
    } else {
        // A bolt at random may kill the wrong crab, and the other gains 99 Block (_rage_blocks).
        let mut risk = base::Sum::new(0.0);
        for &i in &alive {
            if foes[i].rage && foes[i].hp + foes[i].block <= amount {
                for &o in &alive {
                    if o != i && foes[o].rage {
                        risk.add_f(4.0 * foes[o].hp as f64 + 10.0);
                    }
                }
            }
        }
        return amount as f64 * 0.8 * dmg_value - risk.get() / alive.len() as f64;
    };
    let mut total = base::Sum::new(0.0);
    for &i in targets {
        let e = &mut foes[i];
        let removed = _hit(e, amount, 1, false, true);
        total.add_f(_progress(e, removed, chip_rate) * dmg_value * e.worth());
    }
    total.get()
}

/// A newly Vulnerable enemy, for `turns` more turns (up to DEBUFF_CAP). (the original's default: 1 turn.)
fn _expose(e: &mut Enemy, turns: i64) {
    if !_resists(e) {
        e.vulnerable = true;
        let fresh = 0.max(turns.min(DEBUFF_CAP.get() - e.vuln_turns));
        e.vuln_turns += fresh;
        e.vuln_added += fresh;
    }
}

/// Everything a card puts on one enemy. (the original's default: x 1.)
fn _debuff(e: &mut Enemy, c: &CardInfo, x: i64) {
    if c.vulnerable != 0 {
        _expose(e, c.vulnerable * x);
    }
    if c.weak != 0 {
        _weaken(e, c.weak * x);
    }
    if c.enemy_strength_loss != 0 && !_resists(e) {
        // the enemy loses Strength for this turn: every hit is that much weaker
        e.incoming = 0.max(e.incoming - c.enemy_strength_loss * x * e.incoming_hits);
    }
    if c.enemy_strength_gain != 0 && e.incoming != 0 {
        // (Fight Me: the enemy's hits this turn are that much harder too)
        e.incoming += c.enemy_strength_gain * x * 1.max(e.incoming_hits);
    }
    if c.key == "DEBILITATE" && e.vuln_mult < 2.0 && !_resists(e) {
        // "Vulnerable and Weak are twice as effective": for the attacks that follow it this turn too.
        e.incoming = if e.weak { base::trunc(e.incoming as f64 * 0.5 / e.weak_cut) } else { e.incoming };
        e.vuln_mult = 2.0;
        e.weak_cut = 0.5;
    }
}

/// A newly Weak enemy hits for 25% less this turn. (the original's default: 1 turn.)
fn _weaken(e: &mut Enemy, turns: i64) {
    if _resists(e) {
        return;
    }
    let fresh = 0.max(turns.min(DEBUFF_CAP.get() - e.weak_turns));
    e.weak_turns += fresh;
    e.weak_added += fresh;
    if !e.weak {
        e.weak = true;
        e.incoming = base::trunc(e.incoming as f64 * e.weak_cut);
    }
}

/// What `simulate` makes of a line.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    /// in the planner's points: higher is better
    pub score: f64,
    /// (the enemy's entity_id, shared with the Enemy it was read from)
    pub first_target: Option<Arc<str>>,
    /// HP the line expects to lose when the turn ends
    pub lost: i64,
}

/// `simulate`'s `focus`: aim every targeted card at this enemy while it lives (`At`, the original's plain id), or only the last
/// aimed card, so that the turn ends facing it (`Last`, the original's `("last", id)`).
#[derive(Clone, Debug, PartialEq)]
pub enum Focus {
    /// every targeted card at this enemy
    At(String),
    /// only the last targeted card
    Last(String),
}

/// `_wrath_outlook`'s: (the chance next turn's hand has no way out of Wrath, each enemy's (blow, share of turns it attacked) so far,
/// the same chance with Simmering Fury's cards drawn).
pub type Wrath = (f64, IndexMap<String, (f64, f64)>, f64);

crate::defaults! {
    /// The keywords of `simulate`, `Default` giving the original's defaults (its five without one, energy to block: 0).
    #[derive(Clone, Debug, PartialEq)]
    pub struct SimulateArgs {
        /// energy to spend this turn
        pub energy: i64,
        /// Stars (the Regent's) to spend
        pub stars: i64,
        /// our HP, less any Doom on us (it kills once it reaches our HP)
        pub hp: i64,
        /// our Max HP
        pub max_hp: i64,
        /// our Block now, with what Plating adds at the end of the turn and Osty's HP (`pet`)
        pub block: i64,
        /// the kind of fight: monster, elite or boss
        pub fight: String = "monster".to_string(),
        /// the round, from 1
        pub round_no: i64 = 1,
        /// cards that may still be played this turn (None: no limit)
        pub card_limit: Option<i64>,
        /// Block we gain counts (false under No Block)
        pub can_block: bool = true,
        /// turns until the Sandpit swallows us (None: no Sandpit)
        pub sandpit: Option<i64>,
        /// HP we lose at the end of the turn whatever we play
        pub end_loss: i64,
        /// (hand index, HP, stopped by Block) of cards that hurt while held
        pub burns: Vec<(i64, i64, bool)>,
        /// cards in the hand
        pub hand_size: i64,
        /// aim every targeted card at this enemy while it lives, or only the last one (None: each where it does most)
        pub focus: Option<Focus>,
        /// (kind, passive, evoke), oldest first
        pub orbs: Vec<(String, i64, i64)>,
        /// orbs the Defect can hold (0: not counted)
        pub orb_slots: i64,
        /// damage a Shiv deals
        pub shiv_damage: i64 = 4,
        /// each card played costs 1 Strength and 1 Dexterity
        pub tender: bool,
        /// Vigor: damage the next Attack adds (the texts on show have it in already)
        pub vigor: i64,
        /// Gigantification: the next Attack deals three times as much (as the texts on show have it)
        pub giant: bool,
        /// Buffer: hits that would hurt us and are stopped
        pub buffer: i64,
        /// the most HP a turn can take (Beating Remnant; 0: no limit)
        pub loss_cap: i64,
        /// Vital Spark (each Skill makes every hit on us harder)
        pub taint: i64,
        /// what a card drawn is worth (`battle::_draw_worth`)
        pub draw_worth: (f64, f64, f64) = (2.0, 0.0, 0.0),
        /// Block a relic gives when the turn ends without any (Orichalcum)
        pub bare_block: i64,
        /// HP Regen gives back at the end of the turn
        pub regen: i64,
        /// Focus, on every orb's numbers
        pub focus_power: i64,
        /// the chance of no Frantic Escape in the next hand and in one a few turns on (`battle::_escape_odds`)
        pub escape_odds: (f64, f64) = (0.3, 0.3),
        /// Withering Presence: cards played before a Wither lands in the hand (0: none to come)
        pub wither_in: i64,
        /// ... what that Wither burns for at the end of the turn
        pub wither_hp: i64 = 5,
        /// ... and what each card played costs in Withers still to come (`battle::_wither_bill`)
        pub wither_bill: f64 = 7.0,
        /// the Powers in force that act on every card played (`triggers::read`)
        pub trig: Option<triggers::Triggers>,
        /// Osty's HP, already in `block` (-1: none)
        pub pet: i64 = -1,
        /// Hailstorm: damage to every enemy at the end of the turn while we hold a Frost orb
        pub hail: i64,
        /// (cards in the deck this fight, how many of them are dead weight) (`battle::deck_count`)
        pub deck: (i64, i64) = (20, 0),
        /// Necro Mastery: what Osty is hit for, every enemy is hit for this many times
        pub mastery: i64,
        /// Strength not in the card texts yet
        pub might0: i64,
        /// Barricade
        pub holds: bool,
        /// what taking an enemy's Artifact charge off earns (`artifact::outlook`)
        pub strip: (f64, f64),
        /// Friendships in play
        pub friends: i64,
        /// energy a turn already taken away by Powers (Fasting)
        pub drained: i64,
        /// Void Form's free plays
        pub free: i64,
        /// the next card is played twice
        pub doubled: bool,
        /// a Fortifier's multiplier on our Block
        pub fortify: i64 = 1,
        /// damage a round the fight is going at (`closing::pace`)
        pub pace: f64,
        /// what the next hand can spend energy on (`battle::next_room`)
        pub room: (f64, f64) = (99.0, 1.0),
        /// the Fool's Arrows (-1: not counted; fool/turn.rs)
        pub arrows: i64 = -1,
        /// ... his Aim
        pub aiming: i64,
        /// ... and Stretch
        pub stretch: i64,
        /// ... the Melodies played this turn
        pub tune: BTreeSet<String>,
        /// ... Violent Chord: damage to every enemy on a new Wah Melody
        pub chord: i64,
        /// ... Explosive Arrows: damage to every enemy whenever he Impales one
        pub boom: i64,
        /// ... and his other Powers (`fool_powers`)
        pub fool: Option<Powers>,
        /// the Watcher's stance now ("" for none)
        pub stance0: String,
        /// for a Watcher (`_wrath_outlook`)
        pub wrath: Option<Wrath>,
        /// the Fool's Sadness and what is to come of it (fight/fool/sadness.rs `outlook`)
        pub sadness: Option<sad_hand::View>,
        /// the Watcher's Mantra
        pub mantra0: i64,
        /// the Waterfall Giant's Steam Eruption: what the next hand can do about the blast (fight/eruption.rs `outlook`)
        pub eruption: Option<eruption::View>,
        /// we are Vulnerable already (the shown blows have it in them)
        pub vulnerable: bool,
    }
}

/// Score playing `line` in order (None if it cannot be afforded), in the turn `_context` reads; the keywords are `SimulateArgs`.
/// `line` is a slice of cards or of references to them; `args` a `SimulateArgs` or a reference to one.
pub fn simulate<L: Borrow<CardInfo>, A: Borrow<SimulateArgs>>(line: &[L], enemies: &[Enemy], args: A) -> Option<Outcome> {
    let args = args.borrow();
    simulate_aimed(line, enemies, args, args.focus.as_ref())
}

mod line;
use line::simulate_aimed;

mod plan;
pub use plan::*;

/// What the golden tests of the planner and of run/potions.rs share: the cases of tests/golden/combat, read back.
#[cfg(test)]
pub(crate) mod testing;

#[cfg(test)]
mod tests;

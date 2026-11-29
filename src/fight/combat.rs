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
pub use crate::fight::battle::{
    clone, constrict, cards_left_this_turn, deck_count, end_of_turn_block, end_of_turn_loss, expected_loss, free_plays, hand_burns, intent_damage, intent_hits, junk_cost, kill_reach, loss_cap,
    next_energy_worth, osty_hp, power_amount, reacted, read_enemies, Enemy, _angers, _bare_block, _draw_worth, _escape_odds, _fated, _has_power, _hit, _hit_count, _is_attack, _next_wither, _pick_target,
    _poison_total, _power_worth, _progress, _rage_blocks, _resists, _respawns, _sandpit, _set_up, _wither_bill, _would_kill, BEYOND_REACH, ENERGY_DRAIN, LETHAL_PENALTY, ORB_VALUES, POWER_VALUE,
    RAGE_BLOCK, RAGE_COST, REATTACH_REACH, SLIP_WORTH, THREAT_FLOOR, WIN_BONUS,
};
use crate::cards::{order_key, parse, CardInfo};
use crate::fight::battle::{self, _pick_target_among};
use crate::fight::fool::sadness as sad_hand;
use crate::fight::fool::turn::{arrows_owned, concerns, fool_powers, impaled_pool, played_melodies, FoolTurn, Powers};
use crate::fight::{artifact, closing, eruption, sandpit as pit, triggers};
use crate::games::sts1::stance::{carry_cost, read as read_stance, stuck_odds, Stance, CALM_EXIT, CALM_LATER, MANTRA_DIVINITY, MANTRA_LATER, TAKEN};
use crate::learn::knob;
use crate::logging::{Level, Logger};
use crate::base::{self, fmax, fmin, JsonExt};
pub use crate::run::potions::{describe, escape, fortifier, potion_actions};
pub use crate::Action;

mod own {
    crate::tunables! {
        pub MAX_SEARCH_CARDS: i64 = 11;
        // what a point of our HP costs a line, in damage: at full health, more as it runs out, more for a turn that takes it all
        pub HP_BASE: f64 = 1.5;
        pub HP_SLOPE: f64 = 2.5;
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

/// stands in for a rule that cannot apply in this fight
#[inline]
/// `sum(_progress(e, _hit(e, amount, 1, raw=True), chip_rate) * dmg_value * e.worth for e in foes if e.alive [and e is not skip])`.
fn _hit_all(foes: &mut [Enemy], amount: i64, skip: Option<usize>, chip_rate: f64, dmg_value: f64) -> f64 {
    let mut total = base::Sum::new(0.0);
    for (i, e) in foes.iter_mut().enumerate() {
        if e.alive() && skip != Some(i) {
            let removed = _hit(e, amount, 1, false, true);
            total.add_f(_progress(e, removed, chip_rate) * dmg_value * e.worth());
        }
    }
    total.get()
}

/// What an orb's damage is worth, taken off the enemies it lands on: Glass hits everyone, Dark the weakest, Lightning one at random.
pub fn _orb_damage(kind: &str, amount: i64, foes: &mut [Enemy], chip_rate: f64, dmg_value: f64) -> f64 {
    let alive: Vec<usize> = (0..foes.len()).filter(|&i| foes[i].alive()).collect();
    if amount <= 0 || alive.is_empty() {
        return 0.0;
    }
    let dark;
    let targets: &[usize] = if kind == "GLASS" {
        &alive
    } else if kind == "DARK" {
        dark = [base::min_by_key(alive.iter().copied(), |&i| foes[i].hp).unwrap()];
        &dark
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

/// (the original's default: 1 turn.)
pub fn _expose(e: &mut Enemy, turns: i64) {
    if !_resists(e) {
        e.vulnerable = true;
        let fresh = 0.max(turns.min(DEBUFF_CAP.get() - e.vuln_turns));
        e.vuln_turns += fresh;
        e.vuln_added += fresh;
    }
}

/// Everything a card puts on one enemy. (the original's default: x 1.)
pub fn _debuff(e: &mut Enemy, c: &CardInfo, x: i64) {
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

/// What the Fool pays: nothing for a Wah or Ki card Cho Chorus plays, nor for Cho Limbs once a Wah or Ki Melody is in, and
/// Coda 2 less for each Melody the line has added (the cost on show counts those it started with).
fn melody_cost(c: &CardInfo, cost: i64, ft: &FoolTurn, chorus: bool) -> i64 {
    let sings = |m: &str| m == "WAH" || m == "KI";
    if (chorus && c.melody.iter().any(|m| sings(m))) || (c.key == "CHO_LIMBS" && ft.tune.iter().any(|m| sings(m))) {
        0
    } else if c.key == "CODA" {
        0.max(cost - 2 * (ft.tune.len() as i64 - ft.tune0))
    } else {
        cost
    }
}

/// A newly Weak enemy hits for 25% less this turn. (the original's default: 1 turn.)
pub fn _weaken(e: &mut Enemy, turns: i64) {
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

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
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
    At(String),
    Last(String),
}

/// `_wrath_outlook`'s: (the chance next turn's hand has no way out of Wrath, each enemy's (blow, share of turns it attacked) so far,
/// the same chance with Simmering Fury's cards drawn).
pub type Wrath = (f64, IndexMap<String, (f64, f64)>, f64);

crate::defaults! {
    /// The keywords of `simulate`, `Default` giving the original's defaults (its five without one, energy to block: 0).
    #[derive(Clone, Debug, PartialEq)]
    pub struct SimulateArgs {
        pub energy: i64,
        pub stars: i64,
        pub hp: i64,
        pub max_hp: i64,
        pub block: i64,
        pub fight: String = "monster".to_string(),
        pub round_no: i64 = 1,
        pub card_limit: Option<i64>,
        pub can_block: bool = true,
        pub sandpit: Option<i64>,
        /// HP we lose at the end of the turn whatever we play
        pub end_loss: i64,
        /// (hand index, HP, stopped by Block) of cards that hurt while held
        pub burns: Vec<(i64, i64, bool)>,
        pub hand_size: i64,
        pub focus: Option<Focus>,
        /// (kind, passive, evoke), oldest first
        pub orbs: Vec<(String, i64, i64)>,
        pub orb_slots: i64,
        pub shiv_damage: i64 = 4,
        /// each card played costs 1 Strength and 1 Dexterity
        pub tender: bool,
        /// vigor, giant: the next Attack only
        pub vigor: i64,
        pub giant: bool,
        pub buffer: i64,
        pub loss_cap: i64,
        /// Vital Spark (each Skill makes every hit on us harder)
        pub taint: i64,
        pub draw_worth: (f64, f64, f64) = (2.0, 0.0, 0.0),
        pub bare_block: i64,
        pub regen: i64,
        pub focus_power: i64,
        pub escape_odds: (f64, f64) = (0.3, 0.3),
        /// wither_*: Withering Presence
        pub wither_in: i64,
        pub wither_hp: i64 = 5,
        pub wither_bill: f64 = 7.0,
        pub trig: Option<triggers::Triggers>,
        /// Osty's HP, already in `block` (-1: none)
        pub pet: i64 = -1,
        pub hail: i64,
        pub deck: (i64, i64) = (20, 0),
        pub mastery: i64,
        /// Strength not in the card texts yet
        pub might0: i64,
        /// Barricade
        pub holds: bool,
        pub strip: (f64, f64),
        pub friends: i64,
        pub drained: i64,
        /// Void Form's free plays
        pub free: i64,
        /// the next card is played twice
        pub doubled: bool,
        /// a Fortifier's multiplier on our Block
        pub fortify: i64 = 1,
        pub pace: f64,
        pub room: (f64, f64) = (99.0, 1.0),
        /// arrows to fool: the Fool's (fool/turn.rs)
        pub arrows: i64 = -1,
        pub aiming: i64,
        pub stretch: i64,
        pub tune: BTreeSet<String>,
        pub chord: i64,
        pub boom: i64,
        pub fool: Option<Powers>,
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

/// Score playing `line` in order (None if it cannot be afforded), in the turn _context reads. Among the keywords: end_loss: HP we lose
/// at the end of the turn whatever we play; burns: (hand index, HP, stopped by Block) of cards that hurt while held; focus: aim every
/// targeted card at this enemy while it lives; orbs: (kind, passive, evoke), oldest first; tender: each card played costs 1 Strength and
/// 1 Dexterity; vigor, giant: the next Attack only; taint: Vital Spark (each Skill makes every hit on us harder); pet: Osty's HP, already
/// in `block` (-1: none); might0: Strength not in the card texts yet; holds: Barricade; free: Void Form's free plays; doubled: the next card
/// is played twice; fortify: a Fortifier's multiplier on our Block; wither_*: Withering Presence; arrows to fool: the Fool's (fool/turn.rs);
/// wrath: (the chance next turn's hand has no way out of Wrath, each enemy's (blow, share of turns it attacked) so far) for a Watcher (`_wrath_outlook`);
/// sadness: the Fool's Sadness and what is to come of it (fight/fool/sadness.rs `outlook`); mantra0: the Watcher's Mantra.
///
/// `line` is a slice of cards or of references to them; `args` a `SimulateArgs` or a reference to one.
pub fn simulate<L: Borrow<CardInfo>, A: Borrow<SimulateArgs>>(line: &[L], enemies: &[Enemy], args: A) -> Option<Outcome> {
    let args = args.borrow();
    simulate_aimed(line, enemies, args, args.focus.as_ref())
}

#[inline]
fn info<L: Borrow<CardInfo>>(c: &L) -> &CardInfo {
    c.borrow()
}

/// `simulate(line, enemies, **args, focus=focus)`: the keywords as they are, and this `focus` whatever theirs is (the planner
/// tries a line at every aim without copying the keywords).
pub fn simulate_aimed<L: Borrow<CardInfo>>(line: &[L], enemies: &[Enemy], args: &SimulateArgs, focus: Option<&Focus>) -> Option<Outcome> {
    let (mut energy, mut stars, mut hp, max_hp, mut block) = (args.energy, args.stars, args.hp, args.max_hp, args.block);
    let (fight, round_no, can_block, hand_size) = (args.fight.as_str(), args.round_no, args.can_block, args.hand_size);
    let (mut card_limit, mut buffer, mut friends, mut drained) = (args.card_limit, args.buffer, args.friends, args.drained);
    let mut intangible = 0i64; // Intangible the line gives us (any we had already is in the intents the game shows)
    let (deck, taint, pet_start) = (args.deck, args.taint, args.pet);
    let (caution, debuff_worth) = (knob("caution"), knob("debuff_worth"));
    if card_limit.is_some_and(|limit| line.len() as i64 > limit) {
        return None;
    }
    if line.len() > 1 && line[..line.len() - 1].iter().any(|c| info(c).ends_turn) {
        return None; // "End your turn": nothing is played after it
    }
    let mut foes: Vec<Enemy> = enemies.iter().map(|e| Enemy { chipped: 0, stripped: 0, vuln_added: 0, weak_added: 0, ..clone(e) }).collect();
    let mut score = 0.0;
    // ("last", id): the last aimed card goes at that enemy, so the turn ends facing it
    let (turn_to, focus): (Option<&str>, Option<&str>) = match focus {
        Some(Focus::Last(id)) => (Some(id.as_str()), None),
        Some(Focus::At(id)) => (None, Some(id.as_str())),
        None => (None, None),
    };
    let last_aimed: i64 = line.iter().enumerate().filter(|(_, c)| info(*c).needs_target).map(|(n, _)| n as i64).max().unwrap_or(-1);
    let mut first_target: Option<Arc<str>> = None;
    // Damage is worth more where the fight is a race: bosses and elites, enemies that gain Strength every turn, fights that drag on.
    let mut dmg_value = (match fight {
        "boss" => 1.5,
        "elite" => 1.3,
        _ => 1.0,
    }) + fmin(0.4, 0.08 * 0.max(round_no - 5) as f64);
    dmg_value *= 1.0 + fmin(1.5, 0.15 * base::max_of(enemies.iter().filter(|e| e.worth() >= 1.0).map(|e| e.grows)).unwrap_or(0.0));
    dmg_value += 0.5 * 0.max(round_no - 12) as f64;
    let chip_rate = fmin(1.0, 0.25 + 0.05 * 0.max(round_no - 10) as f64); // worth of temporary Block removed
    let kept_block: Vec<&Arc<str>> = enemies.iter().filter(|e| e.keeps_block).map(|e| &e.entity_id).collect();
    // As the line goes on:
    let (mut self_loss, mut paid) = (0i64, 0i64); // HP it costs us, and of that what the cards themselves cost (Offering, Hemokinesis)
    let (mut escapes, mut osty_hits, mut attacks, mut plays) = (0i64, 0i64, 0i64, 0i64); // Frantic Escapes, Osty attacks, Attacks and all cards played (one played again counts again)
    let mut free_next: Option<&'static str> = None; // the kind of card that costs nothing next, after one that says so
    let mut surcharge = 0i64; // energy every further card costs on top of its own, after one that says so
    let mut echo: Option<&'static str> = if args.doubled { Some("Any") } else { None }; // the kind of card that is played an extra time next (Burst, One-Two Punch)
    let (mut dooming, mut free_all) = (false, false); // a card applied Doom; Bullet Time: everything left in the hand is free this turn
    let mut chorus = false; // Cho Chorus: it plays every Wah and Ki card in the hand, free
    let (mut healed, mut nimble, mut might, mut summoned, mut pet, pet0) = (0i64, 0i64, args.might0, 0i64, pet_start, pet_start); // HP given back; Dexterity and Strength gained; HP given Osty (and his HP as the texts were written)
    let mut faced: Option<Arc<str>> = None; // the last enemy a card was aimed at
    let mut exposed = false; // a card made us Vulnerable (Berserk)
    let mut held: Vec<(&str, i64, i64)> = args.orbs.iter().map(|(kind, passive, burst)| (kind.as_str(), *passive, *burst)).collect(); // the Defect's orbs
    let (mut drawn, mut debris, mut dazed, mut tainted, mut junked) = (0i64, 0i64, 0i64, 0i64, 0i64); // cards drawn; Debris and Dazed (Personal Hive) put in our deck; Vital Spark's extra damage a hit; other statuses
    let (mut lasting, mut enduring, mut future) = (0.0, 0.0, 0.0); // worth of effects that pay off over the fight (x `span`), of what stays all fight, of all that pays off after this turn
    let (mut later, mut nexte, mut kept) = (0.0, 0i64, false); // worth of things that arrive next turn; energy next turn, and whether the hand is Retained
    let mut mantra = args.mantra0; // the Watcher's Mantra as the line goes on
    let mut carried = 0i64; // Block the line gives us next turn (what stands against a Steam Eruption)
    let (mut sad, mut sad_rate, mut sad_draw) = (0i64, 0i64, 0i64); // Sadness the line puts in the hand, and more (or fewer) each turn from its Powers, with their draw
    // What a lasting effect is still worth: boss fights go on for a dozen turns, ordinary ones are over in four.
    let mut span = match fight {
        "boss" => 3.0,
        "elite" => 2.0,
        _ => 1.0,
    };
    let late = match fight {
        "boss" => 7,
        "elite" => 5,
        _ => 3,
    };
    span *= if round_no <= late { 1.0 } else { 0.4 };
    // the Fool's Arrows, Aim, Stretch and Melodies; the Watcher's stance
    let mut ft = FoolTurn::new(args.arrows, args.aiming, args.stretch, &args.tune, args.chord, args.boom, args.fool, &foes);
    let mut st = if args.stance0.is_empty() { Stance { start: "", now: "" } } else { Stance::new(args.stance0.as_str()) };
    let angered = if args.vulnerable { 1.5 } else { 1.0 } * TAKEN.get(st.start).copied().unwrap_or(1.0); // (_angers)
    let mut known_dead: HashSet<Arc<str>> = foes.iter().filter(|e| !e.alive()).map(|e| e.entity_id.clone()).collect();
    let (beating, softens) = (foes.iter().any(|e| e.beat != 0), foes.iter().any(|e| e.malleable != 0)); // (the first game's Heart; its Snake Plant)
    // (Only Stock and Adaptable enemies come back and only crabs hand on Block: for the rest both are skipped.)
    let (respawn, rage_blocks) = (foes.iter().any(|e| e.respawns > 0 || e.adapts), foes.iter().any(|e| e.rage));
    let trig = args.trig.as_ref();
    let mut alive: Vec<usize> = Vec::with_capacity(foes.len());
    let mut alive_now: Vec<usize> = Vec::with_capacity(foes.len());

    macro_rules! evoke {
        ($orb:expr, $plasma:expr) => {{
            let (kind, _passive, burst): (&str, i64, i64) = $orb;
            if kind == "FROST" && can_block {
                block += burst;
            } else if kind == "LIGHTNING" || kind == "DARK" || kind == "GLASS" {
                score += _orb_damage(kind, burst, &mut foes, chip_rate, dmg_value);
            } else if kind == "PLASMA" && $plasma {
                energy += 2;
            }
        }};
    }

    for (n, card) in line.iter().enumerate() {
        let card: &CardInfo = info(card);
        let mut c: Cow<CardInfo> = Cow::Borrowed(card);
        let n = n as i64;
        if respawn {
            _respawns(&mut foes);
        }
        if rage_blocks {
            _rage_blocks(&mut foes, &mut known_dead); // a crab that died with the last card hands its ally Block
        }
        let before = if trig.is_some() { triggers::marks(&foes) } else { Vec::new() };
        if c.star_cost > stars {
            return None;
        }
        let mut x = 1;
        if c.star_cost < 0 {
            // costs X Stars: all of them
            if stars <= 0 {
                return None;
            }
            x = stars;
            stars = 0;
        } else {
            stars -= c.star_cost;
        }
        if c.is_x() {
            if energy <= 0 {
                return None;
            }
            x = energy;
            energy = 0;
            score += 8.0 * x as f64 * dmg_value * ((c.key == "CASCADE") as i64 as f64); // "Play the top X cards of your Draw Pile": a card is about 8
        } else {
            // Flatten costs 0 once Osty has attacked this turn, after a Poke in the same line too.
            let free_kind = free_next.is_some_and(|kind| c.r#type == kind);
            let cost = if (c.key == "FLATTEN" && osty_hits != 0) || free_kind || free_all || n < args.free { 0 } else { c.cost + surcharge };
            let cost = if battle::FOOL_READS.get() { melody_cost(&c, cost, &ft, chorus) } else { cost };
            free_next = if free_kind { None } else { free_next };
            if cost > energy {
                return None;
            }
            energy -= cost;
        }
        // Played again (its own Replay, or the card before said so): everything it does, it does again, and each time is one of the cards a turn allows.
        let echoed = echo.is_some_and(|kind| kind == "Any" || c.r#type == kind);
        let k = 1 + c.replay + echoed as i64 + ft.encore(&c); // (Ki Verse: the next Wah, Cho or Ki card again)
        echo = if echoed { None } else { echo };
        if card_limit.is_some_and(|limit| plays >= limit) {
            return None;
        }
        plays += k;
        if c.play_limit >= 0 {
            // Encore: "You can only play 1 more card this turn"
            card_limit = Some(match card_limit {
                None => plays + c.play_limit,
                Some(limit) => limit.min(plays + c.play_limit),
            });
        }
        if k > 1 {
            let c = c.to_mut();
            c.hits *= if c.damage != 0 { k } else { 1 };
            c.energy_gain *= k;
            c.block *= k;
            c.draw *= k;
            c.summon *= k;
            c.doom *= k;
            c.poison *= k;
            c.shivs *= k;
            c.souls *= k;
        }
        echo = triggers::ECHO_NEXT.get(c.key.as_str()).copied().or(echo);
        if concerns(&c) || (c.block != 0 && (ft.stretch != 0 || ft.stretch0 != 0)) {
            let aim = match turn_to {
                Some(id) if !id.is_empty() && n == last_aimed => Some(id),
                _ => focus,
            };
            let changed = match ft.before(&c, &foes, aim) {
                Cow::Owned(new) => Some(new),
                Cow::Borrowed(_) => None,
            };
            if let Some(new) = changed {
                c = Cow::Owned(new);
            }
        }
        chorus = chorus || c.key == "CHO_CHORUS";
        energy *= if c.key == "DOUBLE_ENERGY" { 2 } else { 1 };
        free_all = free_all || c.key == "BULLET_TIME";
        energy += c.energy_gain;
        free_next = triggers::FREE_NEXT.get(c.key.as_str()).copied().or(free_next); // Unrelenting: "The next Attack you play costs 0"
        surcharge += triggers::SURCHARGE.get(c.key.as_str()).copied().unwrap_or(0);
        healed += c.heal;
        self_loss += c.hp_loss;
        paid += c.hp_loss;
        if c.hp_loss != 0 && paid >= hp + healed {
            // a card's HP is paid as it is played: no Regen, Block or kill at the end of the turn gives it back
            score -= LETHAL_PENALTY.get();
        }
        if c.osty_attack && pet == 0 {
            // Osty is dead: his attacks do nothing
            let c = c.to_mut();
            c.damage = 0;
            c.block = if c.osty_dies { 0 } else { c.block };
        } else if c.osty_attack {
            if c.key == "RATTLE" {
                c.to_mut().hits += osty_hits;
            }
            osty_hits += 1;
            // Unleash adds Osty's HP to its damage and Protector his Max HP: what was Summoned earlier in the line counts too.
            let grown = if c.key == "UNLEASH" {
                pet - pet0
            } else if c.key == "PROTECTOR" {
                summoned
            } else {
                0
            };
            if grown != 0 {
                c.to_mut().damage = 0.max(c.damage + grown);
            }
        }
        if c.osty_dies && pet > 0 {
            // ... and the HP he stood in front of us with goes with him
            block -= block.min(pet);
            pet = 0;
        }
        pet += if pet >= 0 { c.summon * x } else { 0 };
        if can_block && c.block != 0 {
            block += 0.max(c.block + nimble) * x;
        }
        if can_block && c.summon != 0 {
            // Osty's HP soaks hits like Block that does not go away at the end of the turn
            block += c.summon * x;
            summoned += c.summon * x;
        }
        if c.block_lock {
            // trading away future Block is only worth it to survive this turn
            score -= 30.0;
        }
        if c.deadly {
            score -= LETHAL_PENALTY.get(); // never gamble the run on one card
        }
        let xs = if c.is_x() { x } else { 1 };
        alive.clear();
        alive.extend((0..foes.len()).filter(|&i| foes[i].alive()));
        // the enemy this card is aimed at, if any
        let aim = match turn_to {
            Some(id) if !id.is_empty() && n == last_aimed => Some(id),
            _ => focus,
        };
        let mut focused: Option<usize> = match aim {
            Some(aim) => alive.iter().copied().find(|&i| &*foes[i].entity_id == aim),
            None => None,
        };
        let mut t = focused;
        if (c.key == "TIMES_UP" || c.key == "TIME_S_UP") && !alive.is_empty() {
            // "Deal damage equal to the enemy's Doom": no number in its text
            focused = focused.or_else(|| base::max_by_key(alive.iter().copied(), |&i| foes[i].doom));
            t = focused;
            let c = c.to_mut();
            c.damage = foes[t.unwrap()].doom;
            c.hits = 1;
        }
        if (c.key == "DEATHS_DOOR" || c.key == "DEATH_S_DOOR") && dooming && can_block {
            // "If you applied Doom this turn, gain Block 2 additional times"
            block += 2 * 0.max(c.block + nimble);
        }
        dooming = dooming || c.doom != 0;
        if c.key == "FIEND_FIRE" {
            // "Exhaust your Hand. Deal 7 damage for each card Exhausted": a hit for every card still in it
            c.to_mut().hits = 0.max(hand_size - n - 1 + drawn);
        }
        let mut dealt = 0; // what the card's hits do to its target: a Shot's Stretch (fool/turn.rs), Rain Shot's splash below
        if c.damage != 0 {
            let (mut per, hits) = (c.damage + (if c.osty_attack { 0 } else { might }), c.hits * x); // (Osty's attacks take no Strength)
            let attack = c.r#type == "Attack";
            if attack {
                if attacks != 0 {
                    // Vigor and Gigantification went with the first Attack
                    per = if args.giant { base::round(per as f64 / 3.0) } else { per };
                    per -= args.vigor;
                }
                attacks += 1;
                per = st.deal(per);
            }
            per = 0.max(per);
            dealt = per * hits;
            let one;
            let struck: &[usize] = if c.aoe {
                t = None;
                &alive
            } else if c.random_target && alive.len() > 1 {
                t = None;
                score += (per * hits) as f64 * 0.8 * dmg_value;
                // each hit lands on one of them at random, and its Thorns hits back (2026-11-29: a Defect on 21 HP played Rip and
                // Tear into two Spikers with Thorns 14 and died of it; the hits were counted on nobody)
                let thorns: i64 = alive.iter().map(|&i| foes[i].thorns).sum();
                self_loss += (hits * thorns + alive.len() as i64 - 1) / alive.len() as i64;
                &[]
            } else {
                t = focused.or_else(|| {
                    if c.impaled_only || c.on_impaled.is_some() || c.impaled_double || c.dislodge {
                        _pick_target_among(&foes, &impaled_pool(&c, &foes), per, hits, c.double_if_vulnerable)
                    } else {
                        _pick_target(&foes, per, hits, c.double_if_vulnerable)
                    }
                });
                if let (true, Some(i)) = (c.key == "HANG", t) {
                    // "Double the damage ALL Hang cards deal to this enemy": 10, 20, 40, 80 on the same enemy, though the text goes on saying 10.
                    let hang = 1.max(foes[i].hang);
                    per *= hang;
                    foes[i].hang = 2 * hang;
                }
                match t {
                    Some(i) => {
                        one = [i];
                        &one
                    }
                    None => &[],
                }
            };
            // Several hits on ALL enemies land one round at a time: a crab that dies of the first hands the other its 99 Block for the rest.
            let waves = if c.aoe && hits > 1 && struck.iter().any(|&i| foes[i].rage) { hits } else { 1 };
            for _ in 0..waves {
                for &i in struck {
                    let e = &mut foes[i];
                    if !e.alive() {
                        continue;
                    }
                    let n_hits = base::floordiv(hits, waves);
                    self_loss += e.thorns * _hit_count(e, n_hits, c.double_if_vulnerable);
                    dazed += e.hive * _hit_count(e, n_hits, c.double_if_vulnerable) * attack as i64;
                    let done = _fated(e); // damage that does not kill it now changes nothing
                    let per = if c.shoots && e.marked != 0 { per * (100 + e.marked) / 100 } else { per };
                    if c.shoots && !c.aoe {
                        dealt = per * hits; // (Blossom Shot's Stretch and Rain Shot's splash go by what it deals)
                    }
                    let removed = _hit(e, per, n_hits, c.double_if_vulnerable, false);
                    let gain = _progress(e, removed, chip_rate) * dmg_value * e.worth() * e.focus;
                    score += gain * (if done && e.alive() { 0.2 } else { 1.0 });
                    if e.reacts != 0 && e.alive() && attack {
                        // (a new intent in place of the one shown: battle.REACTIVE_HIT)
                        e.incoming = reacted(e.incoming, e.reacts, e.reacts_worst);
                        e.incoming_hits = e.incoming_hits.max(1);
                    }
                }
                if waves > 1 {
                    _rage_blocks(&mut foes, &mut known_dead);
                }
            }
            for &i in struck {
                if foes[i].alive() {
                    _debuff(&mut foes[i], &c, xs);
                    if c.key == "DISLIKE_YOU" && battle::FOOL_READS.get() {
                        foes[i].marked += if c.name.ends_with('+') { 75 } else { 50 };
                    }
                }
            }
        } else if c.needs_target {
            if focused.is_some() {
            } else if c.enemy_strength_loss != 0 {
                t = base::max_by_key(alive.iter().copied(), |&i| foes[i].incoming.min(c.enemy_strength_loss * foes[i].incoming_hits));
            } else if c.weak != 0 && c.vulnerable == 0 {
                t = base::max_by_key(alive.iter().copied(), |&i| (!foes[i].weak, foes[i].incoming)); // the hardest hitter not Weak yet
            } else if c.doom != 0 && c.vulnerable == 0 {
                t = _pick_target(&foes, 0, 0, false); // Doom goes where the attacks go: together they end one enemy sooner
            } else if c.poison_needs {
                t = base::max_by_key(alive.iter().copied(), |&i| (foes[i].poison, foes[i].worth())); // (Bubble Bubble) only the poisoned one takes it
            } else {
                // (Uproot: the Impaled one)
                let refs: Vec<&Enemy> = alive.iter().map(|&i| &foes[i]).collect();
                let pool = impaled_pool(&c, &refs);
                let fresh: Vec<usize> = pool.iter().copied().filter(|&k| !refs[k].vulnerable).collect();
                let among = if fresh.is_empty() { &pool } else { &fresh };
                // Vulnerable: on whom we will hit the longest (the next to die, by a kill order)
                t = base::max_by_key(among.iter().map(|&k| alive[k]), |&i| (foes[i].focus, foes[i].hp + foes[i].block));
            }
            if let Some(i) = t {
                _debuff(&mut foes[i], &c, xs);
            }
        } else {
            t = None;
            if c.aoe {
                for &i in &alive {
                    _debuff(&mut foes[i], &c, xs);
                }
            }
        }
        if ft.books(&c) {
            // Violent Chord, Explosive Arrows: a Wah Melody gained, an enemy Impaled hits ALL enemies
            let chord = ft.after(&c, &mut foes, t, xs, dealt);
            if chord != 0 || ft.got != (0, 0, 0) {
                // (Song Path, Lullaby; Motif; Yah!)
                block += ft.got.0 * can_block as i64;
                drawn += ft.got.1;
                energy += ft.got.2;
                score += if chord != 0 { _hit_all(&mut foes, chord, None, chip_rate, dmg_value) } else { 0.0 };
            }
        }
        if let (true, Some(i), true) = (c.splash, t, dealt != 0) {
            // Rain Shot: "Damage ALL other enemies equal to the damage dealt"
            score += _hit_all(&mut foes, dealt, Some(i), chip_rate, dmg_value);
        }
        if let Some(i) = t {
            faced = Some(foes[i].entity_id.clone());
            if n == 0 {
                first_target = Some(foes[i].entity_id.clone());
            }
        }
        alive_now.clear();
        alive_now.extend((0..foes.len()).filter(|&i| foes[i].alive()));
        let aim: Option<&str> = match &faced {
            Some(id) if !id.is_empty() => Some(id),
            _ => focus,
        };
        let aimed: Option<usize> = match aim {
            Some(aim) => alive_now.iter().copied().find(|&i| &*foes[i].entity_id == aim),
            None => None,
        };
        if c.poison != 0 || c.doom != 0 || c.enemy_hp_loss != 0 || c.shivs != 0 {
            let one;
            let victims: &[usize] = if c.aoe {
                &alive_now
            } else if let (Some(i), true) = (aimed, c.needs_target || c.damage != 0) {
                one = [i];
                &one
            } else {
                // untargeted or random: the enemy that matters most
                match base::min_by_key(alive_now.iter().copied(), |&i| (-foes[i].worth(), foes[i].hp)) {
                    Some(i) => {
                        one = [i];
                        &one
                    }
                    None => &[],
                }
            };
            for (nth, &i) in victims.iter().enumerate() {
                let e = &mut foes[i];
                if c.poison != 0 && (e.poison > 0 || !c.poison_needs) && !_resists(e) {
                    e.poison += c.poison * x;
                }
                if c.doom != 0 && !_resists(e) {
                    let doom = c.doom * x + triggers::more_doom(&c, e);
                    // (Doom beyond its HP: nothing, unless a form follows)
                    score += (if e.adapts { doom } else { doom.min(0.max(e.hp - e.doom)) }) as f64 * 0.8 * dmg_value * e.worth();
                    e.doom += doom;
                }
                if c.enemy_hp_loss != 0 {
                    let lost_hp = e.hp.min(c.enemy_hp_loss);
                    e.hp -= lost_hp;
                    score += lost_hp as f64 * dmg_value * e.worth();
                }
                if c.shivs != 0 && nth == 0 {
                    // Shivs are free 4-damage cards: as good as that damage now
                    let removed = _hit(e, args.shiv_damage + might, c.shivs * x, false, false);
                    score += _progress(e, removed, chip_rate) * dmg_value * e.worth() * 0.9;
                }
            }
        }
        if c.needs_target && c.damage == 0 && aimed.is_none() && !alive_now.is_empty() && (c.poison != 0 || c.doom != 0) && n == 0 && first_target.is_none() {
            let i = base::min_by_key(alive_now.iter().copied(), |&i| (-foes[i].worth(), -foes[i].hp)).unwrap();
            first_target = Some(foes[i].entity_id.clone());
        }
        if trig.is_some() || c.doom_kills {
            let (won, shield) = triggers::fire(
                trig.unwrap_or(&triggers::NONE),
                &c,
                &mut foes,
                &before,
                &mut |e: &mut Enemy, d: i64| _hit(e, d, 1, false, true),
                &mut |e: &mut Enemy, hp: i64| _progress(e, hp, chip_rate) * dmg_value * e.worth(),
            );
            score += won;
            block += if can_block { shield } else { 0 };
        }
        // Stars are worth what they will be spent on: less the more of them there are.
        score += c.star_gain as f64
            * (if stars < 4 {
                2.5
            } else if stars < 8 {
                1.0
            } else {
                0.2
            })
            + c.souls as f64 * 2.5;
        stars += c.star_gain;
        enduring += c.forge as f64 * 0.5;
        later = later + c.next_draw as f64 * 2.0 * dmg_value + c.next_block as f64 * 0.8;
        carried += c.next_block;
        nexte += c.next_energy * xs; // (energy: priced after the line)
        kept = kept || (c.keeps_hand.len() == 1 && c.keeps_hand[0] == "ANY") || c.keeps_hand.iter().any(|m| ft.tune.contains(m)); // (Ki Rest with a Wah or Cho Melody)
        energy += st.enter(&c.stance); // (after the card's own damage: Eruption hits, then she is in Wrath)
        if c.mantra != 0 {
            // (the Watcher's: at 10 she enters Divinity at once, and the 10 are used up)
            mantra += c.mantra * xs;
            if mantra >= MANTRA_DIVINITY {
                mantra -= MANTRA_DIVINITY;
                energy += st.enter("DIVINITY");
            }
        }
        if c.dexterity != 0 {
            nimble += c.dexterity;
            if c.dexterity_lasts {
                enduring += c.dexterity as f64 * 3.5;
            }
        }
        if rage_blocks && (!c.channel.is_empty() || c.evoke != 0 || c.evoke_all != 0) {
            _rage_blocks(&mut foes, &mut known_dead); // a crab this card killed has already handed on its Block
        }
        for _ in 0..xs {
            for kind in &card.channel {
                let kind = kind.as_str();
                if args.orb_slots != 0 && held.len() as i64 >= args.orb_slots {
                    evoke!(held.remove(0), false); // no room: the oldest orb is evoked to make space
                }
                let (mut passive, mut burst) = ORB_VALUES.get(kind).copied().unwrap_or((3, 6));
                if kind != "PLASMA" {
                    passive = 0.max(passive + args.focus_power);
                    burst = 0.max(burst + args.focus_power);
                }
                held.push((kind, passive, burst));
                lasting += match kind {
                    "FROST" => 3.0,
                    "LIGHTNING" => 3.0,
                    "DARK" => 4.0,
                    "PLASMA" => 6.0,
                    "GLASS" => 4.0,
                    _ => 3.0,
                };
            }
        }
        // "Evoke your rightmost Orb": the one channeled first, which the game lists first.
        for _ in 0..(if !held.is_empty() { c.evoke * xs } else { 0 }) {
            evoke!(held[0], true);
        }
        if c.evoke != 0 && !held.is_empty() {
            lasting -= 6.0 * ((held[0].0 == "PLASMA") as i64 as f64); // its energy every turn goes with it
            held.remove(0); // evoking uses the orb up
        }
        if c.evoke_all != 0 {
            // Shatter: every orb goes off, and all of them are used up
            for at in 0..held.len() {
                for _ in 0..c.evoke_all {
                    evoke!(held[at], true);
                }
            }
            lasting -= 6.0 * held.iter().filter(|o| o.0 == "PLASMA").count() as f64;
            held.clear();
        }
        escapes += (c.key == "FRANTIC_ESCAPE") as i64;
        if c.sadness != 0 || c.sad_turn.is_some() {
            sad += c.sadness;
            if let Some((rate, draw)) = c.sad_turn {
                sad_rate += rate;
                sad_draw += draw;
            }
        }
        junked += c.junk;
        if c.debris != 0 {
            // (Crash Landing fills what room the hand has left: fewest when it is played first)
            debris += if c.debris > 0 { c.debris } else { 0.max(10 - (hand_size - (n + 1) + drawn + debris)) };
        }
        buffer += (c.key == "BUFFER") as i64; // played now, it stops this turn's hit
        intangible = intangible.max(c.intangible);
        exposed |= c.key == "BERSERK";
        for e in foes.iter_mut() {
            if e.slow >= 0 {
                e.slow += 10; // for the cards after this one (the card itself gets no bonus)
            }
        }
        if args.tender {
            might -= 1;
            nimble -= 1;
        }
        if c.r#type == "Skill" {
            tainted += taint;
            // Enrage: each Skill, Strength for good
            score -= base::fsum(foes.iter().filter(|e| e.alive()).map(|e| e.enrage as f64 * ENRAGE_PRICE.get() * 1.max(e.incoming_hits) as f64 * fmin(4.0, 1.0 + e.hp as f64 / 35.0)));
            foes.iter_mut().for_each(|e| _angers(e, e.enrage, angered));
        }
        drawn += c.draw * xs;
        if c.strength != 0 {
            might += c.strength;
            if c.strength_lasts {
                // pays off on every attack for the rest of the fight (or costs on every one: Friendship, Shared Fate)
                future += c.strength as f64 * 4.0 * span;
            }
        }
        if c.enemy_strength_lasts {
            // ... and Strength taken off an enemy for good comes off every hit it has left (this turn's share: in `incoming`)
            let all = c.aoe || t.is_none();
            let on = (if all { &alive[..] } else { &[] }).iter().copied().chain(if all { None } else { t });
            future += base::fsum(on.filter(|&i| foes[i].alive()).map(|i| (c.enemy_strength_loss * 1.max(foes[i].incoming_hits)) as f64 * 2.0 * foes[i].worth())) * span;
        }
        if c.enemy_strength_gain != 0 {
            // ... and Strength given to one goes on every hit it has left (Fight Me; until 2026-11-26 not seen at all)
            let all = c.aoe || t.is_none();
            let on = (if all { &alive[..] } else { &[] }).iter().copied().chain(if all { None } else { t });
            future -= base::fsum(on.filter(|&i| foes[i].alive()).map(|i| (c.enemy_strength_gain * 1.max(foes[i].incoming_hits)) as f64 * 2.0 * foes[i].worth())) * span;
        }
        if c.r#type == "Power" {
            // (as Enrage: Curiosity)
            score -= base::fsum(foes.iter().filter(|e| e.alive()).map(|e| e.curious as f64 * ENRAGE_PRICE.get() * 1.max(e.incoming_hits) as f64 * fmin(4.0, 1.0 + e.hp as f64 / 35.0)));
            foes.iter_mut().for_each(|e| _angers(e, e.curious, angered));
            // (An Ethereal Power not played now is never played: more in a long fight. A second Friendship is energy the hand has no cards for.)
            let again = if c.key == "FRIENDSHIP" {
                let again = 0.5f64.powf(friends as f64);
                friends += 1;
                again
            } else {
                1.0
            };
            // (Ennui's Sadness and draw: as fight/fool/sadness.rs works them out over the turns left.)
            let told = (c.strength_lasts && c.strength > 0) || (args.sadness.is_some() && c.sad_turn.is_some_and(|turn| turn.0 > 0));
            future += if told { 0.0 } else { again * _power_worth(&c, fight != "monster") * span * (if c.ethereal && fight != "monster" { 1.6 } else { 1.0 }) };
            future -= c.energy_drain as f64 * ENERGY_DRAIN.get() * (1 + drained) as f64 * span;
            drained += c.energy_drain;
        } else if c.r#type == "Status" || c.r#type == "Curse" {
            // only to use up energy nothing else can, unless playing it gets it out of the deck (Debris, Slimed)
            score += 0.1 + (if c.key == "DEBRIS" || c.key == "SLIMED" { junk_cost(fight, round_no, (deck.0 - 1, 0.max(deck.1 - 1)), 1) * dmg_value } else { 0.0 });
        } else if !c.known && !triggers::READ.contains(&c.key.as_str()) {
            score += 2.5 + c.cost.max(0) as f64;
        }
        future += triggers::kept(&c, dmg_value) * span; // (an Ethereal card not played now is Exhausted)
        if beating {
            // Beat of Death: each play hits us once it has resolved, Block first
            let beat = foes.iter().filter(|e| e.alive()).map(|e| e.beat).sum::<i64>() * k;
            if beat != 0 {
                let soak = 0.max(block).min(beat);
                block -= soak;
                self_loss = self_loss + beat - soak;
            }
        }
        if softens {
            // Malleable: the Block its hits earned it comes once the card is done
            for e in foes.iter_mut() {
                e.block += e.soft;
                e.soft = 0;
            }
        }
    }

    if healed != 0 {
        // HP given back is HP not lost, at the price HP has right now; and it is there for this turn's blow
        healed = healed.min(0.max(max_hp - hp));
        score += healed as f64 * (1.5 + 2.5 * (1.0 - hp as f64 / 1.max(max_hp) as f64)) * caution;
        hp += healed;
    }
    // Cards drawn: the free ones as they come, the rest as far as the energy left over stretches (and only as many as may still be played).
    drawn = match card_limit {
        None => drawn,
        Some(limit) => drawn.min(0.max(limit - plays)),
    };
    let (free, paid_share, per_energy) = args.draw_worth;
    score += drawn as f64 * fmax(1.0, free) + fmin(energy.max(0) as f64, drawn as f64 * paid_share) * per_energy;
    score += 15.0 * foes.iter().filter(|e| e.alive() && kept_block.contains(&&e.entity_id) && !e.keeps_block).count() as f64; // breaking Block it was keeping Stuns it
    // The Defect's orbs act when the turn ends, before the enemy does (Frost adds Block, Lightning hits something): one that dies of them does not attack.
    if respawn {
        _respawns(&mut foes);
    }
    if rage_blocks {
        _rage_blocks(&mut foes, &mut known_dead);
    }
    for &(kind, passive, _burst) in &held {
        if kind == "FROST" && can_block {
            block += passive;
        } else if kind == "LIGHTNING" || kind == "GLASS" {
            score += 0.9 * _orb_damage(kind, passive, &mut foes, chip_rate, dmg_value);
        }
    }
    if args.hail != 0 && held.iter().any(|o| o.0 == "FROST") {
        score += _hit_all(&mut foes, args.hail, None, chip_rate, dmg_value);
    }
    later += 0.max(mantra - args.mantra0) as f64 * MANTRA_LATER; // (Mantra short of Divinity: on the way to it)
    if let Some(sadness) = args.sadness {
        if sad != 0 || sad_rate != 0 || sad_draw != 0 {
            later += sad_hand::worth(sadness, sad, sad_rate, sad_draw);
        }
    }
    let fury = line.iter().any(|c| info(c).wrath_next); // Simmering Fury: next turn begins in Wrath, whatever this one ends in
    let calm_out = if fury && st.now == "CALM" { CALM_EXIT - CALM_LATER } else { 0 }; // (... and leaves Calm for its 2 energy then)
    // (Aim, Stretch)
    later += ft.later(dmg_value) + next_energy_worth(nexte + st.later_energy() + calm_out, args.room, if kept { 0.max(hand_size + drawn - line.len() as i64) } else { 0 }) * dmg_value;
    future += (lasting + enduring) * span + later;
    score += future;
    if debris != 0 {
        score -= junk_cost(fight, round_no, deck, debris) * dmg_value;
    }
    if junked != 0 {
        // Wounds, Dazed, Burns and Voids the line puts in our piles (until 2026-11-26 free): dead draws for the rest of the fight
        score -= junk_cost(fight, round_no, deck, junked) * dmg_value;
    }
    if dazed != 0 {
        // A Dazed is a draw lost (it is Ethereal): a card of ours, as far as the deck has live ones. The first two a turn cost little (a hand
        // of five has cards to spare), the rest a card each, and only as far as the fight will last long enough to draw them.
        let live = 10.max(deck.0);
        let left: i64 = foes.iter().filter(|e| e.alive() && e.hive != 0).map(|e| e.hp + e.block).sum();
        let in_time = if left != 0 { fmin(1.0, fmax(0.25, (left as f64 / HIVE_PACE.get()) / (live as f64 / 5.0))) } else { 0.0 };
        score -= HIVE_COST.get() * (0.35 * dazed.min(2) as f64 + 0.max(dazed - 2) as f64) * in_time * fmax(0.3, 1.0 - deck.1 as f64 / live as f64);
    }
    // Poison bites before the enemy acts: poisoned through is as good as dead. Otherwise what is added ticks for as long as the stack lasts.
    let poison_turns = if round_no <= late {
        match fight {
            "boss" => 7,
            "elite" => 4,
            _ => 3,
        }
    } else {
        3
    };
    for (e, orig) in foes.iter_mut().zip(enemies) {
        if !e.alive() {
            continue;
        }
        if (if e.hit_cap != 0 { e.poison.min(e.hit_cap) } else { e.poison }) >= e.hp {
            // (not through Intangible)
            e.hp = 0;
            continue;
        }
        if e.poison > orig.poison {
            let gain = _poison_total(e.poison, poison_turns) - _poison_total(orig.poison, poison_turns);
            score += e.hp.min(gain) as f64 * e.worth() * (if e.hp > 60 { dmg_value } else { 1.0 });
        }
        score += e.hp.min(e.poison) as f64 * 0.3 * e.worth(); // the tick that comes this turn
    }
    // Vulnerable is half again our damage and Weak a quarter off theirs, for every turn they last: in long fights more than any single attack.
    let vuln_turn = (match fight {
        "boss" => 7.0,
        "elite" => 5.0,
        _ => 3.0,
    }) * debuff_worth;
    let weak_turn = (match fight {
        "boss" => 5.0,
        "elite" => 3.5,
        _ => 2.0,
    }) * debuff_worth;
    for e in &foes {
        if e.alive() {
            // (The first turn of Weak is in `incoming` already, and Vulnerable used this turn in the damage dealt.)
            score += (0.max(e.vuln_added - 1) as f64 + 0.5 * e.vuln_added.min(1) as f64) * vuln_turn * e.worth();
            score += (0.max(e.weak_added - 1) as f64 + 0.3 * e.weak_added.min(1) as f64) * weak_turn * (if e.incoming_hits != 0 || !e.minion { 1.0 } else { 0.5 });
        }
    }
    score += base::fsum(foes.iter().zip(enemies).filter(|(e, orig)| e.alive() && e.artifact < orig.artifact).map(|(e, orig)| artifact::gain(orig.artifact, e.artifact, args.strip) * e.worth()));
    score += 20.0 * base::fsum(foes.iter().zip(enemies).filter(|(e, orig)| e.alive() && e.doom >= e.hp && orig.doom < orig.hp).map(|(e, _)| e.worth())); // Doom kills at the end of its turn
    if respawn {
        _respawns(&mut foes); // a Stock enemy killed by the last card comes back too
    }
    // A Steam Eruption set off: by this line's kill, or earlier this turn (the Giant stands Stunned, out of reach, the power still on it).
    // (blast, still Weak when it comes: one turn of its Weak wears off in the Stun)
    let blast_due: Option<(i64, bool)> = foes.iter().zip(enemies).find(|(e, orig)| orig.blast > 0 && (!e.alive() || orig.spent)).map(|(e, orig)| (orig.blast, e.weak_turns >= 2));
    let kills = foes.iter().zip(enemies).filter(|(e, orig)| !e.alive() && orig.alive()).count() as i64;
    exposed |= foes.iter().zip(enemies).any(|(e, orig)| orig.spores && orig.alive() && !e.alive()); // (Spore Cloud)
    score += 25.0 * base::fsum(foes.iter().zip(enemies).filter(|(e, orig)| !e.alive() && orig.alive()).map(|(e, _)| e.worth()));
    score += FORM_WORTH.get() * foes.iter().filter(|e| e.adapted).count() as f64; // a form beaten: that much of the fight is done
    let mut survivors: Vec<usize> = (0..foes.len()).filter(|&i| foes[i].alive()).collect();
    if survivors.is_empty() || (survivors.iter().all(|&i| foes[i].minion) && !enemies.iter().all(|e| e.minion)) {
        // every leader dead: minions leave with them
        score += WIN_BONUS.get();
        survivors.clear();
    }
    if kills != 0 && !survivors.is_empty() {
        // Crab Rage: the one left standing gets 99 Block (its attacks this turn are wasted, see _rage_blocks) and 6 Strength for good.
        for &i in &survivors {
            let e = &mut foes[i];
            if e.ravenous != 0 {
                // Ravenous: it eats the dead, Stunned for the turn and that much stronger for good (priced as Enrage)
                score -= (kills * e.ravenous) as f64 * ENRAGE_PRICE.get() * 1.max(e.incoming_hits) as f64 * fmin(4.0, 1.0 + e.hp as f64 / 35.0);
                (e.incoming, e.incoming_hits) = (0, 0);
            }
            if e.rage {
                score -= kills as f64 * RAGE_COST.get() * e.hp as f64;
                e.incoming += 6 * e.incoming_hits * kills;
            }
        }
    }
    if let (Some(sandpit), false) = (args.sandpit, survivors.is_empty()) {
        // The Insatiable: Sandpit counts down every turn and at 0 we are eaten; each Frantic Escape played pushes it back by one (sandpit.rs).
        if sandpit + escapes <= 1 {
            score -= LETHAL_PENALTY.get();
        } else {
            let dealt = enemies.iter().filter(|e| !e.minion).map(|e| e.max_hp - e.hp).max().unwrap_or(0);
            score -= pit::price(sandpit + escapes, survivors.iter().map(|&i| foes[i].hp).max().unwrap(), dealt, round_no, args.escape_odds);
        }
    }
    for &i in &survivors {
        let bite = foes[i].poison.min(foes[i].hp);
        foes[i].shift(bite); // (Poison bites before it moves)
    }
    for (e, was) in foes.iter().zip(enemies) {
        // (the Champ just under half: see battle::CHAMP_HOLD)
        if e.entity_id.contains("CHAMP") && was.hp * 2 >= was.max_hp && e.hp > 0 && e.hp * 2 < e.max_hp {
            score -= fmax(0.0, battle::CHAMP_HOLD.get() - (e.max_hp / 2 - e.hp) as f64) * dmg_value;
        }
    }
    if let Some(faced) = &faced {
        // turning to face an enemy takes away its 50% bonus and gives it to the other one
        for &i in &survivors {
            let e = &mut foes[i];
            if e.flanker && e.behind && e.entity_id == *faced {
                e.incoming = base::round(e.incoming as f64 / 1.5);
            } else if e.flanker && !e.behind && e.entity_id != *faced {
                e.incoming = base::round(e.incoming as f64 * 1.5);
            }
        }
    }
    if exposed && !args.vulnerable && battle::SELF_VULN.get() {
        for &i in &survivors {
            foes[i].incoming = base::trunc(foes[i].incoming as f64 * 1.5);
        }
    }
    let survivors: Vec<&Enemy> = survivors.iter().map(|&i| &foes[i]).collect();
    let mut incoming = base::round(survivors.iter().map(|e| e.incoming + tainted * e.incoming_hits).sum::<i64>() as f64 * st.taken()) + survivors.iter().map(|e| e.fuse).sum::<i64>();
    if intangible > 0 && battle::INTANGIBLE.get() {
        // Intangible: every hit takes 1 HP, Wrath and all (Wraith Form's second turn is left unpriced: pricing it as Block then lost 0.26 floors in
        // model runs; it is a Power valued already, and its Dexterity loss is not)
        incoming = survivors.iter().map(|e| (if e.incoming > 0 { e.incoming_hits.max(1) } else { 0 }) + e.fuse.min(1)).sum();
    }
    if block <= 0 && can_block {
        block = args.bare_block;
    }
    let played = |index: i64| line.iter().any(|c| info(c).index == index);
    let left = 0.max(hand_size - line.len() as i64);
    // Cards that burn in the hand go off when our turn ends, before the enemy moves: the ones that deal damage eat into our Block first.
    let mut scorch: i64 = args.burns.iter().filter(|(index, _, blocked)| *blocked && !played(*index)).map(|(_, amount, _)| *amount).sum();
    let mut burnt: i64 = args.burns.iter().filter(|(index, _, blocked)| !*blocked && !played(*index)).map(|(_, amount, _)| if *amount < 0 { left } else { *amount }).sum();
    if args.wither_in > 0 && line.len() as i64 >= args.wither_in {
        // a Wither lands in the hand and burns when the turn ends
        scorch += args.wither_hp * (1 + base::floordiv(line.len() as i64 - args.wither_in, 6));
    }
    let guard = pet.max(0).min(block.max(0)); // (Osty stops attacks and nothing else)
    let own = 0.max(block - guard) * args.fortify; // Block that is ours
    burnt += 0.max(scorch - own);
    let mut through = 0.max(incoming - 0.max(own - scorch) - guard);
    if through != 0 && buffer >= survivors.iter().map(|e| (if e.incoming != 0 { e.incoming_hits } else { 0 }) + (e.fuse != 0) as i64).sum::<i64>() {
        through = 0; // Buffer swallows each hit that would have hurt
    }
    if through != 0 {
        // only the hits that get through leave a scar
        for e in &survivors {
            if e.incoming != 0 && e.scar != 0.0 {
                let per = 1.max(base::floordiv(e.incoming, 1.max(e.incoming_hits)));
                score -= e.scar * e.incoming_hits.min(-base::floordiv(-through, per)) as f64;
            }
        }
    }
    if args.wither_in > 0 {
        // ... and a Wither stays in the deck, burning whenever it is drawn: every card played is a sixth of that bill
        score -= line.len() as f64 * args.wither_bill;
    }
    let mut lost = through + self_loss + args.end_loss + burnt;
    lost = 0.max(lost - args.regen.min(0.max(max_hp - hp + self_loss))); // Regen mends what was missing first
    lost = if args.loss_cap != 0 { lost.min(args.loss_cap) } else { lost };
    let ratio = hp as f64 / 1.max(max_hp) as f64;
    // Imbalanced (Bowlbug Rock): an attack of his that our Block stops whole leaves him Stunned for his next turn (Osty's HP left out).
    let mut cover = 0.max(block - pet.max(0) - scorch);
    for e in &survivors {
        let hit = e.incoming + tainted * e.incoming_hits;
        if e.imbalanced && hit != 0 && cover >= hit {
            score += 0.85 * hit as f64 * (1.5 + 2.5 * (1.0 - ratio)) * caution;
        }
        cover -= cover.min(hit);
    }
    // Osty keeps the HP he is not hit for: unlike Block it is still there next turn (and what he soaks now he cannot soak later).
    if pet > 0 {
        let kept = pet.min(0.max(0.max(own - scorch) + guard - incoming));
        // (less than ours: the fight may end first)
        score += kept as f64
            * (1.5 + 2.5 * (1.0 - ratio))
            * caution
            * (match fight {
                "boss" => 0.85,
                "elite" => 0.7,
                _ => 0.5,
            });
        if args.mastery != 0 {
            // ... and under Necro Mastery what he is hit for, every enemy is hit for as well
            score += ((pet - kept) * args.mastery) as f64 * dmg_value * base::fsum(survivors.iter().map(|e| e.worth()));
        }
    }
    if args.holds {
        // Block that outlasts the turn is next turn's Block (as Osty's HP is, and a little surer)
        score += 0.max(block - pet.max(0) - scorch - incoming) as f64
            * (1.5 + 2.5 * (1.0 - ratio))
            * caution
            * (match fight {
                "boss" => 0.8,
                "elite" => 0.7,
                _ => 0.5,
            });
    }
    // Every leader left is Doomed to die at the end of its turn: the fight is won if we live through that turn, so more damage is wasted energy.
    let mut leaders = survivors.iter().filter(|e| !e.minion).peekable();
    let doomed = leaders.peek().is_some() && leaders.all(|e| e.doom >= e.hp) && !survivors.iter().any(|e| e.adapts || e.spent);
    if doomed {
        score += WIN_BONUS.get() / 2.0;
    }
    // A point of our HP is worth more than a point of enemy HP even at full health, and more still when this one turn would take a big bite of what is left.
    // The Waterfall Giant blows up after it falls: while it stands, part of our HP is spoken for (eruption.rs), and a turn's losses
    // are priced against the rest.
    let steaming = args.eruption.as_ref().and_then(|view| survivors.iter().find(|e| e.blast > 0 && !e.spent).map(|e| (view, e.blast, e.hp + e.block)));
    let spare = match steaming {
        Some((view, blast, left)) => 1.max(hp - view.reserve(blast, left, args.pace)),
        None => hp,
    };
    let ratio = if steaming.is_some() { spare as f64 / 1.max(max_hp) as f64 } else { ratio };
    let bite = fmin(1.0, lost as f64 / 1.max(spare) as f64);
    let worth = HP_BASE.get() + HP_SLOPE.get() * (1.0 - ratio) + HP_BITE.get() * bite;
    let mut price = lost as f64 * worth * (if doomed { 4.0 } else { 1.0 }) * caution;
    if steaming.is_none() {
        price *= closing::discount(args.pace, lost, hp, &survivors); // (a boss about to die: the HP we keep past its death buys nothing)
    }
    score -= price;
    if let (Some(view), Some((blast, weak)), true) = (&args.eruption, blast_due, lost < hp) {
        // ... and once it has fallen (in this line, or earlier this turn) the fight is won only if the next hand stops the blast
        // (Block that is still there then: Barricade, or Blur played in this line or before it)
        let holds = args.holds || view.blurred || line.iter().any(|c| info(c).key == "BLUR");
        let (dead, taken) = view.after(blast, weak, carried + if holds { 0.max(block - pet.max(0) - scorch - incoming) } else { 0 }, hp - lost);
        score -= eruption::BLAST_DEATH.get() * dead + taken * worth * caution;
    }
    if let (Some((odds, blows, odds_fury)), true) = (&args.wrath, (st.now == "WRATH" || fury) && !survivors.is_empty() && lost < hp) {
        // Ending the turn in Wrath: next turn's blows land double unless the next hand holds a way out (2026-11-25: a Hyper Beam of 104).
        let odds = if fury { *odds_fury } else { *odds }; // (Simmering Fury's cards drawn are more chances of a way out)
        // (a first turn: what it shows now)
        let seen: Vec<(f64, f64)> = survivors.iter().map(|e| blows.get(&*e.entity_id).copied().unwrap_or_else(|| (e.incoming as f64 / TAKEN.get(st.start).copied().unwrap_or(1.0), 1.0))).collect();
        score -= carry_cost(odds, base::fsum(seen.iter().map(|(b, _)| *b)), hp - lost, base::max_of(seen.iter().filter(|(b, _)| *b > 0.0).map(|(_, share)| *share)).unwrap_or(0.0));
    }
    if (line.len() as i64) < args.wither_in {
        // stopping short of the next Wither only puts it off (the count carries over) to the next turn's first card
        score -= args.wither_hp as f64 * (1.5 + 2.5 * (1.0 - ratio)) * caution;
    }
    if lost >= hp {
        // Dead on paper is dead: the HP is not priced; what counts is cards drawn while there is energy to play them, and how near the line comes to a kill.
        let short = lost - hp;
        score += price - fmax(0.0, future); // (nor is there a later)
        score -= LETHAL_PENALTY.get() - (if energy > 0 { 150.0 } else { 30.0 }) * drawn.min(3) as f64;
        score += 400.0 * fmax(0.0, 1.0 - short as f64 / 12.0) + 3000.0 * fmax(0.0, 1.0 - kill_reach(&survivors, lost - through < hp) / 30.0);
    }
    Some(Outcome { score, first_target, lost })
}


mod plan;
pub use plan::*;

/// What the golden tests of the planner and of run/potions.rs share: the cases of tests/golden/combat, read back.
#[cfg(test)]
pub(crate) mod testing;

#[cfg(test)]
mod tests;

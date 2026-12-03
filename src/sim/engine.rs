//! One fight: the bot's planner picks every card and potion, the engine carries out what they and the enemies do.
//!
//! The order of a round is the first game's: our turn (Block gone unless kept, energy, start-of-turn powers, draw,
//! cards, end-of-turn powers and orbs, discard), then each enemy in turn (its Block gone, Poison, its move), then the
//! debuffs tick down and the enemies choose their next moves. Damage is worked out the game's way: base plus
//! Strength, times Weak, stance and Vulnerable, rounded down, Block first.
//!
//! How this differs from the original (see also sim/content/mod.rs): the fight owns its run while it lasts
//! (`Fight::new(run, foes, kind)`, `f.run`), the random generator is the run's (`f.run.rng`), enemies are named by
//! their index in `f.foes`, cards by their `uid`, orbs are [`Orb`]s.

use std::collections::HashSet;
use std::rc::Rc;

use indexmap::IndexMap;

use crate::base::{self, Random};
use crate::sim::cards::Card;
use crate::sim::content::Content;
use crate::sim::effects::{self, add, Powers};
use crate::sim::monsters::{self, FightLike};
use crate::sim::run::Run;

mod turn;
mod view;

/// A monster in one of our fights.
pub type Foe = monsters::Foe<Fight>;
/// A monster's table, for our fights.
pub type Spec = monsters::Spec<Fight>;
/// One move of a monster's table, for our fights.
pub type Move = monsters::Move<Fight>;
/// One effect of a monster's move, for our fights.
pub type Fx = monsters::Fx<Fight>;

/// The most cards a hand holds: a card drawn or made beyond it is not added.
const HAND_MAX: i64 = 10;
/// A fight still going after this many rounds is lost (a stalemate the planner cannot break).
const MAX_ROUNDS: i64 = 45;
/// Actions in one turn before the engine ends it for the bot.
const MAX_ACTIONS: i64 = 80;

/// `ORB_BASE[kind]`: (passive, evoke).
fn ORB_BASE(kind: &str) -> Option<(i64, i64)> {
    Some(match kind {
        "LIGHTNING" => (3, 8),
        "FROST" => (2, 5),
        "DARK" => (6, 6),
        "PLASMA" => (1, 2),
        _ => return None,
    })
}

/// Counters the engine keeps among our powers that the game would not show as powers.
const INTERNAL: &[&str] = &[
    "DRAWN_TURN",
    "OSTY_MAX",
    "FORGE",
    "TURN_ENERGY",
    "VOID_FREE",
    "KEEP_HAND_ALWAYS",
    "SURCHARGE",
    "MANTRA_GAINED",
    "CLAW_BONUS",
    "EXPUNGER_X",
    "DISCARDED_TURN",
    "BLASPHEMY_DUE",
    "SIMMERING",
    "DEVA_ENERGY",
    "KEEP_HAND",
    "KEEP_BLOCK",
    "TURN_OVER",
    "EXTRA_TURN",
    "COMBUST_HP",
    "DOUBLE_DAMAGE_NEXT",
    "AMPLIFY",
    "CONFUSED",
    "BLUR",
    "WELL_LAID_PLANS",
    "LIGHTNING_CHANNELED",
    "FROST_CHANNELED",
    "DARK_CHANNELED",
    "PLASMA_CHANNELED",
    "GLASS_CHANNELED",
];

/// An orb: the original's `[kind, Dark's stored damage]` (the list object's identity is `uid`).
#[derive(Clone, Debug, PartialEq)]
pub struct Orb {
    /// LIGHTNING, FROST, DARK or PLASMA.
    pub kind: String,
    /// The damage a Dark orb has stored (0 for the others).
    pub dark: i64,
    pub(crate) uid: u64,
}

/// One of our piles of cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pile {
    Hand,
    Draw,
    Discard,
    Exhausted,
}

/// One fight in progress, holding the run it is part of.
pub struct Fight {
    /// The run, ours while the fight lasts (`Run::fight` swaps it back).
    pub run: Run,
    /// The game's content.
    pub game: Rc<Content>,
    /// "monster", "elite" or "boss".
    pub(crate) kind: String,
    /// The monsters, in the order met: summons and splits join at the end, the dead stay (`gone`), so an index names one.
    pub foes: Vec<Foe>,
    /// The draw pile (the end of the list is the top).
    pub draw: Vec<Card>,
    /// The hand, leftmost first.
    pub hand: Vec<Card>,
    /// The discard pile.
    pub discard: Vec<Card>,
    /// The Exhausted cards.
    pub exhausted: Vec<Card>,
    /// Our Block.
    pub block: i64,
    /// Our energy left this turn.
    pub energy: i64,
    /// Our powers by id (STRENGTH, WEAK ...) and the engine's own counters among them (`INTERNAL`).
    pub pw: IndexMap<String, i64>,
    /// Strength, Dexterity and Focus that go at the end of this turn.
    pub temp: IndexMap<String, i64>,
    /// Our orbs, oldest first.
    pub orbs: Vec<Orb>,
    /// How many orbs we can hold.
    pub orb_slots: i64,
    /// WRATH, CALM, DIVINITY, or empty for none.
    pub stance: String,
    /// Mantra towards Divinity (at 10).
    pub mantra: i64,
    pub(crate) stars: i64,
    /// Osty's HP (Slay the Spire 2's Necrobinder); -1 for a character without him.
    pub osty: i64,
    /// The round under way, from 1.
    pub round: i64,
    pub(crate) attacks_turn: i64,
    pub(crate) skills_turn: i64,
    /// The names of the cards played this turn, in order.
    pub turn_cards: Vec<String>,
    pub(crate) last_type: String,
    /// Double Tap: Attacks to play twice.
    pub(crate) double_next: i64,
    /// Burst: Skills to play twice.
    pub(crate) burst: i64,
    pub(crate) no_draw: bool,
    pub(crate) free_attack: bool,
    /// Every monster that counts is dead (or the fight was escaped).
    pub won: bool,
    /// We are dead, or the fight ran out of rounds.
    pub lost: bool,
    pub(crate) escaped: bool,
    /// Each foe's (damage so far, rounds, blows outside Wrath, attacks), as the bot keeps them: `note_threat`.
    pub(crate) threat: IndexMap<String, (i64, i64, f64, i64)>,
    /// The enemy we last targeted (Slay the Spire 2's back attacks hit harder from the others).
    pub(crate) facing: Option<String>,
    /// The trace of the planner's actions this fight: P (a card: index, target), Q (a potion: slot), E (turn ended).
    pub(crate) digest: Vec<String>,
    /// Slay the Spire 2's Powers, read from their text: (when, what, card key).
    pub(crate) triggers: Vec<(String, String, String)>,
    /// Debuffs an enemy gave us this round: the round's end passes them by once.
    pub(crate) fresh: HashSet<String>,
    /// Chains of Binding: the cards Bound this turn (one of them can be played).
    pub(crate) bound: HashSet<u64>,
    /// Slay the Spire 2's Nightmare: the cards it adds three copies of to the hand next turn.
    pub(crate) nightmares: Vec<Card>,
    /// Foregone Conclusion: how many cards it puts from the draw pile into the hand next turn.
    pub(crate) foregone: i64,
    orb_uid: u64,
}

impl FightLike for Fight {
    fn with_foe<R>(&mut self, i: usize, body: impl FnOnce(&mut Foe, &mut Random) -> R) -> R {
        body(&mut self.foes[i], &mut self.run.rng)
    }
}

impl Fight {
    /// A fight against `foes` (`kind`: "monster", "elite" or "boss"): the run's deck copied and shuffled into the draw pile,
    /// Innate cards on top.
    pub fn new(mut run: Run, foes: Vec<Foe>, kind: &str) -> Fight {
        let mut deck: Vec<Card> = run.deck.iter().map(|c| c.copy()).collect();
        run.rng.shuffle(&mut deck);
        let (innate, rest): (Vec<Card>, Vec<Card>) = deck.into_iter().partition(|c| c.has("Innate"));
        let mut draw = rest;
        draw.extend(innate);
        let orb_slots = run.orb_slots;
        let osty = if run.character == "NECROBINDER" { 0 } else { -1 };
        Fight {
            game: run.game.clone(),
            run,
            kind: kind.to_string(),
            foes,
            draw,
            hand: Vec::new(),
            discard: Vec::new(),
            exhausted: Vec::new(),
            block: 0,
            energy: 0,
            pw: IndexMap::new(),
            temp: IndexMap::new(),
            orbs: Vec::new(),
            orb_slots,
            stance: String::new(),
            mantra: 0,
            stars: 0,
            osty,
            round: 0,
            attacks_turn: 0,
            skills_turn: 0,
            turn_cards: Vec::new(),
            last_type: String::new(),
            double_next: 0,
            burst: 0,
            no_draw: false,
            free_attack: false,
            won: false,
            lost: false,
            escaped: false,
            threat: IndexMap::new(),
            facing: None,
            digest: Vec::new(),
            triggers: Vec::new(),
            fresh: HashSet::new(),
            bound: HashSet::new(),
            nightmares: Vec::new(),
            foregone: 0,
            orb_uid: 0,
        }
    }

    // ------------------------------------------------------------------ cards by identity

    pub(crate) fn pile(&self, pile: Pile) -> &Vec<Card> {
        match pile {
            Pile::Hand => &self.hand,
            Pile::Draw => &self.draw,
            Pile::Discard => &self.discard,
            Pile::Exhausted => &self.exhausted,
        }
    }

    pub(crate) fn pile_mut(&mut self, pile: Pile) -> &mut Vec<Card> {
        match pile {
            Pile::Hand => &mut self.hand,
            Pile::Draw => &mut self.draw,
            Pile::Discard => &mut self.discard,
            Pile::Exhausted => &mut self.exhausted,
        }
    }

    /// `pile.remove(c)`: the card itself, taken out (None if it is not there).
    pub(crate) fn take_from(&mut self, pile: Pile, uid: u64) -> Option<Card> {
        let cards = self.pile_mut(pile);
        let at = cards.iter().position(|c| c.uid == uid)?;
        Some(cards.remove(at))
    }

    /// The card with this `uid`, in whichever pile it lies.
    pub(crate) fn card(&self, uid: u64) -> Option<&Card> {
        self.hand.iter().chain(&self.draw).chain(&self.discard).chain(&self.exhausted).find(|c| c.uid == uid)
    }

    pub(crate) fn card_mut(&mut self, uid: u64) -> Option<&mut Card> {
        self.hand.iter_mut().chain(&mut self.draw).chain(&mut self.discard).chain(&mut self.exhausted).find(|c| c.uid == uid)
    }

    // ------------------------------------------------------------------ numbers

    /// Our Strength, this turn's included.
    pub fn strength(&self) -> i64 {
        self.pw.val("STRENGTH") + self.temp.val("STRENGTH")
    }

    /// Our Dexterity, this turn's included.
    pub fn dexterity(&self) -> i64 {
        self.pw.val("DEXTERITY") + self.temp.val("DEXTERITY")
    }

    /// Focus, this turn's included (Slay the Spire 2's Hotfix and Hyperbeam: until 2026-11-26 only the lasting kind counted).
    pub fn focus(&self) -> i64 {
        self.pw.val("FOCUS") + self.temp.val("FOCUS")
    }

    /// Damage times our stance: Wrath 2, Divinity 3.
    pub(crate) fn stance_mult(&self) -> f64 {
        match self.stance.as_str() {
            "WRATH" => 2.0,
            "DIVINITY" => 3.0,
            _ => 1.0,
        }
    }

    /// What one hit of ours does before Block: Strength, Vigor, Weak, stance, and the target's Vulnerable (`plain`: none of them).
    pub(crate) fn attack_value(&self, base: i64, foe: Option<usize>, osty: bool, plain: bool) -> i64 {
        if plain {
            return base.max(0);
        }
        let mut d = (base + if osty { self.pw.val("CALCIFY") } else { self.strength() + self.pw.val("VIGOR") }) as f64;
        if self.pw.on("WEAK") && !osty {
            d *= 0.75;
        }
        if self.pw.on("SHRINK") && !osty {
            d *= 0.7;
        }
        d *= if osty { 1.0 } else { self.stance_mult() };
        if let Some(foe) = foe.map(|i| &self.foes[i]) {
            if foe.powers.on("VULNERABLE") {
                d *= (if self.run.has("PAPER_PHROG") { 1.75 } else { 1.5 }) + (if self.pw.on("CRUELTY") { 0.25 } else { 0.0 });
            }
            if foe.powers.on("WEAK") && self.pw.on("TRACKING") {
                d *= 1.5;
            }
            if foe.powers.on("FLUTTER") || foe.powers.on("SOAR") {
                d *= 0.5;
            }
            if foe.powers.on("SLOW") {
                // 10% more for each card played before this one this turn
                d *= 1.0 + 0.1 * (self.turn_cards.len() as i64 - 1).max(0) as f64;
            }
        }
        (d.floor() as i64).max(0)
    }

    /// What a card's Block comes to: plus Dexterity, times Frail, rounded down.
    pub(crate) fn block_value(&self, base: i64) -> i64 {
        let mut b = (base + self.dexterity()) as f64;
        if self.pw.on("FRAIL") {
            b *= 0.75;
        }
        (b.floor() as i64).max(0)
    }

    /// What one of its hits does to us before Block (what its intent shows).
    pub(crate) fn foe_hit(&self, foe: usize, base: i64) -> i64 {
        let foe = &self.foes[foe];
        let mut d = (base + foe.powers.val("STRENGTH") + foe.mem.get("spark", 0)) as f64;
        if self.pw.on("SURROUNDED") && (foe.powers.on("BACK_ATTACK_LEFT") || foe.powers.on("BACK_ATTACK_RIGHT")) && self.facing.as_deref() != Some(foe.eid.as_str()) {
            d *= 1.5;
        }
        if foe.powers.on("WEAK") {
            d *= 0.75;
        }
        if self.pw.on("VULNERABLE") {
            d *= if self.run.has("ODD_MUSHROOM") { 1.25 } else { 1.5 };
        }
        if self.stance == "WRATH" {
            d *= 2.0;
        }
        (d.floor() as i64).max(0)
    }

    // ------------------------------------------------------------------ hurting

    /// The enemies alive, by index.
    pub(crate) fn alive(&self) -> Vec<usize> {
        (0..self.foes.len()).filter(|i| self.foes[*i].alive()).collect()
    }

    /// Damage, not an attack, on every enemy alive.
    pub(crate) fn hurt_all(&mut self, amount: i64) {
        for i in self.alive() {
            self.hurt(i, amount, false);
        }
    }

    /// Damage on an enemy; the HP it lost.
    pub(crate) fn hurt(&mut self, i: usize, mut amount: i64, attack: bool) -> i64 {
        if !self.foes[i].alive() || amount <= 0 {
            return 0;
        }
        let boot = attack && self.run.has("THE_BOOT");
        let foe = &mut self.foes[i];
        if foe.powers.on("INTANGIBLE") {
            amount = amount.min(1);
        }
        if attack && foe.powers.on("SLIPPERY") {
            foe.powers["SLIPPERY"] -= 1;
            amount = amount.min(1);
        }
        if foe.powers.on("HARD_TO_KILL") {
            amount = amount.min(foe.block + foe.powers["HARD_TO_KILL"]);
        }
        if foe.powers.on("HARDENED_SHELL") {
            amount = amount.min(foe.block + (foe.powers["HARDENED_SHELL"] - foe.mem.get("shell", 0)).max(0));
        }
        if boot && 0 < amount && amount < 5 {
            amount = 5;
        }
        let took = foe.block.min(amount);
        foe.block -= took;
        let rest = foe.hp.min(amount - took);
        if attack && foe.powers.on("CURL_UP") && amount > 0 {
            foe.block += foe.powers.shift_remove("CURL_UP").unwrap_or(0);
        }
        if foe.powers.on("SKITTISH") && !foe.mem.truthy("skittish") && amount > 0 {
            foe.mem.set_flag("skittish", true);
            foe.block += foe.powers["SKITTISH"];
        }
        if took != 0 && foe.block == 0 && foe.powers.on("BURROWED") {
            foe.powers.shift_remove("BURROWED");
            foe.stun();
        }
        if rest > 0 {
            foe.hp -= rest;
            foe.mem.add("shell", rest);
            effects::foe_hurt(self, i, rest, attack);
        }
        if self.foes[i].hp <= 0 {
            self.kill(i);
        }
        rest
    }

    /// The enemy at `i` dies: its own death rule first (it may rise again), then the allies that react, and the fight is won
    /// when no enemy that counts is left.
    pub fn kill(&mut self, i: usize) {
        self.foes[i].hp = 0;
        if effects::foe_hook(self, i, "death", 0, false) {
            return; // it is not gone (a Darkling waiting to rise, the Awakened One reborn)
        }
        self.foes[i].gone = true;
        for ally in self.foes.iter_mut() {
            if ally.alive() && ally.powers.on("CRAB_RAGE") {
                add(&mut ally.powers, "STRENGTH", 6);
                ally.block += 99;
            }
            if ally.alive() && ally.powers.on("RAVENOUS") {
                let n = ally.powers["RAVENOUS"];
                add(&mut ally.powers, "STRENGTH", n);
                ally.stun();
                ally.mem.set_str("state", "STUNNED"); // (what follows it)
            }
        }
        if self.foes[i].mem.truthy("corpse") {
            let n = self.foes[i].max_hp;
            self.hurt_all(n);
        }
        if self.run.has("GREMLIN_HORN") {
            self.energy += 1;
            self.draw_cards(1);
        }
        if !self.foes.iter().any(|f| f.alive() && !f.minion) {
            for f in self.foes.iter_mut() {
                f.gone = true;
            }
            self.won = true;
        }
    }

    /// Damage on us; the HP we lost.
    pub(crate) fn take(&mut self, mut amount: i64, foe: Option<usize>, attack: bool) -> i64 {
        if amount <= 0 {
            return 0;
        }
        if self.pw.on("INTANGIBLE") {
            amount = amount.min(1);
        }
        let took = self.block.min(amount);
        self.block -= took;
        let mut rest = amount - took;
        if rest != 0 && self.osty > 0 && attack {
            let soak = self.osty.min(rest);
            self.osty -= soak;
            rest -= soak;
        }
        if let (true, Some(foe)) = (attack, foe) {
            let thorns = self.pw.val("THORNS") + self.temp.val("FLAME_BARRIER");
            if thorns != 0 {
                self.hurt(foe, thorns, false);
            }
        }
        if rest <= 0 {
            return 0;
        }
        if attack && self.run.has("TORII") && rest <= 5 {
            rest = 1;
        }
        if self.run.has("TUNGSTEN_ROD") {
            rest -= 1;
        }
        if rest <= 0 {
            return 0;
        }
        if self.pw.on("BUFFER") {
            self.pw["BUFFER"] -= 1;
            return 0;
        }
        self.lose_hp(rest, false)
    }

    /// HP lost, not damage (no Block, no Intangible; `from_card`: a card's own price, for Rupture); the HP lost.
    pub(crate) fn lose_hp(&mut self, n: i64, from_card: bool) -> i64 {
        if n <= 0 {
            return 0;
        }
        let n = n.min(self.run.hp);
        self.run.hp -= n;
        if from_card && self.pw.on("RUPTURE") {
            let r = self.pw["RUPTURE"];
            add(&mut self.pw, "STRENGTH", r);
        }
        if self.run.hp <= 0 {
            effects::on_death(self);
        }
        n
    }

    pub(crate) fn heal(&mut self, n: i64) {
        self.run.hp = self.run.max_hp.min(self.run.hp + n.max(0));
    }

    /// Block gained (none under No Block, twice under Shadowmeld), and what reacts to it.
    pub(crate) fn gain_block(&mut self, mut n: i64) {
        if n <= 0 || self.pw.on("NO_BLOCK") {
            return;
        }
        n *= if self.pw.on("SHADOWMELD") { 2 } else { 1 };
        self.block += n;
        effects::block_gained(self, n);
    }

    // ------------------------------------------------------------------ piles

    /// Draws `n` cards one at a time (the discard pile shuffled in when the draw pile runs out) until the hand is full;
    /// none under No Draw.
    pub(crate) fn draw_cards(&mut self, n: i64) {
        if self.no_draw {
            return;
        }
        for _ in 0..n {
            if self.hand.len() as i64 >= HAND_MAX {
                return;
            }
            self.refill();
            let Some(c) = self.draw.pop() else { return };
            let uid = c.uid;
            self.hand.push(c);
            add(&mut self.pw, "DRAWN_TURN", 1);
            effects::drawn(self, uid);
        }
    }

    /// An empty draw pile takes the discard pile, shuffled.
    pub(crate) fn refill(&mut self) {
        if self.draw.is_empty() && !self.discard.is_empty() {
            self.draw = std::mem::take(&mut self.discard);
            self.run.rng.shuffle(&mut self.draw);
        }
    }

    /// `add_card(c, where="hand")`: `where_` is "hand", "draw" (somewhere in it), "top" (of the draw pile) or "discard".
    pub(crate) fn add_card(&mut self, c: Card, where_: &str) {
        if where_ == "hand" && (self.hand.len() as i64) < HAND_MAX {
            self.hand.push(c);
        } else if where_ == "draw" {
            let at = self.run.rng.randrange1(self.draw.len() as i64 + 1) as usize;
            self.draw.insert(at, c);
        } else if where_ == "top" {
            self.draw.push(c);
        } else {
            self.discard.push(c);
        }
    }

    /// n new copies of a card (Shivs, statuses ...) into a pile (`add_new(key, n=1, where="hand", up=False)`).
    pub(crate) fn add_new(&mut self, key: &str, n: i64, where_: &str, up: bool) {
        let make = self.game.make;
        for _ in 0..n {
            self.add_card(make(key, up), where_);
        }
    }

    /// A card Exhausted, and what reacts to it.
    pub(crate) fn exhaust(&mut self, c: Card) {
        let seen = c.clone();
        self.exhausted.push(c);
        effects::exhausted(self, &seen);
    }

    // ------------------------------------------------------------------ orbs and stances

    /// An orb of `kind` channelled, the oldest evoked to make room when the slots are full (nothing without slots).
    pub fn channel(&mut self, kind: &str) {
        if self.orb_slots <= 0 {
            return;
        }
        if self.orbs.len() as i64 >= self.orb_slots {
            self.evoke(1, false);
        }
        self.orb_uid += 1;
        self.orbs.push(Orb { kind: kind.to_string(), dark: if kind == "DARK" { 6 + self.focus() } else { 0 }, uid: self.orb_uid });
    }

    /// `evoke(times=1, keep=False)`.
    pub(crate) fn evoke(&mut self, times: i64, keep: bool) {
        let Some(o) = self.orbs.first().cloned() else { return };
        for _ in 0..times {
            let amount = self.orb_evoke(&o);
            self.orb_effect(&o, amount, true);
        }
        if !keep && !self.orbs.is_empty() {
            self.orbs.remove(0);
        }
    }

    /// What an orb does for `amount`: Frost Block, Plasma energy, Lightning damage to a random enemy (to all with
    /// Electrodynamics), Dark (evoked only) to the enemy with the least HP.
    pub(crate) fn orb_effect(&mut self, o: &Orb, amount: i64, evoke: bool) {
        match o.kind.as_str() {
            "FROST" => self.gain_block(amount),
            "PLASMA" => self.energy += amount,
            "LIGHTNING" => {
                let targets = if self.pw.on("ELECTRODYNAMICS") {
                    self.alive()
                } else {
                    let alive = self.alive();
                    if alive.is_empty() {
                        vec![]
                    } else {
                        vec![*self.run.rng.choice(&alive)]
                    }
                };
                for f in targets {
                    self.hurt(f, amount, false);
                }
            }
            "DARK" if evoke => {
                let alive = self.alive();
                if let Some(low) = base::min_by_key(alive, |i| self.foes[*i].hp) {
                    self.hurt(low, amount, false);
                }
            }
            _ => {}
        }
    }

    /// Enters a stance ("EXIT" or empty: none): Calm's energy as it is left, Divinity's as it is entered.
    pub(crate) fn enter(&mut self, stance: &str) {
        let new = if stance == "EXIT" { "" } else { stance };
        if new == self.stance {
            return;
        }
        if self.stance == "CALM" {
            self.energy += 2 + self.run.has("VIOLET_LOTUS") as i64;
        }
        if new == "DIVINITY" {
            self.energy += 3;
        }
        self.stance = new.to_string();
        effects::stance_changed(self, new);
    }

    /// Mantra gained; at 10, Divinity.
    pub(crate) fn gain_mantra(&mut self, n: i64) {
        self.mantra += n;
        add(&mut self.pw, "MANTRA_GAINED", n);
        if self.mantra >= 10 {
            self.mantra -= 10;
            self.enter("DIVINITY");
        }
    }
}

//! Playing a fight: cards and potions, the turns of a round, the planner asked for each action, and its picks.

use std::collections::HashSet;

use serde_json::json;

use crate::base::{self, JsonExt};
use crate::fight::combat;
use crate::run::strategy;
use crate::sim::cards::{Card, ViewArgs};
use crate::sim::content::fool;
use crate::sim::effects::{self, Powers};
use crate::sim::engine::{Fight, Pile, MAX_ACTIONS, MAX_ROUNDS};
use crate::sim::monsters;

impl Fight {
    /// The enemy with this id, if it is alive.
    pub(crate) fn foe_named(&self, target: Option<&str>) -> Option<usize> {
        let target = target?;
        (0..self.foes.len()).find(|i| self.foes[*i].eid == target && self.foes[*i].alive())
    }

    /// Plays the card at `index` of the hand on the enemy `target` (an entity id; the enemy alive with the least HP when the card needs
    /// a target and that one is missing). False, and nothing done, if there is no such card or it cannot be played.
    pub fn play(&mut self, index: i64, target: Option<&str>) -> bool {
        if !(0 <= index && index < self.hand.len() as i64) {
            return false;
        }
        let index = index as usize;
        let seen = self.hand[index].clone();
        if !self.playable(&seen) {
            return false;
        }
        let cost = self.cost_of(&seen);
        let mut x = 0;
        if cost == -1 {
            x = self.energy + if self.run.has("CHEMICAL_X") { 2 } else { 0 };
            self.energy = 0;
        } else {
            self.energy -= cost;
        }
        if let Some(stars) = seen.star_cost().filter(|s| *s != 0) {
            self.stars -= stars;
            self.game_hook("stars", Some(&seen));
        }
        if self.pw.on("VOID_FREE") && cost >= 0 {
            self.pw["VOID_FREE"] -= 1;
        }
        if seen.r#type() == "Attack" && self.free_attack {
            self.free_attack = false;
        }
        let mut foe = self.foe_named(target);
        if seen.info().needs_target && foe.is_none() {
            foe = base::min_by_key(self.alive(), |i| self.foes[*i].hp);
        }
        if let Some(foe) = foe {
            self.facing = Some(self.foes[foe].eid.clone());
        }
        let mut c = match self.hand.get(index) {
            Some(h) if h.uid == seen.uid => self.hand.remove(index),
            _ => self.take_from(Pile::Hand, seen.uid).unwrap_or(seen),
        };
        self.turn_cards.push(c.name());
        if self.bound.contains(&c.uid) {
            self.pw.insert("BOUND_PLAYED".to_string(), 1);
        }
        let ctype = c.r#type().to_string();
        let mut times = 1;
        if ctype == "Attack" && self.double_next != 0 {
            self.double_next -= 1;
            times = 2;
        } else if ctype == "Skill" && self.burst != 0 {
            self.burst -= 1;
            times = 2;
        }
        if self.pw.on("DUPLICATION") {
            self.pw["DUPLICATION"] -= 1;
            times += 1;
        }
        if self.pw.val("ECHO_FORM") > self.turn_cards.len() as i64 - 1 {
            times += 1;
        }
        if ctype == "Power" && self.pw.on("AMPLIFY") {
            self.pw["AMPLIFY"] -= 1;
            times += 1;
        }
        times += c.info().replay + fool::encore(self, &c);
        for _ in 0..times {
            if self.won || self.lost {
                break;
            }
            let at = match foe {
                Some(i) if !self.foes[i].alive() => self.alive().first().copied(),
                other => other,
            };
            effects::resolve(self, &mut c, at, x);
        }
        self.attacks_turn += (ctype == "Attack") as i64;
        self.skills_turn += (ctype == "Skill") as i64;
        self.last_type = ctype;
        effects::played(self, &c);
        // Beat of Death (the Corrupt Heart): each card played hurts us
        let beat: i64 = self.alive().iter().map(|&i| self.foes[i].powers.get("BEAT_OF_DEATH").copied().unwrap_or(0)).sum();
        if beat > 0 {
            self.take(beat, None, false);
        }
        let uid = c.uid;
        self.put_away(c);
        fool::put_back(self, uid);
        true
    }

    /// A played card goes where it goes: a Power nowhere, Tantrum into the draw pile, an Exhaust card (or a Skill under
    /// Corruption) Exhausted, the rest discarded.
    pub(crate) fn put_away(&mut self, c: Card) {
        if c.r#type() == "Power" {
            return;
        }
        if effects::BACK_TO_DRAW.contains(&c.key()) {
            self.add_card(c, "draw");
        } else if c.has("Exhaust") || (c.r#type() == "Skill" && self.pw.on("CORRUPTION")) {
            self.exhaust(c);
        } else {
            self.discard.push(c);
        }
    }

    /// Drinks the potion in `slot` on `target`; false if there is none or it is not drunk in a fight.
    pub(crate) fn use_potion(&mut self, slot: i64, target: Option<&str>) -> bool {
        let Some(pot) = self.run.potion_at(slot).cloned() else { return false };
        if !effects::potion_usable(self, &pot) {
            return false;
        }
        let foe = self.foe_named(target).or_else(|| self.alive().first().copied());
        self.run.drop_potion(slot);
        self.run.log_add("potions", 1);
        effects::drink(self, &pot, foe);
        if self.run.has("TOY_ORNITHOPTER") {
            self.heal(5);
        }
        true
    }

    // ------------------------------------------------------------------ the fight

    /// The fight starts: the game's and the relics' start-of-fight rules and each enemy's, then every enemy picks its first move.
    pub fn start(&mut self) {
        effects::fight_start(self);
        let mut i = 0;
        while i < self.foes.len() {
            monsters::choose(self, i);
            i += 1;
        }
    }

    /// `game_hook(what, card=None)`.
    pub(crate) fn game_hook(&mut self, what: &str, card: Option<&Card>) {
        if let Some(hook) = self.game.ON {
            hook(self, what, card);
        }
    }

    /// Our turn starts: Block goes (unless kept), energy, start-of-turn powers and relics, then the draw.
    pub fn player_turn_start(&mut self) {
        self.round += 1;
        for f in self.foes.iter_mut() {
            f.mem.ints.remove("shell");
            f.mem.ints.remove("skittish");
        }
        self.turn_cards = Vec::new();
        self.attacks_turn = 0;
        self.skills_turn = 0;
        self.pw.shift_remove("DISCARDED_TURN");
        self.no_draw = false;
        if self.round > 1 && !self.pw.on("BARRICADE") && self.pw.shift_remove("KEEP_BLOCK").unwrap_or(0) == 0 {
            self.block = if self.run.has("CALIPERS") { (self.block - 15).max(0) } else { 0 };
        }
        if self.stance == "DIVINITY" {
            self.enter("");
        }
        self.energy = (self.run.energy - self.pw.val("ENERGY_DOWN")).max(0) + self.pw.shift_remove("ENERGY_NEXT_TURN").unwrap_or(0);
        effects::turn_start(self);
        let mut draw = 5 + self.pw.shift_remove("DRAW_CARDS_NEXT_TURN").unwrap_or(0);
        draw += effects::extra_draw(self);
        draw -= self.pw.shift_remove("DRAW_REDUCTION").unwrap_or(0);
        let held = self.hand.len();
        self.draw_cards(draw.max(0));
        self.pw.shift_remove("BOUND_PLAYED");
        let chains = self.pw.val("CHAINS_OF_BINDING").max(0) as usize;
        self.bound = self.hand.iter().skip(held).take(chains).map(|c| c.uid).collect();
        effects::after_draw(self);
    }

    /// Our turn ends: end-of-turn powers, orbs and statuses in the hand, then the hand is discarded (Retain, Well-Laid Plans
    /// and Runic Pyramid keep cards; Ethereal ones are Exhausted) and this turn's Strength, Dexterity and Focus go.
    pub fn player_turn_end(&mut self) {
        effects::turn_end(self);
        let keep_all = self.pw.shift_remove("KEEP_HAND").unwrap_or(0) != 0 || self.run.has("RUNIC_PYRAMID");
        let mut planned: Vec<&Card> = self.hand.iter().filter(|c| !matches!(c.r#type(), "Status" | "Curse") && !c.has("Retain")).collect();
        base::sort_by_key(&mut planned, |c| -c.cost());
        let kept: HashSet<u64> = planned.iter().take(self.pw.val("WELL_LAID_PLANS").max(0) as usize).map(|c| c.uid).collect();
        let hexed = self.foes.iter().any(|x| x.alive() && x.powers.on("HEX")); // (the Spectral Knight: all our cards are Ethereal)
        let hand: Vec<u64> = self.hand.iter().map(|c| c.uid).collect();
        for uid in hand {
            let Some(c) = self.hand.iter_mut().find(|c| c.uid == uid) else { continue };
            let ethereal = hexed || c.has("Ethereal");
            if c.has("Retain") || kept.contains(&uid) || keep_all && !matches!(c.r#type(), "Status" | "Curse") && !ethereal {
                c.retained += 1;
                effects::retained(self, uid);
                continue;
            }
            let Some(c) = self.take_from(Pile::Hand, uid) else { continue };
            if ethereal {
                self.exhaust(c);
            } else {
                self.discard.push(c);
            }
        }
        for k in ["STRENGTH", "DEXTERITY", "FOCUS", "FLAME_BARRIER"] {
            self.temp.shift_remove(k);
        }
        for k in ["RAGE", "ENTANGLED"] {
            self.pw.shift_remove(k);
        }
        self.free_attack = false;
        for c in self.hand.iter_mut().chain(&mut self.draw).chain(&mut self.discard) {
            c.cost_turn = None;
        }
    }

    /// The enemies' turn: each in order loses its Block, takes its Poison and makes its move; then the round ends.
    pub fn enemies_turn(&mut self) {
        for i in 0..self.foes.len() {
            if self.won || self.lost {
                return;
            }
            if !self.foes[i].alive() {
                continue;
            }
            let f = &mut self.foes[i];
            if !(f.powers.on("BARRICADE") || f.powers.on("BURROWED")) {
                f.block = 0;
            }
            if f.powers.on("POISON") {
                let dose = f.powers["POISON"];
                f.powers["POISON"] = dose - 1;
                let n = if f.powers.on("INTANGIBLE") { 1 } else { dose };
                self.hurt(i, n, false);
                if !self.foes[i].alive() {
                    continue;
                }
            }
            let f = &mut self.foes[i];
            let m = f.r#move();
            f.history.push(f.move_name.clone());
            if m.kind == "Escape" || m.fx.iter().any(|fx| fx.word == "escape") {
                f.gone = true;
                if !self.foes.iter().any(|x| x.alive() && !x.minion) {
                    self.escaped = true;
                    self.won = true;
                }
                continue;
            }
            effects::foe_acts(self, i, &m);
            let f = &self.foes[i];
            if f.powers.on("DOOM") && f.alive() && f.powers["DOOM"] >= f.hp {
                self.kill(i);
            }
        }
        self.end_of_round();
    }

    /// The round ends: Strength lost for a turn comes back, debuffs tick down (ours, then each enemy's), the game's
    /// round-end rule, then each enemy picks its next move.
    pub(crate) fn end_of_round(&mut self) {
        for f in self.foes.iter_mut() {
            // Strength lost "this turn" (Piercing Wail, Shifting) is back once the enemies have acted
            let back = f.mem.pop("str_back", 0);
            *f.powers.entry("STRENGTH".to_string()).or_insert(0) += back;
        }
        for k in ["WEAK", "VULNERABLE", "FRAIL", "INTANGIBLE"] {
            if self.pw.on(k) && !self.fresh.contains(k) {
                self.pw[k] -= 1;
            }
        }
        if self.pw.on("REGEN") {
            let n = self.pw["REGEN"];
            self.heal(n);
            self.pw["REGEN"] -= 1;
        }
        let mut i = 0;
        while i < self.foes.len() {
            if self.foes[i].alive() {
                let f = &mut self.foes[i];
                for k in ["WEAK", "VULNERABLE", "INTANGIBLE"] {
                    if f.powers.on(k) {
                        f.powers[k] -= 1;
                    }
                }
                effects::foe_round_end(self, i);
            }
            i += 1;
        }
        (self.game.ROUND_END)(self);
        self.fresh.clear();
        let mut i = 0;
        while i < self.foes.len() {
            if self.foes[i].alive() {
                monsters::choose(self, i);
            }
            i += 1;
        }
    }

    /// Each foe's damage a turn so far and its blows, as the bot keeps them (`_threat`, `_blow`; a blow as it is outside Wrath).
    pub(crate) fn note_threat(&mut self) {
        for i in 0..self.foes.len() {
            if self.foes[i].alive() {
                let m = self.foes[i].r#move();
                let hit = if m.dmg != 0 && m.kind.is_empty() { self.foe_hit(i, effects::move_damage(self, i, &m)) * effects::move_hits(self, i, &m) } else { 0 };
                let wrath = self.stance == "WRATH";
                let seen = self.threat.entry(self.foes[i].eid.clone()).or_insert((0, 0, 0.0, 0));
                seen.0 += hit;
                seen.1 += 1;
                if hit != 0 {
                    seen.2 += hit as f64 / if wrath { 2.0 } else { 1.0 };
                    seen.3 += 1;
                }
            }
        }
    }

    /// Ask the planner for one action at a time until it ends the turn.
    pub(crate) fn bot_turn(&mut self) {
        for _ in 0..MAX_ACTIONS {
            if self.won || self.lost || self.pw.shift_remove("TURN_OVER").unwrap_or(0) != 0 {
                return;
            }
            let mut acted = false;
            for (action, params) in combat::actions(&self.state()) {
                if action == "end_turn" {
                    self.digest.push("E".to_string());
                    return;
                }
                if action == "play_card" && self.play(params["card_index"].int_or(-1), params["target"].as_str()) {
                    self.digest.push(format!("P{}{}", base::str_of(&params["card_index"]), params["target"].s()));
                    acted = true;
                    break;
                }
                if action == "use_potion" && self.use_potion(params["slot"].int_or(-1), params["target"].as_str()) {
                    self.digest.push(format!("Q{}", base::str_of(&params["slot"])));
                    acted = true;
                    break;
                }
            }
            if !acted {
                return;
            }
        }
    }

    /// Play the fight out. True if it was won (or escaped from).
    pub fn run_fight(&mut self) -> bool {
        self.start();
        'fight: while !(self.won || self.lost) {
            if self.round >= MAX_ROUNDS {
                self.lost = true;
                break;
            }
            let steps: [fn(&mut Fight); 4] = [Fight::player_turn_start, Fight::note_threat, Fight::bot_turn, Fight::player_turn_end];
            for step in steps {
                step(self);
                if self.won || self.lost {
                    continue 'fight;
                }
            }
            if self.pw.shift_remove("EXTRA_TURN").unwrap_or(0) == 0 {
                self.enemies_turn();
            }
        }
        self.won && !self.lost
    }

    /// Cards from the hand for a card's "choose a card" (the bot's hand_select handler orders them): clones of
    /// the cards picked, out of `cards` (default: the whole hand).
    pub(crate) fn hand_pick(&mut self, prompt: &str, n: i64, cards: Option<&[Card]>) -> Vec<Card> {
        let pool: Vec<Card> = match cards {
            Some(cards) => cards.to_vec(),
            None => self.hand.clone(),
        };
        if pool.is_empty() || n <= 0 {
            return vec![];
        }
        let mut state = self.state();
        state["state_type"] = json!("hand_select");
        state["_fight"] = json!(self.kind);
        state["hand_select"] = json!({"prompt": prompt, "cards": pool.iter().enumerate().map(|(i, c)| c.view(ViewArgs { index: Some(i as i64), ..Default::default() })).collect::<Vec<_>>(),
                                      "can_confirm": false, "mode": "simple_select"});
        let mut order: Vec<i64> = Vec::new();
        for (a, p) in strategy::hand_select(&state, &mut self.run.mem) {
            if let (true, Some(i)) = (a == "combat_select_card", p["card_index"].as_i64()) {
                if 0 <= i && i < pool.len() as i64 && !order.contains(&i) {
                    order.push(i);
                }
            }
        }
        order.into_iter().take(n as usize).map(|i| pool[i as usize].clone()).collect()
    }

    /// Cards from a pile for a "choose" screen (Headbutt, Exhume, Seek): the bot's card_select handler orders them.
    /// Clones of the cards picked (`pile_pick(prompt, pool, n=1)`).
    pub(crate) fn pile_pick(&mut self, prompt: &str, pool: &[Card], n: i64) -> Vec<Card> {
        if pool.is_empty() {
            return vec![];
        }
        let state = json!({"state_type": "card_select", "run": self.run.r#where(), "player": {"hp": self.run.hp, "max_hp": self.run.max_hp},
                           "card_select": {"screen_type": "choose", "prompt": prompt,
                                           "cards": pool.iter().enumerate().map(|(i, c)| c.view(ViewArgs { index: Some(i as i64), ..Default::default() })).collect::<Vec<_>>()}});
        let mem = &mut self.run.mem;
        mem.select_key = String::new();
        let order: Vec<i64> = strategy::card_select(&state, mem).into_iter().filter(|(a, _)| a == "select_card").filter_map(|(_, p)| p["index"].as_i64()).collect();
        order.into_iter().take(n.max(0) as usize).filter(|i| 0 <= *i && *i < pool.len() as i64).map(|i| pool[i as usize].clone()).collect()
    }
}

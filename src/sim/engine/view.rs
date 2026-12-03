//! What the bot sees of a fight: the state it is shown (the mod's shape), cards' live numbers, what can be played.

use indexmap::IndexMap;
use serde_json::{json, Map, Value};

use crate::base::JsonExt;
use crate::sim::cards::{Card, ViewArgs};
use crate::sim::content::fool;
use crate::sim::effects::{self, Powers};
use crate::sim::engine::{Fight, Orb, INTERNAL, ORB_BASE};

impl Fight {
    /// The damage a hit and the Block the card shows now (None where it has none).
    pub(crate) fn live(&self, c: &Card) -> (Option<i64>, Option<i64>) {
        let i = c.info();
        let base = effects::base_damage(self, c);
        let dmg = match base {
            Some(base) if c.r#type() == "Attack" => Some(self.attack_value(base, None, i.osty_attack, false)),
            _ => None,
        };
        let blk = if i.block != 0 && i.melody_block == 0 { Some(self.block_value(i.block + c.bonus + self.pw.val("STRETCH"))) } else { None };
        (dmg, blk)
    }

    /// Whether the card can be played now: its cost and its own rule, and what limits play (Entangled, Velvet Choker, Normality,
    /// Chains of Binding ...).
    pub fn playable(&self, c: &Card) -> bool {
        let cost = self.cost_of(c);
        if cost == -2
            || !effects::can_play(self, c)
            || self.pw.on("ENTANGLED") && c.r#type() == "Attack"
            || self.pw.on("SMOGGY") && c.r#type() == "Skill" && self.skills_turn != 0
            || self.limit_left() == Some(0)
            || c.star_cost().is_some_and(|s| s > self.stars)
            || self.bound.contains(&c.uid) && self.pw.on("BOUND_PLAYED")
        {
            return false;
        }
        cost < 0 || cost <= self.energy
    }

    /// Cards that can still be played this turn under a limit on plays (Velvet Choker, Normality, Ringing, Sloth); None
    /// without one.
    pub(crate) fn limit_left(&self) -> Option<i64> {
        let caps = [if self.run.has("VELVET_CHOKER") { 6 } else { 0 }, if self.hand.iter().any(|h| h.key() == "NORMALITY") { 3 } else { 0 }, if self.pw.on("RINGING") { 1 } else { 0 }, if self.pw.on("SLOTH") { 3 } else { 0 }];
        let least = caps.iter().filter(|n| **n != 0).min()?;
        Some((least - self.turn_cards.len() as i64).max(0))
    }

    /// What the card costs to play now: nothing under Corruption, a free Attack or Void Form, the Fool's own costs, plus
    /// Surcharge and Tangled.
    pub(crate) fn cost_of(&self, c: &Card) -> i64 {
        let cost = c.cost();
        if cost < 0 {
            return cost;
        }
        if c.r#type() == "Skill" && self.pw.on("CORRUPTION") || c.r#type() == "Attack" && self.free_attack || self.pw.on("VOID_FREE") {
            return 0;
        }
        let cost = if fool::playing(self) { fool::cost(self, c, cost) } else { cost };
        cost + self.pw.val("SURCHARGE") + if c.r#type() == "Attack" && self.pw.on("TANGLED") { 1 } else { 0 }
    }

    /// The fight as the mod shows it to the bot: player, hand, piles and enemies, and the bot's own `_` keys (its threat
    /// record, the cards played this turn).
    pub fn state(&self) -> Value {
        let mut hand = Vec::with_capacity(self.hand.len());
        for (n, c) in self.hand.iter().enumerate() {
            let (dmg, blk) = self.live(c);
            let mut view = c.view(ViewArgs { index: Some(n as i64), damage: dmg, block: blk, playable: self.playable(c) });
            let cost = self.cost_of(c);
            view["cost"] = json!(if cost == -1 { "X".to_string() } else { cost.max(0).to_string() });
            if !view["can_play"].truthy() && self.game.SHORT_REASON && cost > self.energy && effects::can_play(self, c) {
                view["unplayable_reason"] = json!("EnergyCostTooHigh");
            }
            hand.push(view);
        }
        let mut shown: IndexMap<&str, i64> = self.pw.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        for (k, v) in self.temp_view() {
            shown.insert(k, v);
        }
        let mut status: Vec<Value> = shown.iter().filter(|(k, v)| **v != 0 && !INTERNAL.contains(k) && !k.starts_with('_')).map(|(k, v)| json!({"id": format!("{k}_POWER"), "amount": v, "description": ""})).collect();
        if self.mantra != 0 {
            status.push(json!({"id": "MANTRA_POWER", "amount": self.mantra, "description": ""}));
            // (the game shows Mantra as a power)
        }
        let mut player = json!({
            "character": self.run.title, "hp": self.run.hp, "max_hp": self.run.max_hp, "block": self.block, "energy": self.energy,
            "max_energy": self.run.energy, "stars": self.stars, "gold": self.run.gold, "status": status, "hand": hand,
            "draw_pile": self.draw.iter().map(|c| c.view(ViewArgs::default())).collect::<Vec<_>>(),
            "discard_pile": self.discard.iter().map(|c| c.view(ViewArgs::default())).collect::<Vec<_>>(),
            "draw_pile_count": self.draw.len(), "discard_pile_count": self.discard.len(), "exhaust_pile_count": self.exhausted.len(),
            "potions": self.run.potion_views(), "max_potion_slots": self.run.potion_slots(), "relics": self.run.relic_views(),
            "orbs": self.orbs.iter().map(|o| json!({"id": o.kind, "passive_val": self.orb_passive(o), "evoke_val": self.orb_evoke(o)})).collect::<Vec<_>>(),
            "orb_slots": self.orb_slots, "stance": if self.stance.is_empty() { "Neutral" } else { self.stance.as_str() },
        });
        if self.osty >= 0 {
            player["pets"] = json!([{"name": "Osty", "hp": self.osty, "alive": self.osty > 0}]);
        }
        let enemies: Vec<Value> = (0..self.foes.len()).filter(|i| !self.foes[*i].gone).map(|i| self.foe_view(i)).collect();
        let threat: Map<String, Value> = self.threat.iter().map(|(k, (total, rounds, _b, _n))| (k.clone(), json!(*total as f64 / *rounds as f64))).collect();
        let blow: Map<String, Value> = self.threat.iter().filter(|(_, (_t, _r, _b, attacks))| *attacks != 0).map(|(k, (_t, rounds, blows, attacks))| (k.clone(), json!([blows / *attacks as f64, *attacks as f64 / *rounds as f64]))).collect();
        let mut costs = Map::new();
        for c in &self.run.deck {
            costs.insert(c.name(), json!(c.cost().max(0)));
        }
        let mut state = json!({
            "state_type": self.kind, "run": self.run.r#where(), "player": player,
            "battle": {"round": self.round, "turn": "player", "is_play_phase": true, "enemies": enemies},
            "_plays_this_turn": self.turn_cards.len(), "_played_names": self.turn_cards, "_dislodged": false, "_facing": self.facing,
            "_revive_pending": false, "_threat": if self.kind == "monster" { Value::Object(threat) } else { json!({}) }, "_blow": blow, "_costs": costs,
        });
        if fool::playing(self) {
            let mut player = state["player"].take();
            fool::view(self, &mut player, &mut state);
            state["player"] = player;
        }
        state
    }

    /// Strength, Dexterity and Focus with this turn's part, as the state shows them.
    pub(crate) fn temp_view(&self) -> Vec<(&str, i64)> {
        self.temp.iter().filter(|(k, _)| matches!(k.as_str(), "STRENGTH" | "DEXTERITY" | "FOCUS")).map(|(k, v)| (k.as_str(), self.pw.val(k) + v)).collect()
    }

    /// The enemy at `i` as the mod shows it: HP, Block, powers and intents.
    pub(crate) fn foe_view(&self, i: usize) -> Value {
        let f = &self.foes[i];
        // (a move the table lacks shows its first move, as `Foe::move` makes; a table with no moves shows one that does nothing)
        let m = f.spec.moves.get(&f.move_name).or_else(|| f.spec.moves.first().map(|(_, m)| m)).cloned().unwrap_or_default();
        let mut intents: Vec<Value> = Vec::new();
        if self.run.has("RUNIC_DOME") || !m.kind.is_empty() {
            intents.push(json!({"type": if self.run.has("RUNIC_DOME") { "Unknown" } else { m.kind.as_str() }, "label": ""}));
        } else {
            if m.dmg != 0 {
                let (d, hits) = (self.foe_hit(i, effects::move_damage(self, i, &m)), effects::move_hits(self, i, &m));
                intents.push(json!({"type": "Attack", "label": if hits > 1 { format!("{d}x{hits}") } else { d.to_string() }}));
            }
            let has = |words: &[&str]| m.fx.iter().any(|fx| words.contains(&fx.word.as_str()));
            for (kind, shown) in [("Debuff", has(effects::DEBUFF_FX)), ("Buff", has(effects::BUFF_FX)), ("Defend", m.block != 0 && m.dmg == 0)] {
                if shown {
                    intents.push(json!({"type": kind, "label": ""}));
                }
            }
            if intents.is_empty() {
                intents.push(json!({"type": "Unknown", "label": ""}));
            }
        }
        let mut status: Vec<Value> = f.powers.iter().filter(|(_, v)| **v != 0).map(|(k, v)| json!({"id": format!("{k}_POWER"), "amount": v, "description": ""})).collect();
        if ["SLIME_BOSS", "ACID_SLIME_L", "SPIKE_SLIME_L"].contains(&f.key.as_str()) && !f.mem.truthy("splitting") && crate::fight::battle::SPLITS.get() {
            status.push(json!({"id": "SPLIT_POWER", "amount": -1, "description": ""}));
        }
        if f.key == "THE_GUARDIAN" && !f.mem.truthy("defensive") && crate::fight::battle::MODE_SHIFTS.get() {
            status.push(json!({"id": "MODE_SHIFT_POWER", "amount": f.mem.get("shift", 30) - f.mem.get("taken", 0), "description": ""}));
        }
        json!({"entity_id": f.eid, "name": f.name, "hp": if f.half_dead { 0 } else { f.hp }, "max_hp": f.max_hp, "block": f.block,
               "status": status, "intents": intents})
    }

    /// An orb's passive amount now (Focus added, except to Plasma).
    pub fn orb_passive(&self, o: &Orb) -> i64 {
        let base = ORB_BASE(&o.kind).unwrap_or((0, 0)).0;
        if o.kind == "PLASMA" {
            base
        } else {
            (base + self.focus()).max(0)
        }
    }

    /// An orb's evoke amount now (a Dark orb's: what it has stored).
    pub(crate) fn orb_evoke(&self, o: &Orb) -> i64 {
        let base = ORB_BASE(&o.kind).unwrap_or((0, 0)).1;
        if o.kind == "DARK" {
            o.dark
        } else if o.kind == "PLASMA" {
            base
        } else {
            (base + self.focus()).max(0)
        }
    }
}

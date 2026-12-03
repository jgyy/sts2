//! What the bot keeps track of through a fight, beyond what the game shows (its turns so far, each enemy's damage, the deck
//! as the fight began), handed to the combat planner with the state.

use std::collections::BTreeSet;

use indexmap::IndexMap;
use serde_json::{json, Map, Value};

use super::{Bot, TurnKey, LOG, MAX_PLAYS_PER_TURN, NOT_OURS};
use crate::base::{self, JsonExt};
use crate::cards;
use crate::fight::combat;
use crate::games::sts1::stance;
use crate::logging::Level;
use crate::run::strategy;
use crate::Action;

impl Bot {
    /// What to do on our turn in a fight (nothing while the fight starts or ends, on the enemies' turn, or while a card just
    /// played still shows in the hand).
    pub fn _combat(&mut self, state: &Value) -> Vec<Action> {
        let (battle, player) = (&state["battle"], &state["player"]);
        if !battle.truthy() || !(player.truthy() && player.has("hand")) {
            return vec![]; // combat is starting or just ended
        }
        if battle["turn"] != "player" || !battle["is_play_phase"].truthy() {
            return vec![];
        }
        self._fight_kind = base::str_of(&state["state_type"]);
        self._note_deck(state);
        let at = strategy::_where(state);
        let key: TurnKey = (at, battle["round"].clone());
        let stuck: BTreeSet<String> = battle["enemies"].list().iter().filter(|e| e["hp"].int() > 0 && combat::power_amount(e, "IMPALED") > 0).map(|e| base::str_of(&e["entity_id"])).collect();
        self._dislodged = Some(&key) == self._turn_key.as_ref() && (self._dislodged || self._stuck.difference(&stuck).next().is_some());
        self._stuck = stuck;
        if Some(&key) != self._turn_key.as_ref() {
            // (What each turn of the fight came to: the Knowledge Demon's offers are judged by it, see afflictions.rs.)
            if Some(at) == self._turn_key.as_ref().map(|k| k.0) {
                self._turns.push((self._turn_cards, self._turn_energy));
            } else {
                self._turns = Vec::new();
            }
            (self._turn_key, self._turn_plays, self._turn_cards, self._turn_names) = (Some(key.clone()), 0, 0, Vec::new());
            // Each enemy's damage over the fight: one intent says little, the average says who is doing the damage.
            if Some(at) != self._threat_fight {
                (self._threat_fight, self._threat) = (Some(at), IndexMap::new());
            }
            let calm = stance::TAKEN.get(stance::read(&player["stance"])).copied().unwrap_or(1.0); // (the first game's intents show Wrath's doubling)
            for e in battle["enemies"].list() {
                let seen = self._threat.entry(base::str_of(&e["entity_id"])).or_insert((0, 0, 0.0, 0));
                let hit: i64 = e["intents"].list().iter().map(combat::intent_damage).sum();
                seen.0 += hit;
                seen.1 += 1;
                if hit != 0 {
                    // its blows, as they would be outside Wrath (what ending a turn in Wrath risks)
                    (seen.2, seen.3) = (seen.2 + hit as f64 / calm, seen.3 + 1);
                }
            }
        }
        self._turn_energy = player["energy"].int();
        if Some(at) != self._facing_fight {
            (self._facing_fight, self._facing) = (Some(at), Value::Null); // a new fight
        }
        if self._turn_plays >= MAX_PLAYS_PER_TURN {
            return vec![("end_turn".to_string(), json!({}))];
        }
        // A card just played lingers in the hand: sending it again (and again) left the game hanging at the end of turn.
        if !self._played_from.is_null() && Bot::_hand_sig(state) == self._played_from && self.clock() - self._played_at < 2.0 {
            return vec![];
        }
        // An enemy that revives stronger (Adaptable) leaves the field for the rest of the turn it is beaten in: it is coming back.
        let standing: Vec<&Value> = battle["enemies"].list().iter().filter(|e| e["hp"].int() > 0).collect();
        if !standing.is_empty() {
            self._revive_fight = if standing.iter().any(|e| combat::power_amount(e, "ADAPTABLE") != 0) { Some(at) } else { None };
        }
        let revive = standing.is_empty() && self._revive_fight == Some(at);
        let threat: Map<String, Value> = self._threat.iter().map(|(k, (total, rounds, _b, _n))| (k.clone(), json!(*total as f64 / *rounds as f64))).collect();
        // (its blow, how often it attacks)
        let blow: Map<String, Value> = self._threat.iter().filter(|(_, t)| t.3 != 0).map(|(k, (_t, rounds, blows, attacks))| (k.clone(), json!([*blows / *attacks as f64, *attacks as f64 / *rounds as f64]))).collect();
        let mut costs = Map::new(); // (as the fight began: Void Form hides them)
        for c in &self.mem.deck {
            costs.insert(base::str_of(&c["name"]), json!(cards::_cost(&c["cost"])));
        }
        let mut fight_state = state.clone();
        fight_state["_plays_this_turn"] = json!(self._turn_cards);
        fight_state["_played_names"] = json!(self._turn_names);
        fight_state["_dislodged"] = json!(self._dislodged);
        fight_state["_facing"] = self._facing.clone();
        fight_state["_revive_pending"] = json!(revive);
        fight_state["_threat"] = Value::Object(threat);
        fight_state["_blow"] = Value::Object(blow);
        fight_state["_costs"] = Value::Object(costs);
        let wanted = combat::actions(&fight_state);
        self._fight_state = Some(fight_state);
        // Drawn cards (or Reboot's new hand) show up a moment late: look once more before ending a turn with energy left.
        let ending = wanted.first().is_some_and(|w| w.0 == "end_turn");
        if ending && self._turn_plays != 0 && player["energy"].int() > 0 {
            let check = (key, self._turn_plays, player["hand"].list().iter().map(|c| base::str_of(&c["name"])).collect::<Vec<String>>());
            if Some(&check) != self._end_check.as_ref() {
                self._end_check = Some(check);
                return vec![];
            }
        }
        if ending && LOG.enabled(Level::Debug) {
            if let Some(expect) = combat::expected_end_loss(state) {
                crate::log_debug!(LOG, "ending r{} on {} HP, expecting to lose {}", base::str_of(&battle["round"]), base::str_of(&player["hp"]), expect);
            }
        }
        wanted
    }

    /// The hand and what we have to spend: unchanged until a played card has left it.
    pub(super) fn _hand_sig(state: &Value) -> Value {
        let player = &state["player"];
        let hand: Vec<Value> = player["hand"].list().iter().map(|c| json!([c["index"], c["name"]])).collect();
        json!([state["battle"]["round"], hand, player["energy"], player["stars"]])
    }

    /// Remember the deck as a fight begins: later the piles also hold what the fight added (Wounds, Shivs, Souls).
    fn _note_deck(&mut self, state: &Value) {
        let (player, battle) = (&state["player"], &state["battle"]);
        let fresh = battle["round"].int() == 1 && player["discard_pile_count"].int() == 0 && player["exhaust_pile_count"].int() == 0;
        if fresh && player["max_energy"].int() > 0 {
            self.mem.max_energy = player["max_energy"].int();
        }
        if !fresh {
            if self.mem.deck_size <= 0 {
                self.mem.deck_size = player["hand"].list().len() as i64 + player["draw_pile_count"].int();
            }
            return;
        }
        let keep = ["id", "name", "type", "cost", "star_cost", "description", "rarity", "is_upgraded"];
        let pile = &player["draw_pile"];
        let whole = pile.is_array() && pile.list().len() as i64 == player["draw_pile_count"].int();
        let cards: Vec<Value> = player["hand"].list().iter().chain(if whole { pile.list() } else { &[] }).map(|c| Value::Object(keep.iter().filter(|k| !c[**k].is_null()).map(|k| (k.to_string(), c[*k].clone())).collect())).collect();
        if whole {
            self.mem.deck = cards.into_iter().filter(|c| base::str_of(&c["type"]) != "Status" && !NOT_OURS.contains(&base::str_of(&c["name"]).as_str())).collect();
            self.mem.deck_size = self.mem.deck.len() as i64;
        } else {
            // a mod that does not show the piles: the count has to do
            self.mem.deck_size = cards.len() as i64 + player["draw_pile_count"].int();
        }
    }

    /// Log the text of each power, odd card, keyword and potion the first time it is met (to notice what the planner lacks).
    pub(super) fn _note_powers(&mut self, state: &Value) {
        let seen_powers = &mut self._seen_powers;
        let mut once = |seen: String, message: &dyn Fn() -> String| {
            if !seen_powers.contains(&seen) {
                seen_powers.insert(seen);
                crate::log_info!(LOG, "{}", message());
            }
        };
        let s = base::str_of;
        let player = &state["player"];
        for c in std::iter::once(player).chain(state["battle"]["enemies"].list()) {
            for p in c["status"].list() {
                let on = c["name"].or(&c["character"]);
                once(s(&p["id"]), &|| format!("power {} (on {}): {}", s(&p["id"]), if on.truthy() { s(on) } else { "player".to_string() }, s(&p["description"])));
            }
        }
        for c in player["hand"].list() {
            if ["Status", "Curse"].contains(&s(&c["type"]).as_str()) {
                once(format!("card:{}", s(&c["name"])), &|| format!("card {} ({}, cost {}): {}", s(&c["name"]), s(&c["type"]), s(&c["cost"]), s(&c["description"])));
            }
            for k in c["keywords"].list() {
                once(format!("kw:{}", s(&k["name"])), &|| format!("keyword {} (on {}): {}", s(&k["name"]), s(&c["name"]), s(&k["description"])));
            }
        }
        for p in player["potions"].list() {
            // (the mod's wiki has no potions)
            once(format!("potion:{}", s(&p["name"])), &|| format!("potion {} ({}): {}", s(&p["name"]), s(&p["target_type"]), s(&p["description"])));
        }
    }
}

//! Out-of-combat decisions (strategy.rs): the helpers its tests share; the tests by subject in test_strategy/.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;

use indexmap::IndexMap;
use serde_json::{json, Value};
use sts2bot::base::Random;
use sts2bot::cards::{deck_value, upgrade_gain};
use sts2bot::fight::{combat, handpick};
use sts2bot::learn;
use sts2bot::logging;
use sts2bot::run::events::{self, EventOptionValueArgs};
use sts2bot::run::strategy::{self, Memory};
use sts2bot::run::{crowd, decks};
use sts2bot::Action;

use crate::support::fake_game::{card, with};
use crate::support::helpers::{approx, combat_state, enemy, DEFEND, STRIKE};

mod hand;
mod menu;
mod ratings;
mod rewards;
mod route;
mod shops;

/// A card as the deck lists it. (the original's `**kw`: `with`.)
fn c(cid: &str, name: &str, ctype: &str, cost: i64, text: &str) -> Value {
    json!({"id": cid, "name": name, "type": ctype, "cost": cost, "description": text})
}

fn IRON_STRIKE() -> Value {
    c("STRIKE_IRONCLAD", "Strike", "Attack", 1, "Deal 6 damage.")
}
fn IRON_DEFEND() -> Value {
    c("DEFEND_IRONCLAD", "Defend", "Skill", 1, "Gain 5 Block.")
}
const STAR: &str = "[star_icon.png]";

fn node(col: i64, row: i64, kind: &str, children: &[(i64, i64)]) -> Value {
    json!({"col": col, "row": row, "type": kind, "children": children.iter().map(|(c, r)| json!([c, r])).collect::<Vec<_>>()})
}

fn opt(index: i64, col: i64, row: i64, kind: &str) -> Value {
    json!({"index": index, "col": col, "row": row, "type": kind})
}

/// (the original's default: stocked True; its `**kw`: `with`.)
fn item(index: i64, category: &str, price: i64) -> Value {
    json!({"index": index, "category": category, "price": price, "is_stocked": true, "can_afford": true})
}

/// What the bot remembers standing on the rest site at (col, row), the boss next.
fn boss_after(col: i64, row: i64, boss_col: i64) -> Memory {
    let mut mem = Memory { boss_next: true, ..Memory::new() };
    mem.map_nodes = IndexMap::from([((col, row), node(col, row, "RestSite", &[(boss_col, row + 1)])), ((boss_col, row + 1), node(boss_col, row + 1, "Boss", &[]))]);
    mem.map_at = Some((col, row));
    mem
}

/// The cards a hand selection clicks on, in order.
fn picks(state: &Value) -> Vec<i64> {
    strategy::hand_select(state, &mut Memory::new()).iter().filter(|a| a.0 == "combat_select_card").map(|a| a.1["card_index"].as_i64().unwrap()).collect()
}

/// The character select screen ({id: locked}), with the confirm button lit. (the original's defaults: ascension 0, max_ascension 3.)
fn character_select(locked: &[(&str, bool)]) -> Value {
    let mut options: Vec<Value> = locked.iter().filter(|(_, v)| !v).map(|(k, _)| json!({"name": k, "enabled": true})).collect();
    options.push(json!({"name": "confirm", "enabled": true}));
    json!({"state_type": "menu", "menu_screen": "character_select", "characters": locked.iter().map(|(k, v)| json!({"id": k, "locked": v})).collect::<Vec<_>>(),
           "options": options, "ascension": 0, "max_ascension": 3})
}

fn act(name: &str, params: Value) -> Action {
    (name.to_string(), params)
}

/// `strategy.path_value(rooms, hp, max_hp, gold, act)`.
fn path_value(rooms: &[(&str, i64)], hp: f64, max_hp: i64, gold: i64, act: i64) -> f64 {
    let rooms: Vec<(&str, Option<i64>)> = rooms.iter().map(|(kind, row)| (*kind, Some(*row))).collect();
    strategy::path_value(&rooms, hp, max_hp, gold, act, 1.0)
}

/// `strategy.deck_fit(card, deck, act)`: energy 3.
fn deck_fit(card: &Value, deck: &[Value], act: i64) -> f64 {
    strategy::deck_fit(card, deck, Some(act), 3)
}

fn times(card: Value, n: usize) -> Vec<Value> {
    vec![card; n]
}

/// The first action's params.
fn first(acts: &[Action]) -> &Value {
    &acts[0].1
}

/// `self.base(kind, hp=80, gold=100, act=1, max_hp=80, **body)`: the keywords and the body as one dict.
fn base(kind: &str, kw: Value) -> Value {
    let or = |k: &str, default: i64| kw.get(k).cloned().unwrap_or(json!(default));
    let mut state = json!({"state_type": kind, "run": {"act": or("act", 1), "floor": 5}, "player": {"hp": or("hp", 80), "max_hp": or("max_hp", 80), "gold": or("gold", 100), "potions": []}});
    for (k, v) in kw.as_object().unwrap() {
        if !["hp", "gold", "act", "max_hp"].contains(&k.as_str()) {
            state[k.as_str()] = v.clone();
        }
    }
    state
}

/// `self.rest(hp, ids=("REST", "SMITH"), **kw)`.
fn rest(hp: i64, ids: &[&str], kw: Value) -> Value {
    let options: Vec<Value> = ids.iter().enumerate().map(|(i, x)| json!({"index": i, "id": x, "is_enabled": true})).collect();
    base("rest_site", with(with(json!({"hp": hp}), json!({"rest_site": {"options": options}})), kw))
}

/// `self.shop(gold, *items, **kw)`.
fn shop(gold: i64, items: &[Value]) -> Value {
    base("shop", json!({"gold": gold, "shop": {"items": items, "can_proceed": true}}))
}

fn first_index(acts: &[Action]) -> i64 {
    acts[0].1["index"].as_i64().unwrap()
}

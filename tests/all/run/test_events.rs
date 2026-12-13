//! Events priced by the HP they cost: a fight an event starts, and relics that come only after five more fights.

use indexmap::IndexMap;
use serde_json::{json, Value};
use sts2bot::run::events::{self, EventOptionValueArgs};
use sts2bot::run::strategy;

/// `events._event_option_value(opt, hp, max_hp, act=act)`.
fn value(opt: &Value, hp: i64, max_hp: i64, act: i64) -> f64 {
    events::_event_option_value(opt, hp, max_hp, EventOptionValueArgs { act: Some(act), ..Default::default() })
}

// EventFights

fn punch() -> Value {
    json!({"title": "I Can Take Them", "description": "Fight them for Greater Rewards."})
}

fn nab() -> Value {
    json!({"title": "Nab", "description": "Add Injury to your Deck. Obtain a random Relic."})
}

#[test]
fn test_a_fight_an_event_starts_costs_its_hp_so_punch_off_loses_to_nab() {
    // Taken at 55/73 (the fight took 44 HP, the walk on left 2) and at 37/66 (a death); rated 4.5 at any HP, Nab 3.5.
    assert!(value(&punch(), 55, 73, 1) < value(&nab(), 55, 73, 1));
    assert!(value(&punch(), 37, 66, 1) < value(&nab(), 37, 66, 1));
}

#[test]
fn test_a_fight_that_could_kill_is_never_taken() {
    assert!(value(&punch(), 30, 66, 1) < -900.0);
}

#[test]
fn test_the_same_fight_costs_more_in_act_3() {
    // Priced as an HP loss is, by ACT3_HP: the last acts' HP is worth more.
    assert!(value(&punch(), 73, 73, 3) < value(&punch(), 73, 73, 1));
}

// DelayedRelics

fn mystery_box() -> Value {
    json!({"title": "Wongo's Mystery Box", "description": "Pay 300 Gold. Obtain 3 random Relics after 5 combats."})
}

fn bargain() -> Value {
    json!({"title": "Wongo's Bargain Bin", "description": "Pay 100 Gold. Obtain 1 random Common Relic."})
}

#[test]
fn test_three_relics_after_five_combats_lose_to_one_now_at_low_hp() {
    // Taken at 8/75 (16.5 against the Bin's 5.8): the run died three fights later holding no box relics.
    assert!(value(&mystery_box(), 8, 75, 2) < value(&bargain(), 8, 75, 2));
    assert!(value(&mystery_box(), 75, 75, 2) > value(&bargain(), 75, 75, 2)); // at full health the box still wins
    assert_eq!(value(&bargain(), 8, 75, 2), value(&bargain(), 75, 75, 2)); // (a relic now is not discounted)
}

#[test]
fn test_surviving_five_fights_is_likelier_above_half_hp() {
    assert!(events::_lives_through(5, 40, 75) > events::_lives_through(5, 30, 75));
    assert!(events::_lives_through(5, 75, 75) > 0.9);
}

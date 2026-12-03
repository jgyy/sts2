//! What the tests of the fight modules share: the states of tests/golden/fight, and the original's objects read back from JSON.

use super::*;
use crate::games;

/// A CardInfo from the fields `v` names (`{"C": {...}}` or the fields themselves), the rest as `CardInfo::default()` has them.
pub fn card_from_json(v: &Value) -> CardInfo {
    serde_json::from_value(if v.has("C") { &v["C"] } else { v }.clone()).unwrap()
}

pub fn cards_from_json(v: &Value) -> Vec<CardInfo> {
    v.list().iter().map(card_from_json).collect()
}

/// An Enemy from the fields `v` names, the rest as `Enemy::default()` has them.
pub fn enemy(v: &Value) -> Enemy {
    serde_json::from_value(v.clone()).unwrap()
}

/// An Enemy as JSON.
pub fn enemy_json(e: &Enemy) -> Value {
    serde_json::to_value(e).unwrap()
}

/// An Enemy from `{"E": {...}}`.
pub fn foe(v: &Value) -> Enemy {
    assert!(v.has("E"), "not an enemy: {v}");
    enemy(&v["E"])
}

pub fn foes(v: &Value) -> Vec<Enemy> {
    v.list().iter().map(foe).collect()
}

/// A float as the golden files hold it (an infinite one as "inf").
pub fn fj(x: f64) -> Value {
    if x == f64::INFINITY {
        json!("inf")
    } else if x == f64::NEG_INFINITY {
        json!("-inf")
    } else {
        json!(x)
    }
}

/// The game, constants, tables and settings a case was recorded under, in force until dropped.
pub struct Env {
    _game: games::Playing,
    _constants: Vec<crate::base::tunable::Restore>,
    _threat: Option<KnownThreatGuard>,
    _minions: Option<MainMinionsGuard>,
    _knobs: crate::learn::KnobGuard,
}

pub fn env(v: &Value) -> Env {
    let mut constants =
        vec![crate::fight::bosses::eruption::ERUPTION.set(false), SHIFTING.set(false), FOOL_READS.set(false), CHAMP_HOLD.set(0.0), SELF_VULN.set(false), BARRICADE_HOLDS.set(false), INTANGIBLE.set(false), ENRAGE_NOW.set(false), RAVENS.set(false)]; // (the recordings are older than these rules)
    for (name, x) in v["tun"].entries() {
        constants.push(match name.as_str() {
            "RAGE_BLOCK" => RAGE_BLOCK.set(x.int()),
            "ETHEREAL_KEEP" => crate::fight::triggers::ETHEREAL_KEEP.set(x.float()),
            other => panic!("no constant {other} to set"),
        });
    }
    Env {
        _game: games::playing(v["g"].as_str().unwrap_or("sts2")),
        _constants: constants,
        _threat: v.get("kt").map(|t| with_known_threat(t.entries().map(|(k, x)| (k.clone(), x.float())).collect())),
        _minions: v.get("mm").map(|t| with_main_minions(&t.list().iter().map(|x| x.s()).collect::<Vec<_>>())),
        _knobs: crate::learn::with_knobs(&[("debuff_worth", v["dw"].float_or(2.0))]),
    }
}

/// The states of tests/golden/fight/states*.json: {"g": game, "dw": the debuff_worth setting, "s": state, "r": what the original made of it}.
pub fn states() -> Vec<Value> {
    let mut out = Vec::new();
    for text in [include_str!("../../../tests/golden/fight/states.json"), include_str!("../../../tests/golden/fight/states2.json")] {
        let v: Value = serde_json::from_str(text).unwrap();
        out.extend(v["states"].list().iter().cloned());
    }
    assert!(out.len() > 100, "{} states", out.len());
    out
}

/// The recorded calls of one function: {"a": arguments, "r": result, "m": arguments as it left them, "env": ...}.
pub fn calls<'a>(golden: &'a Value, name: &str, at_least: usize) -> &'a [Value] {
    let got = golden[name].list();
    assert!(got.len() >= at_least, "{name}: {} cases", got.len());
    got
}

pub const TARGETS: [(i64, i64, bool); 7] = [(0, 0, false), (6, 1, false), (12, 1, false), (5, 3, false), (30, 1, false), (9, 2, true), (60, 1, false)];

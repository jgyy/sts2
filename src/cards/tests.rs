//! The golden cases of the card reader and the ratings (tests/golden/cards.json).

use serde_json::json;

use super::read::immediate_text;
use super::worth::_known_nudge;
use super::*;
use crate::games;
use crate::learn;

/// The fields of `info` that are not as `CardInfo::default()` has them (what tests/golden/cards.json keeps of each card).
fn diff(info: &CardInfo) -> Value {
    let (base, info) = (serde_json::to_value(CardInfo::default()).unwrap(), serde_json::to_value(info).unwrap());
    Value::Object(info.as_object().unwrap().iter().filter(|(k, v)| base[k.as_str()] != **v).map(|(k, v)| (k.clone(), v.clone())).collect())
}

#[test]
fn golden() {
    let g: Value = serde_json::from_str(include_str!("../../tests/golden/cards.json")).unwrap();
    let cases = g["cases"].as_array().unwrap();
    let mut checked = 0;
    for (n, case) in cases.iter().enumerate() {
        let _game = games::playing(case["g"].as_str().unwrap());
        let card = &case["card"];
        let why = format!("case {n} {}", base::json_dumps(card));
        let info = parse(card);
        assert_eq!(info, _parse(card), "{why}");
        assert_eq!(info, parse(card), "{why}");
        assert_eq!(diff(&info), case["info"], "{why}");
        assert_eq!(kind(card), case["kind"].as_str().unwrap(), "{why}");
        assert_eq!(json!([is_basic(card), is_junk(card), is_known(card)]), case["flags"], "{why}");
        let order = order_key(&info);
        assert_eq!(json!([order.0, order.1, order.2]), case["order"], "{why}");
        assert_eq!(json!(melodies(&card["name"].text())), case["mel"], "{why}");
        assert_eq!(key_of(&card["name"].text()), case["key"].as_str().unwrap(), "{why}");
        assert_eq!(_card_key(card), case["ckey"].as_str().unwrap(), "{why}");
        assert_eq!(_known_nudge(card), case["nudge"].as_f64().unwrap(), "{why}");
        assert_eq!(json!([info.is_x(), info.total_damage()]), case["tot"], "{why}");
        let text = card["description"].text();
        assert_eq!(immediate_text(&text), case["imm"].as_str().unwrap_or(&text), "{why}");
        if let Some(values) = case["dv"].as_array() {
            for (crowd, want) in [0.0, 0.3, 0.6].iter().zip(values) {
                let _knob = learn::with_knobs(&[("crowd", *crowd)]);
                assert_eq!(deck_value(card), want.as_f64().unwrap(), "deck_value at crowd {crowd}: {why}");
                checked += 1;
            }
        }
        checked += 10;
    }
    for row in g["gains"].as_array().unwrap() {
        let _game = games::playing(row[0].as_str().unwrap());
        let (a, b) = (&cases[row[1].as_u64().unwrap() as usize]["card"], &cases[row[2].as_u64().unwrap() as usize]["card"]);
        assert_eq!(json!([upgrade_gain(a, b), upgrade_gain(b, a), upgrade_gain(a, a)]), json!([row[3], row[4], row[5]]), "upgrade_gain {a} {b}");
        checked += 3;
    }
    for row in g["cost"].as_array().unwrap() {
        assert_eq!(_cost(&row[0]), row[1].as_i64().unwrap(), "_cost {}", row[0]);
        checked += 1;
    }
    assert!(cases.len() > 2400 && checked > 30_000, "{} cases, {checked} checks", cases.len());
}

#[test]
fn a_card_is_remembered_by_all_that_parse_reads() {
    let card = json!({"id": "BASH", "name": "Bash", "type": "Attack", "cost": 2, "description": "Deal 8 damage. Apply 2 Vulnerable.", "target_type": "AnyEnemy"});
    let first = parse(&card);
    assert_eq!((first.damage, first.vulnerable, first.playable, first.index), (8, 2, true, 0));
    let mut other = card.clone();
    other["description"] = json!("Deal 10 damage. Apply 3 Vulnerable.");
    other["can_play"] = json!(false);
    other["index"] = json!(4);
    let second = parse(&other);
    assert_eq!((second.damage, second.vulnerable, second.playable, second.index), (10, 3, false, 4));
    assert_eq!(parse(&card), first);
    assert_eq!(CardInfo { cost: 0, ..first.clone() }.cost, 0);
}

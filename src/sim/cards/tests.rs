//! Card definitions, parses and views against tests/golden/sim_cards.json (recorded from the original).

use super::*;
use crate::base::{self, JsonExt};
use crate::games;

fn def_of(v: &Value) -> CardDef {
    let words = |x: &Value| x.list().iter().map(|k| k.s().to_string()).collect::<Vec<_>>();
    CardDef {
        key: v["key"].s().into(),
        name: v["name"].s().into(),
        r#type: v["type"].s().into(),
        cost: v["cost"].as_i64().unwrap(),
        rarity: v["rarity"].s().into(),
        targeted: v["targeted"].as_bool().unwrap(),
        text: v["text"].s().into(),
        text_up: v["text_up"].s().into(),
        cost_up: v["cost_up"].as_i64().unwrap(),
        color: v["color"].s().into(),
        star_cost: v["star_cost"].as_i64(),
        star_cost_up: v["star_cost_up"].as_i64(),
        keywords: words(&v["keywords"]),
        keywords_up: words(&v["keywords_up"]),
    }
}

/// The fields of `info` that are not as `CardInfo::default()` has them (as tests/golden/cards.json keeps them).
fn diff(info: &CardInfo) -> Value {
    let (base, info) = (serde_json::to_value(CardInfo::default()).unwrap(), serde_json::to_value(info).unwrap());
    Value::Object(info.as_object().unwrap().iter().filter(|(k, v)| base[k.as_str()] != **v).map(|(k, v)| (k.clone(), v.clone())).collect())
}

fn opt(v: &Value) -> Option<i64> {
    v.as_i64()
}

/// A view against the golden file's: the whole dict as the original prints it, or the start of the SHA-1 of that text.
fn same(got: &Value, want: &Value, why: &str) {
    use sha1::{Digest, Sha1};
    let text = base::json_dumps(got);
    match want.as_str() {
        Some(hash) => {
            let digest: String = Sha1::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(&digest[..10], hash, "{why}: {text}");
        }
        None => assert_eq!(text, base::json_dumps(want), "{why}"),
    }
}

#[test]
fn golden() {
    let g: Value = serde_json::from_str(include_str!("../../../tests/golden/sim_cards.json")).unwrap();
    let mut checked = 0;
    for case in g["cards"].list() {
        let _game = games::playing(case["g"].s());
        let d = Rc::new(def_of(&case["d"]));
        let why = format!("{} {}", case["g"].s(), d.key);
        for (n, up) in [false, true].into_iter().enumerate() {
            let want = &case["ups"][n];
            assert_eq!(target_type(&d, up), want["target"].s(), "{why}");
            let info = info_of(&d, up);
            assert!(Rc::ptr_eq(&info, &info_of(&d, up)), "{why}");
            assert_eq!(diff(&info), want["info"], "{why} up {up}");
            let mut c = Card::new(&d, up);
            assert_eq!(*c.info(), *info);
            assert_eq!(json!([c.key(), c.r#type(), c.name(), c.printed_cost(), c.cost(), c.star_cost(), c.keywords()]), want["props"], "{why}");
            let has: Vec<bool> = ["Exhaust", "Ethereal", "Retain", "Innate", "Unplayable", "Sly", "Eternal"].iter().map(|k| c.has(k)).collect();
            assert_eq!(json!(has), want["has"], "{why}");
            same(&c.view(ViewArgs::default()), &want["view"], &why);
            assert_eq!(c.view(ViewArgs::default())["description"].s(), c.text(), "{why}");
            for v in want["views"].list() {
                let a = &v["args"];
                c.cost_fight = opt(&a[4]);
                c.cost_turn = opt(&a[5]);
                let got = c.view(ViewArgs { index: opt(&a[0]), damage: opt(&a[1]), block: opt(&a[2]), playable: a[3].as_bool().unwrap() });
                same(&got, &v["out"], &format!("{why} {a}"));
                assert_eq!(c.cost(), v["cost"].as_i64().unwrap(), "{why} {a}");
                checked += 1;
            }
            c.bonus = 3;
            c.retained = 2;
            let copy = c.copy();
            assert_eq!((copy.cost_fight, copy.cost_turn, copy.bonus, copy.retained, copy.up), (c.cost_fight, None, 3, 0, up));
            checked += 5;
        }
    }
    assert!(checked > 5000, "{checked} golden cases");
}

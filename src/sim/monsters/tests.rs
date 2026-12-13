//! The move patterns and monster memory against tests/golden/sim_monsters.json (recorded from the original), and hooks reaching the fight.

use super::*;
use crate::base::JsonExt;
use serde_json::{json, Value};

struct Scene {
    foes: Vec<Foe<Scene>>,
    rng: Random,
    calls: i64,
}

impl FightLike for Scene {
    fn with_foe<R>(&mut self, i: usize, body: impl FnOnce(&mut Foe<Self>, &mut Random) -> R) -> R {
        body(&mut self.foes[i], &mut self.rng)
    }
}

// ----------------------------------------------------------------- the patterns the golden file describes
// (Built here: the model's monsters write their own patterns, but these are the ones the recordings were made with.)

thread_local! {
    static KEYS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// A key for a pattern's own count in a monster's memory that nothing else uses (the original's `key = object()`).
fn _key() -> String {
    KEYS.with(|k| {
        k.set(k.get() + 1);
        format!("<object {}>", k.get())
    })
}

/// A count kept in the monster's memory: its value before this call adds one.
fn counter<F>(f: &mut Foe<F>, key: &str, start: i64) -> i64 {
    let i = f.mem.get(key, start);
    f.mem.set(key, i + 1);
    i
}

/// The moves in turn, round and round.
fn cycle<F: FightLike>(names: &[&str], start: i64) -> Pattern<F> {
    let key = _key();
    let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    Rc::new(move |f, i| f.with_foe(i, |foe, _| names[base::modulo(counter(foe, &key, start), names.len() as i64) as usize].clone()))
}

/// These moves first, in order, then the pattern `then`.
fn opening<F: FightLike>(names: &[&str], then: Pattern<F>) -> Pattern<F> {
    let key = _key();
    let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    Rc::new(move |f, i| {
        let first = f.with_foe(i, |foe, _| {
            let n = foe.mem.get(&key, 0);
            if n < names.len() as i64 {
                foe.mem.set(&key, n + 1);
                return Some(names[n as usize].clone());
            }
            None
        });
        match first {
            Some(name) => name,
            None => then(f, i),
        }
    })
}

/// A move at random by weight, never more than `most[move]` times in a row (default: no limit).
fn weighted<F: FightLike>(weights: &[(&str, f64)], most: &[(&str, i64)]) -> Pattern<F> {
    let weights: Vec<(String, f64)> = weights.iter().map(|(m, w)| (m.to_string(), *w)).collect();
    let most: Vec<(String, i64)> = most.iter().map(|(m, n)| (m.to_string(), *n)).collect();
    Rc::new(move |f, i| f.with_foe(i, |foe, rng| weighted_pick(foe, rng, &weights, &most)))
}

/// What the pattern `weighted(weights, most)` picks for this monster: the original's `weighted(weights, most)(foe, rng)`.
fn weighted_pick<F, S: AsRef<str>, T: AsRef<str>>(f: &Foe<F>, rng: &mut Random, weights: &[(S, f64)], most: &[(T, i64)]) -> String {
    let limit = |m: &str| most.iter().find(|(k, _)| k.as_ref() == m).map(|(_, n)| *n).unwrap_or(99);
    let ok: Vec<(&str, f64)> = weights.iter().map(|(m, w)| (m.as_ref(), *w)).filter(|(m, _)| limit(m) > _run_length(&f.history, m)).collect();
    let options: Vec<(&str, f64)> = if ok.is_empty() { weights.iter().map(|(m, w)| (m.as_ref(), *w)).collect() } else { ok };
    let mut r = rng.random() * base::fsum(options.iter().map(|(_, w)| *w));
    for (m, w) in &options {
        r -= w;
        if r <= 0.0 {
            return m.to_string();
        }
    }
    // (no moves to pick from: no name, so `Foe::move` falls back on the table's first move)
    options.first().map_or_else(String::new, |(m, _)| m.to_string())
}

/// How many of the last moves in `history` were `move`, in a row.
fn _run_length(history: &[String], r#move: &str) -> i64 {
    history.iter().rev().position(|m| m != r#move).unwrap_or(history.len()) as i64
}

fn names(v: &Value) -> Vec<&str> {
    v.list().iter().map(|n| n.s()).collect()
}

/// A pattern from its description in the golden file: ["cycle", names, start] | ["opening", names, then] |
/// ["weighted", [[move, weight] ...], [[move, most] ...]] | ["inline", ...] (the helper built anew at every call).
fn pattern_of(v: &Value) -> Pattern<Scene> {
    match v[0].s() {
        "cycle" => cycle(&names(&v[1]), v[2].as_i64().unwrap()),
        "opening" => opening(&names(&v[1]), pattern_of(&v[2])),
        "weighted" => {
            let weights: Vec<(&str, f64)> = v[1].list().iter().map(|w| (w[0].s(), w[1].as_f64().unwrap())).collect();
            let most: Vec<(&str, i64)> = v[2].list().iter().map(|w| (w[0].s(), w[1].as_i64().unwrap())).collect();
            weighted(&weights, &most)
        }
        "inline" => {
            let inner = v[1].clone();
            Rc::new(move |f: &mut Scene, i| pattern_of(&inner)(f, i))
        }
        "counter" => Rc::new(|f: &mut Scene, i| f.with_foe(i, |foe, _| if counter(foe, "i", 0) % 4 == 3 { "blast" } else { "charge" }.to_string())),
        other => panic!("{other}"),
    }
}

fn spec_of(v: &Value) -> Rc<Spec<Scene>> {
    let moves = v["moves"].list().iter().map(|m| (m[0].s().to_string(), Move::new(m[1].as_i64().unwrap(), m[2].as_i64().unwrap(), m[3].as_i64().unwrap(), vec![], m[4].s())));
    let mut spec = Spec::new(v["key"].s(), v["name"].s(), (v["hp"][0].as_i64().unwrap(), v["hp"][1].as_i64().unwrap()), moves, pattern_of(&v["pattern"]));
    spec.powers = v["powers"].entries().map(|(k, n)| (k.clone(), n.as_i64().unwrap())).collect();
    spec.block = v["block"].as_i64().unwrap();
    spec.minion = v["minion"].as_bool().unwrap();
    Rc::new(spec)
}

#[test]
fn golden() {
    let g: Value = serde_json::from_str(include_str!("../../../tests/golden/sim_monsters.json")).unwrap();
    let mut checked = 0;
    for case in g["patterns"].list() {
        let spec = spec_of(&case["spec"]);
        for run in case["runs"].list() {
            let mut scene = Scene { foes: vec![Foe::new(&spec, 0, 30, 1.0), Foe::new(&spec, 1, 30, 1.0)], rng: Random::new(run["seed"].as_i64().unwrap() as i128), calls: 0 };
            let mut got = Vec::new();
            for _ in 0..run["moves"].list().len() {
                choose(&mut scene, 1);
                let foe = &mut scene.foes[1];
                foe.history.push(foe.move_name.clone());
                got.push(foe.move_name.clone());
            }
            assert_eq!(json!(got), run["moves"], "{} seed {}", case["spec"]["pattern"], run["seed"]);
            assert_eq!(scene.rng.random(), run["next"].as_f64().unwrap(), "{} seed {}", case["spec"]["pattern"], run["seed"]);
            assert!(scene.foes[0].history.is_empty() && scene.foes[0].mem == Mem::default());
            checked += got.len() + 1;
        }
    }
    for case in g["foes"].list() {
        let spec = spec_of(&case["spec"]);
        let mut foe = Foe::new(&spec, case["n"].as_i64().unwrap(), case["hp"].as_i64().unwrap(), case["mult"].as_f64().unwrap());
        let powers: serde_json::Map<String, Value> = foe.powers.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
        let seen = json!([foe.key, foe.name, foe.eid, foe.max_hp, foe.hp, foe.block, powers, foe.minion, foe.alive()]);
        assert_eq!(seen, case["made"], "{case}");
        for step in case["moves"].list() {
            foe.move_name = step[0].s().to_string();
            let m = foe.r#move();
            assert_eq!(json!([foe.move_name, m.dmg, m.hits, m.block, m.kind]), step[1], "{case}");
            foe.stun();
            assert_eq!(foe.move_name, step[2].s(), "{case}");
            checked += 2;
        }
        foe.history = names(&case["history"]).iter().map(|s| s.to_string()).collect();
        for (n, want) in case["last"].list().iter().enumerate() {
            assert_eq!(json!(foe.last(n)), *want, "last {n} {case}");
            checked += 1;
        }
        for row in case["runs"].list() {
            assert_eq!(_run_length(&foe.history, row[0].s()), row[1].as_i64().unwrap(), "{case}");
            checked += 1;
        }
        foe.gone = true;
        assert!(!foe.alive());
        checked += 1;
    }
    assert!(checked > 3000, "{checked} golden cases");
}

#[test]
fn hooks_and_calls_reach_the_fight() {
    let mut spec: Spec<Scene> = Spec::new("X", "X", (5, 5), [("hit".to_string(), Move { dmg: 3, fx: vec![Fx::n("str", 2), Fx::call(|f: &mut Scene, _| f.calls += 10)], ..Move::default() })], cycle(&["hit"], 0));
    spec.hooks.insert(
        "hit".into(),
        Rc::new(|f: &mut Scene, i, amount, attack| {
            f.calls += amount;
            f.foes[i].mem.add("taken", amount);
            attack
        }),
    );
    let spec = Rc::new(spec);
    let mut scene = Scene { foes: vec![Foe::new(&spec, 0, 5, 1.0)], rng: Random::new(1), calls: 0 };
    let hook = scene.foes[0].spec.hook("hit").unwrap();
    assert!(hook(&mut scene, 0, 4, true));
    assert!(scene.foes[0].spec.hook("death").is_none());
    let m = scene.foes[0].r#move();
    assert_eq!((m.fx[0].word.as_str(), m.fx[0].int(0), m.fx[0].str(0)), ("str", 2, None));
    m.fx[1].fun(0).unwrap()(&mut scene, 0);
    assert_eq!((scene.calls, scene.foes[0].mem.get("taken", 0), scene.foes[0].move_name.as_str()), (14, 4, "hit"));
    assert_eq!(*m, Move { dmg: 3, fx: m.fx.clone(), ..Move::default() });
    assert_eq!(*spec, (*spec).clone());
    let mem = &mut scene.foes[0].mem;
    assert_eq!((mem.pop("taken", 0), mem.pop("taken", 7), mem.setdefault("m", 3), mem.setdefault("m", 5), mem.truthy("m"), mem.has("x")), (4, 7, 3, 3, true, false));
    mem.set_str("force", "STUN");
    assert_eq!((mem.get_str("force"), mem.get_str("state")), (Some("STUN"), None));
    assert_eq!((mem.pop_str("force"), mem.pop_str("force")), (Some("STUN".to_string()), None));
}

//! Every report table against tests/golden/report.json, made from the runs of tests/golden/report_runs.jsonl.

use super::*;
use serde_json::json;

const RUNS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/report_runs.jsonl");

fn golden() -> Value {
    serde_json::from_str(include_str!("../../../tests/golden/report.json")).unwrap()
}

fn rows(rows: &[CardRow]) -> Value {
    Value::Array(rows.iter().map(|(d, k, n, se)| json!([d, k, n, se])).collect())
}

fn effects_json(e: &Effects) -> Value {
    Value::Array(e.iter().map(|(name, vals)| json!([name, vals.iter().map(|(v, (d, se, n))| json!([v.0, d, se, n])).collect::<Vec<_>>()])).collect())
}

#[test]
fn the_report_is_the_recorded() {
    let g = golden();
    assert_eq!(report(&[RUNS.to_string()], 30).unwrap(), g["report"].s());
    // (two files: the same runs twice over)
    assert_eq!(report(&[RUNS.to_string(), RUNS.to_string()], 30).unwrap(), g["report_twice"].s());
}

#[test]
fn every_table_is_the_recorded() {
    let g = golden();
    let all = load(&[RUNS.to_string()]).unwrap();
    let runs: Vec<&Value> = all.iter().filter(|r| !r.has("error")).collect();
    assert_eq!(all.len() as i64, g["loaded"].int());
    assert_eq!(Value::Array(runs.iter().map(|r| json!(score(r))).collect()), g["scores"]);
    let mut groups: Groups = IndexMap::new();
    for r in &runs {
        groups.entry((r["game"].s().to_string(), r["character"].s().to_string(), r["ascension"].int())).or_default().push(r);
    }
    assert_eq!(groups.len(), g["groups"].list().len());
    for (key, want) in groups.keys().zip(g["groups"].list()) {
        let rs = &groups[key];
        assert_eq!(json!([key.0, key.1, key.2]), want["key"]);
        for (top, min_picks, table) in want["card_tables"].list().iter().map(|t| (t[0].int() as usize, t[1].int() as usize, &t[2])) {
            let (good, bad) = card_table(rs, top, min_picks);
            assert_eq!(json!([rows(&good), rows(&bad)]), *table, "{key:?} {top} {min_picks}");
        }
        assert_eq!(effects_json(&effects(rs)), want["effects"], "{key:?}");
        assert_eq!(json!(boss_record(rs)), want["boss_record"]);
        assert_eq!(json!(habits(rs)), want["habits"]);
        assert_eq!(Value::Array(deaths(rs, 6).iter().map(|((a, k, f), n)| json!([[a, k, f], n])).collect()), want["deaths"]);
        assert_eq!(Value::Array(deaths(rs, 2).iter().map(|((a, k, f), n)| json!([[a, k, f], n])).collect()), want["deaths2"]);
        let (m, se) = mean_se(&rs.iter().map(|r| score(r) as f64).collect::<Vec<f64>>());
        assert_eq!(json!([m, se]), want["mean_se"]);
        assert_eq!(
            Value::Array(
                effects(rs)
                    .values()
                    .map(|v| {
                        let (b, m, s) = best(v);
                        json!([b.0, m, s])
                    })
                    .collect()
            ),
            want["best"]
        );
    }
    assert_eq!(effects_json(&pooled(&groups)), g["pooled"]);
    for game in ["sts1", "sts2", "none"] {
        assert_eq!(json!(settings_table(&groups, game)), g["settings_table"][game]);
        assert_eq!(json!(recommendations(&groups, game)), g["recommendations"][game]);
        assert_eq!(json!(boss_table(&groups, game)), g["boss_table"][game]);
    }
    let all_runs = card_table(&all[..0], 10, 30);
    assert_eq!(all_runs, (vec![], vec![]));
}

#[test]
fn small_things_as_recorded() {
    let g = golden();
    for case in g["mean_se"].list() {
        let xs: Vec<f64> = case[0].list().iter().map(|x| x.float()).collect();
        let (m, se) = mean_se(&xs);
        assert_eq!(json!([m, se]), case[1], "{case}");
    }
    for case in g["pct"].list() {
        assert_eq!(pct(case[0].int(), case[1].int()), case[2].s(), "{case}");
    }
    for case in g["mark"].list() {
        assert_eq!(mark(case[0].float(), case[1].float()), case[2].s(), "{case}");
    }
}

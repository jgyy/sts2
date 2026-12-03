//! The decision trace: every seeded model run of tests/golden/trace.jsonl (played by the original) must come out the
//! same here, decision for decision, and end the same way.

use indexmap::IndexMap;
use serde_json::Value;
use sts2bot::base::{self, JsonExt};
use sts2bot::sim::cli::trace_run;

const GOLDEN: &str = include_str!("../golden/trace.jsonl");

/// What differs between the run played here and the golden one, if anything.
fn compare(want: &Value) -> Option<String> {
    let (game, character, seed, asc) = (want["game"].s(), want["character"].s(), want["seed"].int(), want["ascension"].int());
    let who = format!("{game} {character} seed {seed} ascension {asc}");
    let (digest, result) = trace_run(game, character, seed, asc, &IndexMap::new()).unwrap();
    let golden: Vec<&str> = want["digest"].list().iter().map(|d| d.s()).collect();
    if golden.len() < 10 || digest.is_empty() {
        return Some(format!("{who}: {} decisions here, {} in the golden run", digest.len(), golden.len()));
    }
    for i in 0..digest.len().max(golden.len()) {
        let (got, wanted) = (digest.get(i).map(|d| d.as_str()), golden.get(i).copied());
        if got != wanted {
            let from = i.saturating_sub(4);
            let window = |d: &[&str]| d[from.min(d.len())..(i + 3).min(d.len())].join(" | ");
            let got_all: Vec<&str> = digest.iter().map(|d| d.as_str()).collect();
            return Some(format!("{who}: decision {i} of {} differs\n   got: {:?}\n  want: {:?}\n   got around: {}\n  want around: {}", golden.len(), got, wanted, window(&got_all), window(&golden)));
        }
    }
    // (everything a run returns but the wall-clock time it took)
    for (key, value) in want["result"].entries() {
        if key == "secs" {
            continue;
        }
        if base::json_dumps(&result[key.as_str()]) != base::json_dumps(value) {
            return Some(format!("{who}: result[{key}] differs\n   got: {}\n  want: {}", base::json_dumps(&result[key.as_str()]), base::json_dumps(value)));
        }
    }
    let keys = |v: &Value| v.entries().map(|(k, _)| k.clone()).collect::<Vec<_>>();
    if keys(&result) != keys(&want["result"]) {
        return Some(format!("{who}: the result's keys differ\n   got: {:?}\n  want: {:?}", keys(&result), keys(&want["result"])));
    }
    None
}

/// Every golden run of `game`, on a few threads; the runs that differ.
fn check(game: &str) {
    let lines: Vec<Value> = GOLDEN.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str::<Value>(l).unwrap()).filter(|v| v["game"].s() == game).collect();
    assert!(!lines.is_empty(), "no golden runs of {game}");
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).min(8);
    let per = lines.len().div_ceil(threads);
    let failures: Vec<String> = std::thread::scope(|s| {
        let handles: Vec<_> = lines.chunks(per).map(|chunk| s.spawn(move || chunk.iter().filter_map(compare).collect::<Vec<String>>())).collect();
        handles.into_iter().flat_map(|h| h.join().expect("a run panicked")).collect()
    });
    assert!(failures.is_empty(), "{} of {} runs differ:\n{}", failures.len(), lines.len(), failures.join("\n"));
}

#[test]
fn test_the_first_games_runs_are_the_the_recorded() {
    check("sts1");
}

/// More seeded runs than trace.jsonl holds, kept as the start of the SHA-256 of each run's digest and of its result:
/// the first game's (seeds 5..44 at Ascension 0 and at Ascension 15), and Slay the Spire 2's (seeds 5..44 at Ascension 0
/// and 8, seeds 100..119 with each run's own settings, `knobs_for(seed, True)`: the line's "knobs"; seeds 200..203 at Ascension 10, and at 9 with drawn settings).
fn more(golden: &str, every: usize) {
    use sha2::{Digest, Sha256};
    let hash = |text: &str| Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>()[..16].to_string();
    let lines: Vec<Value> = golden.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str::<Value>(l).unwrap()).collect();
    assert!(lines.len() >= 300, "{} golden runs", lines.len());
    let lines: Vec<Value> = lines.into_iter().step_by(every).collect();
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).min(8);
    let per = lines.len().div_ceil(threads);
    let one = |want: &Value| -> Option<String> {
        let knobs: IndexMap<String, f64> = want["knobs"].entries().map(|(k, v)| (k.clone(), v.float())).collect();
        let (digest, mut result) = trace_run(want["game"].s(), want["character"].s(), want["seed"].int(), want["ascension"].int(), &knobs).unwrap();
        result.as_object_mut().unwrap().shift_remove("secs");
        let got = (digest.len() as i64, hash(&digest.join("|")), hash(&base::json_dumps(&result)));
        let wanted = (want["n"].int(), want["digest"].s().to_string(), want["result"].s().to_string());
        (got != wanted).then(|| format!("{} {} seed {} ascension {} {}: got {:?}, want {:?}", want["game"].s(), want["character"].s(), want["seed"], want["ascension"], want["knobs"], got, wanted))
    };
    let failures: Vec<String> = std::thread::scope(|s| {
        let handles: Vec<_> = lines.chunks(per).map(|chunk| s.spawn(move || chunk.iter().filter_map(one).collect::<Vec<String>>())).collect();
        handles.into_iter().flat_map(|h| h.join().expect("a run panicked")).collect()
    });
    assert!(failures.is_empty(), "{} of {} runs differ:\n{}", failures.len(), lines.len(), failures.join("\n"));
}

const MORE_STS1: &str = include_str!("../golden/trace_sts1_more.jsonl");
const MORE_STS2: &str = include_str!("../golden/trace_sts2_more.jsonl");

/// (One run in four, so that the tests stay quick: the next test plays them all.)
#[test]
fn test_more_of_the_first_games_runs_are_the_the_recorded() {
    more(MORE_STS1, 4);
}

#[test]
#[ignore = "all 320 runs: half a minute or more (cargo test -- --ignored test_all_the_more_runs)"]
fn test_all_the_more_runs_of_the_first_game_are_the_the_recorded() {
    more(MORE_STS1, 1);
}

/// (One run in seven: both ascensions, every character, default settings and drawn ones.)
#[test]
fn test_more_of_slay_the_spire_2s_runs_are_the_the_recorded() {
    more(MORE_STS2, 7);
}

#[test]
#[ignore = "all 640 runs: a minute or more (cargo test -- --ignored test_all_the_more_runs)"]
fn test_all_the_more_runs_of_slay_the_spire_2_are_the_the_recorded() {
    more(MORE_STS2, 1);
}

#[test]
fn test_slay_the_spire_2s_runs_are_the_the_recorded() {
    check("sts2");
}

/// Writes the three golden files again from what the code plays now: for a change that is meant to alter decisions
/// (`cargo test --release -- --ignored rewrite_the_golden_runs`, then read `git diff --stat tests/golden`).
#[test]
#[ignore = "rewrites tests/golden/trace*.jsonl from the runs as they are played now"]
fn rewrite_the_golden_runs() {
    use sha2::{Digest, Sha256};
    let hash = |text: &str| Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>()[..16].to_string();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    for (name, hashed) in [("trace.jsonl", false), ("trace_sts1_more.jsonl", true), ("trace_sts2_more.jsonl", true)] {
        let path = dir.join(name);
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<Value> = text.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str::<Value>(l).unwrap()).collect();
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).min(16);
        let per = lines.len().div_ceil(threads);
        let one = |want: &Value| -> String {
            let knobs: IndexMap<String, f64> = want["knobs"].entries().map(|(k, v)| (k.clone(), v.float())).collect();
            let (digest, mut result) = trace_run(want["game"].s(), want["character"].s(), want["seed"].int(), want["ascension"].int(), &knobs).unwrap();
            let mut line = want.clone();
            if hashed {
                result.as_object_mut().unwrap().shift_remove("secs");
                line["n"] = serde_json::json!(digest.len());
                line["digest"] = serde_json::json!(hash(&digest.join("|")));
                line["result"] = serde_json::json!(hash(&base::json_dumps(&result)));
            } else {
                // (the time a run took is not compared: the golden one's stays)
                result["secs"] = want["result"]["secs"].clone();
                line["digest"] = serde_json::json!(digest);
                line["result"] = result;
            }
            base::json_dumps(&line)
        };
        let out: Vec<String> = std::thread::scope(|s| {
            let handles: Vec<_> = lines.chunks(per).map(|chunk| s.spawn(move || chunk.iter().map(one).collect::<Vec<String>>())).collect();
            handles.into_iter().flat_map(|h| h.join().expect("a run panicked")).collect()
        });
        let changed = out.iter().zip(text.lines().filter(|l| !l.trim().is_empty())).filter(|(new, old)| new.as_str() != *old).count();
        println!("{name}: {changed} of {} runs changed", out.len());
        if changed != 0 {
            std::fs::write(&path, out.join("\n") + "\n").unwrap();
        }
    }
}

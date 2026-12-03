//! The reports fight by fight: bosses, costs, deaths, settings, pace, Artifact, the crabs, boss pace, and one fight shown.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result};
use indexmap::IndexMap;
use serde_json::Value;

use super::files::{log_path, read_jsonl};
use super::parse::{_by_round, _dealt, _enemy_hp, _knobs, lines, load, Fight, ACT, COMBAT, OVER};
use super::values::{fmt_value, from, mean_f, mean_i, push_by_value, same_value, slice, upto, value_cmp};
use crate::base::{self, JsonExt};
use crate::re;
use crate::scripts::modelfight::{int, out, Datum};

/// Won against met for each boss, by act, for all characters and for each, from runs on `min_ascension` or above.
pub(super) fn bosses(min_ascension: i64) -> Result<()> {
    let mut table: IndexMap<(i64, String, Option<String>), [i64; 2]> = IndexMap::new();
    for f in load()? {
        if f.kind == "boss" && f.died.is_some() && f.asc.int() >= min_ascension {
            // A boss room left before its first combat line (the game restarted there) has no enemies: not a fight.
            let Some(enemies) = f.enemies.clone() else { continue };
            for who in [Some("all".to_string()), f.char.clone()] {
                let row = table.entry((f.act, enemies.clone(), who)).or_insert([0, 0]);
                row[0] += (f.died == Some(false)) as i64;
                row[1] += 1;
            }
        }
    }
    let mut rows: Vec<(&(i64, String, Option<String>), &[i64; 2])> = table.iter().collect();
    base::sort_by_key(&mut rows, |(k, _)| (k.0, k.1.clone(), k.2.as_deref() != Some("all"), k.2.clone().unwrap_or_else(|| "None".to_string())));
    for ((act, boss, who), [won, n]) in rows {
        let who = who.as_deref().filter(|w| !w.is_empty()).unwrap_or("?");
        out!("act {} {:28} {:12} {}/{}", act, upto(boss, 28), who, won, n);
    }
    Ok(())
}

/// HP cost and deaths per ordinary encounter (elites and monsters met 4 times or more).
pub(super) fn costs() -> Result<()> {
    // (act, kind, enemies) -> [fights, deaths, costs, rounds]
    let mut table: IndexMap<(i64, String, String), (i64, i64, Vec<f64>, Vec<i64>)> = IndexMap::new();
    for f in load()? {
        let (Some(died), Some(enemies)) = (f.died, f.enemies.as_deref().filter(|e| !e.is_empty())) else { continue };
        if f.kind != "boss" {
            let row = table.entry((f.act, f.kind.clone(), upto(enemies, 56).to_string())).or_default();
            row.0 += 1;
            row.1 += died as i64;
            row.3.push(f.rounds);
            if let (false, Some(hp_out)) = (died, f.hp_out) {
                row.2.push((f.hp_in - hp_out) as f64 / f.max_hp as f64);
            }
        }
    }
    let mut rows: Vec<(&(i64, String, String), &(i64, i64, Vec<f64>, Vec<i64>), f64)> = table.iter().filter(|(_, v)| v.0 >= 4).map(|(k, v)| (k, v, base::fsum(v.2.iter().copied()) / v.2.len().max(1) as f64)).collect();
    base::sort_by_key(&mut rows, |r| (r.0 .0, -r.2));
    for ((act, kind, name), v, cost) in rows {
        out!("act {} {:7} {:56} fights {:3}  deaths {}  cost {:3.0}% of Max HP  rounds {:.1}", act, kind, name, v.0, v.1, 100.0 * cost, mean_i(v.3.iter().copied(), v.3.len()));
    }
    Ok(())
}

/// The first fight of one of `kinds` from `start` on: a line per round, then the plays.
pub(super) fn show(start: &str, kinds: &[String]) -> Result<()> {
    let mut text: Vec<String> = Vec::new();
    let mut plays: Vec<String> = Vec::new();
    let mut rnd: Option<String> = None;
    let mut on = false;

    fn flush(text: &mut Vec<String>, plays: &mut Vec<String>) {
        if !plays.is_empty() {
            text.push(format!("      plays: {}", plays.join(" > ")));
            plays.clear();
        }
    }

    for line in lines()? {
        let line = line?;
        if !on {
            if let Some(m) = ACT().captures(&line) {
                if upto(&line, start.chars().count()) >= start && kinds.iter().any(|k| *k == m[4]) {
                    on = true;
                    text.push(from(&line, 11).to_string());
                }
            }
        } else if ACT().is_match(&line) || OVER().is_match(&line) || line.contains("boss fight over") {
            flush(&mut text, &mut plays);
            text.push(from(&line, 11).to_string());
            if !line.contains("boss fight over") {
                break;
            }
        } else if let Some(m) = COMBAT().captures(&line) {
            if Some(&m[2]) != rnd.as_deref() {
                flush(&mut text, &mut plays);
                rnd = Some(m[2].to_string());
                text.push(format!("r{} hp {}/{} blk {} en {}{} | {} | {}", &m[2], &m[3], &m[4], &m[5], &m[6], &m[7], &m[8], &m[9]));
            }
        } else if let Some(m) = re!(r"DEBUG play_card .*-> Playing '([^']+)'").captures(&line) {
            plays.push(m[1].to_string());
        } else if let Some(m) = re!(r"Using potion '([^']+)'").captures(&line) {
            plays.push(format!("POTION {}", &m[1]));
        } else if line.contains("DEBUG ending r") {
            plays.push(format!("[{}]", line.split("DEBUG ").nth(1).unwrap_or("")));
        } else if line.contains("hand select") || line.contains("DEBUG choose") {
            let rest = line.split("DEBUG ").nth(1).context("IndexError: list index out of range")?;
            plays.push(format!("{{{}}}", upto(rest, 160)));
        } else if let Some(m) = re!(r"Selecting card from hand: (.*)|Choosing card: (.*)").captures(&line) {
            let picked = m.get(1).map(|g| g.as_str()).filter(|s| !s.is_empty()).or_else(|| m.get(2).map(|g| g.as_str()));
            plays.push(format!("<pick {}>", picked.unwrap_or("None")));
        }
    }
    flush(&mut text, &mut plays);
    out!("{}", text.join("\n"));
    Ok(())
}

/// The fight each run ended in, from `since` on.
pub(super) fn deaths(since: &str) -> Result<()> {
    for f in load()? {
        if f.died == Some(true) && f.t.as_str() >= since {
            let settings = _knobs(&f).iter().map(|(k, v)| format!("{}={}", k, base::str_of(v))).collect::<Vec<_>>().join(" ");
            let who = f.char.clone().unwrap_or_else(|| "None".to_string());
            let enemies = f.enemies.clone().unwrap_or_else(|| "None".to_string());
            out!("{} {:11} a{} act {} floor {:2} {:7} {:34} rounds {:2}  entered on {}/{}  {}", slice(&f.t, 5, 16), upto(&who, 11), base::str_of(&f.asc), f.act, f.floor, f.kind, upto(&enemies, 34), f.rounds, f.hp_in, f.max_hp, settings);
        }
    }
    Ok(())
}

/// Per setting and value: runs, where they ended, and the bosses they got past (a run that died at a boss met it).
pub(super) fn knobs(since: &str) -> Result<()> {
    let mut runs: Vec<Value> = Vec::new();
    for r in read_jsonl(&log_path("runs.jsonl"))? {
        if r["knobs"].truthy() && crate::run::modes::standard(&r) && r["time"].as_str().context("KeyError: 'time'")? >= since {
            runs.push(r);
        }
    }
    let names: BTreeSet<String> = runs.iter().flat_map(|r| r["knobs"].entries().map(|(k, _)| k.clone())).collect();
    for name in names {
        let mut table: Vec<(Value, Vec<&Value>)> = Vec::new();
        for r in &runs {
            if r["knobs"].has(&name) {
                push_by_value(&mut table, &r["knobs"][&name], r);
            }
        }
        table.sort_by(|a, b| value_cmp(&a.0, &b.0));
        for (value, rs) in table {
            let count = |test: &dyn Fn(&Value) -> bool| rs.iter().filter(|r| test(r)).count();
            let won = count(&|r| r["result"] == "win");
            let met2 = count(&|r| (r["act"].int() == 2 && r["floor"].int() == 33) || r["act"].int() >= 3);
            let met3 = count(&|r| (r["act"].int() == 3 && r["floor"].int() == 48) || r["result"] == "win");
            out!(
                "{:14} {}  runs {:3}  mean floor {:4.1}  past act 1 {:3}/{:<3}  past the act 2 boss {:2}/{:<2}  last boss {}/{}",
                name,
                fmt_value(&value, 5),
                rs.len(),
                mean_i(rs.iter().map(|r| r["floor"].int()), rs.len()),
                count(&|r| r["act"].int() >= 2),
                rs.len(),
                count(&|r| r["act"].int() >= 3),
                met2,
                won,
                met3
            );
        }
    }
    Ok(())
}

/// Rounds and enemy HP removed a round in ordinary fights, by act.
pub(super) fn pace(since: &str) -> Result<()> {
    let mut table: BTreeMap<i64, Vec<(i64, f64, bool)>> = BTreeMap::new();
    for f in load()? {
        if let (true, false, Some(died), true) = (f.kind == "monster", f.turns.is_empty(), f.died, f.t.as_str() >= since) {
            table.entry(f.act).or_default().push((f.rounds, _dealt(&f)? as f64 / f.rounds.max(1) as f64, died));
        }
    }
    for (act, rows) in table {
        out!("act {}: ordinary fights {:4}  rounds {:.2}  enemy HP removed a round {:.1}  deaths {}", act, rows.len(), mean_i(rows.iter().map(|r| r.0), rows.len()), mean_f(rows.iter().map(|r| r.1), rows.len()), rows.iter().filter(|r| r.2).count());
    }
    Ok(())
}

/// Ordinary fights under each value of the setting `name`, by character and act.
pub(super) fn rooms(name: &str, since: &str) -> Result<()> {
    // (who, act, value) -> [(rounds, enemy HP a round, cost, died)]
    let mut table: Vec<((Option<String>, i64, Value), Vec<(i64, f64, f64, bool)>)> = Vec::new();
    for f in load()? {
        let value = _knobs(&f).get(name).cloned().unwrap_or(Value::Null);
        let Some(died) = f.died else { continue };
        if f.kind != "monster" || f.turns.is_empty() || value.is_null() || f.t.as_str() < since {
            continue;
        }
        let out = if died { Some(0) } else { f.hp_out };
        if let Some(out) = out {
            for who in [f.char.clone(), Some("all".to_string())] {
                let row = (f.rounds, _dealt(&f)? as f64 / f.rounds.max(1) as f64, (f.hp_in - out) as f64 / f.max_hp as f64, died);
                match table.iter_mut().find(|(k, _)| k.0 == who && k.1 == f.act && same_value(&k.2, &value)) {
                    Some((_, list)) => list.push(row),
                    None => table.push(((who, f.act, value.clone()), vec![row])),
                }
            }
        }
    }
    let text = |who: &Option<String>| who.clone().unwrap_or_else(|| "None".to_string());
    table.sort_by(|(a, _), (b, _)| (a.0.as_deref() == Some("all"), text(&a.0), a.1).cmp(&(b.0.as_deref() == Some("all"), text(&b.0), b.1)).then_with(|| value_cmp(&a.2, &b.2)));
    for ((who, act, value), v) in table {
        if v.len() >= 8 {
            let who = who.context("TypeError: unsupported format string passed to NoneType.__format__")?;
            out!(
                "{:12} act {} {} {}: fights {:3}  rounds {:.2}  enemy HP a round {:5.1}  cost {:4.1}% of Max HP  deaths {}",
                who,
                act,
                name,
                fmt_value(&value, 4),
                v.len(),
                mean_i(v.iter().map(|x| x.0), v.len()),
                mean_f(v.iter().map(|x| x.1), v.len()),
                100.0 * base::fsum(v.iter().map(|x| x.2)) / v.len() as f64,
                v.iter().filter(|x| x.3).count()
            );
        }
    }
    Ok(())
}

/// Artifact charges on the enemies each round and when they were gone; the fights of `kinds` one by one.
pub(super) fn artifact(since: &str, kinds: &[String]) -> Result<()> {
    let mut gone: BTreeMap<String, Vec<(i64, i64)>> = BTreeMap::new();
    for f in load()? {
        let left = _by_round(&f, |e| re!(r"ARTIFACT:(\d+)").captures_iter(e).map(|m| int(&m[1])).sum::<Result<i64>>())?;
        let Some(died) = f.died else { continue };
        if left.is_empty() || left[0] == 0 || f.t.as_str() < since {
            continue;
        }
        let by = left.iter().position(|a| *a == 0).map(|n| n as i64 + 1);
        gone.entry(f.kind.clone()).or_default().push((by.unwrap_or(left.len() as i64 + 1) - 1, left.len() as i64));
        if kinds.contains(&f.kind) {
            out!(
                "{} {:7} {:24} {:11} {:4} rounds {:2}  gone by {:>2}  | {}",
                slice(&f.t, 5, 16),
                f.kind,
                upto(f.enemies.as_deref().unwrap_or(""), 24),
                f.char.as_deref().unwrap_or("None"),
                if died { "lost" } else { "won " },
                left.len(),
                by.map_or("-".to_string(), |b| b.to_string()),
                left.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(" ")
            );
        }
    }
    for (kind, rows) in gone {
        out!("{:7} {:3} fights: Artifact stood for {:.1} of {:.1} rounds", kind, rows.len(), mean_i(rows.iter().map(|r| r.0), rows.len()), mean_i(rows.iter().map(|r| r.1), rows.len()));
    }
    Ok(())
}

/// Crusher and Rocket: which died first and when, then both crabs' HP by round.
pub(super) fn crabs(since: &str) -> Result<()> {
    let mut tally: BTreeMap<(String, String), i64> = BTreeMap::new();
    for f in load()? {
        let Some(died) = f.died else { continue };
        if f.enemies.as_deref() != Some("CRUSHER+ROCKET") || f.t.as_str() < since {
            continue;
        }
        let path = _by_round(&f, |e| {
            let mut hp = [0i64, 0];
            for m in re!(r"(CRUSHER|ROCKET)_\d+ (\d+)hp").captures_iter(e) {
                hp[(&m[1] == "ROCKET") as usize] = int(&m[2])?;
            }
            Ok(hp)
        })?;
        let at = path.iter().position(|[c, r]| *c == 0 || *r == 0);
        let first = match at {
            None => "neither",
            Some(at) if path[at][0] == 0 => "Crusher",
            Some(_) => "Rocket",
        };
        *tally.entry((first.to_string(), if died { "lost" } else { "won" }.to_string())).or_insert(0) += 1;
        let when = match at {
            Some(at) => format!("by round {:2}, the other on {:3}", at + 1, path[at][0].max(path[at][1])),
            None => " ".repeat(31),
        };
        out!(
            "{} {:11} {:4} rounds {:2}  first to die: {:7} {} | {}",
            slice(&f.t, 5, 16),
            f.char.as_deref().unwrap_or("None"),
            if died { "lost" } else { "won " },
            path.len(),
            first,
            when,
            path.iter().map(|[c, r]| format!("{c}/{r}")).collect::<Vec<_>>().join(" ")
        );
    }
    out!("{}", Datum::Dict(tally.into_iter().map(|((a, b), n)| (Datum::Str(format!("{a} {b}")), Datum::Int(n))).collect()).repr());
    Ok(())
}

/// HP the other side lost a round in this fight, from one round's first look to the next (a heal or a new form is not a loss).
fn boss_pace(f: &Fight) -> Result<f64> {
    let hp = _by_round(f, _enemy_hp)?;
    let lost: i64 = hp.iter().zip(hp.iter().skip(1)).map(|(a, b)| (a - b).max(0)).sum();
    Ok(lost as f64 / (hp.len() as i64 - 1).max(1) as f64)
}

/// Boss HP lost a round by act, won against lost by that pace, and the pace under each value of each setting (against the
/// character's usual against that boss).
pub(super) fn bosspace(since: &str) -> Result<()> {
    let mut rows: Vec<(Fight, f64)> = Vec::new();
    for f in load()? {
        if f.kind == "boss" && f.died.is_some() && f.rounds >= 3 && f.char.as_deref().is_some_and(|c| !c.is_empty()) && f.t.as_str() >= since {
            let pace = boss_pace(&f)?;
            rows.push((f, pace));
        }
    }
    let acts: BTreeSet<i64> = rows.iter().map(|(f, _)| f.act).collect();
    for act in acts {
        let sub: Vec<&(Fight, f64)> = rows.iter().filter(|(f, _)| f.act == act).collect();
        let bands = [(0, 20), (20, 25), (25, 30), (30, 35), (35, 45), (45, 999)];
        let won = |lo: i64, hi: i64| {
            let v: Vec<&&(Fight, f64)> = sub.iter().filter(|x| lo as f64 <= x.1 && x.1 < hi as f64).collect();
            format!("{}/{}", v.iter().filter(|(f, _)| f.died == Some(false)).count(), v.len())
        };
        out!(
            "act {}: {} boss fights, {:.1} a round; won by HP a round: {}",
            act,
            sub.len(),
            mean_f(sub.iter().map(|(_, p)| *p), sub.len()),
            bands.iter().map(|(lo, hi)| format!("{}-{}: {}", lo, if *hi < 999 { hi.to_string() } else { String::new() }, won(*lo, *hi))).collect::<Vec<_>>().join("  ")
        );
        let key = |f: &Fight| (f.char.clone().unwrap_or_default(), f.enemies.clone());
        let mut lists: IndexMap<(String, Option<String>), Vec<f64>> = IndexMap::new();
        for (f, p) in &sub {
            lists.entry(key(f)).or_default().push(*p);
        }
        let usual: IndexMap<(String, Option<String>), f64> = lists.into_iter().map(|(k, v)| (k, base::fsum(v.iter().copied()) / v.len() as f64)).collect();
        let names: BTreeSet<String> = sub.iter().flat_map(|(f, _)| _knobs(f).keys().cloned().collect::<Vec<_>>()).collect();
        for name in names {
            let mut arms: Vec<(Value, Vec<(f64, bool)>)> = Vec::new();
            for (f, p) in &sub {
                if let Some(value) = _knobs(f).get(&name).filter(|v| !v.is_null()) {
                    push_by_value(&mut arms, value, (p - usual[&key(f)], f.died == Some(false)));
                }
            }
            if arms.len() < 2 {
                continue;
            }
            arms.sort_by(|a, b| value_cmp(&a.0, &b.0));
            let mut cells: Vec<String> = Vec::new();
            for (value, v) in arms {
                let mean = mean_f(v.iter().map(|(d, _)| *d), v.len());
                let se = (base::fsum(v.iter().map(|(d, _)| (d - mean).powf(2.0))) / (v.len() as i64 - 1).max(1) as f64 / v.len() as f64).powf(0.5);
                cells.push(format!("{}: {:+5.1} a round (se {:.1}), won {}/{}", base::str_of(&value), mean, se, v.iter().filter(|(_, w)| *w).count(), v.len()));
            }
            out!("    {:14} {}", name, cells.join("   "));
        }
    }
    Ok(())
}

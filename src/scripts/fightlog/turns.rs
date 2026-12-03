//! The reports turn by turn: what the planner read against what a play did, cards left in hand, turns that cost more than
//! planned, idle turns, and the Insatiable's Sandpit.

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::rc::Rc;

use anyhow::{Context, Result};
use indexmap::IndexMap;

use super::parse::{_endings, _enemy_hp, _turns, lines, Combat, IN_HAND};
use super::values::{from, mean_i, slice, upto, Counter};
use crate::base;
use crate::re;
use crate::scripts::modelfight::{int, out, Datum};

/// Single-enemy plays with nothing on the enemy that bends damage, read against done. X-cost cards are left out (the hand
/// shows their damage for one energy); orb cards read 0 (their damage and Block come from the orbs, in `combat::simulate`).
pub(super) fn reads() -> Result<()> {
    let odd = ["SLIPPERY", "INTANGIBLE", "HARD_TO_KILL", "FLUTTER", "SOAR", "SKITTISH", "BURROWED", "PLATING", "ASLEEP", "ADAPTABLE", "SLOW", "VULNERABLE", "HANG"];
    let mut table: IndexMap<String, Vec<[i64; 4]>> = IndexMap::new();
    let took = |g: &Combat| -> Result<i64> { Ok(_enemy_hp(g.group(8))? + re!(r"hp/(\d+)blk").captures_iter(g.group(8)).map(|m| int(&m[1])).sum::<Result<i64>>()?) };
    for (_kind, _first, plays, _last) in _turns()? {
        for (before, name, after) in plays {
            if before.group(8).contains(" ; ") || odd.iter().any(|o| before.group(8).contains(o)) || _enemy_hp(after.group(8))? == 0 {
                continue;
            }
            let Some(card) = IN_HAND().captures_iter(before.group(9)).find(|c| c[2].trim() == name) else { continue };
            if &card[3] == "X" {
                continue;
            }
            let d = re!(r"d(\d+)(?:x(\d+))?").captures(&card[5]);
            let b = re!(r"b(\d+)").captures(&card[5]);
            let read = match d {
                Some(d) => int(&d[1])? * d.get(2).map_or(Ok(1), |x| int(x.as_str()))?,
                None => 0,
            };
            let row = [read, took(&before)? - took(&after)?, b.map_or(Ok(0), |b| int(&b[1]))?, int(after.group(5))? - int(before.group(5))?];
            table.entry(name.trim_end_matches('+').to_string()).or_default().push(row);
        }
    }
    let mut rows: Vec<(&String, usize, [f64; 4])> = table.iter().filter(|(_, v)| v.len() >= 5).map(|(n, v)| (n, v.len(), [0, 1, 2, 3].map(|i| mean_i(v.iter().map(|x| x[i]), v.len())))).collect();
    base::sort_by_key(&mut rows, |r| -((r.2[0] - r.2[1]).abs() + (r.2[2] - r.2[3]).abs()));
    for (n, k, [rd, dd, rb, gb]) in rows.into_iter().take(50) {
        out!("{:24} n {:4}  damage read {:5.1} did {:5.1}   Block read {:5.1} got {:5.1}", n, k, rd, dd, rb, gb);
    }
    Ok(())
}

/// Per card, in fights of `kinds`: played against left in hand at the end of a turn that could pay for it.
pub(super) fn unplayed(kinds: &[String]) -> Result<()> {
    let (mut played, mut left) = (Counter::default(), Counter::default());
    for (kind, first, plays, last) in _turns()? {
        if kind.is_some_and(|k| kinds.contains(&k)) {
            for (_before, name, _after) in &plays {
                played.add(name.trim_end_matches('+'));
            }
            let energy = int(first.group(6))?;
            for c in IN_HAND().captures_iter(last.group(9)) {
                if c[4].is_empty() && c[3].chars().all(|x| x.is_numeric()) && int(&c[3])? <= energy {
                    left.add(c[2].trim().trim_end_matches('+'));
                }
            }
        }
    }
    let names: BTreeSet<&String> = left.0.keys().chain(played.0.keys()).collect();
    let mut rows: Vec<(f64, &String)> = names.into_iter().filter(|n| left.get(n) + played.get(n) >= 12).map(|n| (left.get(n) as f64 / (left.get(n) + played.get(n)) as f64, n)).collect();
    rows.sort_by(|a, b| b.partial_cmp(a).unwrap_or(Ordering::Equal));
    for (share, n) in rows.into_iter().take(45) {
        out!("{:24} played {:4}  left {:4}  ({:.0}% left)", n, played.get(n), left.get(n), 100.0 * share);
    }
    Ok(())
}

/// `print`'s text of a kind of fight.
fn kind_text(kind: &Option<String>) -> &str {
    kind.as_deref().unwrap_or("None")
}

/// Turns that cost 3 HP or more beyond the plan, by enemy, and the last twelve of them.
pub(super) fn surprises(since: &str) -> Result<()> {
    // (time, kind, names, last, expected, lost)
    let mut rows: Vec<(String, Option<String>, String, Rc<Combat>, i64, i64)> = Vec::new();
    for (t, kind, names, last, expected, after) in _endings()? {
        if let (Some(after), true) = (after, t.as_str() >= since) {
            let lost = int(last.group(3))? - after;
            rows.push((t, kind, names, last, expected, lost));
        }
    }
    let under: Vec<&(String, Option<String>, String, Rc<Combat>, i64, i64)> = rows.iter().filter(|r| r.5 - r.4 >= 3).collect();
    out!("turns {}; lost 3 HP or more beyond the plan: {}; 3 or more less: {}", rows.len(), under.len(), rows.iter().filter(|r| r.4 - r.5 >= 3).count());
    let (mut turns, mut worst) = (Counter::default(), Counter::default());
    for r in &rows {
        turns.add(upto(&r.2, 44));
    }
    for r in &under {
        worst.add(upto(&r.2, 44));
    }
    for (name, n) in worst.most_common(Some(15)) {
        out!("  {:44} {:3} of {:4} turns", name, n, turns.get(&name));
    }
    for (t, kind, _names, last, expected, lost) in under.iter().skip(under.len().saturating_sub(12)).map(|r| (&r.0, &r.1, &r.2, &r.3, r.4, r.5)) {
        out!(
            "{} {} expected {} lost {} | r{} hp {} blk {} en {}{} | {} | {}",
            from(t, 5),
            kind_text(kind),
            expected,
            lost,
            last.group(2),
            last.group(3),
            last.group(5),
            last.group(6),
            last.group(7),
            upto(last.group(8), 150),
            upto(last.group(9), 160)
        );
    }
    Ok(())
}

/// Turns ended with energy and a payable card while 8 HP or more was about to go.
pub(super) fn idle(since: &str) -> Result<()> {
    let mut rows: Vec<(String, Option<String>, String, Rc<Combat>, i64)> = Vec::new();
    for (t, kind, names, last, expected, _after) in _endings()? {
        let energy = int(last.group(6))?;
        let mut spare = false;
        for c in IN_HAND().captures_iter(last.group(9)) {
            if c[4].is_empty() && c[3].chars().all(|x| x.is_numeric()) && int(&c[3])? <= energy && !c[5].trim().is_empty() {
                spare = true;
                break;
            }
        }
        // (Under Vital Spark every Skill played makes each hit on us harder: holding a Defend there is no idle turn.)
        if t.as_str() >= since && energy >= 1 && spare && expected >= 8 && !last.group(8).contains("VITAL_SPARK") {
            rows.push((t, kind, names, last, expected));
        }
    }
    let mut tally = Counter::default();
    for r in &rows {
        tally.add(upto(&r.2, 40));
    }
    out!("{}", Datum::List(tally.most_common(Some(15)).into_iter().map(|(k, n)| Datum::Tuple(vec![Datum::Str(k), Datum::Int(n)])).collect()).repr());
    for (t, kind, _names, last, expected) in rows.iter().skip(rows.len().saturating_sub(25)) {
        out!("{} {} energy {} expects to lose {} | hp {}{} | {} | {}", from(t, 5), kind_text(kind), last.group(6), expected, last.group(3), last.group(7), upto(last.group(8), 150), upto(last.group(9), 170));
    }
    Ok(())
}

/// The Insatiable's fights, and the Sandpit round by round (E: a Frantic Escape in hand).
pub(super) fn pit(since: &str) -> Result<()> {
    let mut fight: Vec<String> = Vec::new();
    let mut tally = Counter::default();
    let no_group = "AttributeError: 'NoneType' object has no attribute 'group'";
    for line in lines()? {
        let line = line?;
        if line.contains(" combat r") && line.contains("THE_INSATIABLE_0") || (!fight.is_empty() && line.contains(" ending r")) {
            fight.push(line);
        } else if line.contains("boss fight over") && line.contains("INSATIABLE") && !fight.is_empty() {
            let states: Vec<&String> = fight.iter().filter(|x| x.contains(" combat r")).collect();
            let last = states[states.len() - 1];
            let end = fight.iter().rfind(|x| x.contains(" ending r"));
            let mut shown: IndexMap<String, String> = IndexMap::new();
            for x in &states {
                // the first state of each round: the Sandpit as the turn began
                let rnd = re!(r"combat r(\d+) ").captures(x).context(no_group)?[1].to_string();
                let sand = re!(r"SANDPIT:(\d+)").captures(x);
                let hand = x.rsplit_once("| hand").map_or(x.as_str(), |p| p.1);
                shown.entry(rnd).or_insert_with(|| format!("{}{}", sand.map_or("-".to_string(), |s| s[1].to_string()), if hand.contains("Frantic Escape") { "E" } else { "" }));
            }
            let sand = re!(r"SANDPIT:(\d+)").captures(last).map(|s| s[1].to_string());
            let hp = int(&re!(r" hp (\d+)/").captures(last).context(no_group)?[1])?;
            let expect = match end {
                Some(e) => int(&re!(r"expecting to lose (\d+)").captures(e).context(no_group)?[1])?,
                None => 0,
            };
            let eaten = || -> Result<bool> { Ok(sand.as_deref().map(int).transpose()?.is_some_and(|s| s <= 1) && hp > expect) };
            let how = if line.contains(" won;") {
                "won"
            } else if eaten()? {
                "eaten"
            } else {
                "lost"
            };
            if upto(&line, 16) >= since {
                tally.add(how);
                let boss = re!(r"boss hp \d+ -> (\d+)").captures(&line).context(no_group)?[1].to_string();
                out!("{} {:5} rounds {:2}  boss left {:>3}  hp {:2}  Sandpit at the end {}  | {}", slice(&line, 5, 16), how, shown.len(), boss, hp, sand.as_deref().unwrap_or("-"), shown.values().cloned().collect::<Vec<_>>().join(" "));
            }
            fight = Vec::new();
        }
    }
    out!("{}", Datum::Dict(tally.0.iter().map(|(k, n)| (Datum::str(k), Datum::Int(*n))).collect()).repr());
    Ok(())
}

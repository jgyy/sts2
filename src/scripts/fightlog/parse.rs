//! The bot's log line by line: the patterns of the lines the reports read, and the fights, turns and turn ends in it.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use anyhow::{Context, Result};
use indexmap::IndexMap;
use regex::Regex;
use serde_json::{Map, Value};

use super::files::{file_lines, io_error, join, log_path, read_jsonl, read_text, LOGS};
use super::values::{strftime, strptime, upto};
use crate::re;
use crate::scripts::modelfight::int;

/// An "act" line: (1) the time, (2) the act, (3) the floor, (4) the kind of room, (5) HP, (6) Max HP, (7) gold.
pub(super) fn ACT() -> &'static Regex {
    re!(r"^(\S+ \S+) INFO act (\d) floor (\d+)  (\w+)  hp (\d+)/(\d+)  gold (\d+)")
}

/// A "run N over" line: (1) the time, (2) win or loss, (3) the act, (4) the floor.
pub(super) fn OVER() -> &'static Regex {
    re!(r"^(\S+ \S+) INFO run \d+ over: (\w+) on act (\d) floor (\d+)")
}

/// A `combat r` line: see [`Combat`].
pub(super) fn COMBAT() -> &'static Regex {
    re!(r"^(\S+ \S+) DEBUG combat r(\d+) hp (\d+)/(\d+) blk (\d+) en (\d+)(.*?) \| (.*?) \| hand (.*)$")
}

/// A play: (1) the action's parameters, (2) the card's name.
pub(super) fn PLAYED() -> &'static Regex {
    re!(r"DEBUG play_card (\{.*?\}) -> Playing '(.+?)'(?: targeting .*)?$")
}

/// A card of the hand of a `combat r` line: (1) its index, (2) its name, (3) its cost, (4) "!" when it cannot be played,
/// (5) the damage and Block it shows (" d6", " d3x2", " b5").
pub(super) fn IN_HAND() -> &'static Regex {
    re!(r"(\d+):(.+?)\((\w+)(!?)((?: [db]\d+(?:x\d+)?)*)\)(?:, |$)")
}

/// A turn ended by the planner: (1) the time, (2) the round, (3) HP, (4) the HP it expects to lose.
pub(super) fn ENDING() -> &'static Regex {
    re!(r"^(\S+ \S+) DEBUG ending r(\d+) on (\d+) HP, expecting to lose (\d+)")
}

/// A `combat r` line as COMBAT matched it: `group(1)` the time, then the round, HP, Max HP, Block, energy, our powers, the
/// enemies, and `group(9)` the hand.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Combat(Vec<String>);

impl Combat {
    /// The line's groups, or None for a line of another kind.
    pub(super) fn of(line: &str) -> Option<Combat> {
        COMBAT().captures(line).map(|m| Combat((0..10).map(|i| m.get(i).map_or("", |g| g.as_str()).to_string()).collect()))
    }

    /// `m.group(n)`.
    pub(super) fn group(&self, n: usize) -> &str {
        &self.0[n]
    }
}

/// Every log line, oldest first (a log that cannot be read gives its error in its place).
pub(super) fn lines() -> Result<impl Iterator<Item = Result<String>>> {
    let logs = LOGS();
    let mut names: Vec<(i64, String)> = Vec::new();
    for entry in std::fs::read_dir(if logs.is_empty() { "." } else { &logs }).map_err(|e| io_error(&e, &logs))? {
        let name = entry.map_err(|e| io_error(&e, &logs))?.file_name().to_string_lossy().into_owned();
        if name.starts_with("bot.log") {
            let key = if name.chars().last().is_some_and(|c| c.is_numeric()) { -int(name.rsplit_once('.').map_or("", |x| x.1))? } else { 1 };
            names.push((key, name));
        }
    }
    names.sort_by_key(|(key, _)| *key);
    Ok(names.into_iter().flat_map(move |(_, name)| match read_text(&join(&logs, &name)) {
        Ok(text) => file_lines(&text).into_iter().map(|line| Ok(line.to_string())).collect::<Vec<_>>(),
        Err(e) => vec![Err(e)],
    }))
}

/// The enemies of a combat line by name, e.g. CRUSHER+ROCKET.
pub(super) fn _names(enemies: &str) -> String {
    let names: BTreeSet<String> = enemies.split(" ; ").map(|e| re!(r"_\d+$").replace(e.split(' ').next().unwrap_or(""), "").into_owned()).collect();
    names.into_iter().collect::<Vec<_>>().join("+")
}

/// `(f.get("run") or {}).get("knobs") or {}`.
pub(super) fn _knobs(f: &Fight) -> Map<String, Value> {
    match f.run.as_deref().map(|r| &r["knobs"]) {
        Some(Value::Object(m)) => m.clone(),
        _ => Map::new(),
    }
}

/// HP of everything on the other side (an enemy "on 999999999" is one already beaten).
pub(super) fn _enemy_hp(enemies: &str) -> Result<i64> {
    re!(r" (\d+)hp/").captures_iter(enemies).map(|m| int(&m[1]).map(|x| if x < 100_000 { x } else { 0 })).sum()
}

/// Enemy HP removed in a fight: all of it, unless it was our death.
pub(super) fn _dealt(f: &Fight) -> Result<i64> {
    Ok(_enemy_hp(&f.turns[0].enemies)? - if f.died == Some(true) { _enemy_hp(&f.turns[f.turns.len() - 1].enemies)? } else { 0 })
}

/// read(enemies) at the first look of each round of a fight, in round order.
pub(super) fn _by_round<T>(f: &Fight, read: impl Fn(&str) -> Result<T>) -> Result<Vec<T>> {
    let mut first: BTreeMap<i64, T> = BTreeMap::new();
    for t in &f.turns {
        if let Entry::Vacant(e) = first.entry(t.rnd) {
            e.insert(read(&t.enemies)?);
        }
    }
    Ok(first.into_values().collect())
}

/// A look at the fight: of the original's `(round, hp, block, energy, powers, enemies, hand, time)`, what the reports read.
#[derive(Clone, Debug)]
pub(super) struct Turn {
    pub(super) rnd: i64,
    /// the enemies' part of the `combat r` line
    pub(super) enemies: String,
}

/// One fight of the log. `died` is None while the original's record had no "died" key (a fight still going when the log ends, or
/// when its run did); `run`, `char`, `asc` are those of the run it was in (None: the run is not over, or not on record).
#[derive(Clone, Debug)]
pub(super) struct Fight {
    pub(super) t: String,
    pub(super) act: i64,
    pub(super) floor: i64,
    pub(super) kind: String,
    pub(super) hp_in: i64,
    pub(super) max_hp: i64,
    pub(super) enemies: Option<String>,
    pub(super) rounds: i64,
    pub(super) turns: Vec<Turn>,
    pub(super) hp_out: Option<i64>,
    pub(super) died: Option<bool>,
    pub(super) run: Option<Rc<Value>>,
    pub(super) char: Option<String>,
    pub(super) asc: Value,
}

/// Every fight of the log, those of Blitz runs left out. A fight that was still going when the log ends has no "died".
pub(super) fn load() -> Result<Vec<Fight>> {
    let mut by_time: IndexMap<String, Rc<Value>> = IndexMap::new();
    for r in read_jsonl(&log_path("runs.jsonl"))? {
        let time = upto(r["time"].as_str().context("KeyError: 'time'")?, 19).replace('T', " ");
        by_time.insert(time, Rc::new(r));
    }
    let mut fights: Vec<Fight> = Vec::new();
    let mut cur: Option<usize> = None;
    let mut in_run: Vec<usize> = Vec::new();
    for line in lines()? {
        let line = line?;
        if let Some(m) = ACT().captures(&line) {
            let (t, act, floor, kind, hp, mx) = (&m[1], int(&m[2])?, int(&m[3])?, &m[4], int(&m[5])?, int(&m[6])?);
            if let Some(c) = cur {
                if (floor, act) != (fights[c].floor, fights[c].act) {
                    fights[c].hp_out = Some(hp);
                    fights[c].died = Some(false);
                    cur = None;
                }
            }
            if matches!(kind, "monster" | "elite" | "boss") && cur.is_none() {
                fights.push(Fight { t: t.to_string(), act, floor, kind: kind.to_string(), hp_in: hp, max_hp: mx, enemies: None, rounds: 0, turns: Vec::new(), hp_out: None, died: None, run: None, char: None, asc: Value::Null });
                cur = Some(fights.len() - 1);
                in_run.push(fights.len() - 1);
            }
        } else if let (Some(c), Some(m)) = (cur, if cur.is_some() { COMBAT().captures(&line) } else { None }) {
            let f = &mut fights[c];
            let (rnd, hp) = (int(&m[2])?, int(&m[3])?);
            if f.enemies.is_none() {
                f.enemies = Some(_names(&m[8]));
                f.hp_in = hp;
            }
            f.rounds = f.rounds.max(rnd);
            f.turns.push(Turn { rnd, enemies: m[8].to_string() });
        } else if let Some(m) = OVER().captures(&line) {
            let result = m[2].to_string();
            let at = strptime(&m[1])?;
            let run = (-2..8).find_map(|d| by_time.get(&strftime(at + d)).cloned());
            if let Some(c) = cur {
                fights[c].died = Some(result == "loss");
                fights[c].hp_out = if result == "loss" { Some(0) } else { None };
            }
            let char = match &run {
                Some(r) => Some(r["character"].as_str().context("AttributeError: 'NoneType' object has no attribute 'replace'")?.replace("The ", "")),
                None => None,
            };
            for i in in_run.drain(..) {
                let f = &mut fights[i];
                f.run = run.clone();
                f.char = char.clone();
                f.asc = run.as_ref().map_or(Value::Null, |r| r["ascension"].clone());
            }
            cur = None;
        }
    }
    // (the reports are about the standard game: Blitz's floors and ascensions mean something else)
    fights.retain(|f| f.run.as_deref().is_none_or(crate::run::modes::standard));
    Ok(fights)
}

/// A turn ended: (kind of fight, first state of the turn, [(state before a play, card name, state after)], last state).
pub(super) type TurnEnded = (Option<String>, Rc<Combat>, Vec<(Rc<Combat>, String, Rc<Combat>)>, Rc<Combat>);

/// Every turn ended, in the order of the log.
pub(super) fn _turns() -> Result<Vec<TurnEnded>> {
    let mut ended: Vec<TurnEnded> = Vec::new();
    let mut kind: Option<String> = None;
    let (mut first, mut last): (Option<Rc<Combat>>, Option<Rc<Combat>>) = (None, None);
    let mut pending: Option<(Rc<Combat>, String)> = None;
    let mut plays: Vec<(Rc<Combat>, String, Rc<Combat>)> = Vec::new();
    for line in lines()? {
        let line = line?;
        if let Some(m) = ACT().captures(&line) {
            kind = Some(m[4].to_string());
            (first, last, pending) = (None, None, None);
            plays = Vec::new();
        } else if let Some(m) = Combat::of(&line).map(Rc::new) {
            if first.as_ref().is_none_or(|f| f.group(2) != m.group(2)) {
                first = Some(m.clone());
                plays = Vec::new();
            }
            if let Some((before, name)) = pending.take() {
                plays.push((before, name, m.clone()));
            }
            last = Some(m);
        } else if let (Some(m), Some(l)) = (PLAYED().captures(&line), &last) {
            pending = Some((l.clone(), m[2].to_string()));
        } else if line.contains("DEBUG end_turn") && line.contains("->") && first.is_some() {
            // (a turn with a first state has a last one: the two are set together)
            if let Some((f, l)) = first.take().zip(last.take()) {
                ended.push((kind.clone(), f, plays.clone(), l));
            }
            pending = None;
        }
    }
    Ok(ended)
}

/// The end of a turn: (time, kind of fight, enemy names, the last combat state of the turn, HP expected to be lost, HP the
/// next round began on or None).
pub(super) type Ending = (String, Option<String>, String, Rc<Combat>, i64, Option<i64>);

/// Every turn the planner ended, in the order of the log.
pub(super) fn _endings() -> Result<Vec<Ending>> {
    let mut found: Vec<Ending> = Vec::new();
    let mut kind: Option<String> = None;
    let mut last: Option<Rc<Combat>> = None;
    let mut pending: Option<(String, Option<String>, String, Rc<Combat>, i64)> = None;
    for line in lines()? {
        let line = line?;
        let act = ACT().captures(&line);
        if act.is_some() || OVER().is_match(&line) {
            if let Some((t, k, names, l, expected)) = pending.take() {
                found.push((t, k, names, l, expected, None));
            }
            if let Some(m) = act {
                kind = Some(m[4].to_string());
            }
            last = None;
        } else if let Some(m) = Combat::of(&line).map(Rc::new) {
            if let Some((t, k, names, l, expected)) = pending.take() {
                if int(m.group(2))? == int(l.group(2))? + 1 {
                    found.push((t, k, names, l, expected, Some(int(m.group(3))?)));
                } else {
                    pending = Some((t, k, names, l, expected));
                }
            }
            last = Some(m);
        } else if let (Some(m), Some(l)) = (ENDING().captures(&line), &last) {
            pending = Some((m[1].to_string(), kind.clone(), _names(l.group(8)), l.clone(), int(&m[4])?));
        }
    }
    Ok(found)
}

//! The map: what each room on the way to the boss is worth and costs, and which node to walk to next.

use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::LazyLock;

use super::*;

/// What a room of these kinds is worth on the way when the map is not known (the other kinds are worked out in `_room_value`).
const _ROOM_BASE: [(&str, f64); 4] = [("Unknown", 2.2), ("Treasure", 4.0), ("Boss", 0.0), ("Ancient", 3.0)];
/// Act 1 rows where the deck is still close to the starter deck.
const EARLY_ROWS: i64 = 8;

/// What one room is worth with the map unknown, by its kind, our HP (a share of Max HP) and gold (`early`: an act 1 row
/// under EARLY_ROWS). (the original's defaults: `early` False, `act` None.)
pub(super) fn _room_value(kind: &str, hp: f64, gold: i64, early: bool, act: Option<i64>) -> f64 {
    let mut v = _ROOM_BASE.iter().find(|(k, _)| *k == kind).map_or(1.0, |(_, v)| *v);
    if kind == "Elite" && early {
        v = -5.0; // a starter deck loses about 35 HP to an act 1 elite: only when there is no other way
    } else if kind == "Elite" {
        // only from a strong position
        v = if hp >= 0.9 {
            3.0
        } else if hp >= 0.7 {
            0.5
        } else {
            -6.0
        };
        if act == Some(1) && hp >= 0.7 {
            v = 3.5; // act 1 elites are cheap once the deck has a few cards, and their relics carry the run
        }
    } else if kind == "Monster" {
        v = if hp >= 0.45 { 1.5 } else { -1.0 };
    } else if kind == "RestSite" {
        v = 3.0 + (1.0 - hp) * 5.0;
    } else if kind == "Shop" {
        // (gold is worth nothing at the end of a run)
        v = if gold >= 300 {
            4.5
        } else if gold >= 150 {
            3.0
        } else if gold >= 80 {
            1.5
        } else {
            0.3
        };
    }
    v
}

/// HP a room costs on average (our runs): act -> (Monster, Elite)
const FIGHT_COST: [(i64, (i64, i64)); 3] = [(1, (5, 21)), (2, (12, 30)), (3, (14, 38))];
/// From this row of acts 2 and 3 an ordinary fight costs more than the act's average, before it less.
const LATE_ROW: i64 = 5;
/// Act -> (before LATE_ROW, from it): what an ordinary fight costs there, as a share of FIGHT_COST's.
const LATE_COST: [(i64, (f64, f64)); 2] = [(2, (0.85, 1.2)), (3, (0.93, 1.08))];
/// How much more than average a fight costs when the draws go wrong.
const BAD_LUCK: f64 = 1.7;
/// What getting past the boss is worth, in the units of the room rewards.
const BOSS_WORTH: f64 = 16.0;
/// Slay the Spire 2's Spoils Map marks a node of the next act's map worth 600 Gold to whoever walks through it (map_screen tags it
/// "Spoils:<type>"): the gold is spent at the shops after it (in the path's own shop value), and a little more for the rest of the run.
const SPOILS: &str = "Spoils:";
/// The Spoils Map's gold.
const SPOILS_GOLD: i64 = 600;
/// What the Spoils Map's gold is worth beyond the shops on the way.
const SPOILS_BONUS: f64 = 3.0;
/// The first game's burning elite, which holds the Emerald Key for act 4 (games/sts1/keys.rs): the key comes first (user, 2026-11-25:
/// "focus more collecting all keys"), and in acts 1-2 its elite kills seldom (3 of 58 fights) where act 3's kill one in six. Raised
/// 2026-11-26 (user: "focus even more on getting keys"): of 87 runs since act 4 opened the Ruby came in 72, the Emerald in 44; of the
/// 53 map choices with the burning elite on offer it was taken 28 times, and some of the rest went to a hallway fight by 2-13 points.
/// Raised again the same evening ("sts1 help focus even more to collect key"): the route aims for it from each act's first row; the
/// elite HP penalties and ELITE_FLOOR still keep it from being fought badly hurt (a run that dies collects no key).
pub static EMERALD_WORTH: LazyLock<IndexMap<i64, f64>> = LazyLock::new(|| IndexMap::from([(1, 30.0), (2, 32.0), (3, 28.0)]));
/// The most ways on the route walks before it judges the rest by the way so far.
pub(super) const MAX_PATHS: i64 = 1500;
/// The act 2 boss win chance by the HP it is met on, as a share of that from full HP (even HP above 85% counts there).
const ACT2_ODDS: [(f64, f64); 8] = [(0.0, 0.0), (0.3, 0.05), (0.5, 0.15), (0.6, 0.23), (0.7, 0.42), (0.8, 0.68), (0.9, 0.86), (1.0, 1.0)];
/// What an Unknown room costs on average, as a share of Max HP (in act 2 a fight one time in five); read with `unknown_cost`.
pub(super) static UNKNOWN_COST: LazyLock<IndexMap<i64, f64>> = LazyLock::new(|| IndexMap::from([(2, 0.03)]));

/// Straight lines between (x, y) points, flat beyond the ends.
pub(super) fn _between(points: &[(f64, f64)], x: f64) -> f64 {
    if x <= points[0].0 {
        return points[0].1;
    }
    for (&(x0, y0), &(x1, y1)) in points.iter().zip(&points[1..]) {
        if x <= x1 {
            return y0 + (y1 - y0) * (x - x0) / (x1 - x0);
        }
    }
    points[points.len() - 1].1
}

/// `max(0.0, x)`.
fn at_least_zero(x: f64) -> f64 {
    if x > 0.0 {
        x
    } else {
        0.0
    }
}

/// Chance of beating the boss given how healthy we arrive, next to arriving at full HP. Act 1: no difference from 85%
/// up, hardly a win below 60%. Act 2: ACT2_ODDS. Act 3: the last boss is beaten from (nearly) full HP only.
/// (the original's default: `act` 1.)
pub fn boss_odds(hp_ratio: f64, act: i64) -> f64 {
    if act == 2 {
        return _between(&ACT2_ODDS, hp_ratio);
    }
    if act >= 3 {
        return if hp_ratio >= 0.95 {
            1.0
        } else if hp_ratio >= 0.8 {
            0.3 + 0.7 * (hp_ratio - 0.8) / 0.15
        } else {
            at_least_zero(0.3 * (hp_ratio - 0.5) / 0.3)
        };
    }
    if hp_ratio >= 0.85 {
        1.0
    } else if hp_ratio >= 0.6 {
        0.45 + 0.55 * (hp_ratio - 0.6) / 0.25
    } else {
        at_least_zero(0.45 * (hp_ratio - 0.3) / 0.3)
    }
}

/// What a rest heals, as a share of Max HP.
pub(super) const REST_HEAL: f64 = 0.3;
/// What an upgrade counts for against resting in act 1 (later acts: the `upgrade_worth` setting, see learn.CHOICES).
const UPGRADE_EARLY: f64 = 4.0;

/// What an upgrade at a rest site counts for, in the units of the room rewards.
pub(super) fn _upgrade_worth(act: Option<i64>) -> f64 {
    if act == Some(1) {
        UPGRADE_EARLY
    } else {
        knob("upgrade_worth")
    }
}

/// Expected worth of walking through `rooms` (type, row) in order, starting at `hp`: rewards along the way weighed
/// against the state we reach the boss in, and at each rest site whichever of resting and upgrading comes out ahead.
/// (the original's default: `harsh` 1.0. A row that is not an int is None.)
pub fn path_value<S: AsRef<str>>(rooms: &[(S, Option<i64>)], hp: f64, max_hp: i64, gold: i64, act: i64, harsh: f64) -> f64 {
    let (mut hp, mut gold) = (hp, gold);
    let max = max_hp as f64;
    let costs = FIGHT_COST.iter().find(|(a, _)| *a == act).map_or(FIGHT_COST[2].1, |(_, c)| *c);
    let late = LATE_COST.iter().find(|(a, _)| *a == act).map(|(_, c)| *c);
    let mut score = 0.0;
    for (n, (kind, row)) in rooms.iter().enumerate() {
        let (mut kind, row) = (kind.as_ref(), *row);
        if let Some(rest) = kind.strip_prefix(SPOILS) {
            (score, gold, kind) = (score + SPOILS_BONUS, gold + SPOILS_GOLD, rest);
        }
        if kind == "EmeraldElite" {
            (score, kind) = (score + EMERALD_WORTH.get(&act).copied().unwrap_or(EMERALD_WORTH[&3]), "Elite");
        }
        if kind == "Monster" || kind == "Elite" {
            let elite = kind == "Elite";
            let mut cost = if elite { costs.1 } else { costs.0 } as f64;
            if elite && act == 1 && row.is_some_and(|row| row < EARLY_ROWS) {
                cost = 32.0; // a starter deck against an elite
            }
            if elite && hp < 0.75 * max {
                // Elites met below three quarters HP end runs far more often than their average cost says.
                score -= if hp >= 0.65 * max {
                    2.5
                } else if hp >= 0.5 * max {
                    6.0
                } else {
                    14.0
                };
            }
            if elite && act >= 3 {
                score -= 6.0; // an act 3 elite ends the run one time in five whatever the HP, and its relic has one boss left
            }
            if let (false, Some(late), Some(row)) = (elite, late, row) {
                cost *= if row >= LATE_ROW { late.1 } else { late.0 };
            }
            let ease = if elite && act <= 2 { EASE.with(|e| e.get()) } else { 0.0 };
            cost *= 1.0 - (1.0 - ELITE_COST.get()) * ease;
            if !elite && act >= 2 && hp < 0.3 * max {
                score -= if act >= 3 { 14.0 } else { 10.0 }; // the same for an ordinary fight met badly hurt (a run ended is 30 here)
            } else if !elite && act >= 2 && hp < 0.6 * max {
                score -= if act >= 3 { 3.0 } else { 1.5 };
            }
            hp -= cost * harsh;
            score += if elite { knob("elite_worth") + ELITE_MORE.get() * ease } else { 1.0 };
            gold += if elite { 30 } else { 15 };
            if hp <= 0.0 {
                score -= 30.0; // this is where the run ends, on average
                hp = 1.0;
            } else if hp < 0.2 * max {
                score -= 6.0; // one bad draw from dead
            } else if hp < 0.35 * max {
                score -= 2.0;
            }
            if max < hp {
                hp = max;
            }
        } else if kind == "RestSite" {
            let onward = &rooms[n + 1..];
            let smith = _upgrade_worth(Some(act)) + path_value(onward, hp, max_hp, gold, act, harsh);
            if hp >= 0.95 * max {
                return score + smith;
            }
            let healed = hp + REST_HEAL * max;
            let rest = path_value(onward, if healed < max { healed } else { max }, max_hp, gold, act, harsh);
            return score + if rest > smith { rest } else { smith };
        } else if kind == "Treasure" {
            score += 2.0;
        } else if kind == "Shop" {
            let buys = gold as f64 / 120.0;
            score += 0.3 + if buys < 8.0 { buys } else { 8.0 }; // gold is only worth what it buys
            gold = base::modulo(gold, 75);
        } else if kind == "Unknown" {
            score += 0.9;
            let left = hp - unknown_cost(act) * max * harsh;
            hp = if left > 1.0 { left } else { 1.0 };
        } else if kind == "Ancient" {
            score += 3.0;
        } else if kind == "Boss" {
            score += BOSS_WORTH * boss_odds(hp / 1.max(max_hp) as f64, act);
        }
    }
    score
}

/// Best value over every way on from node `key` (`rooms` is the way so far, that node included).
/// (`key`: None for Memory's "no node"; `budget`: the original's one-item list, the paths still to be walked.)
pub(super) fn best_onward(nodes: &IndexMap<(i64, i64), Value>, key: Option<(i64, i64)>, rooms: &[(String, Option<i64>)], hp: f64, max_hp: i64, gold: i64, act: i64, budget: &mut i64) -> f64 {
    let mut way: Vec<(Cow<str>, Option<i64>)> = rooms.iter().map(|(kind, row)| (Cow::Borrowed(kind.as_str()), *row)).collect();
    _onward(nodes, key, &mut way, hp, max_hp, gold, act, budget, false)
}

/// (`burning`: only ways through the burning elite: a way not yet through it goes on only to where it still lies ahead.)
fn _onward<'a>(nodes: &'a IndexMap<(i64, i64), Value>, key: Option<(i64, i64)>, rooms: &mut Vec<(Cow<'a, str>, Option<i64>)>, hp: f64, max_hp: i64, gold: i64, act: i64, budget: &mut i64, burning: bool) -> f64 {
    let node = key.and_then(|k| nodes.get(&k));
    let mut kids: Vec<(i64, i64)> = node.map_or(&[][..], |n| n["children"].list()).iter().filter_map(pair).filter(|k| nodes.contains_key(k)).collect();
    if burning && !rooms.iter().any(|(kind, _)| kind == "EmeraldElite") {
        kids.retain(|k| nodes[k]["type"] == "EmeraldElite" || _burning_after(nodes, *k, &mut HashSet::new()));
    }
    if kids.is_empty() || *budget <= 0 {
        *budget -= 1;
        // A route is also judged by how it goes when fights cost a good deal more than average.
        return 0.6 * path_value(rooms, hp, max_hp, gold, act, 1.0) + 0.4 * path_value(rooms, hp, max_hp, gold, act, BAD_LUCK);
    }
    let mut best = f64::NEG_INFINITY;
    for (n, k) in kids.into_iter().enumerate() {
        let kind = &nodes[&k]["type"];
        rooms.push((kind.as_str().map_or_else(|| Cow::Owned(base::str_of(kind)), Cow::Borrowed), Some(k.1)));
        let v = _onward(nodes, Some(k), rooms, hp, max_hp, gold, act, budget, burning);
        rooms.pop();
        if n == 0 || v > best {
            best = v;
        }
    }
    best
}

/// Whether the burning elite is on some way on from node `key` (`seen`: nodes already looked past).
fn _burning_after(nodes: &IndexMap<(i64, i64), Value>, key: (i64, i64), seen: &mut HashSet<(i64, i64)>) -> bool {
    nodes[&key]["children"].list().iter().filter_map(pair).any(|k| nodes.contains_key(&k) && seen.insert(k) && (nodes[&k]["type"] == "EmeraldElite" || _burning_after(nodes, k, seen)))
}

/// Which node to walk to next: every way on from each option valued by `path_value` (with the burning elite kept in
/// reach for the Emerald Key, see EMERALD_HOLD), best first; notes the map and whether the boss is next in `mem`.
pub fn map_screen(state: &Value, mem: &mut Memory) -> Vec<Action> {
    note_ease(state);
    let m = &state["map"];
    let options = m["next_options"].list();
    if options.is_empty() {
        return vec![];
    }
    let (player, hp_now, max_hp) = _vitals(state);
    let hp = hp_now as f64 / max_hp as f64;
    let gold = player["gold"].int();
    let mut nodes: IndexMap<(i64, i64), Value> = IndexMap::new();
    for n in m["nodes"].list() {
        if let Some(key) = col_row(n) {
            nodes.insert(key, n.clone());
        }
    }
    let act_raw = &state["run"]["act"];
    let act = as_int(act_raw);
    let mut budget = MAX_PATHS;
    for q in m["quests"].list() {
        // the Spoils Map's 600 Gold: a node of this act's map to walk through (the mod's `quests`)
        let Some(key) = col_row(q) else { continue };
        if q["kind"] == "spoils" && same(&q["act"], act_raw) && nodes.contains_key(&key) && !base::str_of(&nodes[&key]["type"]).starts_with(SPOILS) {
            let kind = format!("{SPOILS}{}", base::str_of(&nodes[&key]["type"]));
            nodes[&key]["type"] = json!(kind);
            crate::log_debug!(LOG, "map: the Spoils Map's gold at ({}, {})", key.0, key.1);
        }
    }

    let is_early = |row: &Value| -> bool { act == Some(1) && as_int(row).is_some_and(|row| row < EARLY_ROWS) };

    let mut scored: Vec<(f64, &Value)> = Vec::new();
    for opt in options {
        let v = match col_row(opt).filter(|key| nodes.contains_key(key)) {
            Some(key) => {
                let mut way = vec![(Cow::Owned(base::str_of(&nodes[&key]["type"])), Some(key.1))];
                _onward(&nodes, Some(key), &mut way, hp_now as f64, max_hp, gold, act.unwrap_or(1), &mut budget, false)
            }
            None => {
                let mut ahead: Option<f64> = None;
                for k in opt["leads_to"].list() {
                    let v = _room_value(&base::str_of(&k["type"]), hp, gold, is_early(&k["row"]), act);
                    if ahead.is_none_or(|a| v > a) {
                        ahead = Some(v);
                    }
                }
                _room_value(&base::str_of(&opt["type"]), hp, gold, is_early(&opt["row"]), act) + 0.9 * ahead.unwrap_or(0.0)
            }
        };
        scored.push((v, opt));
    }
    let is_elite = |o: &Value| base::str_of(&o["type"]).contains("Elite");
    if hp < ELITE_FLOOR.get() && scored.iter().any(|(_, o)| !is_elite(o)) {
        // Badly hurt, every road "dies" on paper and the values no longer tell them apart: not an elite.
        scored = scored.into_iter().map(|(v, o)| (v - if is_elite(o) { 1000.0 } else { 0.0 }, o)).collect();
    }
    if EMERALD_HOLD.get() > 0.0 {
        let (hold, go) = if act == Some(3) { (EMERALD_LAST_HOLD.get(), EMERALD_LAST.get()) } else { (EMERALD_HOLD.get(), EMERALD_GO.get()) };
        // each option's best value along a way through the burning elite, with HP enough to keep it in reach
        let through: Vec<Option<f64>> = scored
            .iter()
            .map(|(_, o)| {
                let key = col_row(o).filter(|key| nodes.contains_key(key))?;
                let burning = nodes[&key]["type"] == "EmeraldElite";
                if hp < if burning { go } else { hold } || !(burning || _burning_after(&nodes, key, &mut HashSet::new())) {
                    return None;
                }
                let mut way = vec![(Cow::Owned(base::str_of(&nodes[&key]["type"])), Some(key.1))];
                Some(_onward(&nodes, Some(key), &mut way, hp_now as f64, max_hp, gold, act.unwrap_or(1), &mut MAX_PATHS.clone(), true))
            })
            .collect();
        if through.iter().any(Option::is_some) {
            scored = scored.into_iter().zip(through).map(|((v, o), t)| (t.unwrap_or(v - 1e6), o)).collect();
        }
    }
    let mut ranked = scored.clone();
    base::sort_by_key_rev(&mut ranked, |t| t.0);
    let ranked: Vec<&Value> = ranked.into_iter().map(|(_, o)| o).collect();
    if LOG.enabled(Level::Debug) && scored.len() > 1 {
        let shown: Vec<String> = scored.iter().map(|(v, o)| format!("{}@{} {:.1}", base::str_of(&o["type"]), base::str_of(&o["col"]), v)).collect();
        crate::log_debug!(LOG, "map: {}", shown.join(", "));
    }
    let best = ranked[0];
    let leads = best["leads_to"].list();
    mem.boss_next = if !leads.is_empty() {
        leads.iter().any(|k| base::str_of(&k["type"]) == "Boss")
    } else {
        let here = col_row(best).and_then(|key| nodes.get(&key));
        here.map_or(&[][..], |n| n["children"].list()).iter().any(|c| pair(c).and_then(|k| nodes.get(&k)).is_some_and(|n| n["type"] == "Boss"))
    };
    let out = ranked.iter().map(|o| act_("choose_map_node", json!({"index": index_of(o)}))).collect();
    let at = col_row(best);
    (mem.map_nodes, mem.map_at) = (nodes, at);
    out
}

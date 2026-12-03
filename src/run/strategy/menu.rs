//! The game's menus: the main menu and the Timeline, which character to play at what ascension, and the end-of-run screen.

use std::collections::HashMap;
use std::sync::LazyLock;

use super::*;

// --------------------------------------------------------------------- menu
/// The game's menus: the main menu (the Timeline first while it has epochs to reveal), the mode, the character and its
/// ascension (`character`: the `--character` setting, see [`choose_character`]), tutorials and popups.
pub fn menu(state: &Value, mem: &mut Memory, character: &str) -> Vec<Action> {
    let screen = if state["menu_screen"].truthy() { state["menu_screen"].as_str().unwrap_or("?") } else { "main" };
    let names = _option_names(&state["options"]);
    let mut lower: IndexMap<String, String> = IndexMap::new();
    for n in &names {
        lower.insert(n.to_lowercase(), n.clone());
    }

    let pick = |wanted: &[&str]| -> Vec<Action> { wanted.iter().filter_map(|w| lower.get(*w)).map(|n| act_("menu_select", json!({"option": n}))).collect() };

    if screen == "main" {
        mem.timeline_done = false;
        // Unlocks only count once revealed on the Timeline (until then the game may not even offer Singleplayer): reveal them first.
        let pending = state["pending_epoch_ids"].list();
        let left = pending.iter().any(|e| !matches!(e, Value::String(s) if mem.timeline_stuck.contains(s)));
        if lower.contains_key("timeline") && left && !lower.contains_key("continue") {
            return pick(&["timeline", "singleplayer"]);
        }
        let first = pick(&["continue", "singleplayer"]);
        return if first.is_empty() { pick(&["timeline"]) } else { first };
    }
    if screen == "timeline" {
        return if mem.timeline_done { pick(&["back", "advance"]) } else { pick(&["advance", "back"]) };
    }
    if screen == "singleplayer" {
        let offered: Vec<String> = lower.keys().cloned().collect();
        let mode = if mem.pin_ascension.is_some() { "standard" } else { mem.modes.next(&offered, &mem.max_ascension) };
        return if mode == "standard" { pick(&[mode]) } else { pick(&[mode, "standard"]) };
    }
    if screen == "character_select" {
        let ids: Vec<String> = state["characters"].list().iter().filter(|c| !c["locked"].truthy()).map(|c| base::str_of(&c["id"])).collect();
        // The lowest in this mode first: standard by the ascension unlocked (then a win at it), epochs owed before that.
        let mode = modes::of(state);
        let unlocked = |id: &str| mem.max_ascension.iter().find(|(k, _)| k.to_uppercase() == id.to_uppercase()).map_or(0, |(_, v)| *v);
        let climb = crate::games::sts1::achieve::climb(mem.runs_finished, &mem.max_ascension.iter().map(|(k, v)| (k.clone(), *v)).collect::<Vec<_>>()).filter(|c| mode == "standard" && ids.contains(c));
        let pin = mem.pin_ascension.filter(|_| mode == "standard" && climb.is_none());
        let levels: IndexMap<String, i64> = ids.iter().map(|id| (id.clone(), if pin.is_some() { 0 } else { mem.modes.level(mode, id, unlocked(id)) })).collect();
        let (epochs, recent) = if mode == "standard" { (pin.is_none().then_some(&mem.epochs), &mem.recent[..]) } else { (None, mem.modes.recent.get(mode).map_or(&[][..], |r| &r[..])) };
        let want = climb.or_else(|| choose_character(character, &ids, mem.runs_finished, Some(&levels), epochs, Some(recent)));
        let select: Vec<Action> = match &want {
            Some(w) if !w.is_empty() => vec![act_("menu_select", json!({"option": w}))],
            _ => vec![],
        };
        let embark = pick(&["confirm", "embark"]);
        if !mem.character_selected {
            return [select, embark].concat();
        }
        // Every run is played at the highest ascension the character (in Blitz: everyone) has unlocked: a win there unlocks the next.
        let (top, now) = (as_int(&state["max_ascension"]), as_int(&state["ascension"]));
        let goal = top.map(|top| pin.map_or(top, |pin| pin.min(top)));
        let raise_asc: Vec<Action> = match (goal, now) {
            (Some(goal), Some(now)) if now != goal => vec![act_("set_ascension", json!({"level": if pin.is_some() { json!(goal) } else { state["max_ascension"].clone() }}))],
            _ => vec![],
        };
        if pin.is_some() && raise_asc.is_empty() {
            mem.ascension_waits += (now != goal) as i64; // (a pinned level is never embarked on unseen: the screen must show it first, not for ever)
            return if now != goal && mem.ascension_waits <= 20 { select } else { [embark, select].concat() };
        }
        // The levels of a character just picked show a moment later (embarking before then starts at ascension 0): wait, not for ever.
        let wanted = want.as_deref().unwrap_or("None").to_uppercase();
        let mut known = 0;
        for (k, v) in &mem.max_ascension {
            if mode == "standard" && k.to_uppercase() == wanted {
                known = *v; // (Blitz's and Dread's levels show at once: they are not the character's)
            }
        }
        let patience = if top.is_some() { 4 } else { 20 };
        let now_is_known = match &state["ascension"] {
            Value::Bool(b) => *b as i64 == known,
            Value::Number(n) => n.as_f64() == Some(known as f64),
            _ => false,
        };
        if known > 0 && raise_asc.is_empty() && !now_is_known && mem.ascension_waits < patience {
            mem.ascension_waits += 1;
            return select;
        }
        return [raise_asc, embark, select].concat();
    }
    if screen == "tutorial_prompt" {
        return pick(&["no"]);
    }
    if screen == "tutorial" {
        return pick(&["advance", "proceed"]);
    }
    if screen == "popup" {
        let first = pick(&["yes", "confirm", "ok", "continue"]);
        return if first.is_empty() { names.iter().map(|n| act_("menu_select", json!({"option": n}))).collect() } else { first };
    }
    // Timeline, settings, compendium, multiplayer screens: get out.
    pick(&["back", "advance"])
}

/// The epoch states that count as earned.
pub(crate) const _EARNED: [&str; 3] = ["Obtained", "ObtainedNoSlot", "Revealed"];

/// Every epoch the profile lists has been earned (False when it lists none: a game without a Timeline, or not asked yet).
pub(super) fn timeline_complete(epochs: Option<&IndexMap<String, String>>) -> bool {
    epochs.is_some_and(|e| !e.is_empty() && e.values().all(|state| _EARNED.contains(&state.as_str())))
}

/// How many of this character's own epochs (IRONCLAD2_EPOCH, ...) are still to be earned.
pub(super) fn missing_epochs(character: &str, epochs: Option<&IndexMap<String, String>>) -> i64 {
    let prefix = base::re::cached(&format!(r"^{}\d+_EPOCH\n?\z", base::re::escape(&character.to_uppercase())));
    epochs.map_or(0, |e| e.iter().filter(|(eid, state)| prefix.is_match(&eid.to_uppercase()) && !_EARNED.contains(&state.as_str())).count() as i64)
}

/// so a restart does not replay the same draws
static _SESSION_DRAWN: LazyLock<i64> = LazyLock::new(|| base::Random::unseeded().getrandbits(32) as i64);

/// `_SESSION`: drawn once a process; a test (or a replay) can set its own for this thread with `set_session`.
fn _SESSION() -> i64 {
    SESSION.with(|s| s.get()).unwrap_or(*_SESSION_DRAWN)
}

/// `strategy._SESSION = n` on this thread (None: back to the one drawn for the process).
#[cfg(test)]
pub(crate) fn set_session(session: Option<i64>) {
    SESSION.with(|s| s.set(session));
}

/// False for the game's "Random" tile and Dread's rotating one: listed among the characters, and in the profile.
pub(crate) fn is_character(id: &str) -> bool {
    let id = id.to_uppercase();
    !(id.starts_with("RANDOM") || id.starts_with("ROTATING"))
}

/// A character's name as the menu lists it ("THE_SILENT", "SILENT") and as runs.jsonl keeps it ("The Silent"), alike.
pub(crate) fn _who(name: &str) -> String {
    let upper = name.to_uppercase();
    let key = crate::re!(r"[^A-Z]+").replace_all(&upper, "_");
    let key = key.trim_matches('_');
    key.strip_prefix("THE_").unwrap_or(key).to_string()
}

/// `setting` is a character id, or "auto" / "cycle" / "random" over the unlocked ones.
/// "auto" first plays the characters with a Timeline epoch of their own still to earn; among those (or everyone) one on
/// the lowest ascension unlocked: drawn at random once a run, or with `recent` (oldest first) the one played longest ago.
/// (the original's defaults: `max_ascension`, `epochs` and `recent` None.)
pub fn choose_character(setting: &str, unlocked: &[String], runs_finished: i64, max_ascension: Option<&IndexMap<String, i64>>, epochs: Option<&IndexMap<String, String>>, recent: Option<&[String]>) -> Option<String> {
    // The game's own "Random" tile (and Dread's rotating one) is listed like a character, on ascension 0 for ever: never pick it.
    let mut unlocked: Vec<&String> = unlocked.iter().filter(|u| is_character(u)).collect();
    if unlocked.is_empty() {
        return None;
    }
    let mut by_upper: HashMap<String, &String> = HashMap::new();
    for u in &unlocked {
        by_upper.insert(u.to_uppercase(), u);
    }
    let mut s = base::strip(setting).to_uppercase();
    if let Some(u) = by_upper.get(&s) {
        return Some((*u).clone());
    }
    if let Some(rest) = s.strip_prefix("AUTO:") {
        // "auto:IRONCLAD": that character first, for as long as it has epochs of its own to earn.
        let first = by_upper.get(base::strip(rest)).copied();
        if let Some(first) = first {
            if !first.is_empty() && missing_epochs(first, epochs) > 0 {
                return Some(first.clone());
            }
        }
        s = "AUTO".to_string();
    }
    let mut levels: HashMap<String, i64> = HashMap::new();
    for (k, v) in max_ascension.into_iter().flatten() {
        levels.insert(k.to_uppercase(), *v);
    }
    let level = |u: &String| levels.get(&u.to_uppercase()).copied().unwrap_or(0);
    if s == "AUTO" || s == "RANDOM" {
        if s == "AUTO" {
            // While any character still has an epoch of its own to earn, only those play.
            let owed: Vec<&String> = unlocked.iter().copied().filter(|u| missing_epochs(u, epochs) > 0).collect();
            if !owed.is_empty() {
                unlocked = owed;
            }
        }
        let low = unlocked.iter().map(|u| level(u)).min()?;
        let mut lowest: Vec<&String> = unlocked.iter().copied().filter(|u| level(u) == low).collect();
        if let (true, Some(recent)) = (s == "AUTO", recent.filter(|r| !r.is_empty())) {
            let mut last: HashMap<String, i64> = HashMap::new();
            for (n, c) in recent.iter().enumerate() {
                last.insert(_who(c), n as i64);
            }
            let ago = |u: &String| last.get(&_who(u)).copied().unwrap_or(-1);
            if let Some(longest) = lowest.iter().map(|u| ago(u)).min() {
                lowest.retain(|u| ago(u) == longest);
            }
        }
        let drawn = base::Random::new((_SESSION() + runs_finished) as i128).choice_index(lowest.len());
        return Some(lowest[drawn].clone());
    }
    if s == "CYCLE" {
        return Some(unlocked[base::modulo(runs_finished, unlocked.len() as i64) as usize].clone());
    }
    Some(unlocked[0].clone())
}

/// Looks at the end-of-run summary before giving up on it.
pub const OVER_PATIENCE: i64 = 60;

/// Leave the end-of-run screen, by way of the run summary: that is where the game adds the run's score to the
/// profile, and the epochs that unlock "by accumulating score" only ever come from there.
pub fn game_over(state: &Value, mem: &mut Memory) -> Vec<Action> {
    let options = &state["game_over"]["options"];
    let has = |name: &str| match options {
        Value::Array(list) => list.iter().any(|o| o == name),
        Value::Object(dict) => dict.contains_key(name),
        Value::String(text) => text.contains(name),
        _ => false,
    };
    let go = |option: &str| vec![act_("menu_select", json!({"option": option}))];
    if mem.last_result == "loss" && timeline_complete(Some(&mem.epochs)) && has("force_main_menu") {
        // With every epoch revealed the score has nothing left to buy: a death goes straight back to the menu.
        return go("force_main_menu");
    }
    if has("continue") {
        mem.over_waits = 0;
        return go("continue");
    }
    if has("main_menu") {
        return go("main_menu");
    }
    if has("force_main_menu") {
        // The summary is still counting up: wait for its Main Menu button, but not for ever.
        mem.over_waits += 1;
        return if mem.over_waits > OVER_PATIENCE { go("force_main_menu") } else { vec![] };
    }
    go("main_menu") // a mod without the summary patch
}

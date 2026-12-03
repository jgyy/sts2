//! What the bot notes as it plays: what each accepted action changed, the game's own records (ascensions, wins, the
//! Timeline), where a run stands, and each finished run, logged and written to runs.jsonl.

use std::collections::BTreeSet;
use std::io::Write;

use indexmap::IndexMap;
use serde::Serialize;
use serde_json::Value;

use super::{_eq, in_combat, Bot, LOG, RECENT_RUNS};
use crate::base::{self, JsonExt};
use crate::learn;
use crate::run::{modes, relics, strategy};

/// `time.strftime("%Y-%m-%dT%H:%M:%S%z")`: the local time now, with its offset from UTC.
fn _now() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&secs, &mut tm) };
    let off = tm.tm_gmtoff;
    let (sign, off) = if off < 0 { ('-', -off) } else { ('+', off) };
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{}{:02}{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec, sign, off / 3600, off % 3600 / 60)
}

/// A finished run as runs.jsonl keeps it, a line each (the fields in the file's order; the game's own values as it showed them).
#[derive(Serialize)]
struct RunRecord {
    time: String,
    character: Value,
    /// "win" or "loss"
    result: &'static str,
    act: Value,
    floor: Value,
    ascension: Value,
    hp: Value,
    max_hp: Value,
    gold: Value,
    /// the relics' ids
    relics: Vec<Value>,
    deck_size: i64,
    /// the cards' names, sorted
    deck: Vec<String>,
    /// (floor, card) for each card reward taken
    picks: Vec<(i64, String)>,
    /// the first game's act 4 keys, once act 4 is open
    #[serde(skip_serializing_if = "Value::is_null")]
    keys: Value,
    /// (only outside a standard run)
    #[serde(skip_serializing_if = "Option::is_none")]
    mode: Option<Value>,
    /// the settings in force, when they were there from the run's first floor
    knobs: Option<IndexMap<String, f64>>,
}

impl Bot {
    /// The game's own records (None if they cannot be asked for: an old mod or a hiccup must not stop the bot).
    fn _profile(&self) -> Option<Value> {
        let profile = self.client.borrow_mut().profile();
        match profile {
            Ok(profile) => profile.is_object().then_some(profile),
            Err(e) => {
                crate::log_debug!(LOG, "could not read the profile: {}", e);
                None
            }
        }
    }

    /// Epoch id -> its state, as the profile lists them.
    fn _epochs(profile: &Value) -> IndexMap<String, String> {
        profile["epochs"].list().iter().filter(|e| e["id"].truthy()).map(|e| (base::str_of(&e["id"]), base::str_of(&e["state"]))).collect()
    }

    /// Ask the game how far each character has climbed (used to pick who plays next).
    pub fn _refresh_ascensions(&mut self) {
        let Some(profile) = self._profile() else { return };
        if profile["total_wins"].is_number() || profile["total_wins"].is_boolean() {
            self._wins_seen = Some(profile["total_wins"].int());
        }
        self.mem.modes.profile(&profile);
        // (What the original raised on a profile of another shape, an AttributeError, TypeError or ValueError, is the `Err` here.)
        let read = || -> anyhow::Result<(IndexMap<String, i64>, IndexMap<String, String>)> {
            let listed = |v: &Value, what: &str| if v.truthy() && !v.is_array() { Err(anyhow::anyhow!("{what} is not a list")) } else { Ok(()) };
            listed(&profile["characters"], "characters")?;
            let mut climbed = IndexMap::new();
            for c in profile["characters"].list() {
                if !c.is_object() {
                    anyhow::bail!("{} object has no attribute 'get'", base::repr_of(c));
                }
                if !c["id"].truthy() || !strategy::is_character(&c["id"].text()) {
                    continue;
                }
                let top = &c["max_ascension"];
                let n = match top {
                    Value::String(s) if !s.is_empty() => s.trim().parse::<i64>().map_err(|_| anyhow::anyhow!("invalid literal for int() with base 10: {}", base::str_repr(s)))?,
                    Value::Array(a) if !a.is_empty() => anyhow::bail!("int() argument must be a string, a bytes-like object or a real number, not 'list'"),
                    Value::Object(m) if !m.is_empty() => anyhow::bail!("int() argument must be a string, a bytes-like object or a real number, not 'dict'"),
                    other => other.int(),
                };
                climbed.insert(base::str_of(&c["id"]), n);
            }
            listed(&profile["epochs"], "epochs")?;
            if let Some(e) = profile["epochs"].list().iter().find(|e| !e.is_object()) {
                anyhow::bail!("{} object has no attribute 'get'", base::repr_of(e));
            }
            Ok((climbed, Bot::_epochs(&profile)))
        };
        match read() {
            Ok((climbed, epochs)) => {
                self.mem.max_ascension = climbed;
                self.mem.epochs = epochs;
            }
            Err(e) => crate::log_debug!(LOG, "could not read the profile: {}", e),
        }
    }

    /// The game accepted `action`: note what it does to the run, the turn or the menu.
    pub fn _after_success(&mut self, state: &Value, action: &str, params: &Value) {
        let kind = &state["state_type"];
        if action == "select_card" {
            if let Some(index) = params["index"].as_i64() {
                self.mem.selected.insert(index);
            }
        } else if action == "select_card_reward" && !state["card_reward"]["in_combat"].truthy() {
            // (a card for this fight only is no pick)
            for c in state["card_reward"]["cards"].list() {
                if _eq(&c["index"], &params["card_index"]) {
                    self.mem.deck.push(Value::Object(c.entries().filter(|(k, _)| !["index", "keywords"].contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect()));
                    self.mem.deck_size += 1;
                    self.mem.picks.push((state["run"]["floor"].int(), base::str_of(&c["name"])));
                }
            }
        } else if action == "skip_card_reward" || action == "discard_potion" {
            let (table, at) = (if action == "skip_card_reward" { &mut self.mem.card_skips } else { &mut self.mem.potion_swaps }, strategy::_where(state));
            *table.entry(at).or_insert(0) += 1;
        } else if action == "play_card" || action == "use_potion" {
            self._turn_plays += 1;
            if action == "play_card" {
                self._turn_cards += 1; // (apart from potions: under Sloth a potion and two cards are not three cards)
                (self._played_from, self._played_at) = (Bot::_hand_sig(state), self.clock());
                let hand = state["player"]["hand"].list();
                self._turn_names.extend(hand.iter().filter(|c| _eq(&c["index"], &params["card_index"])).map(|c| base::str_of(&c["name"])));
            }
            if params["target"].truthy() {
                self._facing = params["target"].clone(); // we turn towards whatever we aim at
            }
        } else if action == "menu_select" && kind == "menu" {
            let option = base::str_of(&params["option"]);
            if state["menu_screen"] == "character_select" && !["confirm", "embark"].contains(&option.as_str()) {
                self.mem.character_selected = true;
            } else if option == "abandon_run" {
                crate::log_warning!(LOG, "abandoning the current run");
                self.careful_until = 0.0;
                self._crashed.clear();
            } else if ["yes", "confirm"].contains(&option.as_str()) && self.abandon_next && state["menu_screen"] == "popup" {
                self.abandon_next = false;
                self.mem.reset_run();
            }
        }
    }

    /// Follow the Timeline: the mod reveals one thing per click and says when nothing is left.
    pub(super) fn _after_timeline_click(&mut self, params: &Value, result: &Value) {
        let message = result["message"].text();
        if message.starts_with("Revealing epoch") || message.starts_with("Confirmed") {
            crate::log_info!(LOG, "timeline: {}", message);
        }
        if base::str_of(&params["option"]) == "advance" {
            let progressed = ["Revealing", "Confirmed", "Closed", "Clicked", "Opening"].iter().any(|p| message.starts_with(p));
            // "Done" must hold for a few clicks (between animations the Timeline looks finished), or nothing happen for long.
            let done = result["done"].truthy();
            self._timeline_idle = if progressed { 0 } else { self._timeline_idle + if done { 3 } else { 1 } };
            if self._timeline_idle >= if done { 9 } else { 45 } {
                self._timeline_idle = 0;
                self.mem.timeline_done = true;
                self.mem.timeline_stuck = result["pending_epoch_ids"].list().iter().map(base::str_of).collect();
                // cannot be revealed yet: do not come back for it
            }
        }
        self.sleep(0.6); // let the reveal animation run before the next click
    }

    /// Note a state the bot has read: boss and fight records, where the run stands (logged when it moves on), the keys, and the
    /// end of a run (recorded) or the start of the next one (the run's memory reset, the next settings drawn).
    pub fn _note_state(&mut self, state: &Value) {
        let kind = &state["state_type"];
        let prev = std::mem::replace(&mut self._prev_kind, kind.clone());
        let ended = self._boss_watch.update(state, kind.as_str());
        if let Some(ended) = ended.as_ref().filter(|e| !e.is_empty()) {
            crate::log_info!(LOG, "{}", ended);
        }
        if let Some(brought) = self._boss_watch.brought.take() {
            if !brought.is_empty() {
                crate::log_info!(LOG, "{}", brought);
            }
        }
        self._fight_watch.update(state, kind.as_str());
        if in_combat(kind) {
            self._note_powers(state);
        }
        if state["run"].truthy() {
            if self._wins_seen.is_none() && kind != "game_over" && !self._wins_asked {
                // Started mid-run, the bot has not read the win counter in the menu (else the run's end falls back on HP).
                self._wins_asked = true;
                self._wins_seen = self._profile_wins();
            }
            let at = strategy::_where(state);
            if Some(at) != self._last_where {
                self._last_where = Some(at);
                let (p, run) = (&state["player"], &state["run"]);
                let s = base::str_of;
                crate::log_info!(LOG, "act {} floor {}  {}  hp {}/{}  gold {}", s(&run["act"]), s(&run["floor"]), s(kind), s(&p["hp"]), s(&p["max_hp"]), s(&p["gold"]));
                if modes::of(run) == "blitz" && self._blitz_saved.is_none() {
                    self._blitz_saved = Some(learn::knobs());
                    learn::update_knobs(&modes::blitz_knobs());
                }
            }
            let held = &state["run"]["keys"];
            if !held.is_null() && Some(held) != self._keys_seen.as_ref() {
                if self._keys_seen.is_some() || held.truthy() {
                    let names = held.list().iter().map(base::str_of).collect::<Vec<_>>().join(", ");
                    crate::log_info!(LOG, "keys: {}", if names.is_empty() { "none" } else { &names });
                }
                self._keys_seen = Some(held.clone());
            }
        }
        if kind == "game_over" {
            if !self._over_logged {
                self._over_logged = true;
                // A death: straight out of a fight, or a boss fight the boss watch saw lost (a won last boss leaves its fight first).
                self._record_run(state, in_combat(&prev) || ended.is_some_and(|e| e.contains(" lost;")));
            }
        } else if self._over_logged {
            self._over_logged = false;
            // The game has run long enough to be started afresh, between two runs (2026-12-03: after two hours the first game's
            // frame took ten times the work, 0.8 -> 8 ms, its worst frames 2.5 s, 4 GB held).
            self.refresh_now = self.refresh_after > 0.0 && self.game_up.is_some_and(|t| t.elapsed().as_secs_f64() > self.refresh_after);
            self._keys_seen = None;
            self.mem.reset_run();
            self._crashed.clear();
            if let Some(saved) = self._blitz_saved.take() {
                learn::update_knobs(&saved);
            }
            if self.tune {
                let drawn = self.knobs.draw();
                crate::log_info!(LOG, "settings for the next run: {{{}}}", drawn.iter().map(|(k, v)| format!("{}: {}", base::str_repr(k), base::float_repr(*v))).collect::<Vec<_>>().join(", "));
                self._knobs_whole_run = true;
            }
            self.mem.runs_finished = self.runs_finished;
        }
    }

    /// Total wins according to the game's own records (None if it cannot be asked).
    fn _profile_wins(&self) -> Option<i64> {
        let profile = self._profile()?;
        let wins = &profile["total_wins"];
        (wins.is_number() || wins.is_boolean()).then(|| wins.int())
    }

    /// Log the Timeline epochs the run just finished has earned, and remember where the Timeline stands.
    fn _note_epochs_earned(&mut self) {
        let Some(profile) = self._profile() else { return };
        self.mem.modes.profile(&profile);
        let epochs = Bot::_epochs(&profile);
        let earned = |table: &IndexMap<String, String>| -> BTreeSet<String> { table.iter().filter(|(_, v)| strategy::_EARNED.contains(&v.as_str())).map(|(k, _)| k.clone()).collect() };
        let had = earned(&self.mem.epochs);
        let new: Vec<String> = earned(&epochs).into_iter().filter(|k| !had.contains(k)).collect(); // (sorted: a BTreeSet's order)
        if !new.is_empty() && !self.mem.epochs.is_empty() {
            // (a bot started mid-run has not seen the Timeline yet: everything would look new)
            crate::log_info!(LOG, "epochs earned this run: {}", new.join(", "));
        }
        self.mem.epochs = epochs;
    }

    /// A run has ended on this state (`died`: it was seen to end in a fight): count it, log it, learn from it and append it to
    /// runs.jsonl. (A runs.jsonl that cannot be written ends the program, as the original's OSError did.)
    pub fn _record_run(&mut self, state: &Value, died: bool) {
        self._repeats.clear(); // (the next run's floors are new ones)
        let (p, run) = (&state["player"], &state["run"]);
        // The end screen looks the same for a win and a loss, and its HP is unreliable; the game's win counter goes up on a win.
        let (before, mut now) = (self._wins_seen, self._profile_wins());
        if before.is_some() && now == before && run["act"].int() >= 3 && !died {
            // The game records a win a moment after the end screen comes up (not awaited after a death: no win is coming).
            for _ in 0..8 {
                self.sleep(0.5);
                now = self._profile_wins();
                if now.is_none() || now > before {
                    break;
                }
            }
        }
        self._note_epochs_earned();
        if now.is_some() {
            self._wins_seen = now;
        }
        let won = match (before, now) {
            (Some(before), Some(now)) => now > before,
            _ => p["hp"].int() > 0,
        };
        self.runs_finished += 1;
        self.wins += won as i64;
        self.mem.last_result = if won { "win" } else { "loss" }.to_string();
        let standard = modes::standard(run);
        if standard {
            self.mem.recent.push(p["character"].text());
            if self.mem.recent.len() > RECENT_RUNS {
                self.mem.recent.drain(..self.mem.recent.len() - RECENT_RUNS);
            }
        }
        let mut deck: Vec<String> = self.mem.deck.iter().map(|c| base::str_of(&c["name"])).collect();
        deck.sort();
        let entry = base::to_json(&RunRecord {
            time: _now(),
            character: p["character"].clone(),
            result: if won { "win" } else { "loss" },
            act: run["act"].clone(),
            floor: run["floor"].clone(),
            ascension: run["ascension"].clone(),
            hp: p["hp"].clone(),
            max_hp: p["max_hp"].clone(),
            gold: p["gold"].clone(),
            relics: p["relics"].list().iter().map(|r| r["id"].clone()).collect(),
            deck_size: self.mem.deck_size,
            deck,
            picks: self.mem.picks.clone(),
            keys: run["keys"].clone(),
            mode: (!standard).then(|| run["mode"].clone()),
            knobs: self._knobs_whole_run.then(learn::knobs),
        });
        self.mem.modes.note(&entry);
        let who = entry["character"].text();
        let usual = self.card_stats.borrow().usual(&who, 0);
        let floor = &entry["floor"];
        // (Blitz and Dread runs teach nothing: another game and another difficulty, with floors that do not compare)
        if let (true, Some(usual), true) = (self._knobs_whole_run && standard, usual, floor.is_int() || floor.is_boolean()) {
            self.knobs.record(Some((floor.int() + if won { learn::WIN_BONUS } else { 0 }) as f64 - usual));
        }
        if standard {
            self.card_stats.borrow_mut().record(&who, entry["floor"].int(), won, &self.mem.picks);
            relics::note(&entry, true);
        }
        let tag = if standard { String::new() } else { format!(" [{} A{}]", modes::of(&entry), base::str_of(&entry["ascension"])) };
        crate::log_info!(LOG, "run {} over: {} on act {} floor {} ({} wins so far){}", self.runs_finished, base::str_of(&entry["result"]), base::str_of(&entry["act"]), base::str_of(&entry["floor"]), self.wins, tag);
        if let Some(dir) = &self.log_dir {
            let written = std::fs::create_dir_all(dir).and_then(|_| std::fs::OpenOptions::new().create(true).append(true).open(dir.join("runs.jsonl"))).and_then(|mut f| f.write_all(format!("{}\n", base::json_dumps(&entry)).as_bytes()));
            if let Err(e) = written {
                // (the run is lost from the history, not the play: stopping would not make the file writable)
                crate::log_error!(LOG, "could not write {}: {}", dir.join("runs.jsonl").display(), e);
            }
        }
    }
}

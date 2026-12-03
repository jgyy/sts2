//! The game's selection screens: cards to remove, upgrade, transform or choose, cards from the hand mid-fight (discard,
//! exhaust, put back), bundles and relics; and overlays to click through.

use std::collections::{BTreeSet, HashMap};

use super::*;

// --------------------------------------------------------------- selections
/// A prompt that takes the worst cards first (Bonfire Spirits, A Note For Yourself).
fn _WORST_FIRST() -> &'static regex::Regex {
    crate::re!(r"(?i)remove|transform|exhaust|discard|lose|purge|sacrifice|destroy|\boffer\b|\bstore\b")
}
/// Cards never given up: Frantic Escape is the only way out of the Sandpit.
const KEEP_AT_ALL_COSTS: [&str; 1] = ["FRANTIC_ESCAPE"];

/// Lower = get rid of it first.
pub(super) fn _removal_rank(card: &Value) -> f64 {
    if KEEP_AT_ALL_COSTS.contains(&_card_key(card).as_str()) {
        return 1000.0; // (a Status card, so it went first when a card or relic asked for one)
    }
    if is_junk(card) {
        return -100.0;
    }
    let mut v = deck_value(card);
    if is_basic(card) {
        v -= if _card_key(card).starts_with("STRIKE") { 5.5 } else { 5.0 }; // a Strike before a Defend (the two rate alike)
    }
    v
}

/// The cards of a selection screen in the order to pick them: worst first to remove or transform; to upgrade, by the card's
/// worth and what its upgrade adds (`gain`); else best first. (the original's defaults: `screen_type` "", `gain` None.)
pub fn _pick_order(cards: &[Value], prompt: &str, screen_type: &str, gain: Option<&UpgradeGain>) -> Vec<Value> {
    if _WORST_FIRST().is_match(prompt) || screen_type == "transform" {
        return sorted_by(cards.iter().cloned(), _removal_rank, false);
    }
    if prompt.to_lowercase().contains("upgrade") || screen_type == "upgrade" {
        let fresh: Vec<Value> = cards.iter().filter(|c| !c["is_upgraded"].truthy()).cloned().collect();

        let rank = |c: &Value| -> f64 {
            // A good card we play often, and an upgrade that does a lot for it (capped, and little for a card we hardly play).
            let g = gain.and_then(|gain| gain(c));
            let v = deck_value(c);
            let old = match g {
                None => v,
                Some(g) => 0.6 * v + (if 12.0 < g { 12.0 } else { g }) * (if v >= 2.5 { 1.0 } else { 0.3 }),
            };
            // (trial) UPG_TABLE: a file of what each card's upgrade did at the last boss in model runs
            thread_local! { static TABLE: Option<HashMap<String, f64>> = upgrade_table(); }
            TABLE.with(|t| match t {
                Some(t) => UPG_W.get() * (t.get(&base::str_of(&c["name"])).copied().unwrap_or(0.1) - 0.1) + old,
                None => old,
            })
        };

        let ranked = sorted_by(if fresh.is_empty() { cards.to_vec() } else { fresh }, rank, true);
        if gain.is_some() && LOG.enabled(Level::Debug) {
            let shown: Vec<String> = ranked.iter().take(5).map(|c| format!("{} {:.1}", base::str_of(&c["name"]), rank(c))).collect();
            crate::log_debug!(LOG, "upgrade: {}", shown.join(", "));
        }
        return ranked;
    }
    sorted_by(cards.iter().cloned(), deck_value, true)
}

/// The trial upgrade table that UPG_TABLE names, if it is set (one that cannot be read is logged and left out).
fn upgrade_table() -> Option<HashMap<String, f64>> {
    let path = std::env::var("UPG_TABLE").ok()?;
    let table = std::fs::read_to_string(&path).map_err(anyhow::Error::from).and_then(|text| Ok(serde_json::from_str(&text)?));
    table.inspect_err(|e| crate::log_error!(LOG, "UPG_TABLE {path}: {e}")).ok()
}

/// A card selection screen (remove, upgrade, transform, choose one): the cards in `_pick_order`, ticked until the prompt's
/// count, then confirmed; or the hook a test set (see [`with_card_select_hook`]).
pub fn card_select(state: &Value, mem: &mut Memory) -> Vec<Action> {
    match CARD_SELECT.with(|h| h.borrow().clone()) {
        Some(f) => f(state, mem),
        None => _card_select(state, mem),
    }
}

/// `card_select` itself (see [`with_card_select_hook`]).
fn _card_select(state: &Value, mem: &mut Memory) -> Vec<Action> {
    let cs = &state["card_select"];
    let prompt = cs["prompt"].text();
    let kind = cs["screen_type"].text();
    let cards = cs["cards"].list();
    let key = format!("{}|{}|{}|{}", where_repr(state), kind, prompt, cards.len());
    if key != mem.select_key {
        (mem.select_key, mem.selected) = (key.clone(), BTreeSet::new());
    }
    let mut ordered = afflictions::order(&_pick_order(cards, &prompt, &kind, mem.upgrade_gain.as_ref()), state);
    let can_leave = cs["can_skip"].truthy() || cs["can_cancel"].truthy();
    if kind == "choose" {
        ordered = afflictions::offered(&ordered, &state["_fight_state"]); // (a card a potion offers mid-fight: by the turn)
        if LOG.enabled(Level::Debug) {
            let shown = format!("{}|{}", key, cards.iter().map(|c| base::str_of(&c["name"])).collect::<Vec<_>>().join(","));
            if shown != mem.logged_select {
                mem.logged_select = shown;
                let each: Vec<String> = ordered.iter().map(|c| format!("{}: {}", base::str_of(&c["name"]), base::str_of(&c["description"]))).collect();
                crate::log_debug!(LOG, "choose ({}): {}", prompt, each.join(" | "));
            }
        }
        // One click picks and closes the screen; a click while it is still opening is ignored, so always offer it again.
        let mut out: Vec<Action> = ordered.iter().map(|c| act_("select_card", json!({"index": index_of(c)}))).collect();
        if can_leave {
            out.push(act_("cancel_selection", json!({})));
        }
        return out;
    }

    let indices: Vec<i64> = ordered.iter().map(index_of).collect();
    let preview = cs["preview_showing"].truthy();
    if !preview && !indices.is_empty() && indices.iter().all(|i| mem.selected.contains(i)) {
        mem.selected = BTreeSet::new(); // our clicks did not register; start over
    }
    // When the prompt says how many, tick exactly that many before confirming (some screens report confirm ready too early).
    let wanted = crate::re!(r"(?i)choose\s+(\d+)\s+card").captures(&prompt);
    let ready = match wanted {
        Some(wanted) if !preview => mem.selected.len() as i64 >= int_of(&wanted[1]),
        _ => preview || cs["can_confirm"].truthy(),
    };
    let mut out: Vec<Action> = if ready { vec![act_("confirm_selection", json!({}))] } else { vec![] };
    out.extend(indices.iter().filter(|i| !mem.selected.contains(i)).map(|i| act_("select_card", json!({"index": i}))));
    if can_leave {
        out.push(act_("cancel_selection", json!({})));
    }
    out.push(act_("confirm_selection", json!({})));
    out
}

/// `int(digits)` of a number a pattern found (one too long for an i64, never seen, reads as a very large one).
fn int_of(digits: &str) -> i64 {
    digits.parse().unwrap_or(i64::MAX >> 16)
}

/// A prompt to put a card of the hand back on the draw pile.
fn _PUT_BACK() -> &'static regex::Regex {
    crate::re!(r"(?i)on top of your draw pile")
}

/// Which card of the hand to put on top of the draw pile (Photon Cut, Glimmer, Thinking Ahead): one that would not be
/// played this turn anyway, the best of what we cannot pay for or of what is left over once the energy is spent.
pub(super) fn _put_back_order(cards: &[Value], energy: Option<i64>) -> Vec<Value> {
    fn cost(c: &Value) -> i64 {
        match &c["cost"] {
            Value::Bool(b) => *b as i64,
            Value::Number(n) => n.as_i64().unwrap_or_else(|| n.as_f64().map_or(0, base::trunc)),
            Value::String(s) => base::strip(s).parse().unwrap_or(0), // X-cost: playable with anything
            _ => 0,
        }
    }

    let real: Vec<Value> = cards.iter().filter(|c| !is_junk(c)).cloned().collect();
    let Some(energy) = energy else {
        let mut out = sorted_by(real, deck_value, false);
        out.extend(cards.iter().filter(|c| is_junk(c)).cloned());
        return out;
    };
    let mut spare: Vec<Value> = real.iter().filter(|c| cost(c) > energy).cloned().collect();
    let mut left = energy;
    for c in sorted_by(real.iter().filter(|c| cost(c) <= energy).cloned(), |c| -deck_value(c) / 1.max(cost(c)) as f64, false) {
        if cost(&c) <= left {
            left -= cost(&c);
        } else {
            spare.push(c);
        }
    }
    let spare = sorted_by(spare, deck_value, true);
    // Nothing to spare: a dead card costs a draw next turn, a live one costs its play now.
    let mut rest: Vec<Value> = cards.iter().filter(|c| is_junk(c)).cloned().collect();
    rest.extend(sorted_by(real.iter().filter(|c| !spare.contains(c)).cloned(), deck_value, false));
    let mut out = spare.clone();
    out.extend(rest.into_iter().filter(|c| !spare.contains(c)));
    out
}

/// A prompt that takes as many cards as we like: Ashwater, Gambler's Brew, Gambling Chip; Purity.
fn _OPTIONAL() -> &'static regex::Regex {
    crate::re!(r"(?i)\bany number of cards\b|\bup to (\d+) cards?\b")
}
/// "Choose any number of cards to replace." (discarded, then as many drawn)
fn _REPLACE() -> &'static regex::Regex {
    crate::re!(r"(?i)\breplace\b")
}
/// A prompt to exhaust cards.
fn _EXHAUST() -> &'static regex::Regex {
    crate::re!(r"(?i)\bexhaust\b")
}

/// The card is `word` itself ("Retain.", "Ethereal."): not a card that only names it (Salvo: "Retain your Hand this turn").
pub(super) fn _keyword(c: &Value, word: &str) -> bool {
    if c["keywords"].list().iter().any(|k| k.is_object() && base::str_of(&k["name"]).to_lowercase() == word) {
        return true;
    }
    base::re::cached(&format!(r"(?i)(?:^|\.\s*){word}\.")).is_match(&c["description"].text())
}

/// Unplayed cards stay in the hand this turn: Runic Pyramid, Ringing Triangle on the first turn, "Retain your Hand this turn".
pub(super) fn _hand_kept(state: &Value) -> bool {
    let player = &state["player"];
    let relics: BTreeSet<String> = player["relics"].list().iter().filter(|r| r.is_object()).map(|r| r["id"].or(&r["name"]).text().to_uppercase().replace(' ', "_")).collect();
    let round = &state["battle"]["round"];
    let first = (if round.truthy() { round.int() } else { 1 }) <= 1;
    let powers: BTreeSet<String> = player["status"].list().iter().filter(|p| p.is_object()).map(|p| p["id"].text().to_uppercase()).collect();
    relics.contains("RUNIC_PYRAMID") || (first && relics.contains("RINGING_TRIANGLE")) || powers.contains("RETAIN_HAND") || powers.contains("RETAIN_HAND_POWER")
}

/// The next card to give to an optional exhaust or replace (the screen opens with Confirm already lit, 2026-11-26: every one
/// had been confirmed empty, Purity, Ashwater, Gambler's Brew and the Gambling Chip doing nothing), or None to confirm now.
/// Junk first: a Status or Curse is exhausted wherever it is, and replaced unless it is Ethereal (Dazed, Ascender's Bane go
/// by themselves at the end of the turn, where a replaced one would come back). Then a card this turn's plan does not miss:
/// replaced, it is a card drawn for nothing (unplayed it is discarded anyway); exhausted, only a Strike in a boss or elite
/// fight, which the rest of the fight then draws past. Retained cards stay.
pub(super) fn _optional_pick(state: &Value, hs: &Value, prompt: &str) -> Option<Value> {
    let cards: Vec<Value> = hs["cards"].list().iter().filter(|c| !KEEP_AT_ALL_COSTS.contains(&_card_key(c).as_str()) && !_keyword(c, "retain")).cloned().collect();
    let m = _OPTIONAL().captures(prompt);
    let most = m.as_ref().and_then(|m| m.get(1)).map(|g| g.as_str()).filter(|g| !g.is_empty());
    if cards.is_empty() || most.is_some_and(|most| int_of(most) <= hs["selected_cards"].list().len() as i64) {
        return None;
    }
    let replacing = _REPLACE().is_match(prompt);
    let junk: Vec<&Value> = cards.iter().filter(|c| is_junk(c) && !(replacing && _keyword(c, "ethereal"))).collect();
    if !junk.is_empty() {
        return base::min_by_key(junk, |c| (_keyword(c, "ethereal"), _removal_rank(c))).cloned();
        // (with few to choose, those that would stay first)
    }
    if !replacing && !matches!(state["_fight"].as_str(), Some("boss" | "elite")) {
        return None;
    }
    if replacing && _hand_kept(state) {
        return None; // (what is not played now is still there next turn: not a card for nothing)
    }
    let pool: Vec<Value> = sorted_by(cards.iter().cloned(), _removal_rank, false).into_iter().filter(|c| !is_junk(c) && (replacing || (is_basic(c) && _card_key(c).starts_with("STRIKE")))).collect();
    if pool.is_empty() {
        return None;
    }
    let asked: Vec<Value> = pool.iter().cloned().chain(cards.iter().filter(|c| !pool.contains(c)).cloned()).collect();
    let costs = handpick::turn_costs(state, &asked, 1e-9).filter(|costs| !costs.is_empty())?;
    pool.into_iter().find(|c| costs.get(&index_of(c)).copied().unwrap_or(handpick::UNPLANNED) <= 1e-6)
}

/// A selection from the hand mid-fight (discard, exhaust, upgrade, put back, replace): the cards this turn's plan misses
/// least first, Sly cards to discard before all.
pub fn hand_select(state: &Value, mem: &mut Memory) -> Vec<Action> {
    let hs = &state["hand_select"];
    let prompt = hs["prompt"].text();
    let kind = if hs["mode"] == "upgrade_select" { "upgrade" } else { "" };
    let confirm = || act_("combat_confirm_selection", json!({}));
    let select = |c: &Value| act_("combat_select_card", json!({"card_index": index_of(c)}));
    let can_confirm = hs["can_confirm"].truthy();
    let names = |cards: &[Value]| cards.iter().map(|c| base::str_of(&c["name"])).collect::<Vec<_>>().join(", ");
    if _OPTIONAL().is_match(&prompt) && (_REPLACE().is_match(&prompt) || _EXHAUST().is_match(&prompt)) && kind.is_empty() {
        let Some(pick) = _optional_pick(state, hs, &prompt) else { return vec![confirm()] };
        crate::log_debug!(LOG, "hand select ({}): {}", prompt, base::str_of(&pick["name"]));
        return vec![select(&pick), confirm()];
    }
    if _PUT_BACK().is_match(&prompt) && !_WORST_FIRST().is_match(&prompt) {
        let energy = match &state["player"]["energy"] {
            Value::Bool(b) => Some(*b as i64),
            Value::Number(n) => Some(n.as_i64().unwrap_or_else(|| n.as_f64().map_or(0, base::trunc))),
            _ => None,
        };
        let ordered = _put_back_order(hs["cards"].list(), energy);
        let mut out: Vec<Action> = if can_confirm { vec![confirm()] } else { vec![] };
        if !can_confirm && LOG.enabled(Level::Debug) {
            crate::log_debug!(LOG, "hand select ({}): {}", prompt, names(&ordered));
        }
        out.extend(ordered.iter().map(select));
        out.push(confirm());
        return out;
    }
    let mut out: Vec<Action> = Vec::new();
    if can_confirm {
        out.push(confirm());
    } else if LOG.enabled(Level::Debug) {
        crate::log_debug!(LOG, "hand select ({}): {}", prompt, names(hs["cards"].list()));
    }
    let mut ordered = _pick_order(hs["cards"].list(), &prompt, kind, mem.upgrade_gain.as_ref());
    if crate::re!(r"(?i)\bmake free\b").is_match(&prompt) {
        // Touch of Insanity ("It is free to play this combat"): the dearest card, the best of those.
        ordered = sorted_by(ordered, |c| (matches!(base::str_of(&c["type"]).as_str(), "Status" | "Curse"), -_parse(c).cost), false);
    }
    if crate::re!(r"(?i)\badd ethereal\b").is_match(&prompt) {
        // Sculpting Strike ("Add Ethereal to a card in your Hand"): on what the deck is better without, not on one Ethereal already.
        let ethereal = |c: &Value| c["description"].text().to_lowercase().contains("ethereal") || c["keywords"].list().iter().any(|k| base::str_of(&k["name"]) == "Ethereal");
        ordered = sorted_by(ordered, |c| (ethereal(c), _removal_rank(c)), false);
    }
    let discarding = crate::re!(r"(?i)\bdiscard\b").is_match(&prompt);
    // A Sly card discarded from the hand is played for free: the best thing to throw away.
    let sly = |c: &Value| discarding && c["keywords"].list().iter().any(|k| base::str_of(&k["name"]) == "Sly");
    let (sly_ones, others): (Vec<Value>, Vec<Value>) = ordered.into_iter().partition(|c| sly(c));
    ordered = sorted_by(sly_ones, deck_value, true);
    ordered.extend(others);
    // Then the card this turn's plan misses least (unless only to be confirmed): a discard by the turn, an Exhaust unless it costs a kill or our life.
    let costs = if _WORST_FIRST().is_match(&prompt) && kind.is_empty() && !can_confirm { handpick::turn_costs(state, &ordered, if discarding { 1e-9 } else { handpick::RUINOUS / 2.0 }) } else { None };
    if let Some(costs) = costs.filter(|costs| !costs.is_empty()) {
        let price = |c: &Value| -> f64 {
            let cost = costs.get(&index_of(c)).copied().unwrap_or(handpick::UNPLANNED);
            if sly(c) {
                return f64::NEG_INFINITY;
            }
            if discarding {
                return if KEEP_AT_ALL_COSTS.contains(&_card_key(c).as_str()) { f64::INFINITY } else { base::round(cost / 2.0) as f64 };
            }
            (cost >= handpick::RUINOUS) as i64 as f64 // (a Frantic Escape too, when every other card is the kill)
        };

        ordered = sorted_by(ordered, price, false); // (stable: equal prices keep the order above)
    }
    out.extend(ordered.iter().map(select));
    out.push(confirm());
    out
}

/// A choice of card bundles: the one whose cards are worth most together.
pub fn bundle_select(state: &Value, _mem: &mut Memory) -> Vec<Action> {
    let bs = &state["bundle_select"];
    let mut out: Vec<Action> = Vec::new();
    if bs["preview_showing"].truthy() || bs["can_confirm"].truthy() {
        out.push(act_("confirm_bundle_selection", json!({})));
    }
    let bundles = sorted_by(bs["bundles"].list().iter().cloned(), |b| base::fsum(b["cards"].list().iter().map(deck_value)), true);
    out.extend(bundles.iter().map(|b| act_("select_bundle", json!({"index": index_of(b)}))));
    out.push(act_("confirm_bundle_selection", json!({})));
    out
}

/// A choice of relics: each in the order offered, then the skip.
pub fn relic_select(state: &Value, _mem: &mut Memory) -> Vec<Action> {
    let rs = &state["relic_select"];
    let mut out: Vec<Action> = rs["relics"].list().iter().map(|r| act_("select_relic", json!({"index": index_of(r)}))).collect();
    out.extend(rs["can_skip"].truthy().then(|| act_("skip_relic_selection", json!({}))));
    out
}

/// Something over the screen that the state does not describe: proceed, confirm or cancel, whichever works.
pub fn overlay(_state: &Value, _mem: &mut Memory) -> Vec<Action> {
    vec![act_("proceed", json!({})), act_("confirm_selection", json!({})), act_("cancel_selection", json!({}))]
}

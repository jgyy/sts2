//! Slay the Spire 2's Powers, read from their own text (see the game module's doc), and the engine's hooks: what happens
//! as a fight starts, as each turn starts and ends, as a round ends, and on the engine's events.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::cards::{_forge, _summon, number};
use super::{foes, CARDS};
use crate::base;
use crate::sim::cards::{Card, CardDef};
use crate::sim::content::sts1::cards::_pick;
use crate::sim::content::{fool, PowerRule};
use crate::sim::effects::{self as fx, add, Powers};
use crate::sim::engine::{Fight, Pile};

/// (when, what) for each sentence of a Power's text.
type Rules = Rc<Vec<(String, String)>>;

thread_local! {
    static POWER_RULES: RefCell<HashMap<String, Rules>> = RefCell::new(HashMap::new());
    static EFFECT_CARDS: RefCell<HashMap<String, Rc<CardDef>>> = RefCell::new(HashMap::new());
    static PLAY_KIND: Rc<HashMap<String, String>> = Rc::new(_play_kinds());
    static WITHERS: RefCell<HashMap<i64, Rc<CardDef>>> = RefCell::new(HashMap::new());
}

// ------------------------------------------------------------------ powers, read from their text

/// (pattern, when): the last group of the pattern is what the Power does then.
fn _TRIGGERS() -> [(&'static regex::Regex, &'static str); 6] {
    [
        (crate::re!(r"(?i)^at the start of your turn, (.+)$"), "start"),
        (crate::re!(r"(?i)^at the end of your turn, (.+)$"), "end"),
        (crate::re!(r"(?i)^whenever you play an? (attack|skill|power|card)(?: that costs [^,]*)?, (.+)$"), "play"),
        (crate::re!(r"(?i)^whenever a card is exhausted, (.+)$"), "exhaust"),
        (crate::re!(r"(?i)^whenever you gain block, (.+)$"), "block"),
        (crate::re!(r"(?i)^gain ((?:\[energy_icon\.png\])+) at the start of each turn\.?$"), "energy"),
    ]
}

// (what the planner's parser already reads in a Power)
fn _DONE_BY_PARSE() -> &'static regex::Regex {
    crate::re!(r"(?i)^(gain|lose) \d+ (strength|dexterity)\.?$")
}

/// The original's `re.split(r"(?<=[.!?])\s+", text)`: the text cut at the spaces after a ".", "!" or "?".
fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut from = 0;
    for m in crate::re!(r"[.!?]\s+").find_iter(text) {
        out.push(&text[from..m.start() + 1]);
        from = m.end();
    }
    out.push(&text[from..]);
    out
}

/// (trigger, what it does) for each sentence of a Power's text; trigger "now" for what happens as it is played.
pub(crate) fn power_rules(text: &str) -> Rules {
    if let Some(rules) = POWER_RULES.with(|m| m.borrow().get(text).cloned()) {
        return rules;
    }
    let mut out: Vec<(String, String)> = Vec::new();
    for s in sentences(text.trim()) {
        let s = s.trim();
        if s.is_empty() || _DONE_BY_PARSE().is_match(s) {
            continue;
        }
        // (`m.group(m.lastindex)`: the last group that took part in the match)
        let rule = _TRIGGERS().into_iter().find_map(|(pat, when)| pat.captures(s).and_then(|m| m.iter().skip(1).flatten().last()).map(|what| (when.to_string(), what.as_str().to_string())));
        out.push(rule.unwrap_or_else(|| ("now".to_string(), s.to_string())));
    }
    let rules: Rules = Rc::new(out);
    POWER_RULES.with(|m| m.borrow_mut().insert(text.to_string(), rules.clone()));
    rules
}

/// A card whose text is this sentence, to carry it out with (made once a sentence).
pub(crate) fn _effect_card(text: &str) -> Rc<CardDef> {
    if let Some(d) = EFFECT_CARDS.with(|m| m.borrow().get(text).cloned()) {
        return d;
    }
    let mut chars = text.chars();
    let shown = match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    };
    let made = Rc::new(CardDef {
        key: "_EFFECT".to_string(),
        name: "Effect".to_string(),
        r#type: "Skill".to_string(),
        cost: 0,
        rarity: "Token".to_string(),
        targeted: false,
        text: shown,
        text_up: text.to_string(),
        cost_up: 0,
        color: "COLORLESS".to_string(),
        ..CardDef::default()
    });
    EFFECT_CARDS.with(|m| m.borrow_mut().insert(text.to_string(), made.clone()));
    made
}

/// Carry out a sentence of a Power's (or a relic's) text as a card that says it would.
fn do_text(f: &mut Fight, text: &str) {
    let alive = f.alive();
    let at = if alive.is_empty() { None } else { Some(*f.run.rng.choice(&alive)) };
    let mut card = Card::new(&_effect_card(text), false);
    fx::resolve(f, &mut card, at, 0);
}

fn _register(f: &mut Fight, c: &mut Card) {
    let rules = power_rules(c.text());
    let amount = number(crate::re!(r"(\d+)"), c.text()).unwrap_or(1);
    add(&mut f.pw, c.key(), amount);
    if let Some(own) = OWN_POWER(c.key()) {
        own(f, c);
        return;
    }
    for (when, what) in rules.iter() {
        if when == "now" {
            do_text(f, what);
        } else if when == "energy" {
            add(&mut f.pw, "TURN_ENERGY", what.matches("energy_icon").count() as i64);
        } else {
            f.triggers.push((when.clone(), what.clone(), c.key().to_string()));
        }
    }
}

/// `OWN_POWER.get(key)`: what a Power the text rules cannot say does as it is played.
pub(crate) fn OWN_POWER(key: &str) -> Option<fn(&mut Fight, &Card)> {
    if fool::POWERS.contains(&key) {
        return Some(fool::power);
    }
    Some(match key {
        "BARRICADE" => |f, _c| f.pw.put("BARRICADE", 1),
        "CORRUPTION" => |f, _c| f.pw.put("CORRUPTION", 1),
        "ECHO_FORM" => |f, _c| f.pw.put("ECHO_FORM", 1),
        "BUFFER" => |_f, _c| {},
        "ACCURACY" => |_f, _c| {},
        "ENVENOM" => |f, _c| f.pw.put("ENVENOM", 1),
        "AFTERIMAGE" => |f, _c| {
            add(&mut f.pw, "AFTER_IMAGE", 1);
        },
        "WELL_LAID_PLANS" => |f, _c| f.pw.put("KEEP_HAND_ALWAYS", 1),
        "VOID_FORM" => |f, _c| {
            f.pw.put("VOID_FORM", 2);
            f.pw.put("TURN_OVER", 1);
        },
        "CAPACITOR" => |f, c| f.orb_slots += if c.up { 3 } else { 2 },
        "BULK_UP" => |f, _c| f.orb_slots = (f.orb_slots - 1).max(0),
        "DEFRAGMENT" => |f, c| {
            add(&mut f.pw, "FOCUS", if c.up { 2 } else { 1 });
        },
        "BIASED_COGNITION" => |f, c| {
            add(&mut f.pw, "FOCUS", if c.up { 6 } else { 5 });
            f.pw.put("BIASED_COGNITION", 1);
        },
        "WRAITH_FORM" => |f, c| {
            add(&mut f.pw, "INTANGIBLE", if c.up { 3 } else { 2 });
            f.pw.put("WRAITH_FORM", 1);
        },
        "NECRO_MASTERY" => |f, c| _summon(f, if c.up { 8 } else { 5 }),
        "SEEKING_EDGE" => |f, c| _forge(f, if c.up { 11 } else { 7 }),
        "FAN_OF_KNIVES" => |f, _c| f.add_new("SHIV", 4, "hand", false),
        "ABRASIVE" => |f, c| {
            add(&mut f.pw, "THORNS", if c.up { 6 } else { 4 });
        },
        "STONE_ARMOR" => |f, c| {
            add(&mut f.pw, "PLATING", if c.up { 6 } else { 4 });
        },
        "NEUTRON_AEGIS" => |f, c| {
            add(&mut f.pw, "PLATING", if c.up { 11 } else { 8 });
        },
        "NEUROSURGE" => |f, _c| {
            f.energy += 3;
            f.draw_cards(2);
            f.pw.put("NEUROSURGE", 3);
        },
        _ => return None,
    })
}

/// `trigger(f, when, card=None)`.
fn trigger(f: &mut Fight, when: &str, card: Option<&Card>) {
    let kinds = _PLAY_KIND();
    for (w, what, key) in f.triggers.clone() {
        // (a Power that names the type of card it waits for)
        let want = match (when, card) {
            ("play", Some(_)) => kinds.get(&key).map(|k| k.as_str()).unwrap_or(""),
            _ => "",
        };
        let other = !want.is_empty() && card.is_some_and(|card| want != card.r#type() && want != "card");
        if w == when && !other {
            do_text(f, &what);
        }
    }
}

fn _play_kinds() -> HashMap<String, String> {
    let mut out = HashMap::new();
    for (k, d) in CARDS().iter() {
        if d.r#type == "Power" {
            if let Some(m) = crate::re!(r"(?i)whenever you play an? (attack|skill|power|card)").captures(&d.text) {
                out.insert(k.clone(), if m[1].to_lowercase() != "card" { base::title(&m[1]) } else { "card".to_string() });
            }
        }
    }
    out
}

/// card key -> the type of card a Power waits for ("Attack", "Skill", "Power", or "card").
pub(crate) fn _PLAY_KIND() -> Rc<HashMap<String, String>> {
    PLAY_KIND.with(|k| k.clone())
}

pub(crate) fn POWER() -> HashMap<String, PowerRule> {
    let rule: PowerRule = Rc::new(_register);
    CARDS().iter().filter(|(_, d)| d.r#type == "Power").map(|(k, _)| (k.clone(), rule.clone())).collect()
}

// ------------------------------------------------------------------ the engine's hooks

pub(crate) fn START(f: &mut Fight) {
    f.triggers = Vec::new();
    if fool::playing(f) {
        fool::fight_start(f);
    }
    if f.run.has("CRACKED_CORE") {
        f.channel("LIGHTNING");
    }
    if f.run.has("DIVINE_RIGHT") {
        f.stars += 3;
    }
    if f.foes.iter().any(|foe| foe.powers.on("BACK_ATTACK_LEFT") || foe.powers.on("BACK_ATTACK_RIGHT")) {
        f.pw.put("SURROUNDED", 1);
    }
    for foe in f.foes.iter_mut() {
        foe.mem.set("fight", 1);
        if foe.powers.on("ILLUSION") {
            foe.minion = true;
        }
    }
}

pub(crate) fn TURN_START(f: &mut Fight) {
    if f.run.has("BOUND_PHYLACTERY") {
        _summon(f, 1);
    }
    f.energy += f.pw.val("TURN_ENERGY");
    if f.pw.on("VOID_FORM") {
        let n = f.pw["VOID_FORM"];
        f.pw.put("VOID_FREE", n);
    }
    f.pw.shift_remove("DRAWN_TURN");
    let n = std::mem::take(&mut f.foregone);
    if n != 0 {
        // Foregone Conclusion: "Next turn, put 2 cards from your Draw Pile into your Hand"
        _pick(f, "Choose a card to put into your hand.", Pile::Draw, None, n, None);
    }
    for h in std::mem::take(&mut f.nightmares) {
        for _ in 0..3 {
            f.add_card(h.copy(), "hand");
        }
    }
    if f.pw.on("NEUROSURGE") {
        let n = f.pw["NEUROSURGE"];
        add(&mut f.pw, "DOOM", n);
    }
    for foe in f.alive() {
        // Rampart: the Living Shield's Turret Operator gains 25 Block as our turn starts
        if f.foes[foe].powers.on("RAMPART") {
            let n = f.foes[foe].powers["RAMPART"];
            for x in f.alive() {
                if f.foes[x].key == "TURRET_OPERATOR" {
                    f.foes[x].block += n;
                }
            }
        }
    }
    if fool::playing(f) {
        fool::turn_start(f);
    }
    trigger(f, "start", None);
}

pub(crate) fn TURN_END(f: &mut Fight) {
    trigger(f, "end", None);
    if fool::playing(f) {
        fool::turn_end(f);
    }
    if f.pw.on("PLATING") {
        // (its Block is in: Plating wears off by 1 a turn)
        f.pw["PLATING"] -= 1;
    }
    if f.pw.on("DISINTEGRATION") {
        f.take(f.pw["DISINTEGRATION"], None, false);
    }
    if f.pw.on("DOOM") && f.pw["DOOM"] >= f.run.hp {
        f.lose_hp(f.run.hp, false);
    }
    f.temp.shift_remove("FOCUS");
    for k in ["MONOLOGUE", "SHADOWMELD", "CORROSIVE_WAVE"] {
        f.pw.shift_remove(k);
    }
    for foe in f.foes.iter_mut() {
        foe.mem.ints.remove("oblivion");
    }
    if f.pw.on("KEEP_HAND_ALWAYS") {
        f.pw.put("KEEP_HAND", 1);
    }
}

pub(crate) fn TURN_CARDS(_f: &mut Fight) {}

pub(crate) fn ROUND_END(f: &mut Fight) {
    foes::revive_round(f);
    for i in f.alive() {
        let foe = &mut f.foes[i];
        if foe.powers.on("SANDPIT") {
            foe.powers["SANDPIT"] -= 1;
            if foe.powers["SANDPIT"] <= 0 {
                f.lose_hp(f.run.hp, false);
            }
        }
        let foe = &mut f.foes[i];
        for k in ["TERRITORIAL", "HIGH_VOLTAGE"] {
            if foe.powers.on(k) {
                let n = foe.powers[k];
                add(&mut foe.powers, "STRENGTH", n);
            }
        }
        if foe.powers.on("PLATING") {
            foe.powers["PLATING"] -= 1;
        }
        if foe.powers.on("NEMESIS") {
            // Intangible every other turn
            let now = !foe.mem.truthy("nemesis");
            foe.mem.set_flag("nemesis", now);
            if now {
                add(&mut foe.powers, "INTANGIBLE", 1);
            }
        }
        if foe.powers.on("SLUMBER") {
            foes::slumber(foe, true);
        }
        if foe.powers.on("ESCAPE_ARTIST") {
            foe.powers["ESCAPE_ARTIST"] -= 1;
            if foe.powers["ESCAPE_ARTIST"] <= 0 {
                foe.gone = true;
            }
        }
        if foe.powers.on("ASLEEP") {
            foe.powers["ASLEEP"] -= 1;
        }
        foe.mem.ints.remove("spark");
    }
    for k in ["RINGING", "SMOGGY", "TENDER", "TANGLED"] {
        if f.pw.on(k) && !f.fresh.contains(k) {
            f.pw[k] -= 1;
        }
    }
    if !f.foes.iter().any(|x| x.alive() && !x.minion) {
        f.won = true;
    }
}

/// The engine's events, for Powers read from their text: a card played, a card Exhausted, Block gained (`ON(f, what, card=None)`).
pub(crate) fn ON(f: &mut Fight, what: &str, card: Option<&Card>) {
    if !f.triggers.is_empty() {
        trigger(f, what, card);
    }
    if what == "play" {
        for i in f.alive() {
            // the Aeonglass's Withering Presence: a Wither into our hand every 6 cards played
            let foe = &mut f.foes[i];
            if foe.powers.on("WITHERING_PRESENCE") {
                foe.powers["WITHERING_PRESENCE"] -= 1;
                if foe.powers["WITHERING_PRESENCE"] <= 0 {
                    foe.powers["WITHERING_PRESENCE"] = 6;
                    let level = foe.mem.get("wither_level", 0);
                    f.add_card(Card::new(&wither(level), false), "hand");
                }
            }
        }
    }
}

/// A Wither of the Aeonglass's level: each time it buffs, every Wither does 3 more.
pub(crate) fn wither(level: i64) -> Rc<CardDef> {
    if let Some(d) = WITHERS.with(|m| m.borrow().get(&level).cloned()) {
        return d;
    }
    let d = CARDS()["WITHER"].clone();
    let made = if level != 0 { Rc::new(CardDef { name: format!("Wither+{level}"), text: format!("Unplayable. At the end of your turn, if this is in your Hand, take {} damage.", 3 * level + 3), ..(*d).clone() }) } else { d };
    WITHERS.with(|m| m.borrow_mut().insert(level, made.clone()));
    made
}

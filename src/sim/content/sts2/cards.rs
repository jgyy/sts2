//! What Slay the Spire 2's cards do beyond what the engine's generic part reads from their text: `EXTRA` (Stars, Forge,
//! Osty, Doom, Souls, statuses, copies, cards moved) and the handler tables effects.rs asks for.

use std::collections::HashMap;
use std::rc::Rc;

use super::{colorless, make, pool, CARDS};
use crate::base;
use crate::cards::CardInfo;
use crate::sim::cards::Card;
use crate::sim::content::common::{self, _pick, replace};
use crate::sim::content::{fool, AfterRule, DamageRule, PlayableRule, PreRule};
use crate::sim::effects::{self as fx, add, Powers};
use crate::sim::engine::{Fight, Pile};

/// The Sovereign Blade among our cards: the pile it is in and its `uid`.
fn _blade(f: &Fight) -> Option<(Pile, u64)> {
    [(Pile::Hand, &f.hand), (Pile::Draw, &f.draw), (Pile::Discard, &f.discard)].into_iter().find_map(|(pile, cards)| cards.iter().find(|c| c.key() == "SOVEREIGN_BLADE").map(|c| (pile, c.uid)))
}

/// Forge: the Sovereign Blade's damage up by `n`, the Blade into the hand if we have none.
pub(crate) fn _forge(f: &mut Fight, n: i64) {
    add(&mut f.pw, "FORGE", n);
    if _blade(f).is_none() {
        f.add_card(make("SOVEREIGN_BLADE", false), "hand");
    }
}

// What a card's text puts in our piles or on the enemy that the engine's generic part left out until 2026-11-26 (Fight Through's two
// Wounds, Boost Away's Dazed, Gunk Up's Slimed, Overclock's Burn, Turbo's Void; Fight Me's Strength for the enemy).
fn _STATUS_ADDED() -> &'static regex::Regex {
    crate::re!(r"(?i)\b(?:add|shuffle)\s+(a|an|\d+)\s+(wound|dazed|slimed|burn|void|soot|toxic)s?\b[^.]*?\binto\s+your\s+(discard pile|draw pile|hand)")
}

fn _PILES(pile: &str) -> &'static str {
    match pile {
        "discard pile" => "discard",
        "draw pile" => "draw",
        "hand" => "hand",
        _ => panic!("KeyError: {pile}"),
    }
}

fn _ENEMY_GAINS() -> &'static regex::Regex {
    crate::re!(r"(?i)\bthe enemy gains (\d+) strength")
}

// ... and what it gives (Adaptive Strike's and Undeath's copies, Bundle of Joy's and Manifest Authority's Colorless cards, Quasar's choice,
// Stoke's new hand, Hyperbeam's lost Focus).
fn _SELF_COPY() -> &'static regex::Regex {
    crate::re!(r"(?i)\badd a (0\[energy_icon\.png\] )?copy of this card into your discard pile")
}

fn _COLORLESS() -> &'static regex::Regex {
    crate::re!(r"(?i)\badd (\d+) random colorless cards? into your hand")
}

fn _QUASAR() -> &'static regex::Regex {
    crate::re!(r"(?i)\bchoose 1 of (\d+) random colorless cards to add into your hand")
}

fn _STOKE() -> &'static regex::Regex {
    crate::re!(r"(?i)\bexhaust your hand\. add 1 random card into your hand for each card exhausted")
}

fn _FOCUS_TURN() -> &'static regex::Regex {
    crate::re!(r"(?i)\blose (\d+) focus this turn")
}

/// The number the pattern's first group takes from a card's text (None: no match, or one too long to be a count).
pub(crate) fn number(pattern: &regex::Regex, text: &str) -> Option<i64> {
    pattern.captures(text).and_then(|m| m[1].parse().ok())
}

/// Stars, Forge, Osty, Doom, Souls, Debris, statuses, copies and cards moved: what Slay the Spire 2's text says that the engine's generic part leaves out.
pub(crate) fn EXTRA(f: &mut Fight, c: &mut Card, foe: Option<usize>, i: &CardInfo, xs: i64) {
    let text = c.text().to_string();
    for m in _STATUS_ADDED().captures_iter(&text) {
        let Some(n) = (if matches!(m[1].to_lowercase().as_str(), "a" | "an") { Some(1) } else { m[1].parse().ok() }) else { continue };
        f.add_new(&m[2].to_uppercase(), n, _PILES(&m[3].to_lowercase()), false);
    }
    if let (Some(n), Some(foe)) = (number(_ENEMY_GAINS(), &text), foe) {
        if f.foes[foe].alive() {
            add(&mut f.foes[foe].powers, "STRENGTH", n);
        }
    }
    if i.osty_dies && f.osty > 0 && !f.game.AFTER.contains_key(c.key()) {
        // Bone Shards: "Osty dies" (until 2026-11-26 he lived on; Sacrifice has its own rule)
        f.osty = 0;
    }
    if let Some(m) = _SELF_COPY().captures(&text) {
        let mut twin = c.copy();
        if m.get(1).is_some() {
            twin.cost_fight = Some(0);
        }
        f.add_card(twin, "discard");
    }
    if let Some(n) = number(_COLORLESS(), &text) {
        let choices = colorless();
        for _ in 0..n {
            let d = f.run.rng.choice(&choices).clone();
            f.add_card(Card::new(&d, false), "hand");
        }
    }
    if let Some(n) = number(_QUASAR(), &text) {
        let offered: Vec<Card> = f.run.rng.sample(&colorless(), n as usize).iter().map(|d| Card::new(d, false)).collect();
        for picked in f.pile_pick("Choose a card to add into your Hand.", &offered, 1).into_iter().take(1) {
            f.add_card(picked, "hand");
        }
    }
    if _STOKE().is_match(&text) {
        let burnt: Vec<u64> = f.hand.iter().filter(|h| h.uid != c.uid).map(|h| h.uid).collect();
        for uid in &burnt {
            if let Some(h) = f.take_from(Pile::Hand, *uid) {
                f.exhaust(h);
            }
        }
        let own = pool(&f.run.character);
        for _ in &burnt {
            let d = f.run.rng.choice(&own).clone();
            f.add_card(Card::new(&d, false), "hand");
        }
    }
    if let Some(n) = number(_FOCUS_TURN(), &text) {
        add(&mut f.temp, "FOCUS", -n);
    }
    if i.star_gain != 0 {
        f.stars += i.star_gain;
        _star_hooks(f, i.star_gain);
    }
    if i.forge != 0 {
        _forge(f, i.forge * xs);
    }
    if i.summon != 0 {
        _summon(f, i.summon * xs);
    }
    if i.doom != 0 {
        let targets: Vec<usize> = if i.aoe {
            f.alive()
        } else {
            match foe {
                Some(v) if f.foes[v].alive() => vec![v],
                _ => vec![],
            }
        };
        for v in targets {
            let mut n = i.doom * xs + if c.key() == "NO_ESCAPE" { 5 * base::floordiv(f.foes[v].powers.val("DOOM"), 10) } else { 0 };
            if c.key() == "BLIGHT_STRIKE" {
                n = f.attack_value(i.damage + c.bonus, Some(v), false, false);
            }
            fx::debuff(f, Some(v), "DOOM", n);
            if f.pw.on("SHROUD") {
                f.gain_block(f.pw["SHROUD"]);
            }
        }
        if i.doom_kills {
            for v in f.alive() {
                if f.foes[v].powers.val("DOOM") >= f.foes[v].hp {
                    f.kill(v);
                }
            }
        }
    }
    f.add_new("SOUL", i.souls * xs, "draw", false);
    if i.debris != 0 {
        let n = if i.debris > 0 { i.debris } else { (10 - f.hand.len() as i64).max(0) };
        f.add_new("DEBRIS", n, "hand", false);
    }
    for _ in 0..xs {
        for kind in &i.channel {
            add(&mut f.pw, &format!("{kind}_CHANNELED"), 1);
        }
    }
}

/// Summon: Osty gains `n` HP (not for a character without him: `osty` below 0).
pub(crate) fn _summon(f: &mut Fight, n: i64) {
    if f.osty < 0 {
        return;
    }
    f.osty += n;
    let most = f.pw.val("OSTY_MAX").max(f.osty);
    f.pw.put("OSTY_MAX", most);
}

fn _star_hooks(f: &mut Fight, n: i64) {
    if f.pw.on("BLACK_HOLE") {
        f.hurt_all(f.pw["BLACK_HOLE"] * n.abs());
    }
}

/// Exhaust these cards (by `uid`) from the hand; how many of them.
fn _exhaust(f: &mut Fight, cards: Vec<u64>) -> i64 {
    for uid in &cards {
        if let Some(card) = f.take_from(Pile::Hand, *uid) {
            f.exhaust(card);
        }
    }
    cards.len() as i64
}

/// `_exhaust_pick(n, prompt="Choose {n} card(s) to Exhaust.")(f)`: `prompt` as it reads with `n` in it.
fn _exhaust_pick(f: &mut Fight, n: i64, prompt: &str) {
    for card in f.hand_pick(prompt, n, None) {
        if let Some(card) = f.take_from(Pile::Hand, card.uid) {
            f.exhaust(card);
        }
    }
}

/// Discard these cards (by `uid`) from the hand (by a card's say); how many of them.
fn _discard(f: &mut Fight, cards: Vec<u64>) -> i64 {
    for uid in &cards {
        if let Some(h) = f.take_from(Pile::Hand, *uid) {
            let seen = h.clone();
            f.discard.push(h);
            fx::discarded(f, &seen);
        }
    }
    cards.len() as i64
}

fn hand_uids(f: &Fight, keep: impl Fn(&Card) -> bool) -> Vec<u64> {
    f.hand.iter().filter(|h| keep(h)).map(|h| h.uid).collect()
}

fn _random_card(kind: &'static str) -> AfterRule {
    a(move |f, _, _, _, _| {
        let pool = (f.game.pool)(&f.run.character);
        let choices: Vec<_> = pool.iter().filter(|d| d.r#type == kind).cloned().collect();
        common::free_card(f, &choices);
    })
}

fn _secret(kind: &'static str) -> AfterRule {
    a(move |f, _, _, _, _| {
        let pool: Vec<Card> = f.draw.iter().filter(|d| d.r#type() == kind).cloned().collect();
        _pick(f, "Choose a card to put into your hand.", Pile::Draw, Some(pool), 1, None);
    })
}

/// A handler that adds to our powers: for each power its key, the amount, the amount once upgraded.
fn _gain(triples: &[(&'static str, i64, i64)]) -> AfterRule {
    let triples = triples.to_vec();
    a(move |f, c, _, _, _| {
        for (k, base, up) in &triples {
            add(&mut f.pw, k, if c.up { *up } else { *base });
        }
    })
}

fn _second_wind(f: &mut Fight, c: &Card) {
    for uid in hand_uids(f, |h| h.r#type() != "Attack") {
        if let Some(h) = f.take_from(Pile::Hand, uid) {
            f.exhaust(h);
        }
        let b = f.block_value(if c.up { 7 } else { 5 });
        f.gain_block(b);
    }
}

fn _havoc(f: &mut Fight, foe: Option<usize>) {
    f.refill();
    if let Some(mut top) = f.draw.pop() {
        if top.cost() >= -1 {
            let at = match foe {
                Some(i) if f.foes[i].alive() => Some(i),
                _ => f.alive().first().copied(),
            };
            let x = if top.cost() == -1 { f.energy } else { 0 };
            fx::resolve(f, &mut top, at, x);
        }
        f.exhaust(top);
    }
}

fn _feed(f: &mut Fight, c: &Card, foe: Option<usize>) {
    if let Some(foe) = foe {
        if !f.foes[foe].alive() && !f.foes[foe].minion {
            f.run.max_hp += if c.up { 4 } else { 3 };
            f.heal(if c.up { 4 } else { 3 });
        }
    }
}

fn _all_for_one(f: &mut Fight) {
    let free: Vec<u64> = f.discard.iter().filter(|h| h.cost() == 0).map(|h| h.uid).collect();
    for uid in free {
        if f.hand.len() < 10 {
            if let Some(h) = f.take_from(Pile::Discard, uid) {
                f.hand.push(h);
            }
        }
    }
}

fn d(rule: impl Fn(&Fight, &Card) -> i64 + 'static) -> DamageRule {
    Rc::new(rule)
}

fn pre(rule: impl Fn(&mut Fight, &mut Card, Option<usize>, Rc<CardInfo>) -> Option<Rc<CardInfo>> + 'static) -> PreRule {
    Rc::new(rule)
}

fn a(rule: impl Fn(&mut Fight, &mut Card, Option<usize>, i64, i64) + 'static) -> AfterRule {
    Rc::new(rule)
}

pub(crate) fn DAMAGE() -> HashMap<String, DamageRule> {
    let rows: Vec<(&str, DamageRule)> = vec![
        ("BODY_SLAM", d(|f, _c| f.block)),
        ("SOVEREIGN_BLADE", d(|f, _c| 10 + f.pw.val("FORGE"))),
        ("UNLEASH", d(|f, c| (if c.up { 9 } else { 6 }) + f.osty.max(0))),
        ("PROTECTOR", d(|f, c| (if c.up { 15 } else { 10 }) + f.pw.val("OSTY_MAX"))),
        ("TIMES_UP", d(|_f, _c| 0)),
        ("DEATH_MARCH", d(|f, c| (if c.up { 10 } else { 8 }) + (if c.up { 5 } else { 4 }) * f.pw.val("DRAWN_TURN"))),
        ("RAMPAGE", d(|_f, c| 10 + c.bonus)),
        ("ANGUISH", d(fool::anguish)),
        ("WAH_SYMPHONY", d(fool::symphony)),
    ];
    let shots = CARDS().values().filter(|d| d.color == "FOOL" && make(&d.key, false).info().shoots).map(|d| (d.key.clone(), self::d(fool::shot_damage))).collect::<Vec<_>>();
    rows.into_iter().map(|(k, r)| (k.to_string(), r)).chain(shots).collect()
}

pub(crate) fn PRE() -> HashMap<String, PreRule> {
    let mut out: HashMap<String, PreRule> = HashMap::new();
    out.insert(
        "TIMES_UP".to_string(),
        pre(|f, _c, foe, i| match foe {
            None => Some(i),
            Some(foe) => {
                let doom = f.foes[foe].powers.val("DOOM");
                replace(&i, |i| {
                    i.damage = doom;
                    i.hits = 1;
                })
            }
        }),
    );
    let osty: PreRule = pre(|f, _c, _foe, i| if f.osty <= 0 && i.osty_attack { replace(&i, |i| i.damage = 0) } else { Some(i) });
    for k in ["FLATTEN", "POKE", "RATTLE", "SNAP", "SIC_EM", "UNLEASH"] {
        out.insert(k.to_string(), osty.clone());
    }
    // "If Osty is alive, he deals ... and you gain ..."
    out.insert(
        "BONE_SHARDS".to_string(),
        pre(|f, _c, _foe, i| {
            if f.osty <= 0 {
                replace(&i, |i| {
                    i.damage = 0;
                    i.block = 0;
                })
            } else {
                Some(i)
            }
        }),
    );
    out.insert(
        "FIEND_FIRE".to_string(),
        pre(|f, _c, _foe, i| {
            let hand = hand_uids(f, |_| true);
            let n = _exhaust(f, hand);
            replace(&i, |i| i.hits = n)
        }),
    );
    out.insert(
        "BURNING_PACT".to_string(),
        pre(|f, _c, _foe, i| {
            _exhaust_pick(f, 1, "Choose 1 card(s) to Exhaust.");
            Some(i)
        }),
    );
    out.insert("SECOND_WIND".to_string(), pre(|_f, _c, _foe, i| replace(&i, |i| i.block = 0)));
    let fools = pre(fool::pre);
    for d in CARDS().values().filter(|d| d.color == "FOOL") {
        out.insert(d.key.clone(), fools.clone());
    }
    out
}

/// Thrash: "Exhaust a random Attack in your Hand and add its damage to this card" (a hit's worth, for the rest of the fight).
fn _thrash(f: &mut Fight, c: &mut Card) {
    let attacks: Vec<u64> = f.hand.iter().filter(|h| h.r#type() == "Attack" && h.uid != c.uid).map(|h| h.uid).collect();
    if attacks.is_empty() {
        return;
    }
    let uid = *f.run.rng.choice(&attacks);
    if let Some(h) = f.take_from(Pile::Hand, uid) {
        let gain = (h.info().damage + h.bonus).max(0);
        f.exhaust(h);
        c.bonus += gain;
    }
}

/// Nightmare: "Choose a card. Next turn, add 3 copies of that card into your Hand" (turn_start brings them).
fn _nightmare(f: &mut Fight) {
    for h in f.hand_pick("Choose a card to copy.", 1, None) {
        let twin = f.card(h.uid).unwrap_or(&h).copy();
        f.nightmares.push(twin);
    }
}

fn _summon_forth(f: &mut Fight) {
    match _blade(f) {
        None => f.add_card(make("SOVEREIGN_BLADE", false), "hand"),
        Some((Pile::Hand, _)) => {}
        Some((pile, uid)) => {
            if let Some(blade) = f.take_from(pile, uid) {
                f.add_card(blade, "hand");
            }
        }
    }
}

pub(crate) fn AFTER() -> HashMap<String, AfterRule> {
    let discard_one = || {
        a(|f, _, _, _, _| {
            fx::discard_from_hand(f, 1);
        })
    };
    let hologram = a(|f, _, _, _, _| _pick(f, "Choose a card to return to your hand.", Pile::Discard, None, 1, None));
    let headbutt = a(|f, _, _, _, _| _pick(f, "Choose a card to put on top of your draw pile.", Pile::Discard, None, 1, Some(|f, card| f.draw.push(card))));
    let rows: Vec<(&str, AfterRule)> = vec![
        ("ANGER", a(|f, c, _, _, _| f.add_card(c.copy(), "discard"))),
        (
            "ARMAMENTS",
            a(|f, c, _, _, _| {
                if c.up {
                    for h in f.hand.iter_mut() {
                        h.up = true;
                    }
                } else {
                    let pool: Vec<Card> = f.hand.iter().filter(|h| !h.up && !matches!(h.r#type(), "Status" | "Curse")).cloned().collect();
                    for h in f.hand_pick("Choose a card to Upgrade.", 1, Some(&pool)) {
                        if let Some(h) = f.card_mut(h.uid) {
                            h.up = true;
                        }
                    }
                }
            }),
        ),
        ("HAVOC", a(|f, _c, foe, _, _| _havoc(f, foe))),
        ("HEADBUTT", headbutt.clone()),
        (
            "TRUE_GRIT",
            a(|f, c, _, _, _| {
                if !f.hand.is_empty() {
                    if c.up {
                        _exhaust_pick(f, 1, "Choose 1 card(s) to Exhaust.");
                    } else {
                        let uid = f.run.rng.choice(&f.hand).uid;
                        _exhaust(f, vec![uid]);
                    }
                }
            }),
        ),
        ("BATTLE_TRANCE", a(|f, _, _, _, _| f.no_draw = true)),
        (
            "DUAL_WIELD",
            a(|f, c, _, _, _| {
                let pool: Vec<Card> = f.hand.iter().filter(|h| matches!(h.r#type(), "Attack" | "Power")).cloned().collect();
                for k in f.hand_pick("Choose a card to copy.", 1, Some(&pool)) {
                    for _ in 0..(if c.up { 2 } else { 1 }) {
                        let twin = f.card(k.uid).unwrap_or(&k).copy();
                        f.add_card(twin, "hand");
                    }
                }
            }),
        ),
        ("INFERNAL_BLADE", _random_card("Attack")),
        ("RAGE", _gain(&[("RAGE", 3, 5)])),
        ("SECOND_WIND", a(|f, c, _, _, _| _second_wind(f, c))),
        ("DOUBLE_TAP", a(|f, c, _, _, _| f.double_next += if c.up { 2 } else { 1 })),
        ("FEED", a(|f, c, foe, _, _| _feed(f, c, foe))),
        (
            "LIMIT_BREAK",
            a(|f, _, _, _, _| {
                let n = f.pw.val("STRENGTH") * 2;
                f.pw.put("STRENGTH", n);
            }),
        ),
        ("SURVIVOR", discard_one()),
        ("ACROBATICS", discard_one()),
        ("DAGGER_THROW", discard_one()),
        (
            "PREPARED",
            a(|f, c, _, _, _| {
                fx::discard_from_hand(f, if c.up { 2 } else { 1 });
            }),
        ),
        (
            "CALCULATED_GAMBLE",
            a(|f, _, _, _, _| {
                let hand = hand_uids(f, |_| true);
                let n = _discard(f, hand);
                f.draw_cards(n);
            }),
        ),
        (
            "BULLET_TIME",
            a(|f, _, _, _, _| {
                for h in f.hand.iter_mut() {
                    h.cost_turn = Some(0);
                }
                f.no_draw = true;
            }),
        ),
        ("BURST", a(|f, c, _, _, _| f.burst += if c.up { 2 } else { 1 })),
        (
            "STORM_OF_STEEL",
            a(|f, c, _, _, _| {
                let hand = hand_uids(f, |_| true);
                let n = _discard(f, hand);
                f.add_new("SHIV", n, "hand", c.up);
            }),
        ),
        (
            "UNLOAD",
            a(|f, _, _, _, _| {
                let cards = hand_uids(f, |h| h.r#type() != "Attack");
                _discard(f, cards);
            }),
        ),
        (
            "STACK",
            a(|f, c, _, _, _| {
                let b = f.block_value(f.discard.len() as i64 + if c.up { 3 } else { 0 });
                f.gain_block(b);
            }),
        ),
        (
            "CHAOS",
            a(|f, c, _, _, _| {
                for _ in 0..(if c.up { 2 } else { 1 }) {
                    let kind = *f.run.rng.choice(&["LIGHTNING", "FROST", "DARK", "PLASMA"]);
                    f.channel(kind);
                }
            }),
        ),
        ("DOUBLE_ENERGY", a(|f, _, _, _, _| f.energy *= 2)),
        ("WHITE_NOISE", _random_card("Power")),
        (
            "REBOOT",
            a(|f, c, _, _, _| {
                let hand = std::mem::take(&mut f.hand);
                let discard = std::mem::take(&mut f.discard);
                f.draw.extend(hand);
                f.draw.extend(discard);
                f.run.rng.shuffle(&mut f.draw);
                f.draw_cards(if c.up { 6 } else { 4 });
            }),
        ),
        ("SEEK", a(|f, c, _, _, _| _pick(f, "Choose a card to put into your hand.", Pile::Draw, None, if c.up { 2 } else { 1 }, None))),
        ("HOLOGRAM", hologram.clone()),
        // What these move between piles (until 2026-11-26 nothing: Hologram's, Headbutt's, All for One's and Secret Technique's rules).
        ("GRAVEBLAST", hologram),
        ("COSMIC_INDIFFERENCE", headbutt),
        ("ALL_FOR_ONE", a(|f, _, _, _, _| _all_for_one(f))),
        ("SECRET_TECHNIQUE", _secret("Skill")),
        ("DREDGE", a(|f, _, _, _, _| _pick(f, "Choose a card to return to your hand.", Pile::Discard, None, 3, None))),
        ("THRASH", a(|f, c, _, _, _| _thrash(f, c))),
        ("NIGHTMARE", a(|f, _, _, _, _| _nightmare(f))),
        ("FOREGONE_CONCLUSION", a(|f, c, _, _, _| f.foregone += if c.up { 3 } else { 2 })),
        (
            "SACRIFICE",
            a(|f, _, _, _, _| {
                if f.osty > 0 {
                    f.osty = 0;
                    f.gain_block(3 * f.pw.val("OSTY_MAX"));
                }
            }),
        ),
        (
            "SPUR",
            a(|f, _, _, _, _| {
                if f.osty > 0 {
                    f.osty += 5;
                }
            }),
        ),
        (
            "EXPOSE",
            a(|f, _c, foe, _, _| {
                if let Some(foe) = foe {
                    f.foes[foe].block = 0;
                    f.foes[foe].powers.shift_remove("ARTIFACT");
                }
            }),
        ),
        ("UP_MY_SLEEVE", a(|_f, c, _, _, _| c.cost_fight = Some((c.cost() - 1).max(0)))),
        ("SUMMON_FORTH", a(|f, _, _, _, _| _summon_forth(f))),
        (
            "KNOCKOUT_BLOW",
            a(|f, _c, foe, _, _| {
                if foe.is_some_and(|foe| !f.foes[foe].alive()) {
                    f.stars += 5;
                }
            }),
        ),
        (
            "HANG",
            a(|f, _c, foe, _, _| {
                if let Some(foe) = foe {
                    let n = (f.foes[foe].powers.val("HANG") * 2).max(2);
                    f.foes[foe].powers.put("HANG", n);
                }
            }),
        ),
        ("RAMPAGE", a(|_f, c, _, _, _| c.bonus += if c.up { 10 } else { 5 })),
        ("ONE_TWO_PUNCH", a(|f, _, _, _, _| f.double_next += 1)),
        (
            "HOTFIX",
            a(|f, c, _, _, _| {
                add(&mut f.temp, "FOCUS", if c.up { 3 } else { 2 });
            }),
        ),
        (
            "TERRAFORMING",
            a(|f, c, _, _, _| {
                add(&mut f.pw, "VIGOR", if c.up { 10 } else { 7 });
            }),
        ),
        ("MONOLOGUE", a(|f, _, _, _, _| f.pw.put("MONOLOGUE", 1))),
        ("SHADOWMELD", a(|f, _, _, _, _| f.pw.put("SHADOWMELD", 1))),
        (
            "FRANTIC_ESCAPE",
            a(|f, c, _, _, _| {
                for v in f.alive() {
                    if f.foes[v].powers.on("SANDPIT") {
                        f.foes[v].powers["SANDPIT"] += 1;
                    }
                }
                c.cost_fight = Some(c.cost() + 1);
            }),
        ),
        (
            "CORROSIVE_WAVE",
            a(|f, c, _, _, _| {
                add(&mut f.pw, "CORROSIVE_WAVE", if c.up { 3 } else { 2 });
            }),
        ),
        (
            "OBLIVION",
            a(|f, _c, foe, _, _| {
                if let Some(foe) = foe {
                    f.foes[foe].mem.add("oblivion", 3);
                }
            }),
        ),
        (
            "SIGNAL_BOOST",
            a(|f, _, _, _, _| {
                add(&mut f.pw, "AMPLIFY", 1);
            }),
        ),
    ];
    rows.into_iter().map(|(k, r)| (k.to_string(), r)).collect()
}

// "Can only be played if ...": (until 2026-11-26 none held here, and Grand Finale was 60 damage to ALL
// enemies for nothing whenever drawn: +7.5 floors a pick at A8, and the card table had it at its +3 cap).
pub(crate) fn PLAYABLE() -> HashMap<String, PlayableRule> {
    let rows: Vec<(&str, PlayableRule)> = vec![
        ("CLASH", Rc::new(|f: &Fight, c: &Card| f.hand.iter().filter(|h| h.uid != c.uid).all(|h| h.r#type() == "Attack"))),
        ("GRAND_FINALE", Rc::new(|f: &Fight, _c: &Card| f.draw.is_empty())),
    ];
    rows.into_iter().map(|(k, r)| (k.to_string(), r)).collect()
}

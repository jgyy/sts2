//! What the first game's cards do that the planner's parser does not read from their text, or reads without its
//! condition: the handlers effects.rs asks for (see its doc comment), as tables built anew on each call (`PRE()`,
//! `AFTER()` ...). The game's `Content` keeps one of each, and Slay the Spire 2's takes the rules it shares out of
//! another. `AFTER`, the longest, is in `after`.

mod after;

pub(crate) use after::AFTER;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::cards::CardInfo;
use crate::sim::cards::Card;
use crate::sim::content::common;
use crate::sim::content::{AfterRule, DamageRule, HandRule, PlayableRule, PowerRule, PreRule};
use crate::sim::effects::{self as fx, add, Powers};
use crate::sim::engine::{Fight, Pile};

/// X cards whose upgrade adds one (Malaise: X Strength down and X Weak, both).
pub(crate) fn X_PLUS() -> HashSet<String> {
    ["MALAISE", "TEMPEST", "MULTI_CAST", "DOPPELGANGER", "COLLECT"].iter().map(|k| k.to_string()).collect()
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

fn p(rule: impl Fn(&mut Fight, &mut Card) + 'static) -> PowerRule {
    Rc::new(rule)
}

/// `replace(i, ...)`: the card read with these fields changed.
pub(crate) fn replace(i: &Rc<CardInfo>, change: impl FnOnce(&mut CardInfo)) -> Option<Rc<CardInfo>> {
    let mut read = (**i).clone();
    change(&mut read);
    Some(Rc::new(read))
}

fn gain(f: &mut Fight, c: &Card, triples: &[(&'static str, i64, i64)]) {
    for (k, base, up) in triples {
        add(&mut f.pw, k, if c.up { *up } else { *base });
    }
}

/// A handler that adds to our powers: for each power its key, the amount, the amount once upgraded.
fn _gain(triples: &[(&'static str, i64, i64)]) -> AfterRule {
    let triples = triples.to_vec();
    a(move |f, c, _, _, _| gain(f, c, &triples))
}

/// `_gain` as a Power's rule.
fn _gain_power(triples: &[(&'static str, i64, i64)]) -> PowerRule {
    let triples = triples.to_vec();
    p(move |f, c| gain(f, c, &triples))
}

/// `_to_hand(key, n=1, where="hand")`.
fn _to_hand(key: &'static str, n: i64, where_: &'static str) -> AfterRule {
    a(move |f, c, _, _, _| f.add_new(key, n, where_, c.up && matches!(key, "SMITE" | "SAFETY" | "INSIGHT" | "THROUGH_VIOLENCE" | "EXPUNGER")))
}

/// Read the card as if the named fields were 0 unless `test(f, c, foe)` holds (`zero` sets them to 0).
fn _if(test: impl Fn(&mut Fight, &Card, Option<usize>) -> bool + 'static, zero: fn(&mut CardInfo)) -> PreRule {
    pre(move |f, c, foe, i| if test(f, c, foe) { Some(i) } else { replace(&i, zero) })
}

fn _attacking(f: &mut Fight, _c: &Card, foe: Option<usize>) -> bool {
    match foe {
        Some(foe) => {
            let m = f.foes[foe].r#move();
            m.dmg > 0 && m.kind.is_empty()
        }
        None => false,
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

/// Up to n cards the bot picks from a pile (or from `pool`, part of it), each taken out and put in the hand (or by `put`).
/// (`_pick(f, prompt, pile, pool=None, n=1, put=None)`.)
pub(crate) fn _pick(f: &mut Fight, prompt: &str, pile: Pile, pool: Option<Vec<Card>>, n: i64, put: Option<fn(&mut Fight, Card)>) {
    let pool = pool.unwrap_or_else(|| f.pile(pile).clone());
    for picked in f.pile_pick(prompt, &pool, n) {
        let Some(card) = f.take_from(pile, picked.uid) else { continue };
        match put {
            Some(put) => put(f, card),
            None => f.add_card(card, "hand"),
        }
    }
}

/// A card of the hand on top of the draw pile (Warcry, Thinking Ahead; Setup: free to play this fight).
fn _to_top(f: &mut Fight, free: bool) {
    for picked in f.hand_pick("Put a card on top of your draw pile.", 1, None) {
        let Some(mut card) = f.take_from(Pile::Hand, picked.uid) else { continue };
        if free {
            card.cost_fight = Some(0);
        }
        f.draw.push(card);
    }
}

fn _random_card(kind: &'static str) -> AfterRule {
    a(move |f, _, _, _, _| {
        let pool = (f.game.pool)(&f.run.character);
        let choices: Vec<_> = pool.iter().filter(|d| d.r#type == kind).cloned().collect();
        common::free_card(f, &choices);
    })
}

fn _scry(base: i64, up: i64) -> AfterRule {
    a(move |f, c, _, _, _| fx::scry(f, if c.up { up } else { base }))
}

fn _secret(kind: &'static str) -> AfterRule {
    a(move |f, _, _, _, _| {
        let pool: Vec<Card> = f.draw.iter().filter(|d| d.r#type() == kind).cloned().collect();
        _pick(f, "Choose a card to put into your hand.", Pile::Draw, Some(pool), 1, None);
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

pub(crate) fn _havoc(f: &mut Fight, foe: Option<usize>) {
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

fn _recursion(f: &mut Fight) {
    if let Some(kind) = f.orbs.first().map(|o| o.kind.clone()) {
        f.evoke(1, false);
        f.channel(&kind);
    }
}

fn _fission(f: &mut Fight, c: &Card) {
    let n = f.orbs.len() as i64;
    while !f.orbs.is_empty() {
        if c.up {
            f.evoke(1, false);
        } else {
            f.orbs.remove(0);
        }
    }
    f.energy += n;
    f.draw_cards(n);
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

pub(crate) fn DAMAGE() -> HashMap<String, DamageRule> {
    let rows: Vec<(&str, DamageRule)> = vec![
        ("BODY_SLAM", d(|f, _c| f.block)),
        (
            "PERFECTED_STRIKE",
            d(|f, c| {
                let strikes = f.hand.iter().chain(&f.draw).chain(&f.discard).chain(&f.exhausted).filter(|x| x.d.name.contains("Strike")).count() as i64;
                6 + (if c.up { 3 } else { 2 }) * (strikes + 1)
            }),
        ),
        ("HEAVY_BLADE", d(|f, c| 14 + ((if c.up { 5 } else { 3 }) - 1) * f.strength())),
        ("MIND_BLAST", d(|f, _c| f.draw.len() as i64)),
        ("BOWLING_BASH", d(|_f, c| if c.up { 10 } else { 7 })),
        ("FLECHETTES", d(|_f, c| if c.up { 6 } else { 4 })),
        ("FINISHER", d(|_f, c| if c.up { 8 } else { 6 })),
        ("BARRAGE", d(|_f, c| if c.up { 7 } else { 5 })),
        ("BRILLIANCE", d(|f, c| (if c.up { 16 } else { 12 }) + f.pw.val("MANTRA_GAINED"))),
        ("BLIZZARD", d(|f, c| (if c.up { 3 } else { 2 }) * f.pw.val("FROST_CHANNELED"))),
        ("THUNDER_STRIKE", d(|_f, c| if c.up { 9 } else { 7 })),
        ("EXPUNGER", d(|_f, c| if c.up { 15 } else { 9 })),
        ("RAMPAGE", d(|_f, c| 8 + c.bonus)),
        ("CLAW", d(|f, c| (if c.up { 5 } else { 3 }) + f.pw.val("CLAW_BONUS"))),
        ("GLASS_KNIFE", d(|_f, c| (if c.up { 12 } else { 8 }) + c.bonus)),
        ("WINDMILL_STRIKE", d(|_f, c| (if c.up { 10 } else { 7 }) + c.bonus)),
    ];
    rows.into_iter().map(|(k, r)| (k.to_string(), r)).collect()
}

pub(crate) fn PRE() -> HashMap<String, PreRule> {
    let rows: Vec<(&str, PreRule)> = vec![
        (
            "DROPKICK",
            _if(
                |f, _c, foe| foe.is_some_and(|i| f.foes[i].powers.on("VULNERABLE")),
                |i| {
                    i.energy_gain = 0;
                    i.draw = 0;
                },
            ),
        ),
        (
            "HEEL_HOOK",
            _if(
                |f, _c, foe| foe.is_some_and(|i| f.foes[i].powers.on("WEAK")),
                |i| {
                    i.energy_gain = 0;
                    i.draw = 0;
                },
            ),
        ),
        ("SPOT_WEAKNESS", _if(_attacking, |i| i.strength = 0)),
        ("GO_FOR_THE_EYES", _if(_attacking, |i| i.weak = 0)),
        ("FEAR_NO_EVIL", _if(_attacking, |i| i.stance = String::new())),
        ("FOLLOW_UP", _if(|f, _c, _foe| f.last_type == "Attack", |i| i.energy_gain = 0)),
        ("SANCTITY", _if(|f, _c, _foe| f.last_type == "Skill", |i| i.draw = 0)),
        ("CRUSH_JOINTS", _if(|f, _c, _foe| f.last_type == "Skill", |i| i.vulnerable = 0)),
        ("SASH_WHIP", _if(|f, _c, _foe| f.last_type == "Attack", |i| i.weak = 0)),
        ("FTL", _if(|f, c, _foe| (f.turn_cards.len() as i64 - 1) < if c.up { 4 } else { 3 }, |i| i.draw = 0)),
        ("SNEAKY_STRIKE", _if(|f, _c, _foe| f.pw.on("DISCARDED_TURN"), |i| i.energy_gain = 0)),
        ("EVISCERATE", pre(|_f, _c, _foe, i| replace(&i, |i| i.hits = 3))),
        (
            "FIEND_FIRE",
            pre(|f, _c, _foe, i| {
                let hand = hand_uids(f, |_| true);
                let n = _exhaust(f, hand);
                replace(&i, |i| i.hits = n)
            }),
        ),
        (
            "BURNING_PACT",
            pre(|f, _c, _foe, i| {
                _exhaust_pick(f, 1, "Choose 1 card(s) to Exhaust.");
                Some(i)
            }),
        ),
        ("SECOND_WIND", pre(|_f, _c, _foe, i| replace(&i, |i| i.block = 0))),
        (
            "COMPILE_DRIVER",
            pre(|f, _c, _foe, i| {
                let kinds: HashSet<&str> = f.orbs.iter().map(|o| o.kind.as_str()).collect();
                let n = kinds.len() as i64;
                replace(&i, |i| i.draw = n)
            }),
        ),
        ("FINISHER", pre(|f, _c, _foe, i| replace(&i, |i| i.hits = f.attacks_turn.max(0)))),
        ("FLECHETTES", pre(|f, _c, _foe, i| replace(&i, |i| i.hits = f.hand.iter().filter(|h| h.r#type() == "Skill").count() as i64))),
        ("BARRAGE", pre(|f, _c, _foe, i| replace(&i, |i| i.hits = f.orbs.len() as i64))),
        ("BOWLING_BASH", pre(|f, _c, _foe, i| replace(&i, |i| i.hits = f.alive().len() as i64))),
        (
            "THUNDER_STRIKE",
            pre(|f, _c, _foe, i| {
                replace(&i, |i| {
                    i.hits = f.pw.val("LIGHTNING_CHANNELED");
                    i.random_target = true;
                })
            }),
        ),
        ("EXPUNGER", pre(|f, _c, _foe, i| replace(&i, |i| i.hits = f.pw.get("EXPUNGER_X").copied().unwrap_or(1).max(1)))),
        (
            "MELTER",
            pre(|f, _c, foe, i| {
                if let Some(foe) = foe {
                    f.foes[foe].block = 0;
                }
                Some(i)
            }),
        ),
        ("AUTO_SHIELDS", pre(|_f, _c, _foe, i| replace(&i, |i| i.block = 0))),
        ("BLIZZARD", pre(|_f, _c, _foe, i| replace(&i, |i| i.aoe = true))),
    ];
    rows.into_iter().map(|(k, r)| (k.to_string(), r)).collect()
}

pub(crate) fn POWER() -> HashMap<String, PowerRule> {
    let mut out: HashMap<String, PowerRule> = HashMap::new();
    for (k, base, up) in [
        ("DEMON_FORM", 2, 3),
        ("METALLICIZE", 3, 4),
        ("BARRICADE", 1, 1),
        ("FEEL_NO_PAIN", 3, 4),
        ("DARK_EMBRACE", 1, 1),
        ("CORRUPTION", 1, 1),
        ("JUGGERNAUT", 5, 7),
        ("EVOLVE", 1, 2),
        ("FIRE_BREATHING", 6, 10),
        ("RUPTURE", 1, 2),
        ("BRUTALITY", 1, 1),
        ("NOXIOUS_FUMES", 2, 3),
        ("AFTER_IMAGE", 1, 1),
        ("A_THOUSAND_CUTS", 1, 2),
        ("ACCURACY", 4, 6),
        ("INFINITE_BLADES", 1, 1),
        ("ENVENOM", 1, 1),
        ("TOOLS_OF_THE_TRADE", 1, 1),
        ("WELL_LAID_PLANS", 1, 2),
        ("LOOP", 1, 2),
        ("STORM", 1, 1),
        ("STATIC_DISCHARGE", 1, 2),
        ("HEATSINKS", 1, 2),
        ("HELLO_WORLD", 1, 1),
        ("CREATIVE_AI", 1, 1),
        ("MACHINE_LEARNING", 1, 1),
        ("BUFFER", 1, 2),
        ("ECHO_FORM", 1, 1),
        ("SELF_REPAIR", 7, 10),
        ("MENTAL_FORTRESS", 4, 6),
        ("RUSHDOWN", 2, 2),
        ("LIKE_WATER", 5, 7),
        ("NIRVANA", 3, 4),
        ("DEVOTION", 2, 3),
        ("DEVA_FORM", 1, 1),
        ("BATTLE_HYMN", 1, 1),
        ("STUDY", 1, 1),
        ("FORESIGHT", 3, 4),
        ("ESTABLISHMENT", 1, 1),
        ("MASTER_REALITY", 1, 1),
        ("OMEGA", 50, 60),
        ("PANACHE", 10, 14),
        ("SADISTIC_NATURE", 5, 7),
        ("MAYHEM", 1, 1),
        ("MAGNETISM", 1, 1),
    ] {
        out.insert(k.to_string(), _gain_power(&[(k, base, up)]));
    }
    let rows: Vec<(&str, PowerRule)> = vec![
        ("CALTROPS", _gain_power(&[("THORNS", 3, 5)])),
        ("DEFRAGMENT", _gain_power(&[("FOCUS", 1, 2)])),
        ("COMBUST", _gain_power(&[("COMBUST", 5, 7), ("COMBUST_HP", 1, 1)])),
        ("BERSERK", _gain_power(&[("VULNERABLE", 2, 1), ("BERSERK", 1, 1)])),
        ("WRAITH_FORM", _gain_power(&[("INTANGIBLE", 2, 3), ("WRAITH_FORM", 1, 1)])),
        ("BIASED_COGNITION", _gain_power(&[("FOCUS", 4, 5), ("BIASED_COGNITION", 1, 1)])),
        ("CAPACITOR", p(|f, c| f.orb_slots += if c.up { 3 } else { 2 })),
        (
            "ELECTRODYNAMICS",
            p(|f, c| {
                f.pw.put("ELECTRODYNAMICS", 1);
                for _ in 0..(if c.up { 3 } else { 2 }) {
                    f.channel("LIGHTNING");
                }
            }),
        ),
    ];
    out.extend(rows.into_iter().map(|(k, r)| (k.to_string(), r)));
    out
}

pub(crate) fn PLAYABLE() -> HashMap<String, PlayableRule> {
    let rows: Vec<(&str, PlayableRule)> = vec![
        ("CLASH", Rc::new(|f: &Fight, c: &Card| f.hand.iter().filter(|h| h.uid != c.uid).all(|h| h.r#type() == "Attack"))),
        ("GRAND_FINALE", Rc::new(|f: &Fight, _c: &Card| f.draw.is_empty())),
        ("SIGNATURE_MOVE", Rc::new(|f: &Fight, c: &Card| !f.hand.iter().any(|h| h.uid != c.uid && h.r#type() == "Attack"))),
        ("SECRET_TECHNIQUE", Rc::new(|f: &Fight, _c: &Card| f.draw.iter().any(|d| d.r#type() == "Skill"))),
        ("SECRET_WEAPON", Rc::new(|f: &Fight, _c: &Card| f.draw.iter().any(|d| d.r#type() == "Attack"))),
    ];
    rows.into_iter().map(|(k, r)| (k.to_string(), r)).collect()
}

pub(crate) fn DRAWN() -> HashMap<String, HandRule> {
    let rows: Vec<(&str, HandRule)> = vec![
        (
            "ENDLESS_AGONY",
            Rc::new(|f: &mut Fight, uid: u64| {
                if let Some(twin) = f.card(uid).map(|c| c.copy()) {
                    f.add_card(twin, "hand");
                }
            }),
        ),
        (
            "DEUS_EX_MACHINA",
            Rc::new(|f: &mut Fight, uid: u64| {
                if let Some(c) = f.take_from(Pile::Hand, uid) {
                    let up = c.up;
                    f.exhaust(c);
                    f.add_new("MIRACLE", if up { 3 } else { 2 }, "hand", false);
                }
            }),
        ),
    ];
    rows.into_iter().map(|(k, r)| (k.to_string(), r)).collect()
}

pub(crate) fn RETAINED() -> HashMap<String, HandRule> {
    fn with(f: &mut Fight, uid: u64, change: impl FnOnce(&mut Card)) {
        if let Some(c) = f.card_mut(uid) {
            change(c);
        }
    }
    let rows: Vec<(&str, HandRule)> = vec![
        ("WINDMILL_STRIKE", Rc::new(|f: &mut Fight, uid: u64| with(f, uid, |c| c.bonus += if c.up { 5 } else { 4 }))),
        ("PERSEVERANCE", Rc::new(|f: &mut Fight, uid: u64| with(f, uid, |c| c.bonus += if c.up { 3 } else { 2 }))),
        ("SANDS_OF_TIME", Rc::new(|f: &mut Fight, uid: u64| with(f, uid, |c| c.cost_fight = Some((c.cost() - 1).max(0))))),
    ];
    rows.into_iter().map(|(k, r)| (k.to_string(), r)).collect()
}

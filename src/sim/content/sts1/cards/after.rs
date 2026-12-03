//! `AFTER[key](fight, card, foe, x, dealt)`: the rest of what a first-game card does, once its damage, Block and the rest
//! the parser reads are in.

use std::collections::HashMap;

use super::{_all_for_one, _discard, _exhaust, _exhaust_pick, _feed, _fission, _gain, _havoc, _pick, _random_card, _recursion, _scry, _second_wind, _secret, _to_hand, _to_top, a, hand_uids};
use crate::sim::cards::Card;
use crate::sim::content::AfterRule;
use crate::sim::effects::{self as fx, add, Powers};
use crate::sim::engine::Pile;

/// card key -> what the card does after its parsed effects.
pub(crate) fn AFTER() -> HashMap<String, AfterRule> {
    let discard_one = || {
        a(|f, _, _, _, _| {
            fx::discard_from_hand(f, 1);
        })
    };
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
        ("HEADBUTT", a(|f, _, _, _, _| _pick(f, "Choose a card to put on top of your draw pile.", Pile::Discard, None, 1, Some(|f, card| f.draw.push(card))))),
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
        ("WARCRY", a(|f, _, _, _, _| _to_top(f, false))),
        ("WILD_STRIKE", _to_hand("WOUND", 1, "draw")),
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
        ("ENTRENCH", a(|f, _, _, _, _| f.gain_block(f.block))),
        (
            "FLAME_BARRIER",
            a(|f, c, _, _, _| {
                add(&mut f.temp, "FLAME_BARRIER", if c.up { 6 } else { 4 });
            }),
        ),
        ("INFERNAL_BLADE", _random_card("Attack")),
        ("POWER_THROUGH", _to_hand("WOUND", 2, "hand")),
        ("RAGE", _gain(&[("RAGE", 3, 5)])),
        ("RAMPAGE", a(|_f, c, _, _, _| c.bonus += if c.up { 8 } else { 5 })),
        ("RECKLESS_CHARGE", _to_hand("DAZED", 1, "draw")),
        ("SECOND_WIND", a(|f, c, _, _, _| _second_wind(f, c))),
        (
            "SEVER_SOUL",
            a(|f, _, _, _, _| {
                let cards = hand_uids(f, |h| h.r#type() != "Attack");
                _exhaust(f, cards);
            }),
        ),
        ("DOUBLE_TAP", a(|f, c, _, _, _| f.double_next += if c.up { 2 } else { 1 })),
        (
            "EXHUME",
            a(|f, _, _, _, _| {
                let pool: Vec<Card> = f.exhausted.iter().filter(|e| e.key() != "EXHUME").cloned().collect();
                _pick(f, "Choose a card to return to your hand.", Pile::Exhausted, Some(pool), 1, None);
            }),
        ),
        ("FEED", a(|f, c, foe, _, _| _feed(f, c, foe))),
        ("IMMOLATE", _to_hand("BURN", 1, "discard")),
        (
            "LIMIT_BREAK",
            a(|f, _, _, _, _| {
                let n = f.pw.val("STRENGTH") * 2;
                f.pw.put("STRENGTH", n);
            }),
        ),
        ("REAPER", a(|f, _c, _foe, _x, dealt| f.heal(dealt))),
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
            "CONCENTRATE",
            a(|f, c, _, _, _| {
                fx::discard_from_hand(f, if c.up { 2 } else { 3 });
            }),
        ),
        (
            "BANE",
            a(|f, c, foe, _, _| {
                if let Some(foe) = foe {
                    if f.foes[foe].alive() && f.foes[foe].powers.on("POISON") {
                        let n = f.attack_value(if c.up { 10 } else { 7 }, Some(foe), false, false);
                        f.hurt(foe, n, true);
                    }
                }
            }),
        ),
        (
            "ALL_OUT_ATTACK",
            a(|f, _, _, _, _| {
                if !f.hand.is_empty() {
                    let uid = f.run.rng.choice(&f.hand).uid;
                    _discard(f, vec![uid]);
                }
            }),
        ),
        ("BLUR", _gain(&[("BLUR", 1, 1)])),
        (
            "CALCULATED_GAMBLE",
            a(|f, _, _, _, _| {
                let hand = hand_uids(f, |_| true);
                let n = _discard(f, hand);
                f.draw_cards(n);
            }),
        ),
        (
            "CATALYST",
            a(|f, c, foe, _, _| {
                if let Some(foe) = foe {
                    if f.foes[foe].powers.on("POISON") {
                        f.foes[foe].powers["POISON"] *= if c.up { 3 } else { 2 };
                    }
                }
            }),
        ),
        (
            "CHOKE",
            a(|f, c, foe, _, _| {
                if let Some(foe) = foe {
                    f.foes[foe].mem.add("choke", if c.up { 5 } else { 3 });
                }
            }),
        ),
        ("DISTRACTION", _random_card("Skill")),
        ("EXPERTISE", a(|f, c, _, _, _| f.draw_cards(((if c.up { 7 } else { 6 }) - f.hand.len() as i64).max(0)))),
        ("SETUP", a(|f, _, _, _, _| _to_top(f, true))),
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
            "CORPSE_EXPLOSION",
            a(|f, _c, foe, _, _| {
                if let Some(foe) = foe {
                    f.foes[foe].mem.set_flag("corpse", true);
                }
            }),
        ),
        (
            "DOPPELGANGER",
            a(|f, _c, _foe, x, _dealt| {
                add(&mut f.pw, "DRAW_CARDS_NEXT_TURN", x);
                add(&mut f.pw, "ENERGY_NEXT_TURN", x);
            }),
        ),
        ("GLASS_KNIFE", a(|_f, c, _, _, _| c.bonus -= 2)),
        ("PHANTASMAL_KILLER", _gain(&[("DOUBLE_DAMAGE_NEXT", 1, 1)])),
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
            "ALCHEMIZE",
            a(|f, _, _, _, _| {
                let p = (f.game.random_potion)(&mut f.run);
                f.run.add_potion(p);
            }),
        ),
        ("CLAW", _gain(&[("CLAW_BONUS", 2, 2)])),
        ("RECURSION", a(|f, _, _, _, _| _recursion(f))),
        (
            "STACK",
            a(|f, c, _, _, _| {
                let b = f.block_value(f.discard.len() as i64 + if c.up { 3 } else { 0 });
                f.gain_block(b);
            }),
        ),
        ("STEAM_BARRIER", a(|_f, c, _, _, _| c.bonus -= 1)),
        ("STREAMLINE", a(|_f, c, _, _, _| c.cost_fight = Some((c.cost() - 1).max(0)))),
        ("TURBO", _to_hand("VOID", 1, "discard")),
        (
            "AUTO_SHIELDS",
            a(|f, c, _, _, _| {
                if f.block == 0 {
                    let b = f.block_value(if c.up { 15 } else { 11 });
                    f.gain_block(b);
                }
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
        (
            "CHILL",
            a(|f, _, _, _, _| {
                for _ in f.alive() {
                    f.channel("FROST");
                }
            }),
        ),
        (
            "CONSUME",
            a(|f, c, _, _, _| {
                add(&mut f.pw, "FOCUS", if c.up { 3 } else { 2 });
                f.orb_slots = (f.orb_slots - 1).max(0);
                f.orbs.truncate(f.orb_slots as usize);
            }),
        ),
        ("DOUBLE_ENERGY", a(|f, _, _, _, _| f.energy *= 2)),
        (
            "EQUILIBRIUM",
            a(|f, _, _, _, _| {
                // (kept by the end of turn)
                for h in f.hand.iter_mut() {
                    h.retained = -1;
                }
                f.pw.put("KEEP_HAND", 1);
            }),
        ),
        ("GENETIC_ALGORITHM", a(|_f, c, _, _, _| c.bonus += if c.up { 3 } else { 2 })),
        ("OVERCLOCK", _to_hand("BURN", 1, "discard")),
        (
            "RECYCLE",
            a(|f, _, _, _, _| {
                for picked in f.hand_pick("Choose a card to Exhaust.", 1, None) {
                    if let Some(k) = f.take_from(Pile::Hand, picked.uid) {
                        f.energy += k.cost().max(0);
                        f.exhaust(k);
                    }
                }
            }),
        ),
        ("REPROGRAM", _gain(&[("FOCUS", -1, -2)])), // (its Strength and Dexterity are the parse's: until 2026-11-26 counted twice)
        (
            "SUNDER",
            a(|f, _c, foe, _, _| {
                if foe.is_some_and(|foe| !f.foes[foe].alive()) {
                    f.energy += 3;
                }
            }),
        ),
        ("WHITE_NOISE", _random_card("Power")),
        ("ALL_FOR_ONE", a(|f, _, _, _, _| _all_for_one(f))),
        ("AMPLIFY", _gain(&[("AMPLIFY", 1, 2)])),
        ("CORE_SURGE", _gain(&[("ARTIFACT", 1, 1)])),
        ("FISSION", a(|f, c, _, _, _| _fission(f, c))),
        ("HYPERBEAM", _gain(&[("FOCUS", -3, -3)])),
        ("MULTI_CAST", a(|f, _c, _foe, x, _dealt| f.evoke(x, false))),
        (
            "RAINBOW",
            a(|f, _, _, _, _| {
                f.channel("FROST");
                f.channel("DARK");
            }),
        ),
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
        ("HOLOGRAM", a(|f, _, _, _, _| _pick(f, "Choose a card to return to your hand.", Pile::Discard, None, 1, None))),
        ("PROSTRATE", a(|f, c, _, _, _| f.gain_mantra(if c.up { 3 } else { 2 }))),
        ("WORSHIP", a(|f, _, _, _, _| f.gain_mantra(5))),
        (
            "PRAY",
            a(|f, c, _, _, _| {
                f.gain_mantra(if c.up { 4 } else { 3 });
                f.add_new("INSIGHT", 1, "draw", false);
            }),
        ),
        ("INNER_PEACE", a(|f, c, _, _, _| if f.stance == "CALM" { f.draw_cards(if c.up { 4 } else { 3 }) } else { f.enter("CALM") })),
        ("INDIGNATION", a(|f, c, _, _, _| if f.stance == "WRATH" { fx::debuff_all(f, "VULNERABLE", if c.up { 5 } else { 3 }) } else { f.enter("WRATH") })),
        (
            "HALT",
            a(|f, c, _, _, _| {
                if f.stance == "WRATH" {
                    let b = f.block_value(if c.up { 14 } else { 9 });
                    f.gain_block(b);
                }
            }),
        ),
        ("THIRD_EYE", _scry(3, 5)),
        ("JUST_LUCKY", _scry(1, 2)),
        ("CUT_THROUGH_FATE", _scry(2, 3)),
        (
            "MEDITATE",
            a(|f, c, _, _, _| {
                _pick(f, "Choose a card to return to your hand.", Pile::Discard, None, if c.up { 2 } else { 1 }, None);
                f.enter("CALM");
                f.pw.put("TURN_OVER", 1);
            }),
        ),
        (
            "SPIRIT_SHIELD",
            a(|f, c, _, _, _| {
                let b = f.block_value((if c.up { 4 } else { 3 }) * f.hand.len() as i64);
                f.gain_block(b);
            }),
        ),
        (
            "CONJURE_BLADE",
            a(|f, c, _foe, x, _dealt| {
                f.pw.put("EXPUNGER_X", x + if c.up { 1 } else { 0 });
                f.add_new("EXPUNGER", 1, "draw", false);
            }),
        ),
        ("DECEIVE_REALITY", _to_hand("SAFETY", 1, "hand")),
        ("EVALUATE", _to_hand("INSIGHT", 1, "draw")),
        ("CARVE_REALITY", _to_hand("SMITE", 1, "hand")),
        ("REACH_HEAVEN", _to_hand("THROUGH_VIOLENCE", 1, "draw")),
        ("ALPHA", _to_hand("BETA", 1, "draw")),
        ("BETA", _to_hand("OMEGA", 1, "draw")),
        ("WALLOP", a(|f, _c, _foe, _x, dealt| f.gain_block(dealt))),
        (
            "JUDGMENT",
            a(|f, c, foe, _, _| {
                if let Some(foe) = foe {
                    if f.foes[foe].alive() && f.foes[foe].hp <= if c.up { 40 } else { 30 } {
                        f.kill(foe);
                    }
                }
            }),
        ),
        (
            "PRESSURE_POINTS",
            a(|f, c, foe, _, _| {
                if let Some(foe) = foe {
                    add(&mut f.foes[foe].powers, "MARK", if c.up { 11 } else { 8 });
                }
                for v in f.alive() {
                    if f.foes[v].powers.on("MARK") {
                        let n = f.foes[v].powers["MARK"];
                        f.hurt(v, n, false);
                    }
                }
            }),
        ),
        (
            "TALK_TO_THE_HAND",
            a(|f, c, foe, _, _| {
                if let Some(foe) = foe {
                    f.foes[foe].mem.add("block_return", if c.up { 3 } else { 2 });
                }
            }),
        ),
        ("WAVE_OF_THE_HAND", _gain(&[("WAVE_OF_THE_HAND", 1, 2)])),
        ("SWIVEL", a(|f, _, _, _, _| f.free_attack = true)),
        (
            "SIMMERING_FURY",
            a(|f, c, _, _, _| {
                f.pw.put("SIMMERING", 1);
                add(&mut f.pw, "DRAW_CARDS_NEXT_TURN", if c.up { 3 } else { 2 });
            }),
        ),
        ("WREATH_OF_FLAME", _gain(&[("VIGOR", 5, 8)])),
        ("WISH", _gain(&[("STRENGTH", 3, 4)])),
        (
            "VAULT",
            a(|f, _, _, _, _| {
                f.pw.put("EXTRA_TURN", 1);
                f.pw.put("TURN_OVER", 1);
            }),
        ),
        ("SCRAWL", a(|f, _, _, _, _| f.draw_cards(10 - f.hand.len() as i64))),
        ("BLASPHEMY", a(|f, _, _, _, _| f.pw.put("BLASPHEMY_DUE", 1))),
        ("CONCLUDE", a(|f, _, _, _, _| f.pw.put("TURN_OVER", 1))),
        (
            "APOTHEOSIS",
            a(|f, _, _, _, _| {
                for h in f.hand.iter_mut().chain(&mut f.draw).chain(&mut f.discard) {
                    h.up = true;
                }
            }),
        ),
        ("PANIC_BUTTON", a(|f, _, _, _, _| f.pw.put("NO_BLOCK", 2))),
        (
            "ENLIGHTENMENT",
            a(|f, _, _, _, _| {
                for h in f.hand.iter_mut() {
                    if h.cost() > 1 {
                        h.cost_turn = Some(1);
                    }
                }
            }),
        ),
        (
            "DEEP_BREATH",
            a(|f, c, _, _, _| {
                let discard = std::mem::take(&mut f.discard);
                f.draw.extend(discard);
                f.run.rng.shuffle(&mut f.draw);
                f.draw_cards(if c.up { 2 } else { 1 });
            }),
        ),
        ("SECRET_TECHNIQUE", _secret("Skill")),
        ("SECRET_WEAPON", _secret("Attack")),
        (
            "MADNESS",
            a(|f, _, _, _, _| {
                let pool = hand_uids(f, |h| h.cost() > 0);
                if !pool.is_empty() {
                    let uid = *f.run.rng.choice(&pool);
                    if let Some(h) = f.card_mut(uid) {
                        h.cost_fight = Some(0);
                    }
                }
            }),
        ),
        ("THINKING_AHEAD", a(|f, _, _, _, _| _to_top(f, false))),
        ("JACK_OF_ALL_TRADES", _random_card("Skill")),
        ("DISCOVERY", _random_card("Attack")),
        ("FOREIGN_INFLUENCE", _random_card("Attack")),
        ("PURITY", a(|f, _, _, _, _| _exhaust_pick(f, 3, "Choose up to 3 card(s) to Exhaust."))),
    ];
    rows.into_iter().map(|(k, r)| (k.to_string(), r)).collect()
}

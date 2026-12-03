//! What happens as a fight starts and as each turn starts and ends: relics, powers, orbs, statuses in the hand.

use crate::base;
use crate::sim::effects::{add, by_text, debuff_all, debuff_me, discard_from_hand, foe_hook, scry, Powers};
use crate::sim::engine::{Fight, Orb};

/// The fight starts: the game's rule, the relics', then each enemy's own.
pub fn fight_start(f: &mut Fight) {
    (f.game.START)(f);
    for rid in f.run.relics.clone() {
        RELIC_START(f, &rid);
    }
    let mut i = 0;
    while i < f.foes.len() {
        foe_hook(f, i, "start", 0, false);
        i += 1;
    }
}

/// `RELIC_START[rid](f)`, for the relics that have a rule.
fn RELIC_START(f: &mut Fight, rid: &str) {
    match rid {
        "ANCHOR" => f.gain_block(10),
        "SONG_BOW" => {
            add(&mut f.pw, "AIM", 6);
        }
        "BLOOD_VIAL" => f.heal(2),
        "MUTAGENIC_STRENGTH" => {
            add(&mut f.temp, "STRENGTH", 3);
        }
        "BAG_OF_MARBLES" => debuff_all(f, "VULNERABLE", 1),
        "RED_MASK" => debuff_all(f, "WEAK", 1),
        "TWISTED_FUNNEL" => debuff_all(f, "POISON", 4),
        "PHILOSOPHER_S_STONE" => {
            for x in f.alive() {
                add(&mut f.foes[x].powers, "STRENGTH", 1);
            }
        }
        "MARK_OF_PAIN" => f.add_new("WOUND", 2, "draw", false),
        "PRESERVED_INSECT" => {
            if f.kind == "elite" {
                for x in f.alive() {
                    f.foes[x].hp = base::trunc(f.foes[x].hp as f64 * 0.75);
                }
            }
        }
        "NUCLEAR_BATTERY" => f.channel("PLASMA"),
        "SYMBIOTIC_VIRUS" => f.channel("DARK"),
        "GIRYA" => {
            let n = f.run.counters.val("GIRYA");
            add(&mut f.pw, "STRENGTH", n);
        }
        _ => {
            let (k, n) = match rid {
                "VAJRA" => ("STRENGTH", 1),
                "ODDLY_SMOOTH_STONE" => ("DEXTERITY", 1),
                "BRONZE_SCALES" => ("THORNS", 3),
                "AKABEKO" => ("VIGOR", 8),
                "THREAD_AND_NEEDLE" => ("PLATING", 4),
                "CLOCKWORK_SOUVENIR" => ("ARTIFACT", 1),
                "FOSSILIZED_HELIX" => ("BUFFER", 1),
                "DATA_DISK" => ("FOCUS", 1),
                _ => return,
            };
            add(&mut f.pw, k, n);
        }
    }
}

/// Cards drawn this turn beyond five, from relics and Machine Learning.
pub fn extra_draw(f: &Fight) -> i64 {
    let (run, mut n) = (&f.run, 0);
    if f.round == 1 {
        n += 2 * run.has("RING_OF_THE_SNAKE") as i64 + 2 * run.has("BAG_OF_PREPARATION") as i64;
    }
    n += 2 * run.has("SNECKO_EYE") as i64 + run.has("RING_OF_THE_SERPENT") as i64 + f.pw.val("MACHINE_LEARNING");
    n
}

/// Our turn starts (after the energy, before the draw): the relics and powers that act then.
pub fn turn_start(f: &mut Fight) {
    if f.pw.on("NEXT_BLOCK") {
        let n = f.pw.shift_remove("NEXT_BLOCK").unwrap_or(0);
        f.gain_block(n);
    }
    if f.round == 1 {
        f.energy += f.run.has("LANTERN") as i64;
        if f.run.has("PANTOGRAPH") && f.kind == "boss" {
            f.heal(25);
        }
    }
    if f.round == 2 && f.run.has("HORN_CLEAT") {
        f.gain_block(14);
    }
    if f.round == 3 && f.run.has("CAPTAIN_S_WHEEL") {
        f.gain_block(18);
    }
    if f.run.has("HAPPY_FLOWER") && add(&mut f.run.counters, "HAPPY_FLOWER", 1) % 3 == 0 {
        f.energy += 1;
    }
    if f.run.has("MERCURY_HOURGLASS") {
        f.hurt_all(3);
    }
    if f.run.has("INCENSE_BURNER") && add(&mut f.run.counters, "INCENSE_BURNER", 1) % 6 == 0 {
        add(&mut f.pw, "INTANGIBLE", 1);
    }
    f.energy += f.orbs.iter().filter(|o| o.kind == "PLASMA").count() as i64;
    if f.pw.on("DEMON_FORM") && !by_text(f, "DEMON_FORM") {
        let n = f.pw["DEMON_FORM"];
        add(&mut f.pw, "STRENGTH", n);
    }
    if f.pw.on("NOXIOUS_FUMES") && !by_text(f, "NOXIOUS_FUMES") {
        debuff_all(f, "POISON", f.pw["NOXIOUS_FUMES"]);
    }
    if f.pw.on("BRUTALITY") {
        f.lose_hp(f.pw["BRUTALITY"], false);
        f.draw_cards(f.pw["BRUTALITY"]);
    }
    if f.pw.on("BERSERK") {
        f.energy += f.pw["BERSERK"];
    }
    if f.pw.on("INFINITE_BLADES") && !by_text(f, "INFINITE_BLADES") {
        f.add_new("SHIV", f.pw["INFINITE_BLADES"], "hand", false);
    }
    if f.pw.on("WRAITH_FORM") {
        let n = f.pw["WRAITH_FORM"];
        add(&mut f.pw, "DEXTERITY", -n);
    }
    if f.pw.on("BIASED_COGNITION") {
        let n = f.pw["BIASED_COGNITION"];
        add(&mut f.pw, "FOCUS", -n);
    }
    if f.pw.on("LOOP") && !f.orbs.is_empty() {
        for _ in 0..f.pw["LOOP"] {
            let Some(o) = f.orbs.first().cloned() else { break };
            passive(f, &o);
        }
    }
    if f.pw.on("DEVOTION") {
        f.gain_mantra(f.pw["DEVOTION"]);
    }
    if f.pw.on("DEVA_FORM") {
        let n = f.pw["DEVA_FORM"];
        f.energy += add(&mut f.pw, "DEVA_ENERGY", n);
    }
    if f.pw.on("BATTLE_HYMN") {
        f.add_new("SMITE", f.pw["BATTLE_HYMN"], "hand", false);
    }
    if f.pw.shift_remove("SIMMERING").unwrap_or(0) != 0 {
        f.enter("WRATH");
    }
    if f.pw.on("BLASPHEMY_DUE") {
        f.lose_hp(f.run.hp, false);
    }
    (f.game.TURN_START)(f);
}

/// After our draw: Tools of the Trade, Foresight, and the powers that make cards each turn.
pub fn after_draw(f: &mut Fight) {
    if f.pw.on("TOOLS_OF_THE_TRADE") && !by_text(f, "TOOLS_OF_THE_TRADE") {
        f.draw_cards(f.pw["TOOLS_OF_THE_TRADE"]);
        discard_from_hand(f, f.pw["TOOLS_OF_THE_TRADE"]);
    }
    if f.pw.on("FORESIGHT") {
        scry(f, f.pw["FORESIGHT"]);
    }
    if f.pw.on("CREATIVE_AI") || f.pw.on("HELLO_WORLD") || f.pw.on("MAYHEM") {
        (f.game.TURN_CARDS)(f);
    }
}

/// An orb's passive (`o`: the orb as it was; a Dark orb still among ours grows).
fn passive(f: &mut Fight, o: &Orb) {
    if o.kind == "DARK" {
        let live = f.orbs.iter().find(|x| x.uid == o.uid).cloned().unwrap_or_else(|| o.clone());
        let n = f.orb_passive(&live);
        if let Some(x) = f.orbs.iter_mut().find(|x| x.uid == o.uid) {
            x.dark += n;
        }
    } else if o.kind != "PLASMA" {
        let n = f.orb_passive(o);
        f.orb_effect(o, n, false);
    }
}

/// Our turn ends (before the discard): end-of-turn powers, the orbs' passives, relics, and the statuses and curses in the
/// hand.
pub fn turn_end(f: &mut Fight) {
    if f.pw.on("METALLICIZE") {
        f.gain_block(f.pw["METALLICIZE"]);
    }
    if f.pw.on("PLATING") {
        f.gain_block(f.pw["PLATING"]);
    }
    if f.pw.on("LIKE_WATER") && f.stance == "CALM" {
        f.gain_block(f.pw["LIKE_WATER"]);
    }
    if f.pw.on("COMBUST") {
        f.lose_hp(f.pw.get("COMBUST_HP").copied().unwrap_or(1), false);
        f.hurt_all(f.pw["COMBUST"]);
    }
    if f.pw.on("OMEGA") {
        f.hurt_all(f.pw["OMEGA"]);
    }
    if f.pw.on("STUDY") {
        f.add_new("INSIGHT", f.pw["STUDY"], "draw", false);
    }
    for o in f.orbs.clone() {
        if f.won {
            break;
        }
        passive(f, &o);
    }
    if f.run.has("FROZEN_CORE") && (f.orbs.len() as i64) < f.orb_slots {
        f.channel("FROST");
    }
    if f.run.has("ORICHALCUM") && f.block == 0 {
        f.gain_block(6);
    }
    if f.run.has("STONE_CALENDAR") && f.round == 7 {
        f.hurt_all(52);
    }
    if f.pw.on("CONSTRICT") {
        f.take(f.pw["CONSTRICT"], None, false);
    }
    for c in f.hand.clone() {
        match c.key() {
            "BURN" | "DECAY" => {
                f.take(if c.up && c.key() == "BURN" { 4 } else { 2 }, None, false);
            }
            "REGRET" => {
                f.lose_hp(f.hand.len() as i64, false);
            }
            "WITHER" => {
                // 3 damage a level (Slay the Spire 2's Aeonglass): "Wither+2" does 9
                let level: i64 = c.d.name.split_once('+').map(|(_, n)| n).and_then(|n| n.parse().ok()).unwrap_or(0);
                f.take(3 + 3 * level, None, false);
            }
            "DOUBT" => debuff_me(f, "WEAK", 1),
            "SHAME" => debuff_me(f, "FRAIL", 1),
            _ => {}
        }
    }
    if f.pw.on("WAVE_OF_THE_HAND") {
        f.pw.shift_remove("WAVE_OF_THE_HAND");
    }
    if f.pw.on("DOUBLE_DAMAGE_NEXT") {
        let n = f.pw.shift_remove("DOUBLE_DAMAGE_NEXT").unwrap_or(0);
        f.pw.put("DOUBLE_DAMAGE", n);
    } else if f.pw.on("DOUBLE_DAMAGE") {
        f.pw.shift_remove("DOUBLE_DAMAGE");
    }
    if f.pw.on("BLUR") {
        f.pw.put("KEEP_BLOCK", 1);
        f.pw["BLUR"] -= 1;
    }
    (f.game.TURN_END)(f);
}

/// An enemy's round ends: Ritual, Metallicize, Plating, Regen, Malleable back to its start, then its own "end" rule.
pub fn foe_round_end(f: &mut Fight, i: usize) {
    let foe = &mut f.foes[i];
    if foe.powers.on("RITUAL") {
        if foe.mem.truthy("ritual_ready") {
            let n = foe.powers["RITUAL"];
            add(&mut foe.powers, "STRENGTH", n);
        }
        foe.mem.set_flag("ritual_ready", true);
    }
    foe.block += foe.powers.val("METALLICIZE") + foe.powers.val("PLATING");
    if foe.powers.on("REGEN") {
        foe.hp = foe.max_hp.min(foe.hp + foe.powers["REGEN"]);
    }
    if foe.powers.on("MALLEABLE") {
        foe.powers["MALLEABLE"] = foe.mem.setdefault("malleable", foe.powers["MALLEABLE"]);
    }
    foe_hook(f, i, "end", 0, false);
}

//! What an enemy's move does: its blows, its Block, and each effect word of the move table (monsters.rs).

use crate::sim::effects::{add, debuff_me, foe_hook, move_damage, move_hits, Powers};
use crate::sim::engine::{Fight, Fx, Move};
use crate::sim::monsters;

/// The enemy at `i` makes move `m`: its blows on us, its Block, then each effect.
pub fn foe_acts(f: &mut Fight, i: usize, m: &Move) {
    if matches!(m.kind.as_str(), "Sleep" | "Stun" | "Unknown") && m.dmg == 0 {
        for fx in &m.fx {
            do_(f, i, fx);
        }
        return;
    }
    if m.dmg != 0 {
        let (base, hits) = (move_damage(f, i, m), move_hits(f, i, m));
        let hp0 = f.run.hp;
        for _ in 0..hits {
            if f.lost || !f.foes[i].alive() {
                break;
            }
            let lost = f.take(f.foe_hit(i, base), Some(i), true);
            if lost != 0 && f.pw.on("STATIC_DISCHARGE") {
                for _ in 0..f.pw["STATIC_DISCHARGE"] {
                    f.channel("LIGHTNING");
                }
            }
            if lost != 0 && (f.foes[i].mem.truthy("painful_stabs") || f.foes[i].powers.on("PAINFUL_STABS")) {
                f.add_new("WOUND", 1, "discard", false);
            }
            let foe = &mut f.foes[i];
            if lost != 0 && foe.powers.on("SUCK") {
                let n = foe.powers["SUCK"];
                add(&mut foe.powers, "STRENGTH", n);
            }
            if lost != 0 && foe.powers.on("PAPER_CUTS") {
                f.run.max_hp -= foe.powers["PAPER_CUTS"];
                f.run.hp = f.run.hp.min(f.run.max_hp);
            }
        }
        if f.foes[i].powers.on("IMBALANCED") && f.run.hp == hp0 {
            f.foes[i].mem.set_flag("off_balance", true);
        }
    }
    if m.block != 0 {
        f.foes[i].block += m.block;
    }
    for fx in &m.fx {
        if f.lost {
            return;
        }
        do_(f, i, fx);
    }
    foe_hook(f, i, "acted", 0, false);
}

/// One effect of an enemy's move (the original's `do`). An effect missing the name or function it needs does nothing, as a
/// missing number counts as 0 (`Fx::int`).
fn do_(f: &mut Fight, i: usize, fx: &Fx) {
    let word = fx.word.as_str();
    let n = fx.int(0);
    let alive = f.alive();
    match word {
        "str" => {
            add(&mut f.foes[i].powers, "STRENGTH", n);
        }
        "str_all" => {
            for x in alive {
                add(&mut f.foes[x].powers, "STRENGTH", n);
            }
        }
        "ritual" | "metallicize" | "plated" | "artifact" | "thorns" | "intangible" | "enrage" | "regen" | "curiosity" => {
            let power = if word == "plated" { "PLATING".to_string() } else { word.to_uppercase() };
            add(&mut f.foes[i].powers, &power, n);
        }
        "block_ally" => {
            let others: Vec<usize> = alive.into_iter().filter(|x| *x != i).collect();
            let pool = if others.is_empty() { vec![i] } else { others };
            let at = *f.run.rng.choice(&pool);
            f.foes[at].block += n;
        }
        "block_all" => {
            for x in alive {
                f.foes[x].block += n;
            }
        }
        "weak" | "vuln" | "frail" => {
            let power = match word {
                "weak" => "WEAK",
                "vuln" => "VULNERABLE",
                _ => "FRAIL",
            };
            if !f.pw.on(power) {
                f.fresh.insert(power.to_string());
            }
            debuff_me(f, power, n);
        }
        "status" => {
            let Some(key) = fx.str(0) else { return };
            let up = f.foes[i].mem.truthy("burn_up") && key == "BURN";
            f.add_new(key, fx.int(1), fx.str(2).unwrap_or("discard"), up);
        }
        "heal" => {
            let foe = &mut f.foes[i];
            foe.hp = foe.max_hp.min(foe.hp + n);
        }
        "heal_all" => {
            for x in alive {
                let x = &mut f.foes[x];
                x.hp = x.max_hp.min(x.hp + n);
            }
        }
        "summon" => {
            let Some(key) = fx.str(0) else { return };
            for _ in 0..(if fx.args.len() > 1 { fx.int(1) } else { 1 }) {
                if f.foes.iter().filter(|x| x.alive()).count() < 5 {
                    let new = (f.game.spawn)(key, f, true, None);
                    f.foes.push(new);
                    monsters::choose(f, f.foes.len() - 1);
                }
            }
        }
        "str_down" | "dex_down" | "focus_down" => {
            let power = match word {
                "str_down" => "STRENGTH",
                "dex_down" => "DEXTERITY",
                _ => "FOCUS",
            };
            add(&mut f.pw, power, -n);
        }
        "draw_down" => f.pw.put("DRAW_REDUCTION", n),
        "entangle" => f.pw.put("ENTANGLED", 1),
        "hex" => f.pw.put("HEX_DAZED", 1),
        "confuse" => f.pw.put("CONFUSED", 1),
        "constrict" => {
            add(&mut f.pw, "CONSTRICT", n);
        }
        "steal_gold" => {
            let took = f.run.gold.min(n);
            f.run.gold -= took;
            f.foes[i].mem.add("stolen", took);
        }
        "remove_debuffs" => {
            let foe = &mut f.foes[i];
            for k in ["WEAK", "VULNERABLE", "POISON"] {
                foe.powers.shift_remove(k);
            }
            if foe.powers.val("STRENGTH") < 0 {
                foe.powers["STRENGTH"] = 0;
            }
        }
        "die" => f.kill(i),
        "damage_all" => {
            // an explosion
            f.take(n, Some(i), false);
        }
        "call" => {
            if let Some(call) = fx.fun(0) {
                call(f, i);
            }
        }
        "power" => {
            if let Some(power) = fx.str(0) {
                add(&mut f.foes[i].powers, power, fx.int(1));
            }
        }
        "player_power" => {
            let Some(power) = fx.str(0) else { return };
            if !f.pw.on(power) {
                f.fresh.insert(power.to_string());
            }
            add(&mut f.pw, power, fx.int(1));
        }
        _ => {}
    }
}

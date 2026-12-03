//! Potions drunk in a fight: what each does, read from its text.

use crate::base;
use crate::sim::effects::{add, debuff, resolve};
use crate::sim::engine::Fight;
use crate::sim::run::Potion;

/// Whether a potion can be drunk in a fight (not Fairy in a Bottle or Smoke Bomb).
pub fn potion_usable(_f: &Fight, pot: &Potion) -> bool {
    !matches!(pot.key.as_str(), "FAIRY_IN_A_BOTTLE" | "SMOKE_BOMB")
}

/// A potion drunk (`foe`: its target if it aims): what its text says, twice as much with Sacred Bark.
pub fn drink(f: &mut Fight, pot: &Potion, foe: Option<usize>) {
    let t = pot.text.as_str();
    let low = t.to_lowercase();
    let sacred = if f.run.has("SACRED_BARK") { 2 } else { 1 };
    let num = |pat: &str| -> i64 { base::re::cached_i(pat).captures(t).and_then(|m| m[1].parse::<i64>().ok()).map_or(0, |n| n * sacred) };
    let n = num(r"deal (\d+) damage to all enemies");
    if n != 0 {
        f.hurt_all(n);
    } else {
        let n = num(r"deal (\d+) damage");
        if let (true, Some(foe)) = (n != 0, foe) {
            f.hurt(foe, n, false);
        }
    }
    let n = num(r"gain (\d+) block");
    if n != 0 {
        f.gain_block(n);
    }
    for (word, power) in [
        ("strength", "STRENGTH"),
        ("dexterity", "DEXTERITY"),
        ("focus", "FOCUS"),
        ("artifact", "ARTIFACT"),
        ("plated armor", "PLATING"),
        ("metallicize", "METALLICIZE"),
        ("thorns", "THORNS"),
        ("regen", "REGEN"),
        ("intangible", "INTANGIBLE"),
        ("ritual", "RITUAL_ME"),
    ] {
        let n = num(&format!(r"gain (\d+) {word}"));
        if n != 0 {
            let passing = matches!(power, "STRENGTH" | "DEXTERITY") && low.contains("at the end of your turn");
            add(if passing { &mut f.temp } else { &mut f.pw }, power, n);
        }
    }
    for (word, power) in [("weak", "WEAK"), ("vulnerable", "VULNERABLE"), ("poison", "POISON")] {
        let n = num(&format!(r"apply (\d+) {word}"));
        if n != 0 {
            let targets: Vec<usize> = if low.contains("all enemies") { f.alive() } else { foe.into_iter().collect() };
            for x in targets {
                debuff(f, Some(x), power, n);
            }
        }
    }
    let n = num(r"draw (\d+) cards");
    if n != 0 {
        f.draw_cards(n);
    }
    let mut n = num(r"gain (\d+) energy");
    if n == 0 {
        n = t.matches("energy_icon").count() as i64 * sacred;
    }
    if n != 0 {
        f.energy += n;
    }
    let n = num(r"heal (\d+)% of your max hp");
    if n != 0 {
        f.heal(base::floordiv(f.run.max_hp * n, 100));
    }
    let n = num(r"gain (\d+) max hp");
    if n != 0 {
        f.run.max_hp += n;
        f.heal(n);
    }
    let n = num(r"add (\d+) upgraded shivs");
    if n != 0 {
        f.add_new("SHIV", n, "hand", true);
    }
    if low.contains("miracles") {
        f.add_new("MIRACLE", 2 * sacred, "hand", false);
    }
    if low.contains("enter divinity") {
        f.enter("DIVINITY");
    } else if low.contains("enter calm or wrath") {
        f.enter("WRATH");
    }
    if low.contains("next card is played twice") {
        add(&mut f.pw, "DUPLICATION", sacred);
    }
    let n = num(r"gain (\d+) orb slots");
    if n != 0 {
        f.orb_slots += n;
    }
    if low.contains("channel 1 dark for each orb slot") {
        for _ in 0..f.orb_slots {
            f.channel("DARK");
        }
    }
    if low.contains("play the top 3 cards") {
        for _ in 0..3 * sacred {
            f.refill();
            if f.won {
                continue;
            }
            if let Some(mut c) = f.draw.pop() {
                let at = f.alive().first().copied();
                resolve(f, &mut c, at, f.energy);
                f.put_away(c);
            }
        }
    }
    if low.contains("upgrade all cards in your hand") {
        for c in f.hand.iter_mut() {
            c.up = true;
        }
    }
    if low.contains("add a random") || low.contains("choose 1 of 3") {
        (f.game.POTION_CARD)(f, pot);
    }
}

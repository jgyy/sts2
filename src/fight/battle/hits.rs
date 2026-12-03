//! What our attacks do to an enemy hit by hit, and whom they go at.

use super::*;

/// Hits an attack lands on this enemy (twice as many for "If the enemy is Vulnerable, hits twice" on a Vulnerable one).
#[inline]
pub fn _hit_count(e: &Enemy, hits: i64, double_if_vulnerable: bool) -> i64 {
    hits * (if double_if_vulnerable && e.vulnerable { 2 } else { 1 })
}

/// What one hit takes off this enemy's Block and HP (see `_hit`).
#[inline]
pub(super) fn _per_hit(e: &Enemy, dmg_per_hit: i64, raw: bool) -> i64 {
    let mut per = dmg_per_hit as f64 * (if !(raw && e.damage_mult != 0.0) { e.damage_mult } else { 1.0 }); // (Flutter and Soar: "less damage from Attacks")
    if !raw {
        per *= (if e.vulnerable { e.vuln_mult } else { 1.0 }) * (if e.weak { e.weak_mult } else { 1.0 });
        if e.slow > 0 {
            per *= 1.0 + e.slow as f64 / 100.0;
        }
    }
    base::trunc(per)
}

/// Whether this attack leaves the enemy dead, without touching it (worked out directly in the plain case: it is asked very often).
pub fn _would_kill(e: &Enemy, dmg_per_hit: i64, hits: i64, double_if_vulnerable: bool) -> bool {
    if e.skittish != 0 || e.hit_cap != 0 || e.slippery != 0 || e.shell >= 0 || e.flutter != 0 || (e.impaled != 0 && e.serrated != 1.0) {
        let mut trial = clone(e);
        _hit(&mut trial, dmg_per_hit, hits, double_if_vulnerable, false);
        return !trial.alive();
    }
    e.hp <= 0 || _per_hit(e, dmg_per_hit, false) * _hit_count(e, hits, double_if_vulnerable) >= e.hp + e.block
}

/// ENRAGE_NOW: `strength` it has just gained, on each hit of the blow it shows (`taken`: our Vulnerable and stance, as in that).
pub fn _angers(e: &mut Enemy, strength: i64, taken: f64) {
    if ENRAGE_NOW.get() && e.alive() && strength != 0 && e.incoming != 0 {
        e.incoming += base::round(strength as f64 * taken * if e.weak { e.weak_cut } else { 1.0 }) * 1.max(e.incoming_hits);
    }
}

/// How far an attack moved the fight on: HP removed, plus Block worn down (Block an enemy keeps between turns is as good as HP).
pub fn _progress(e: &mut Enemy, hp_removed: i64, chip_rate: f64) -> f64 {
    let chip = e.chipped;
    e.chipped = 0;
    if e.fading || e.fuse != 0 {
        return 0.0; // (it is gone long before its HP is: a hit is worth what it takes off its blow, see `shift`)
    }
    // A Slippery stack taken off is a later hit that lands in full.
    let strip = e.stripped;
    e.stripped = 0;
    let hp_removed = hp_removed as f64 + strip as f64 * fmin(SLIP_WORTH.get(), e.hp as f64 / 3.0);
    hp_removed + chip as f64 * (if e.keeps_block || e.barricade || (e.incoming == 0 && chip != 0 && e.block == 0 && chip_rate >= 1.0) { 1.0 } else { chip_rate })
}

/// Apply an attack hit by hit, return HP actually removed. `raw` is damage that is not an Attack (an orb's): Vulnerable does nothing for it.
pub fn _hit(e: &mut Enemy, dmg_per_hit: i64, hits: i64, double_if_vulnerable: bool, raw: bool) -> i64 {
    let mut per = _per_hit(e, dmg_per_hit, raw);
    let mut removed = 0;
    for _ in 0.._hit_count(e, hits, double_if_vulnerable) {
        if e.hp <= 0 {
            break;
        }
        let mut hit = per;
        if e.impaled != 0 && !raw {
            hit = base::trunc(per as f64 * e.serrated); // (the Shot that Impales it lands before the Arrow stands)
            e.impaled -= 1; // (Block or not)
        }
        let absorbed = e.block.min(hit);
        e.block -= absorbed;
        e.chipped += absorbed;
        if absorbed != 0 && e.block == 0 && e.keeps_block {
            e.keeps_block = false;
            e.incoming = 0; // "Stunned if all Block is removed."
        }
        // Skittish: the first hit of a turn lands, the rest meet its Block
        e.block += e.skittish;
        e.skittish = 0;
        let mut through = hit - absorbed;
        if through <= 0 {
            continue;
        }
        if e.hit_cap != 0 {
            through = through.min(e.hit_cap);
        }
        if e.slippery > 0 {
            e.slippery -= 1;
            e.stripped += 1;
            through = 1;
        }
        let mut lost = e.hp.min(through);
        if e.shell >= 0 {
            // "Cannot lose more than 20 HP each turn", counted down as it goes
            lost = lost.min(e.shell);
            e.shell -= lost;
        }
        e.hp -= lost;
        removed += lost;
        e.shift(lost);
        if e.malleable != 0 && lost != 0 && e.hp > 0 && !raw {
            // (an Attack's hit that hurts without killing; orbs and Poison do not count)
            e.soft += e.malleable;
            e.malleable += 1;
        }
        if e.stun_at != 0 && e.hp <= e.stun_at {
            e.stun_at = 0;
            e.block += e.closes;
            e.incoming = 0; // Stunned: its attack this turn never happens
        }
        if e.flutter != 0 && !raw {
            // Flutter ("Deal attack damage 5 times to Stun it"): the fifth hit takes away this turn's move, and the 50% off our Attacks.
            e.flutter -= 1;
            if e.flutter == 0 {
                e.incoming = 0;
                e.incoming_hits = 0;
                e.damage_mult = 1.0;
                per *= 2;
            }
        }
    }
    removed
}

/// HP still in the way of the kill that would save a turn lost on paper (infinite: none would): every leader, or every attacker
/// when the attacks are all that kills us. Poison bites before they move.
pub fn kill_reach<E: Borrow<Enemy>>(survivors: &[E], blow_is_all: bool) -> f64 {
    let left = |pick: &dyn Fn(&Enemy) -> bool| -> f64 {
        let mut group = survivors.iter().map(|e| e.borrow()).filter(|e| pick(e)).peekable();
        if group.peek().is_none() {
            return f64::INFINITY;
        }
        let mut total = 0;
        for e in group {
            if e.spent || e.hit_cap != 0 || e.slippery != 0 || e.respawns != 0 {
                return f64::INFINITY;
            }
            total += 0.max(e.hp - e.poison) + e.block;
        }
        total as f64
    };
    let leaders = left(&|e| !e.minion);
    let attackers = if blow_is_all { left(&|e| e.incoming > 0) } else { f64::INFINITY };
    fmin(leaders, attackers)
}

/// Artifact swallows a debuff (and a charge goes with it).
#[inline]
pub fn _resists(e: &mut Enemy) -> bool {
    if e.artifact > 0 {
        e.artifact -= 1;
        return true;
    }
    false
}

/// HP a Poison stack takes over the next `turns` turns (it loses 1 a turn).
pub fn _poison_total(stack: i64, turns: i64) -> i64 {
    let stack = stack.max(0);
    if stack >= turns {
        return turns * stack - base::floordiv(turns * (turns - 1), 2);
    }
    base::floordiv(stack * (stack + 1), 2)
}

/// Stock: an enemy that dies while it has Stock is summoned again at full HP (not a kill). Adaptable: gone for the turn, back stronger.
pub fn _respawns(foes: &mut [Enemy]) {
    for e in foes.iter_mut() {
        if !e.alive() && e.respawns > 0 && e.max_hp > 0 {
            e.hp = e.max_hp;
            e.block = 0;
            e.respawns -= 1;
            // the new one spends this turn on Defend and Buff: the attack of the one we killed is gone
            e.incoming = 0;
            e.incoming_hits = 0;
        } else if !e.alive() && e.adapts {
            // the Test Subject's first two forms: out of reach for the rest of the turn, and its attack with it
            e.hp = BEYOND_REACH.get();
            e.block = 0;
            e.spent = true;
            e.damage_mult = 0.0;
            e.incoming = 0;
            e.incoming_hits = 0;
            e.poison = 0;
            e.doom = 0;
            e.adapts = false;
            e.adapted = true;
        }
    }
}

/// Crab Rage, as the line plays out: each ally that dies gives the crabs still standing 99 Block for the rest of this turn.
pub fn _rage_blocks(foes: &mut [Enemy], known_dead: &mut HashSet<Arc<str>>) {
    let mut newly = 0;
    for e in foes.iter() {
        if !e.alive() && !known_dead.contains(&e.entity_id) {
            newly += 1;
        }
    }
    if newly == 0 {
        return;
    }
    for e in foes.iter() {
        if !e.alive() {
            known_dead.insert(e.entity_id.clone());
        }
    }
    for e in foes.iter_mut() {
        if e.alive() && e.rage {
            e.block += RAGE_BLOCK.get() * newly;
        }
    }
}

/// Whom an attack goes at: its place in `enemies` (None when nobody is alive).
pub fn _pick_target<E: Borrow<Enemy>>(enemies: &[E], dmg_per_hit: i64, hits: i64, double_if_vulnerable: bool) -> Option<usize> {
    let alive = || enemies.iter().enumerate().map(|(i, e)| (i, e.borrow())).filter(|(_, e)| e.alive());
    alive().next()?;
    // Reattach: a segment killed while another lives comes back, so until the others are within reach none is finished: they die together.
    let mut stay: Vec<&str> = Vec::new();
    if alive().filter(|(_, e)| e.reattach != 0).count() > 1 {
        let segs: Vec<(usize, &Enemy)> = alive().filter(|(_, e)| e.reattach != 0).collect();
        for (i, e) in &segs {
            if segs.iter().filter(|(o, _)| o != i).map(|(_, o)| o.hp + o.block).sum::<i64>() > REATTACH_REACH.get() && !stay.contains(&&*e.entity_id) {
                stay.push(&e.entity_id);
            }
        }
        if !stay.is_empty() && segs.len() == alive().count() {
            let spare: Vec<(usize, &Enemy)> = segs.iter().copied().filter(|(_, e)| !(stay.contains(&&*e.entity_id) && _would_kill(e, dmg_per_hit, hits, double_if_vulnerable))).collect();
            return base::max_by_key(if spare.is_empty() { segs } else { spare }, |(_, e)| e.hp + e.block).map(|(i, _)| i);
        }
    }
    // The biggest threat first, wasting the least damage; not one that revives unless it is about to hit us, nor an idle minion hit with twice its size.
    let size = dmg_per_hit * hits;
    let mut leader: Option<bool> = None; // any(o.worth >= 1.0 for o in alive), once it is asked
    let mut best: Option<(usize, (bool, i64, i64))> = None;
    for (i, e) in alive() {
        if (!stay.is_empty() && stay.contains(&&*e.entity_id)) || !_would_kill(e, dmg_per_hit, hits, double_if_vulnerable) {
            continue;
        }
        if !(e.worth() > 0.0 || e.incoming > 0) {
            continue;
        }
        if e.minion && !e.main_threat && e.incoming == 0 && size > 2 * (e.hp + e.block) && *leader.get_or_insert_with(|| alive().any(|(_, o)| o.worth() >= 1.0)) {
            continue;
        }
        let key = (e.worth() > 0.0, e.incoming, e.hp + e.block);
        if best.as_ref().is_none_or(|(_, held)| key > *held) {
            best = Some((i, key));
        }
    }
    if let Some((i, _)) = best {
        return Some(i);
    }
    // Else whoever dies soonest for the damage it does (Doom as health gone), leaders first, not one Doomed already or whose Block swallows it all.
    let floor = THREAT_FLOOR.get();
    let soaks = |e: &Enemy| e.block >= dmg_per_hit * hits && !e.keeps_block && !e.barricade;
    let left = |e: &Enemy| ((1.max(e.hp - e.doom) + e.block) as f64) / (if e.vulnerable { 1.5 } else { 1.0 });
    base::min_by_key(alive(), |(_, e)| (_fated(e), -e.worth(), soaks(e), left(e) / fmax(e.threat, floor), -e.incoming)).map(|(i, _)| i)
}

/// `_pick_target` among some of the enemies (`pool`: their places in `foes`, as `fool::turn::impaled_pool` gives them): the target's place in `foes`.
pub fn _pick_target_among(foes: &[Enemy], pool: &[usize], dmg_per_hit: i64, hits: i64, double_if_vulnerable: bool) -> Option<usize> {
    if pool.len() == foes.len() {
        return _pick_target(foes, dmg_per_hit, hits, double_if_vulnerable); // (every enemy, in order: `impaled_pool` with nobody Impaled)
    }
    let some: Vec<&Enemy> = pool.iter().map(|&i| &foes[i]).collect();
    _pick_target(&some, dmg_per_hit, hits, double_if_vulnerable).map(|k| pool[k])
}

/// Doom covers its HP: it dies when its turn ends, whatever else we do to it (a boss with another form to come does not).
#[inline]
pub fn _fated(e: &Enemy) -> bool {
    e.doom >= e.hp && e.hp > 0 && !e.adapts
}

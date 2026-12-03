//! What cards, powers, potions and enemy moves do, for the engine (engine::Fight).
//!
//! A card does what its text says as the planner reads it (crate::cards::parse): damage, Block, debuffs, draw,
//! energy, Strength, Poison, orbs, stances. Cards whose text says more than that, or says it under a condition,
//! have a handler in the game's content: `PRE[key](fight, card, foe, info) -> info` adjusts what is read
//! before it is done, `AFTER[key](fight, card, foe, x, dealt)` adds the rest, `DAMAGE[key](fight, card) -> base`
//! works out damage the text does not print. Powers are kept in `fight.pw` under their ids and act through the
//! hooks below.

use std::rc::Rc;

use indexmap::IndexMap;

use crate::base;
use crate::cards::CardInfo;
use crate::sim::cards::Card;
use crate::sim::content::fool;
use crate::sim::engine::{Fight, Move, Pile};

mod foes;
mod potions;
mod turns;

pub use foes::foe_acts;
pub use potions::{drink, potion_usable};
pub use turns::{after_draw, extra_draw, fight_start, foe_round_end, turn_end, turn_start};

/// Effect words that show a Debuff intent.
pub const DEBUFF_FX: &[&str] = &["weak", "vuln", "frail", "status", "str_down", "dex_down", "focus_down", "draw_down", "entangle", "hex", "constrict", "confuse", "steal_gold"];
/// Effect words that show a Buff intent.
pub const BUFF_FX: &[&str] = &["str", "str_all", "ritual", "block_ally", "block_all", "heal", "heal_all", "summon", "metallicize", "plated", "artifact", "thorns", "intangible", "enrage"];
/// Cards that go back into the draw pile when played.
pub const BACK_TO_DRAW: &[&str] = &["TANTRUM"];

/// d[key] += n (from 0); the new value.
pub fn add(d: &mut IndexMap<String, i64>, key: &str, n: i64) -> i64 {
    match d.get_mut(key) {
        Some(v) => {
            *v += n;
            *v
        }
        None => {
            d.insert(key.to_string(), n);
            n
        }
    }
}

/// How the original reads a dict of powers or counters.
pub trait Powers {
    /// `d.get(key, 0)`.
    fn val(&self, key: &str) -> i64;
    /// `bool(d.get(key))`.
    fn on(&self, key: &str) -> bool;
    /// `d[key] = value`.
    fn put(&mut self, key: &str, value: i64);
}

impl Powers for IndexMap<String, i64> {
    fn val(&self, key: &str) -> i64 {
        self.get(key).copied().unwrap_or(0)
    }

    fn on(&self, key: &str) -> bool {
        self.get(key).is_some_and(|v| *v != 0)
    }

    fn put(&mut self, key: &str, value: i64) {
        match self.get_mut(key) {
            Some(v) => *v = value,
            None => {
                self.insert(key.to_string(), value);
            }
        }
    }
}

/// The monster's own rule for an event ("start", "hit", "death", "end" ...), if it has one; the truth of what it returns.
pub fn foe_hook(f: &mut Fight, foe: usize, event: &str, amount: i64, attack: bool) -> bool {
    match f.foes[foe].spec.hook(event) {
        Some(rule) => rule(f, foe, amount, attack),
        None => false,
    }
}

/// A Power whose effect Slay the Spire 2's text triggers carry out (so the first game's handler for its name stays out).
pub fn by_text(f: &Fight, key: &str) -> bool {
    f.triggers.iter().any(|(_w, _t, k)| k == key)
}

/// A card's damage a hit before Strength, or None if it deals none.
pub fn base_damage(f: &Fight, c: &Card) -> Option<i64> {
    if let Some(rule) = f.game.DAMAGE.get(c.key()) {
        return Some(rule(f, c));
    }
    let damage = c.info().damage;
    if damage != 0 {
        Some(damage + c.bonus + if c.key() == "SHIV" { f.pw.val("ACCURACY") } else { 0 })
    } else {
        None
    }
}

/// The card's own rule for being played (Grand Finale, Clash ...), if it has one.
pub fn can_play(f: &Fight, c: &Card) -> bool {
    match f.game.PLAYABLE.get(c.key()) {
        Some(rule) => rule(f, c),
        None => true,
    }
}

/// A move's damage a hit before Strength: the number the monster's rules set for it, else the table's (plus the first
/// game's tenth at Ascension 2 to 4).
pub fn move_damage(f: &Fight, foe: usize, m: &Move) -> i64 {
    let foe = &f.foes[foe];
    // The first game's Ascension 2, 3 and 4 (enemies, elites, bosses "are deadlier"): about a tenth more a hit (Jaw Worm 11 to 12,
    // Lagavulin 18 to 20, the Champ 16 to 18, Hyper Beam 45 to 50), where the damage is the table's own.
    let level = match f.kind.as_str() {
        "boss" => 4,
        "elite" => 3,
        _ => 2,
    };
    let deadlier = if f.game.KEY == "sts1" && f.run.asc >= level { (m.dmg + 5) / 10 } else { 0 };
    foe.mem.dmg.get(&foe.move_name).copied().unwrap_or(m.dmg + deadlier)
}

/// A move's hits: the number the monster's rules set for it, else the table's.
pub fn move_hits(f: &Fight, foe: usize, m: &Move) -> i64 {
    let foe = &f.foes[foe];
    foe.mem.hits.get(&foe.move_name).copied().unwrap_or(m.hits)
}

// ---------------------------------------------------------------- playing a card

/// Everything one play of `c` does (`x`: energy spent on an X card). The card is in no pile while this runs.
pub fn resolve(f: &mut Fight, c: &mut Card, foe: Option<usize>, x: i64) {
    let g = f.game.clone();
    let mut i: Rc<CardInfo> = c.info();
    if let Some(pre) = g.PRE.get(c.key()) {
        match pre(f, c, foe, i) {
            Some(read) => i = read,
            None => return,
        }
    }
    let is_x = c.printed_cost() == -1;
    let xs = if is_x { (x + if c.up && g.X_PLUS.contains(c.key()) { 1 } else { 0 }).max(0) } else { 1 }; // (1 for a card that is not X)
    let mut dealt = 0;
    let base = base_damage(f, c);
    if let Some(base) = base {
        if i.damage != 0 || g.DAMAGE.contains_key(c.key()) {
            let hits = i.hits * if is_x && crate::re!(r"\bX times\b").is_match(c.text()) { xs } else { 1 };
            dealt = attack(f, c, foe, base, hits, &i);
            if f.won || f.lost {
                after(f, c, foe, xs, dealt);
                return;
            }
        }
    }
    let victims: Vec<usize> = if i.aoe {
        f.alive()
    } else {
        match foe {
            Some(v) if f.foes[v].alive() => vec![v],
            _ => vec![],
        }
    };
    for &v in &victims {
        if i.vulnerable != 0 {
            debuff(f, Some(v), "VULNERABLE", i.vulnerable * xs);
        }
        if i.weak != 0 {
            debuff(f, Some(v), "WEAK", i.weak * xs);
        }
        let foe = &mut f.foes[v];
        if i.enemy_strength_loss != 0 && !foe.powers.on("ARTIFACT") {
            add(&mut foe.powers, "STRENGTH", -i.enemy_strength_loss * xs);
            if !i.enemy_strength_lasts {
                foe.mem.add("str_back", i.enemy_strength_loss * xs);
            }
        } else if i.enemy_strength_loss != 0 {
            foe.powers["ARTIFACT"] -= 1;
        }
    }
    if i.poison != 0 && !i.random_target {
        let targets: Vec<usize> = if victims.is_empty() { foe.into_iter().collect() } else { victims.clone() };
        for v in targets {
            if f.foes[v].alive() && (!i.poison_needs || f.foes[v].powers.on("POISON")) {
                debuff(f, Some(v), "POISON", i.poison * xs);
            }
        }
    } else if i.poison != 0 {
        for _ in 0..xs.max(1) {
            let alive = f.alive();
            if !alive.is_empty() {
                let v = *f.run.rng.choice(&alive);
                debuff(f, Some(v), "POISON", i.poison);
            }
        }
    }
    if i.block != 0 && i.melody_block == 0 {
        for _ in 0..xs {
            let base = fool::stretched(f, i.block + c.bonus);
            f.gain_block(f.block_value(base));
        }
        if i.arrow_block && fool::free(f) > 0 {
            f.gain_block(f.block_value(i.block + c.bonus)); // Cho Firm: "If you have an Arrow, gain Block an additional time"
        }
    }
    if i.hp_loss != 0 {
        f.lose_hp(i.hp_loss, true);
        if f.lost {
            return;
        }
    }
    if i.heal != 0 {
        f.heal(i.heal);
    }
    let power = c.r#type() == "Power";
    if i.strength != 0 {
        add(if i.strength_lasts || power { &mut f.pw } else { &mut f.temp }, "STRENGTH", i.strength * xs);
    }
    if i.dexterity != 0 {
        add(if i.dexterity_lasts || power { &mut f.pw } else { &mut f.temp }, "DEXTERITY", i.dexterity);
    }
    if i.energy_drain != 0 {
        add(&mut f.pw, "ENERGY_DOWN", i.energy_drain);
    }
    if i.energy_gain != 0 {
        f.energy += i.energy_gain * xs;
    }
    if i.shivs != 0 {
        let up = c.key() == "CUNNING" || f.pw.val("MASTER_REALITY") > 0;
        f.add_new("SHIV", i.shivs * xs, "hand", up);
    }
    for _ in 0..xs {
        for kind in &i.channel {
            f.channel(kind);
        }
    }
    if i.evoke != 0 {
        f.evoke(i.evoke * xs, false);
    }
    if i.evoke_all != 0 {
        while !f.orbs.is_empty() {
            f.evoke(i.evoke_all, false);
        }
    }
    if !i.stance.is_empty() {
        f.enter(&i.stance);
    }
    if i.next_energy != 0 {
        add(&mut f.pw, "ENERGY_NEXT_TURN", i.next_energy * xs);
    }
    if i.next_draw != 0 {
        add(&mut f.pw, "DRAW_CARDS_NEXT_TURN", i.next_draw * xs);
    }
    if i.next_block != 0 {
        add(&mut f.pw, "NEXT_BLOCK", i.next_block);
    }
    if i.enemy_hp_loss != 0 {
        for &v in &victims {
            f.hurt(v, i.enemy_hp_loss, false);
        }
    }
    if i.draw != 0 {
        f.draw_cards(i.draw * xs);
    }
    (g.EXTRA)(f, c, foe, &i, xs); // the game's own resources (Stars, Osty, Doom, Souls, Forge, Mantra)
    after(f, c, foe, xs, dealt);
}

/// What a card does after its parse is carried out: its game's AFTER rule, the Fool's, and a Power's lasting rule.
pub fn after(f: &mut Fight, c: &mut Card, foe: Option<usize>, xs: i64, dealt: i64) {
    let g = f.game.clone();
    if let Some(rule) = g.AFTER.get(c.key()) {
        rule(f, c, foe, xs, dealt);
    }
    if fool::playing(f) {
        fool::after(f, c, foe, xs, dealt);
    }
    if c.r#type() == "Power" {
        if let Some(rule) = g.POWER.get(c.key()) {
            rule(f, c);
        }
    }
}

/// The hits of an attack; the HP they took off.
pub fn attack(f: &mut Fight, c: &Card, foe: Option<usize>, base: i64, hits: i64, i: &CardInfo) -> i64 {
    let mut dealt = 0;
    let (osty, atk, fool) = (i.osty_attack, c.r#type() == "Attack", fool::playing(f));
    if osty && f.osty == 0 {
        return 0;
    }
    let mut double = if f.pw.on("DOUBLE_DAMAGE") && atk { 2 } else { 1 };
    if atk && f.run.counters.val("PEN_NIB") >= 9 && f.run.has("PEN_NIB") {
        double *= 2;
    }
    for _ in 0..hits.max(0) {
        let alive = f.alive();
        let targets: Vec<usize> = if i.aoe {
            alive
        } else if i.random_target {
            if alive.is_empty() {
                vec![]
            } else {
                vec![*f.run.rng.choice(&alive)]
            }
        } else {
            match foe {
                Some(t) if f.foes[t].alive() => vec![t],
                _ => vec![],
            }
        };
        for t in targets {
            let before = f.foes[t].hp;
            let mut amount = f.attack_value(base, Some(t), osty, !atk) * double;
            let stuck = fool && fool::hit(f, c, i, t, &mut amount);
            dealt += f.hurt(t, amount, atk);
            if stuck {
                fool::wear(f, c, t);
            }
            if atk && f.foes[t].powers.on("THORNS") && !osty {
                let n = f.foes[t].powers["THORNS"];
                f.take(n, Some(t), false);
            }
            if atk && f.foes[t].powers.on("PERSONAL_HIVE") {
                let n = f.foes[t].powers["PERSONAL_HIVE"];
                f.add_new("DAZED", n, "draw", false);
            }
            if atk && f.pw.on("REAPER_FORM") && f.foes[t].alive() && before > f.foes[t].hp {
                let n = before - f.foes[t].hp;
                debuff(f, Some(t), "DOOM", n);
            }
            if atk && f.pw.on("ENVENOM") && f.foes[t].hp < before && f.foes[t].alive() {
                let n = f.pw["ENVENOM"];
                debuff(f, Some(t), "POISON", n);
            }
            if atk && f.foes[t].mem.truthy("block_return") {
                let n = f.foes[t].mem.get("block_return", 0);
                f.gain_block(n);
            }
        }
        if f.won || f.lost {
            break;
        }
    }
    if atk && f.pw.on("VIGOR") {
        f.pw.shift_remove("VIGOR");
    }
    dealt
}

/// A debuff on the enemy at `foe` (Artifact stops one; Sadistic Nature hurts it).
pub fn debuff(f: &mut Fight, foe: Option<usize>, power: &str, n: i64) {
    let Some(i) = foe else { return };
    if n <= 0 {
        return;
    }
    let foe = &mut f.foes[i];
    if foe.powers.on("ARTIFACT") {
        foe.powers["ARTIFACT"] -= 1;
        return;
    }
    add(&mut foe.powers, power, n);
    if f.pw.on("SADISTIC_NATURE") {
        let n = f.pw["SADISTIC_NATURE"];
        f.hurt(i, n, false);
    }
}

/// A debuff on every enemy alive.
pub fn debuff_all(f: &mut Fight, power: &str, n: i64) {
    for foe in f.alive() {
        debuff(f, Some(foe), power, n);
    }
}

/// A debuff on us (Artifact stops one; Ginger stops Weak and Turnip Frail).
pub fn debuff_me(f: &mut Fight, power: &str, n: i64) {
    if f.pw.on("ARTIFACT") {
        f.pw["ARTIFACT"] -= 1;
        return;
    }
    if power == "WEAK" && f.run.has("GINGER") || power == "FRAIL" && f.run.has("TURNIP") {
        return;
    }
    add(&mut f.pw, power, n);
}

/// What happens after any card is played: powers and relics that count cards, and the enemies that react.
pub fn played(f: &mut Fight, c: &Card) {
    let ctype = c.r#type();
    if f.pw.on("AFTER_IMAGE") {
        f.gain_block(f.pw["AFTER_IMAGE"]);
    }
    if f.pw.on("A_THOUSAND_CUTS") {
        f.hurt_all(f.pw["A_THOUSAND_CUTS"]);
    }
    for foe in f.alive() {
        if f.foes[foe].mem.truthy("choke") {
            let n = f.foes[foe].mem.get("choke", 0);
            f.hurt(foe, n, false);
        }
    }
    if f.pw.on("PANACHE") && f.turn_cards.len().is_multiple_of(5) {
        f.hurt_all(f.pw["PANACHE"]);
    }
    if ctype == "Attack" {
        if f.pw.on("RAGE") {
            f.gain_block(f.pw["RAGE"]);
        }
        if f.attacks_turn % 3 == 0 {
            // (Shuriken, Kunai, Ornamental Fan: every third Attack in one turn)
            if f.run.has("SHURIKEN") {
                add(&mut f.pw, "STRENGTH", 1);
            }
            if f.run.has("KUNAI") {
                add(&mut f.pw, "DEXTERITY", 1);
            }
            if f.run.has("ORNAMENTAL_FAN") {
                f.gain_block(4);
            }
        }
        if f.run.has("PEN_NIB") {
            let n = (f.run.counters.val("PEN_NIB") + 1) % 10;
            f.run.counters.put("PEN_NIB", n);
        }
    }
    if ctype == "Skill" {
        if f.run.has("LETTER_OPENER") && f.skills_turn % 3 == 0 {
            f.hurt_all(5);
        }
        for foe in f.alive() {
            let foe = &mut f.foes[foe];
            if foe.powers.on("ENRAGE") {
                let n = foe.powers["ENRAGE"];
                add(&mut foe.powers, "STRENGTH", n);
            }
        }
    }
    if f.pw.on("MONOLOGUE") {
        add(&mut f.temp, "STRENGTH", 1);
    }
    if f.pw.on("TENDER") {
        add(&mut f.temp, "STRENGTH", -1);
        add(&mut f.temp, "DEXTERITY", -1);
    }
    for foe in f.alive() {
        if f.foes[foe].mem.truthy("oblivion") {
            let n = f.foes[foe].mem.get("oblivion", 0);
            debuff(f, Some(foe), "DOOM", n);
        }
        let foe = &mut f.foes[foe];
        if ctype == "Skill" && foe.powers.on("VITAL_SPARK") {
            let n = foe.powers["VITAL_SPARK"];
            foe.mem.add("spark", n);
        }
    }
    f.game_hook("play", Some(c));
    if ctype != "Attack" && f.pw.on("HEX_DAZED") {
        f.add_new("DAZED", f.pw["HEX_DAZED"], "draw", false);
    }
    if ctype == "Power" {
        for foe in f.alive() {
            let foe = &mut f.foes[foe];
            if foe.powers.on("CURIOSITY") {
                let n = foe.powers["CURIOSITY"];
                add(&mut foe.powers, "STRENGTH", n);
            }
        }
        if f.pw.on("STORM") && !by_text(f, "STORM") {
            for _ in 0..f.pw["STORM"] {
                f.channel("LIGHTNING");
            }
        }
        if f.pw.on("HEATSINKS") && !by_text(f, "HEATSINKS") {
            f.draw_cards(f.pw["HEATSINKS"]);
        }
    }
    if f.run.has("NUNCHAKU") && ctype == "Attack" && add(&mut f.run.counters, "NUNCHAKU", 1) % 10 == 0 {
        f.energy += 1;
    }
    if f.run.has("INK_BOTTLE") && add(&mut f.run.counters, "INK_BOTTLE", 1) % 10 == 0 {
        f.draw_cards(1);
    }
    for foe in f.alive() {
        let x = &mut f.foes[foe];
        if x.powers.contains_key("TIME_WARP") && x.alive() && add(&mut x.powers, "TIME_WARP", 1) >= 12 {
            x.powers["TIME_WARP"] = 0;
            for other in f.alive() {
                add(&mut f.foes[other].powers, "STRENGTH", 2);
            }
            f.pw.put("TURN_OVER", 1);
        }
        if f.foes[foe].powers.on("SHARP_HIDE") && ctype == "Attack" {
            let n = f.foes[foe].powers["SHARP_HIDE"];
            f.take(n, Some(foe), false);
        }
    }
    let pain = f.hand.iter().filter(|h| h.key() == "PAIN").count() as i64;
    if pain != 0 {
        f.lose_hp(pain, false);
    }
}

/// A card drawn: it is in the hand (`uid`).
pub fn drawn(f: &mut Fight, uid: u64) {
    let Some(c) = f.card(uid).cloned() else { return };
    if f.pw.on("CORROSIVE_WAVE") {
        debuff_all(f, "POISON", f.pw["CORROSIVE_WAVE"]);
    }
    if c.key() == "VOID" {
        f.energy = (f.energy - 1).max(0);
    }
    if c.r#type() == "Status" && f.pw.on("EVOLVE") {
        f.draw_cards(f.pw["EVOLVE"]);
    }
    if matches!(c.r#type(), "Status" | "Curse") && f.pw.on("FIRE_BREATHING") {
        f.hurt_all(f.pw["FIRE_BREATHING"]);
    }
    if f.pw.on("CONFUSED") && f.card(uid).map_or(c.cost(), |c| c.cost()) >= 0 {
        let cost = f.run.rng.randint(0, 3);
        if let Some(card) = f.card_mut(uid) {
            card.cost_fight = Some(cost);
        }
    }
    let g = f.game.clone();
    if let Some(rule) = g.DRAWN.get(c.key()) {
        rule(f, uid);
    }
}

/// A card Exhausted: what reacts to it (Feel No Pain, Dark Embrace, Sentinel, Charon's Ashes, Dead Branch ...).
pub fn exhausted(f: &mut Fight, c: &Card) {
    f.game_hook("exhaust", Some(c));
    if f.pw.on("FEEL_NO_PAIN") && f.game.KEY == "sts1" {
        f.gain_block(f.pw["FEEL_NO_PAIN"]);
    }
    if f.pw.on("DARK_EMBRACE") && f.game.KEY == "sts1" {
        f.draw_cards(f.pw["DARK_EMBRACE"]);
    }
    if c.key() == "SENTINEL" {
        f.energy += if c.up { 3 } else { 2 };
    }
    if f.run.has("CHARON_S_ASHES") {
        f.hurt_all(3);
    }
    if f.run.has("DEAD_BRANCH") {
        let pool = (f.game.pool)(&f.run.character);
        if !pool.is_empty() {
            let d = f.run.rng.choice(&pool).clone();
            f.add_card(Card::new(&d, false), "hand");
        }
    }
}

/// A card discarded from the hand by a card's own say (not at the end of the turn). `c`: the card as it was
/// put on the discard pile (a clone: the pile's own is found by its `uid`).
pub fn discarded(f: &mut Fight, c: &Card) {
    add(&mut f.pw, "DISCARDED_TURN", 1);
    // (Slay the Spire 2: a Sly card discarded from the hand is played for free)
    if let Some(mut card) = c.has("Sly").then(|| f.take_from(Pile::Discard, c.uid)).flatten() {
        let alive = f.alive();
        let at = if alive.is_empty() { None } else { Some(*f.run.rng.choice(&alive)) };
        let x = if card.printed_cost() == -1 { f.energy } else { 0 };
        resolve(f, &mut card, at, x);
        played(f, &card);
        f.put_away(card);
    }
    if c.key() == "REFLEX" {
        f.draw_cards(if c.up { 3 } else { 2 });
    } else if c.key() == "TACTICIAN" {
        f.energy += if c.up { 2 } else { 1 };
    }
    for card in f.hand.iter_mut().chain(&mut f.draw).chain(&mut f.discard) {
        if card.key() == "EVISCERATE" && card.cost() > 0 {
            card.cost_turn = Some((card.cost() - 1).max(0));
        }
    }
}

/// `discard_from_hand(f, n, prompt="Choose {n} card(s) to Discard.")`.
pub fn discard_from_hand(f: &mut Fight, n: i64) -> i64 {
    let picked = f.hand_pick(&format!("Choose {n} card(s) to Discard."), n, None);
    for c in &picked {
        if let Some(card) = f.take_from(Pile::Hand, c.uid) {
            let seen = card.clone();
            f.discard.push(card);
            discarded(f, &seen);
        }
    }
    picked.len() as i64
}

/// We gained Block: what reacts to it (Juggernaut, Wave of the Hand ...).
pub fn block_gained(f: &mut Fight, _n: i64) {
    f.game_hook("block", None);
    if f.pw.on("JUGGERNAUT") && !f.alive().is_empty() && f.game.KEY == "sts1" {
        let alive = f.alive();
        let at = *f.run.rng.choice(&alive);
        f.hurt(at, f.pw["JUGGERNAUT"], false);
    }
    if f.pw.on("WAVE_OF_THE_HAND") {
        debuff_all(f, "WEAK", f.pw["WAVE_OF_THE_HAND"]);
    }
}

/// We entered a stance: Mental Fortress, Rushdown.
pub fn stance_changed(f: &mut Fight, new: &str) {
    if f.pw.on("MENTAL_FORTRESS") {
        f.gain_block(f.pw["MENTAL_FORTRESS"]);
    }
    if new == "WRATH" && f.pw.on("RUSHDOWN") {
        f.draw_cards(f.pw["RUSHDOWN"]);
    }
}

/// A card kept in the hand as the turn ends (`uid`).
pub fn retained(f: &mut Fight, uid: u64) {
    let g = f.game.clone();
    let Some(key) = f.card(uid).map(|c| c.key().to_string()) else { return };
    if let Some(rule) = g.RETAINED.get(&key) {
        rule(f, uid);
    }
    let n = f.pw.val("ESTABLISHMENT");
    if n != 0 {
        if let Some(c) = f.card_mut(uid) {
            if c.cost() > 0 {
                c.cost_fight = Some((c.cost() - n).max(0));
            }
        }
    }
}

/// Look at the top n cards: the dead ones (statuses, curses, Strikes and Defends when the deck is fine) go.
pub fn scry(f: &mut Fight, n: i64) {
    if n <= 0 {
        return;
    }
    f.refill();
    let from = f.draw.len().saturating_sub(n as usize);
    let top: Vec<(u64, bool)> = f.draw[from..].iter().map(|c| (c.uid, matches!(c.r#type(), "Status" | "Curse"))).collect();
    for (uid, dead) in top {
        if dead {
            if let Some(c) = f.take_from(Pile::Draw, uid) {
                f.discard.push(c);
            }
        }
    }
    if f.pw.on("NIRVANA") {
        f.gain_block(f.pw["NIRVANA"]);
    }
    let weaves: Vec<u64> = f.discard.iter().filter(|c| c.key() == "WEAVE").map(|c| c.uid).collect();
    for uid in weaves {
        if let Some(c) = f.take_from(Pile::Discard, uid) {
            f.add_card(c, "hand");
        }
    }
}

/// Our HP is gone: a Fairy in a Bottle or the Lizard Tail brings us back, else the fight is lost.
pub fn on_death(f: &mut Fight) {
    let run = &mut f.run;
    let fairy = run.potions.iter().position(|p| p.as_ref().is_some_and(|p| p.key == "FAIRY_IN_A_BOTTLE"));
    if let Some(fairy) = fairy {
        run.drop_potion(fairy as i64);
        run.hp = base::trunc(run.max_hp as f64 * 0.3).max(1);
        return;
    }
    if run.has("LIZARD_TAIL") && !run.counters.on("LIZARD_TAIL_USED") {
        run.counters.put("LIZARD_TAIL_USED", 1);
        run.hp = (run.max_hp / 2).max(1);
        return;
    }
    run.hp = 0;
    f.lost = true;
}

/// An enemy lost HP: its powers that react (Angry, Malleable, Flutter, Shifting, Asleep), then its own "hit" rule.
pub fn foe_hurt(f: &mut Fight, i: usize, amount: i64, attack: bool) {
    let foe = &mut f.foes[i];
    if attack && foe.powers.on("ANGRY") {
        let n = foe.powers["ANGRY"];
        add(&mut foe.powers, "STRENGTH", n);
    }
    if attack && foe.powers.on("MALLEABLE") {
        foe.block += foe.powers["MALLEABLE"];
        foe.powers["MALLEABLE"] += 1;
    }
    if attack && foe.powers.on("FLUTTER") {
        foe.powers["FLUTTER"] -= 1;
        if foe.powers["FLUTTER"] <= 0 {
            foe.powers.shift_remove("FLUTTER");
            foe_hook(f, i, "grounded", 0, false);
        }
    }
    let foe = &mut f.foes[i];
    if foe.powers.on("SHIFTING") {
        add(&mut foe.powers, "STRENGTH", -amount);
        foe.mem.add("str_back", amount);
    }
    if foe.powers.on("ASLEEP") {
        foe.powers.shift_remove("ASLEEP");
        foe_hook(f, i, "wake", 0, false);
    }
    foe_hook(f, i, "hit", amount, attack);
}

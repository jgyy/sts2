//! The first game's monsters: their move patterns and hooks, the table of them (in `specs`), and the encounters, elites
//! and bosses by act (Ascension 0 numbers, written from the game's rules).
//!
//! (the original's patterns reach the fight through `foe.mem["fight"]`; here every rule is given the fight and the
//! monster's index: see sim/monsters.rs.)

mod specs;

use std::collections::HashMap;
use std::rc::Rc;

use indexmap::IndexMap;

use crate::base::Random;
use crate::sim::effects::Powers;
use crate::sim::engine::{Fight, Foe, Spec};
use crate::sim::monsters::{self, counter, weighted_pick, Hook, Pattern};

fn _set(foe: &mut Foe, r#move: &str, dmg: Option<i64>, hits: Option<i64>) {
    if let Some(dmg) = dmg {
        foe.mem.dmg.insert(r#move.to_string(), dmg);
    }
    if let Some(hits) = hits {
        foe.mem.hits.insert(r#move.to_string(), hits);
    }
}

/// `weighted(weights, most)(foe, rng)` for the fight's i-th monster.
fn w(f: &mut Fight, i: usize, weights: &[(&str, f64)], most: &[(&str, i64)]) -> String {
    weighted_pick(&f.foes[i], &mut f.run.rng, weights, most)
}

fn pat(rule: impl Fn(&mut Fight, usize) -> String + 'static) -> Pattern<Fight> {
    Rc::new(rule)
}

/// A hook that returns nothing (the original's None).
fn hook(rule: impl Fn(&mut Fight, usize, i64, bool) + 'static) -> Hook<Fight> {
    Rc::new(move |f, i, amount, attack| {
        rule(f, i, amount, attack);
        false
    })
}

// ------------------------------------------------------------------ hooks

fn _louse_start(f: &mut Fight, i: usize) {
    let curl = f.run.rng.randint(3, 7);
    f.foes[i].powers.put("CURL_UP", curl);
    let bite = f.run.rng.randint(5, 7);
    _set(&mut f.foes[i], "bite", Some(bite), None);
}

/// `_split_when_half(into, count)`: `into` is the list of monsters it splits into.
fn _split_when_half(into: &[&str]) -> Hook<Fight> {
    let into: Vec<String> = into.iter().map(|k| k.to_string()).collect();
    hook(move |f, i, _amount, _attack| {
        let foe = &mut f.foes[i];
        if foe.alive() && foe.hp <= foe.max_hp / 2 && !foe.mem.truthy("splitting") {
            foe.mem.set_flag("splitting", true);
            foe.mem.lists.insert("split_into".to_string(), into.clone());
            foe.move_name = "split".to_string();
        }
    })
}

fn _split(f: &mut Fight, i: usize) {
    let into = f.foes[i].mem.lists.get("split_into").cloned().unwrap_or_default();
    let hp = f.foes[i].hp;
    f.foes[i].gone = true;
    for key in into {
        let new = (f.game.spawn)(&key, f, false, Some(hp));
        f.foes.push(new);
        monsters::choose(f, f.foes.len() - 1);
    }
}

fn _give_back_gold(f: &mut Fight, i: usize) {
    f.run.gold += f.foes[i].mem.get("stolen", 0);
}

fn _lagavulin_wake(f: &mut Fight, i: usize) {
    let foe = &mut f.foes[i];
    foe.powers.shift_remove("METALLICIZE");
    foe.mem.set_flag("awake", true);
    foe.move_name = "stunned".to_string();
}

fn _lagavulin(f: &mut Fight, i: usize) -> String {
    let foe = &mut f.foes[i];
    if !foe.mem.truthy("awake") {
        let slept = foe.mem.add("slept", 1);
        if slept <= 3 {
            foe.powers.put("ASLEEP", 4 - slept);
            return "sleep".to_string();
        }
        foe.mem.set_flag("awake", true);
        foe.powers.shift_remove("ASLEEP");
        foe.powers.shift_remove("METALLICIZE");
    }
    ["attack", "attack", "siphon"][(counter(foe, "i", 0) % 3) as usize].to_string()
}

fn _hexa(f: &mut Fight, i: usize) -> String {
    let n = f.foes[i].history.len();
    if n == 0 {
        return "activate".to_string();
    }
    if n == 1 {
        let dmg = f.run.hp / 12 + 1;
        _set(&mut f.foes[i], "divider", Some(dmg), None);
        return "divider".to_string();
    }
    ["sear", "tackle", "sear", "inflame", "tackle", "sear", "inferno"][(n - 2) % 7].to_string()
}

fn _hexa_inferno(f: &mut Fight, i: usize) {
    f.foes[i].mem.set_flag("burn_up", true);
    for c in f.draw.iter_mut().chain(&mut f.discard).chain(&mut f.hand) {
        if c.key() == "BURN" {
            c.up = true;
        }
    }
}

fn _guardian(foe: &mut Foe) -> String {
    let step = foe.mem.get("defensive", 0);
    if step != 0 {
        // (shifted to its defensive mode: two moves, then its Twin Slam)
        foe.mem.set("defensive", step + 1);
        if step < 3 {
            return ["close_up", "roll"][(step - 1) as usize].to_string();
        }
        foe.mem.set("defensive", 0);
        foe.powers.shift_remove("SHARP_HIDE");
        foe.mem.set("i", 3);
        return "twin_slam".to_string();
    }
    ["charge_up", "fierce_bash", "vent_steam", "whirlwind"][(counter(foe, "i", 0) % 4) as usize].to_string()
}

fn _guardian_hit(f: &mut Fight, i: usize, amount: i64, _attack: bool) {
    let foe = &mut f.foes[i];
    if !foe.mem.truthy("defensive") && foe.mem.add("taken", amount) >= foe.mem.get("shift", 30) {
        foe.mem.set("taken", 0);
        let shift = foe.mem.get("shift", 30) + 10;
        foe.mem.set("shift", shift);
        foe.mem.set("defensive", 1);
        foe.block += 20;
        foe.move_name = _guardian(foe);
    }
}

fn _chosen(f: &mut Fight, i: usize) -> String {
    let n = f.foes[i].history.len();
    let rng = &mut f.run.rng;
    if n < 2 {
        return ["poke", "hex"][n].to_string();
    }
    if n.is_multiple_of(2) {
        rng.choice(&["debilitate", "drain"]).to_string()
    } else if rng.random() < 0.4 {
        "zap".to_string()
    } else {
        "poke".to_string()
    }
}

fn _red_slaver(f: &mut Fight, i: usize) -> String {
    if f.foes[i].history.is_empty() {
        return "stab".to_string();
    }
    if !f.foes[i].mem.truthy("entangled") && f.run.rng.random() < 0.25 {
        f.foes[i].mem.set_flag("entangled", true);
        return "entangle".to_string();
    }
    w(f, i, &[("scrape", 55.0), ("stab", 45.0)], &[("scrape", 2), ("stab", 2)])
}

fn _byrd(f: &mut Fight, i: usize) -> String {
    let g = f.foes[i].mem.get("grounded", 0);
    if g != 0 {
        // (knocked down: stunned, then a headbutt, then up again)
        f.foes[i].mem.set("grounded", g - 1);
        return if g == 2 { "headbutt" } else { "fly" }.to_string();
    }
    w(f, i, &[("peck", 50.0), ("swoop", 20.0), ("caw", 30.0)], &[("peck", 2), ("swoop", 1), ("caw", 1)])
}

fn _book(f: &mut Fight, i: usize) -> String {
    let m = w(f, i, &[("multi", 85.0), ("single", 15.0)], &[("multi", 2), ("single", 1)]);
    if m == "multi" {
        let foe = &mut f.foes[i];
        let stabs = foe.mem.get("stabs", 1) + 1;
        foe.mem.set("stabs", stabs);
        _set(foe, "multi", None, Some(stabs));
    }
    m
}

fn _leader(f: &mut Fight, i: usize) -> String {
    let minions = f.foes.iter().filter(|x| x.alive() && x.minion).count();
    if minions < 2 && f.foes[i].last(1) != ["rally"] {
        return "rally".to_string();
    }
    w(f, i, &[("encourage", 50.0), ("stab", 50.0)], &[("encourage", 1), ("stab", 2)])
}

fn _collector(f: &mut Fight, i: usize) -> String {
    let n = f.foes[i].history.len();
    if n == 0 {
        return "spawn".to_string();
    }
    if n == 3 {
        return "mega_debuff".to_string();
    }
    if !f.foes.iter().any(|x| x.alive() && x.minion) && f.run.rng.random() < 0.25 {
        return "spawn".to_string();
    }
    w(f, i, &[("fireball", 70.0), ("buff", 30.0)], &[("fireball", 2), ("buff", 1)])
}

fn _champ(f: &mut Fight, i: usize) -> String {
    let foe = &mut f.foes[i];
    if foe.hp < foe.max_hp / 2 && !foe.mem.truthy("angry") {
        foe.mem.set_flag("angry", true);
        return "anger".to_string();
    }
    let n = foe.history.len();
    if foe.mem.truthy("angry") {
        return if foe.last(1) != ["execute"] { "execute".to_string() } else { w(f, i, &[("heavy_slash", 50.0), ("face_slap", 50.0)], &[]) };
    }
    if n % 4 == 3 {
        return "taunt".to_string();
    }
    let mut table = vec![("face_slap", 30.0), ("heavy_slash", 30.0), ("gloat", 20.0)];
    if foe.history.iter().filter(|m| *m == "defensive").count() < 2 {
        table.push(("defensive", 20.0));
    }
    w(f, i, &table, &[("defensive", 1), ("gloat", 1)])
}

fn _darkling_death(f: &mut Fight, i: usize) -> bool {
    if !f.foes.iter().enumerate().any(|(n, x)| n != i && x.key == "DARKLING" && !x.gone && !x.half_dead) {
        for x in f.foes.iter_mut() {
            if x.key == "DARKLING" {
                x.gone = true;
            }
        }
        return false;
    }
    let foe = &mut f.foes[i];
    foe.half_dead = true;
    foe.hp = 0;
    foe.mem.set("revive", 2);
    foe.move_name = "regrow".to_string();
    true
}

/// The half-dead rise as the enemies' turn ends: Darklings at half HP two rounds on, the Awakened One reborn at full HP.
pub(crate) fn revive_round(f: &mut Fight) {
    for i in 0..f.foes.len() {
        let x = &mut f.foes[i];
        if x.half_dead && x.key == "DARKLING" {
            let left = x.mem.get("revive", 0) - 1;
            x.mem.set("revive", left);
            if left <= 0 {
                x.half_dead = false;
                x.hp = x.max_hp / 2;
                monsters::choose(f, i);
            }
        } else if x.half_dead && x.key == "AWAKENED_ONE" {
            x.half_dead = false;
            x.hp = x.max_hp;
            x.mem.set_flag("risen", true);
        }
    }
}

/// Fading 5: it loses a stack after each of its turns and dies after the fifth.
fn _transient_end(f: &mut Fight, i: usize) {
    let foe = &mut f.foes[i];
    let fading = foe.powers.get("FADING").copied().unwrap_or(5) - 1;
    foe.powers.put("FADING", fading);
    if fading <= 0 {
        f.kill(i);
    }
}

fn _giant_head(f: &mut Fight, i: usize) -> String {
    let n = f.foes[i].history.len() as i64;
    if n < 4 {
        return w(f, i, &[("count", 50.0), ("glare", 50.0)], &[("count", 2), ("glare", 2)]);
    }
    _set(&mut f.foes[i], "it_is_time", Some(60.min(30 + 5 * (n - 4))), None);
    "it_is_time".to_string()
}

fn _nemesis(f: &mut Fight, i: usize) -> String {
    let foe = &f.foes[i];
    if foe.last(1) != ["scythe"] && !foe.last(2).iter().any(|m| m == "scythe") && f.run.rng.random() < 0.35 {
        return "scythe".to_string();
    }
    w(f, i, &[("attack", 50.0), ("debuff", 50.0)], &[("attack", 2), ("debuff", 1)])
}

fn _awakened_death(f: &mut Fight, i: usize) -> bool {
    if f.foes[i].mem.truthy("reborn") {
        for x in f.foes.iter_mut() {
            // beaten for good: the Cultists flee
            x.gone = true;
        }
        return false;
    }
    let foe = &mut f.foes[i];
    foe.mem.set_flag("reborn", true);
    foe.half_dead = true;
    foe.hp = 0;
    // Its debuffs, Curiosity and Unawakened go; Strength and Regenerate stay. It rises as the enemies' turn ends (revive_round).
    foe.powers.retain(|k, v| k == "REGEN" || k == "STRENGTH" && *v > 0);
    foe.move_name = "rebirth".to_string();
    true
}

fn _awakened(f: &mut Fight, i: usize) -> String {
    let foe = &mut f.foes[i];
    if foe.mem.pop("risen", 0) != 0 {
        return "dark_echo".to_string();
    }
    if foe.mem.truthy("reborn") {
        return w(f, i, &[("sludge", 50.0), ("tackle", 50.0)], &[("sludge", 2), ("tackle", 2)]);
    }
    if foe.history.is_empty() {
        return "slash".to_string();
    }
    w(f, i, &[("slash", 75.0), ("soul_strike", 25.0)], &[("slash", 2), ("soul_strike", 1)])
}

fn _time_eater(f: &mut Fight, i: usize) -> String {
    let foe = &mut f.foes[i];
    if foe.hp < foe.max_hp / 2 && !foe.mem.truthy("hasted") {
        foe.mem.set_flag("hasted", true);
        return "haste".to_string();
    }
    w(f, i, &[("reverberate", 45.0), ("head_slam", 35.0), ("ripple", 20.0)], &[("reverberate", 2), ("head_slam", 1), ("ripple", 1)])
}

fn _haste(f: &mut Fight, i: usize) {
    let foe = &mut f.foes[i];
    foe.hp = foe.hp.max(foe.max_hp / 2);
    for k in ["WEAK", "VULNERABLE", "POISON"] {
        foe.powers.shift_remove(k);
    }
}

fn _spire_growth(f: &mut Fight, i: usize) -> String {
    if !f.pw.on("CONSTRICT") && f.foes[i].last(1) != ["constrict"] {
        return "constrict".to_string();
    }
    w(f, i, &[("quick", 50.0), ("smash", 50.0)], &[("quick", 2), ("smash", 2)])
}

fn _maw(f: &mut Fight, i: usize) -> String {
    if f.foes[i].history.is_empty() {
        return "roar".to_string();
    }
    let m = w(f, i, &[("slam", 30.0), ("nom", 40.0), ("drool", 30.0)], &[("slam", 1), ("nom", 1), ("drool", 1)]);
    if m == "nom" {
        let foe = &mut f.foes[i];
        let hits = 1 + foe.mem.add("noms", 1);
        _set(foe, "nom", None, Some(hits));
    }
    m
}

// ------------------------------------------------------------------ the table

/// key -> the monster's spec.
pub(crate) type Table = IndexMap<String, Rc<Spec>>;

thread_local! {
    static SPECS: Rc<Table> = Rc::new(specs::_specs());
    static ENCOUNTER_TABLE: Rc<HashMap<i64, HashMap<&'static str, Vec<Encounter>>>> = Rc::new(_encounters());
}

/// The table of monsters (the original's `S`).
pub(crate) fn S() -> Rc<Table> {
    SPECS.with(|s| s.clone())
}

/// The Gremlins a gang or the Gremlin Leader draws from (twice as many of the common three).
pub(crate) const GREMLINS: [&str; 8] = ["MAD_GREMLIN", "MAD_GREMLIN", "SNEAKY_GREMLIN", "SNEAKY_GREMLIN", "FAT_GREMLIN", "FAT_GREMLIN", "SHIELD_GREMLIN", "GREMLIN_WIZARD"];
/// The Shapes of act 3.
const SHAPES: [&str; 3] = ["SPIKER", "REPULSOR", "EXPLODER"];

/// An encounter: a list of keys, or a function of the random generator giving one (`name`: what tells it from
/// the others for the "not the last two again" rule, where the original has the function's id).
#[derive(Clone)]
pub(crate) enum Encounter {
    /// These monsters.
    Keys(Vec<&'static str>),
    /// (name, the rule that draws them).
    Drawn(String, Rc<dyn Fn(&mut Random) -> Vec<String>>),
}

fn _encounters() -> HashMap<i64, HashMap<&'static str, Vec<Encounter>>> {
    let mut drawn_n = 0;
    let mut drawn = |rule: Rc<dyn Fn(&mut Random) -> Vec<String>>| {
        drawn_n += 1;
        Encounter::Drawn(format!("drawn{drawn_n}"), rule)
    };
    let keys = |k: &[&'static str]| Encounter::Keys(k.to_vec());
    fn pick(rng: &mut Random, of: &[&str]) -> String {
        rng.choice(of).to_string()
    }
    fn _louses(n: usize) -> Rc<dyn Fn(&mut Random) -> Vec<String>> {
        Rc::new(move |rng| (0..n).map(|_| pick(rng, &["RED_LOUSE", "GREEN_LOUSE"])).collect())
    }
    fn _small_slimes(rng: &mut Random) -> Vec<String> {
        vec![pick(rng, &["ACID_SLIME_M", "SPIKE_SLIME_M"]), pick(rng, &["ACID_SLIME_S", "SPIKE_SLIME_S"])]
    }
    fn shapes(n: usize) -> Rc<dyn Fn(&mut Random) -> Vec<String>> {
        Rc::new(move |rng| (0..n).map(|_| pick(rng, &SHAPES)).collect())
    }
    // act -> pool -> list of encounters
    let act1 = HashMap::from([
        ("weak", vec![keys(&["CULTIST"]), keys(&["JAW_WORM"]), drawn(_louses(2)), drawn(Rc::new(_small_slimes))]),
        (
            "strong",
            vec![
                drawn(Rc::new(|rng| rng.sample(&GREMLINS, 4).into_iter().map(String::from).collect())),
                drawn(Rc::new(|rng| vec![pick(rng, &["ACID_SLIME_L", "SPIKE_SLIME_L"])])),
                keys(&["SPIKE_SLIME_S", "SPIKE_SLIME_S", "SPIKE_SLIME_S", "ACID_SLIME_S", "ACID_SLIME_S"]),
                keys(&["BLUE_SLAVER"]),
                keys(&["RED_SLAVER"]),
                drawn(_louses(3)),
                keys(&["FUNGI_BEAST", "FUNGI_BEAST"]),
                drawn(Rc::new(|rng| vec!["LOOTER".to_string(), pick(rng, &["BLUE_SLAVER", "RED_LOUSE", "ACID_SLIME_M"])])),
                drawn(Rc::new(|rng| vec!["FUNGI_BEAST".to_string(), pick(rng, &["JAW_WORM", "RED_LOUSE"])])),
                keys(&["LOOTER"]),
            ],
        ),
        ("elite", vec![keys(&["GREMLIN_NOB"]), keys(&["LAGAVULIN"]), keys(&["SENTRY", "SENTRY_MID", "SENTRY"])]),
        ("boss", vec![keys(&["SLIME_BOSS"]), keys(&["HEXAGHOST"]), keys(&["THE_GUARDIAN"])]),
    ]);
    let act2 = HashMap::from([
        ("weak", vec![keys(&["SPHERIC_GUARDIAN"]), keys(&["CHOSEN"]), keys(&["SHELLED_PARASITE"]), keys(&["BYRD", "BYRD", "BYRD"]), keys(&["LOOTER", "MUGGER"])]),
        (
            "strong",
            vec![
                keys(&["CHOSEN", "BYRD"]),
                keys(&["CULTIST", "CHOSEN"]),
                keys(&["SENTRY", "SPHERIC_GUARDIAN"]),
                keys(&["SNAKE_PLANT"]),
                keys(&["SNECKO"]),
                keys(&["CENTURION", "MYSTIC"]),
                keys(&["CULTIST", "CULTIST", "CULTIST"]),
                keys(&["SHELLED_PARASITE", "FUNGI_BEAST"]),
            ],
        ),
        (
            "elite",
            vec![
                drawn(Rc::new(|rng| {
                    let mut out = vec!["GREMLIN_LEADER".to_string()];
                    out.extend(rng.sample(&GREMLINS, 2).into_iter().map(String::from));
                    out
                })),
                keys(&["BLUE_SLAVER", "TASKMASTER", "RED_SLAVER"]),
                keys(&["BOOK_OF_STABBING"]),
            ],
        ),
        ("boss", vec![keys(&["BRONZE_AUTOMATON"]), keys(&["THE_COLLECTOR"]), keys(&["THE_CHAMP"])]),
    ]);
    let act3 = HashMap::from([
        ("weak", vec![keys(&["DARKLING", "DARKLING", "DARKLING"]), keys(&["ORB_WALKER"]), drawn(shapes(3))]),
        (
            "strong",
            vec![
                keys(&["SPIRE_GROWTH"]),
                keys(&["TRANSIENT"]),
                drawn(shapes(4)),
                keys(&["MAW"]),
                drawn(Rc::new(|rng| vec!["SPHERIC_GUARDIAN".to_string(), pick(rng, &SHAPES), pick(rng, &SHAPES)])),
                keys(&["JAW_WORM_HORDE", "JAW_WORM_HORDE", "JAW_WORM_HORDE"]),
                keys(&["DARKLING", "DARKLING", "DARKLING"]),
                keys(&["WRITHING_MASS"]),
            ],
        ),
        ("elite", vec![keys(&["GIANT_HEAD"]), keys(&["NEMESIS"]), keys(&["REPTOMANCER", "SNAKE_DAGGER", "SNAKE_DAGGER"])]),
        ("boss", vec![keys(&["AWAKENED_ONE", "CULTIST", "CULTIST"]), keys(&["TIME_EATER"]), keys(&["DONU", "DECA"])]),
    ]);
    let act4 = HashMap::from([("boss", vec![keys(&["CORRUPT_HEART"])])]); // (the boss bench's)
    HashMap::from([(1, act1), (2, act2), (3, act3), (4, act4)])
}

/// act -> pool -> list of encounters.
pub(crate) fn ENCOUNTERS() -> Rc<HashMap<i64, HashMap<&'static str, Vec<Encounter>>>> {
    ENCOUNTER_TABLE.with(|e| e.clone())
}

/// The first fights of an act are drawn from its weak pool.
pub(crate) fn WEAK_FIGHTS(act: i64) -> i64 {
    match act {
        1 => 3,
        2 => 2,
        3 => 2,
        _ => panic!("KeyError: {act}"),
    }
}

/// `MINIONS[key]`: the leaders whose company are minions.
pub(crate) fn MINIONS(key: &str) -> Option<&'static [&'static str]> {
    match key {
        "GREMLIN_LEADER" => Some(&GREMLINS),
        "REPTOMANCER" => Some(&["SNAKE_DAGGER"]),
        _ => None,
    }
}

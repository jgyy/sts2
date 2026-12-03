//! Reading a combat state: intents, powers and what the hand will do at the end of the turn, and the enemies as a plan sees them.

use super::*;

/// `str(d.get(key, ""))`.
pub(super) fn _str_of(d: &Value, key: &str) -> String {
    match d.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(x) => base::str_of(x),
        None => String::new(),
    }
}

/// `int(x or default)`.
pub(super) fn _int_or(v: &Value, default: i64) -> i64 {
    if v.truthy() {
        v.int()
    } else {
        default
    }
}

/// `re.sub(r"_\d+$", "", entity_id)`: the enemy's kind, without its place in the row.
pub(super) fn _kind(entity_id: &str) -> String {
    crate::re!(r"_\d+(\n?)\z").replace(entity_id, "${1}").into_owned()
}

/// Intents that hit us (the Waterfall Giant's last move, a "DeathBlow", too).
pub fn _is_attack(intent: &Value) -> bool {
    let kind = _str_of(intent, "type").to_lowercase();
    kind.contains("attack") || kind.contains("deathblow")
}

/// Damage an intent shows in all ("12x3": 36), 0 for one that does not hit us.
pub fn intent_damage(intent: &Value) -> i64 {
    if !_is_attack(intent) {
        return 0;
    }
    for field in ["label", "description"] {
        let text = intent[field].text();
        if let Some(m) = crate::re!(r"(\d+)\s*[xX×*]\s*(\d+)").captures(&text) {
            return m[1].parse::<i64>().unwrap_or(0) * m[2].parse::<i64>().unwrap_or(0);
        }
        if let Some(m) = crate::re!(r"(\d+)").captures(&text) {
            return m[1].parse::<i64>().unwrap_or(0);
        }
    }
    0
}

/// How many hits an intent shows ("12x3": 3; a plain number: 1), 0 for one that does not hit us.
pub fn intent_hits(intent: &Value) -> i64 {
    if !_is_attack(intent) {
        return 0;
    }
    for field in ["label", "description"] {
        if let Some(m) = crate::re!(r"\d+\s*[xX×*]\s*(\d+)").captures(&intent[field].text()) {
            return m[1].parse::<i64>().unwrap_or(0);
        }
    }
    if intent_damage(intent) != 0 {
        1
    } else {
        0
    }
}

/// Whether a power's id, as the game names it (VULNERABLE_POWER, or Vulnerable in any case), is `power_id`.
fn _names(id: &Value, power_id: &str) -> bool {
    match id {
        Value::String(s) if s.is_ascii() => {
            let (s, p) = (s.as_bytes(), power_id.as_bytes());
            let whole = s.len() >= 6 && s[s.len() - 6..].eq_ignore_ascii_case(b"_POWER");
            if whole {
                s[..s.len() - 6].eq_ignore_ascii_case(p)
            } else {
                s.eq_ignore_ascii_case(p)
            }
        }
        other => {
            let upper = base::str_of(other).to_uppercase();
            upper.strip_suffix("_POWER").unwrap_or(&upper) == power_id
        }
    }
}

/// The number the game shows on a power, named like VULNERABLE_POWER (`blank` if it shows none; None if there is no such power:
/// the original's `missing`, which callers give with `.unwrap_or(missing)`).
pub(super) fn _shown(creature: &Value, power_id: &str, blank: i64) -> Option<i64> {
    for p in creature["status"].list() {
        let named = match p.get("id") {
            Some(id) => _names(id, power_id),
            None => power_id.is_empty(),
        };
        if named {
            return Some(match &p["amount"] {
                Value::Number(n) => n.as_i64().unwrap_or_else(|| n.as_f64().map(base::trunc).unwrap_or(blank)),
                Value::Bool(b) => *b as i64,
                _ => blank,
            });
        }
    }
    None
}

/// Stacks of a power on a creature (1 for a power that shows no number).
pub fn power_amount(creature: &Value, power_id: &str) -> i64 {
    match _shown(creature, power_id, 1) {
        None => 0,
        Some(0) => 1,
        Some(n) => n,
    }
}

/// The creature has this power (any number on it but 0).
pub fn _has_power(creature: &Value, power_id: &str) -> bool {
    power_amount(creature, power_id) != 0
}

/// Stacks of a power, 0 for none (or a negative number).
pub fn _stacks(creature: &Value, power_id: &str) -> i64 {
    power_amount(creature, power_id).max(0)
}

/// Block the player gains by itself when the turn ends (Plating).
pub fn end_of_turn_block(player: &Value) -> i64 {
    _stacks(player, "PLATING")
}

/// A Wither's name, and its level after the "+".
fn _WITHER() -> &'static regex::Regex {
    crate::re!(r"^Wither(?:\+(\d+))?\n?\z")
}

/// A card that hurts if it is still in the hand when the turn ends (`\s*`: the mod turns line breaks into spaces, sometimes two).
fn _HAND_BURN() -> &'static regex::Regex {
    crate::re!(r"(?i)at the end of your turn,\s*if this is in your hand,\s*(?:lose|take)\s+(\d+)\s+(?:hp|damage)")
}

/// Damage we take when our turn ends, before the enemy moves (Disintegration). It eats into Block first.
pub fn end_of_turn_loss(player: &Value) -> i64 {
    _stacks(player, "DISINTEGRATION")
}

/// The level a Wither's name shows ("Wither+2": 2; "Wither": 0), None for any other card.
pub(super) fn _wither_level(name: &str) -> Option<i64> {
    _WITHER().captures(name).map(|w| w.get(1).map(|g| g.as_str().parse::<i64>().unwrap_or(0)).unwrap_or(0))
}

/// Cards that hurt if still in the hand when the turn ends: (hand index, HP, whether Block stops it ("take N damage", not "lose N HP")).
/// An amount of -1 stands for Regret: 1 HP for every card left in the hand.
pub fn hand_burns(player: &Value) -> Vec<(i64, i64, bool)> {
    let mut out = Vec::new();
    for c in player["hand"].list() {
        let text = c["description"].text();
        let m = _HAND_BURN().captures(&text);
        if crate::re!(r"(?i)if this is in your hand,\s*lose 1 hp for each card in your hand").is_match(&text) {
            // (Regret first: its text begins like the others)
            out.push((c["index"].int_or(-1), -1, false));
        } else if let Some(m) = m {
            let mut amount = m[1].parse::<i64>().unwrap_or(0);
            if let Some(level) = _wither_level(&c["name"].text()) {
                // whatever the text says, a Wither has cost 3 for each level
                amount = amount.max(3 * (level + 1));
            }
            out.push((c["index"].int_or(-1), amount, m[0].to_lowercase().contains("damage")));
        }
    }
    out
}

/// HP of the Necrobinder's pet, who takes attacks before she does.
pub fn osty_hp(player: &Value) -> i64 {
    player["pets"].list().iter().filter(|p| p.get("alive").map(|a| a.truthy()).unwrap_or(true)).map(|p| p["hp"].int()).sum()
}

/// Damage a turn some enemies do over a whole fight, where their first intents say much less: it orders whom to hit first (`Enemy.threat`).
/// (The table as written; the one in force, which tests and scripts may replace for a while: `known_threat()`.)
pub static KNOWN_THREAT: LazyLock<IndexMap<&'static str, f64>> = LazyLock::new(|| IndexMap::from([("MAGI_KNIGHT", 22.0), ("FLAIL_KNIGHT", 16.0), ("SPECTRAL_KNIGHT", 12.0), ("ROCKET", 20.0), ("CRUSHER", 13.0), ("BOWLBUG_NECTAR", 19.0)]));
/// Minions to kill before their leader although his death takes them along (most of the damage, in hits too small for read_enemies' rule).
/// (The table as written; the one in force: `is_main_minion`.)
pub const MAIN_MINIONS: [&str; 1] = ["KIN_FOLLOWER"];

thread_local! {
    static _KNOWN_THREAT: RefCell<Option<IndexMap<String, f64>>> = const { RefCell::new(None) };
    static _MAIN_MINIONS: RefCell<Option<BTreeSet<String>>> = const { RefCell::new(None) };
}

/// KNOWN_THREAT as it is in force on this thread.
pub fn known_threat() -> IndexMap<String, f64> {
    _KNOWN_THREAT.with(|t| match &*t.borrow() {
        Some(table) => table.clone(),
        None => KNOWN_THREAT.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
    })
}

/// `KNOWN_THREAT.get(kind)`, of the table in force.
pub(super) fn known_threat_of(kind: &str) -> Option<f64> {
    _KNOWN_THREAT.with(|t| match &*t.borrow() {
        Some(table) => table.get(kind).copied(),
        None => KNOWN_THREAT.get(kind).copied(),
    })
}

/// Another KNOWN_THREAT on this thread from now on (None: the table as written).
pub fn set_known_threat(table: Option<IndexMap<String, f64>>) -> Option<IndexMap<String, f64>> {
    _KNOWN_THREAT.with(|t| t.replace(table))
}

/// Puts the earlier KNOWN_THREAT back when dropped.
#[must_use = "the override ends when this is dropped"]
pub struct KnownThreatGuard(Option<Option<IndexMap<String, f64>>>);

impl Drop for KnownThreatGuard {
    fn drop(&mut self) {
        set_known_threat(self.0.take().unwrap_or(None));
    }
}

/// Another KNOWN_THREAT on this thread until the guard is dropped (`mock.patch.object(battle, "KNOWN_THREAT", table)`).
pub fn with_known_threat(table: IndexMap<String, f64>) -> KnownThreatGuard {
    KnownThreatGuard(Some(set_known_threat(Some(table))))
}

/// `kind in MAIN_MINIONS`, of the table in force.
pub(super) fn is_main_minion(kind: &str) -> bool {
    _MAIN_MINIONS.with(|t| match &*t.borrow() {
        Some(table) => table.contains(kind),
        None => MAIN_MINIONS.contains(&kind),
    })
}

/// Another MAIN_MINIONS on this thread from now on (None: the table as written).
pub fn set_main_minions(table: Option<BTreeSet<String>>) -> Option<BTreeSet<String>> {
    _MAIN_MINIONS.with(|t| t.replace(table))
}

/// Puts the earlier MAIN_MINIONS back when dropped.
#[must_use = "the override ends when this is dropped"]
pub struct MainMinionsGuard(Option<Option<BTreeSet<String>>>);

impl Drop for MainMinionsGuard {
    fn drop(&mut self) {
        set_main_minions(self.0.take().unwrap_or(None));
    }
}

/// Another MAIN_MINIONS on this thread until the guard is dropped (`mock.patch.object(battle, "MAIN_MINIONS", set())`).
pub fn with_main_minions(table: &[&str]) -> MainMinionsGuard {
    MainMinionsGuard(Some(set_main_minions(Some(table.iter().map(|k| k.to_string()).collect()))))
}

/// In a fight with a KNOWN_THREAT enemy, what damage on each is worth: by kill order (threat over health left), a point on the
/// first brings all the deaths after it sooner and is worth the whole threat, one on the last only its own.
pub(super) fn _set_focus(enemies: &mut [Enemy]) {
    let mut order: Vec<usize> = (0..enemies.len()).filter(|&i| enemies[i].alive() && !enemies[i].minion && !enemies[i].spent).collect();
    if order.len() < 2 || !order.iter().any(|&i| enemies[i].threat != 0.0 && known_threat_of(&_kind(&enemies[i].entity_id)).is_some()) {
        return;
    }
    let floor = FOCUS_FLOOR.get();
    let left = |e: &Enemy| ((1.max(e.hp - e.doom) + e.block) as f64) / (if e.vulnerable { 1.5 } else { 1.0 });
    base::sort_by_key(&mut order, |&i| -fmax(enemies[i].threat, floor) / left(&enemies[i]));
    let total = base::fsum(order.iter().map(|&i| fmax(enemies[i].threat, floor)));
    for n in 0..order.len() {
        let rest = base::fsum(order[n..].iter().map(|&o| fmax(enemies[o].threat, floor)));
        enemies[order[n]].focus = rest / total;
    }
}

/// A Reactive enemy's new intent as the shown ones are: its Strength (3 hits' worth), our Vulnerable, its Weak, Wrath.
pub(super) fn _reroll(e: &Value, player: &Value, base: i64) -> i64 {
    if !_has_power(e, "REACTIVE") {
        return 0;
    }
    let hit = ((base + 3 * _stacks(e, "STRENGTH")) as f64) * (if _has_power(player, "VULNERABLE") { 1.5 } else { 1.0 }) * (if _has_power(e, "WEAK") { 0.75 } else { 1.0 });
    base::round(hit * (if player["stance"].text().to_uppercase() == "WRATH" { 2.0 } else { 1.0 }))
}

/// The living enemies of a combat state, as a plan sees them.
pub fn read_enemies(state: &Value) -> Vec<Enemy> {
    let mut out: Vec<Enemy> = Vec::new();
    let player = &state["player"];
    let listed = state["battle"]["enemies"].list();
    let ids: Vec<String> = listed.iter().map(|e| base::str_of(&e["entity_id"])).collect();
    let mut raw: HashMap<&str, &Value> = HashMap::new();
    for (id, e) in ids.iter().zip(listed) {
        raw.insert(id.as_str(), e);
    }
    let seen: &Value = if state["state_type"].as_str() == Some("monster") { &state["_threat"] } else { &Value::Null };
    let rounds = 1.max(_int_or(&state["battle"]["round"], 1) - 1);
    for (id, e) in ids.iter().zip(listed) {
        let hp = e["hp"].int();
        if hp <= 0 {
            continue;
        }
        // Damage a turn so far; one that attacks and Buffs itself in the same move is growing: what it does now and half again.
        let intents = e["intents"].list();
        let kinds: Vec<String> = intents.iter().map(|i| _str_of(i, "type").to_lowercase()).collect();
        let grows = kinds.iter().any(|k| k.contains("buff") && !k.contains("debuff")) && intents.iter().any(_is_attack);
        let mut threat = match seen.get(id.as_str()) {
            Some(x) => x.float(),
            None => 0.0,
        };
        if grows && seen.truthy() {
            threat = 1.5 * fmax(threat, intents.iter().map(intent_damage).sum::<i64>() as f64);
        }
        threat = fmax(threat, known_threat_of(&_kind(id)).unwrap_or(0.0));
        let shift = if MODE_SHIFTS.get() { _stacks(e, "MODE_SHIFT") } else { 0 };
        let shift = if shift < hp { shift } else { 0 }; // (it dies before it can close up)
        let half = e["max_hp"].int() / 2;
        let split = if SPLITS.get() && _has_power(e, "SPLIT") && hp > half { half } else { 0 };
        let spent = hp >= BEYOND_REACH.get(); // (the Waterfall Giant, once killed, stands on 999,999,999 HP for the turn it takes to blow up)
        let or = |a: i64, b: &dyn Fn() -> i64| if a != 0 { a } else { b() };
        out.push(Enemy {
            entity_id: Arc::from(id.as_str()),
            hp,
            spent,
            block: e["block"].int(),
            vulnerable: _has_power(e, "VULNERABLE"),
            weak: _has_power(e, "WEAK"),
            vuln_turns: _stacks(e, "VULNERABLE"),
            weak_turns: _stacks(e, "WEAK"),
            slippery: _stacks(e, "SLIPPERY"),
            damage_mult: if spent {
                0.0
            } else if _has_power(e, "FLUTTER") || _has_power(e, "SOAR") {
                0.5
            } else {
                1.0
            },
            hit_cap: if _has_power(e, "INTANGIBLE") { 1 } else { _stacks(e, "HARD_TO_KILL") }, // (Intangible: every hit takes 1 HP)
            enrage: _stacks(e, "ENRAGE"),
            curious: _stacks(e, "CURIOSITY"),
            thorns: _stacks(e, "THORNS"),
            revives: _has_power(e, "ILLUSION"),
            stun_at: if shift != 0 { hp - shift } else { or(_stacks(e, "PLOW"), &|| or(_stacks(e, "SHRIEK"), &|| split)) },
            closes: if shift != 0 { CLOSE_UP_BLOCK } else { 0 },
            ravenous: if RAVENS.get() { _stacks(e, "RAVENOUS") } else { 0 },
            shell: _shown(e, "HARDENED_SHELL", 0).unwrap_or(-1),
            slow: _shown(e, "SLOW", 0).unwrap_or(-1),
            minion: _has_power(e, "MINION"),
            keeps_block: _has_power(e, "BURROWED") || (_has_power(e, "BARRICADE") && !BARRICADE_HOLDS.get()),
            barricade: _has_power(e, "BARRICADE") && BARRICADE_HOLDS.get(),
            artifact: _stacks(e, "ARTIFACT"),
            poison: _stacks(e, "POISON"),
            doom: _stacks(e, "DOOM"),
            incoming: intents.iter().map(intent_damage).sum(),
            incoming_hits: intents.iter().map(intent_hits).sum(),
            vuln_mult: if _has_power(e, "DEBILITATE") { 2.0 } else { 1.5 },
            weak_cut: if _has_power(e, "DEBILITATE") { 0.5 } else { 0.75 },
            weak_mult: if _has_power(player, "TRACKING") { 1.5 } else { 1.0 },
            scar: 8.0 * (_has_power(e, "PAPER_CUTS") as i64 as f64) + STAB_SCAR.get() * (_has_power(e, "PAINFUL_STABS") as i64 as f64) + SUCK_SCAR.get() * (_has_power(e, "SUCK") as i64 as f64),
            rage: _has_power(e, "CRAB_RAGE"),
            respawns: _stacks(e, "STOCK"),
            adapts: _has_power(e, "ADAPTABLE"),
            asleep: _stacks(e, "ASLEEP"),
            imbalanced: _has_power(e, "IMBALANCED"),
            reacts: _reroll(e, player, REACTIVE_HIT.get()),
            reacts_worst: if player["hp"].int() < REACTIVE_SAFE_HP.get() { _reroll(e, player, REACTIVE_WORST.get()) } else { 0 },
            hang: _stacks(e, "HANG"),
            threat,
            hive: _stacks(e, "PERSONAL_HIVE"),
            flutter: _stacks(e, "FLUTTER"),
            thief: _has_power(e, "SWIPE"),
            reattach: _stacks(e, "REATTACH"),
            grows: fmax((_stacks(e, "RITUAL") + _stacks(e, "TERRITORIAL")) as f64, _stacks(e, "STRENGTH") as f64 / rounds as f64),
            skittish: if e["block"].int() != 0 { 0 } else { or(_stacks(e, "SKITTISH"), &|| _stacks(e, "CURL_UP")) },
            max_hp: e["max_hp"].int(),
            impaled: _stacks(e, "IMPALED"),
            marked: if FOOL_READS.get() { _stacks(e, "DISLIKE_YOU") } else { 0 },
            serrated: 1.0 + _stacks(player, "SERRATED_ARROWS") as f64 / 100.0,
            beat: _stacks(e, "BEAT_OF_DEATH"),
            malleable: _stacks(e, "MALLEABLE"),
            // (not once the blast is its intent: it is in `incoming` then)
            // (as its intent shows the blow: with our Vulnerable and Wrath in it)
            shifting: if SHIFTING.get() && _has_power(e, "SHIFTING") { (if _has_power(player, "VULNERABLE") { 1.5 } else { 1.0 }) * (if player["stance"].text().to_uppercase() == "WRATH" { 2.0 } else { 1.0 }) } else { 0.0 },
            fading: SHIFTING.get() && _has_power(e, "FADING"),
            spores: SELF_VULN.get() && _has_power(e, "SPORE_CLOUD"),
            fuse: match _stacks(e, "EXPLOSIVE") {
                1 if _has_power(player, "INTANGIBLE") => 1,
                1 => EXPLOSION,
                _ => 0,
            },
            blast: if crate::fight::bosses::eruption::ERUPTION.get() && (!spent || intents.iter().map(intent_damage).sum::<i64>() == 0) { _stacks(e, "STEAM_ERUPTION") } else { 0 },
            ..Enemy::default()
        });
    }
    // Surrounded: we face whoever we targeted last, and the one behind us hits 50% harder. The fight starts with us facing right.
    if _has_power(player, "SURROUNDED") {
        let facing = &state["_facing"];
        for e in out.iter_mut() {
            let was = raw[&*e.entity_id];
            let left = _has_power(was, "BACK_ATTACK_LEFT");
            e.flanker = left || _has_power(was, "BACK_ATTACK_RIGHT");
            if e.flanker {
                // (the first game's mod says who is behind: CommunicationMod's play turns us as a click would, see speedmod.rs)
                e.behind = if was.has("behind") {
                    was["behind"].truthy()
                } else {
                    match facing.as_str() {
                        Some(f) if raw.contains_key(f) => &*e.entity_id != f,
                        _ => left,
                    }
                };
            }
        }
    }
    // Minions leave when their leader dies, so he is normally the target; not when a minion with far less HP deals all the damage.
    _set_focus(&mut out);
    if out.iter().any(|e| !e.minion) {
        let leader_hp: i64 = out.iter().filter(|e| !e.minion).map(|e| e.hp + e.block).sum();
        let leader_hits: i64 = out.iter().filter(|e| !e.minion).map(|e| e.incoming).sum();
        for e in out.iter_mut() {
            let hard = e.incoming as f64 / (if e.weak { e.weak_cut } else { 1.0 }) >= 15.0; // (its hit as it would be without our Weak)
            if e.minion && hard && e.incoming > 2 * leader_hits && (e.hp + e.block) as f64 <= 0.6 * leader_hp as f64 {
                e.main_threat = true;
            } else if e.minion && is_main_minion(&_kind(&e.entity_id)) {
                e.main_threat = true; // (worth what the leader is: the health order then takes it first while he is far from dead)
            }
        }
    }
    out
}

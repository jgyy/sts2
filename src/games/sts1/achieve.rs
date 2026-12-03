//! The first game's Steam achievements (46: our sts2botachieve mod lets them through while it is modded), which of them are
//! still to earn, and what the bot does differently for them. The game keeps its own record of those earned in
//! preferences/STSAchievements; the live bot follows it (`follow`), tests and model runs never do, so for them nothing changes.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;

use crate::base::JsonExt;
use crate::logging::Logger;

static LOG: Logger = Logger::new("sts2bot.sts1");

/// Every achievement, in the game's own order (AchievementGrid).
#[rustfmt::skip]
pub const ALL: [&str; 46] = [
    "SHRUG_IT_OFF", "PURITY", "COME_AT_ME", "THE_PACT", "ADRENALINE", "POWERFUL", "JAXXED", "IMPERVIOUS", "BARRICADED", "CATALYST", "PLAGUE",
    "NINJA", "INFINITY", "YOU_ARE_NOTHING", "PERFECT", "ONE_RELIC", "SPEED_CLIMBER", "ASCEND_0", "ASCEND_10", "ASCEND_20", "MINIMALIST", "DONUT",
    "COMMON_SENSE", "FOCUSED", "LUCKY_DAY", "NEON", "TRANSIENT", "GUARDIAN", "GHOST_GUARDIAN", "SLIME_BOSS", "AUTOMATON", "COLLECTOR", "CHAMP",
    "CROW", "SHAPES", "TIME_EATER", "RUBY", "EMERALD", "SAPPHIRE", "AMETHYST", "RUBY_PLUS", "EMERALD_PLUS", "SAPPHIRE_PLUS", "AMETHYST_PLUS",
    "THE_ENDING", "ETERNAL_ONE",
];

/// Each character's achievement for beating act 3 (the death screen grants it only for a victory there, so a run that goes
/// on to act 4 and dies earns nothing) and the one for the Heart.
pub const WINS: [(&str, &str, &str); 4] =
    [("IRONCLAD", "RUBY", "RUBY_PLUS"), ("THE_SILENT", "EMERALD", "EMERALD_PLUS"), ("DEFECT", "SAPPHIRE", "SAPPHIRE_PLUS"), ("WATCHER", "AMETHYST", "AMETHYST_PLUS")];

const LOOK_EVERY: Duration = Duration::from_secs(2); // (the record is read again at most this often, and only once it has changed)

struct Record {
    path: PathBuf,
    looked: Option<Instant>,
    stamp: Option<SystemTime>,
    held: BTreeSet<String>,
    grew: Instant, // (the last time the record held more than before; at first, when it was first followed)
}

impl Record {
    fn read(&mut self) -> BTreeSet<String> {
        if self.looked.is_none_or(|t| t.elapsed() >= LOOK_EVERY) {
            self.looked = Some(Instant::now());
            let stamp = std::fs::metadata(&self.path).and_then(|m| m.modified()).ok();
            if stamp != self.stamp {
                self.stamp = stamp;
                let read: Option<Value> = std::fs::read_to_string(&self.path).ok().and_then(|t| serde_json::from_str(&t).ok());
                let on = |v: &Value| v.text() == "true" || v.as_bool() == Some(true);
                let held: BTreeSet<String> = read.map(|v| v.entries().filter(|(_, v)| on(v)).map(|(k, _)| k.clone()).collect()).unwrap_or_default();
                if !self.held.is_empty() && held.len() > self.held.len() {
                    self.grew = Instant::now();
                }
                self.held = held;
            }
        }
        self.held.clone()
    }
}

thread_local! {
    static RECORD: RefCell<Option<Record>> = const { RefCell::new(None) }; // (the bot decides on one thread)
}

/// From now on (on this thread), read the achievements earned from this file (the game's preferences/STSAchievements).
pub fn follow(path: PathBuf) {
    RECORD.with(|r| *r.borrow_mut() = Some(Record { path, looked: None, stamp: None, held: BTreeSet::new(), grew: Instant::now() }));
}

/// The record is followed (the live bot): only then does anything here change what the bot does.
pub fn following() -> bool {
    RECORD.with(|r| r.borrow().is_some())
}

/// The achievements earned so far (none when the record is not followed).
pub fn held() -> BTreeSet<String> {
    RECORD.with(|r| r.borrow_mut().as_mut().map(Record::read).unwrap_or_default())
}

/// Still to earn, and the record is followed.
pub fn wanted(key: &str) -> bool {
    following() && !held().contains(key)
}

/// Act 4's keys are worth having in this run (`game`: CommunicationMod's game state): always, unless the record is followed and
/// either the character's Heart achievement is held (Ruby+ and the like; The Ending asks for the Ironclad's, Silent's and
/// Defect's, VictoryScreen's constructor) or the run is for something the act 3 boss's death decides: the character's act 3 win
/// still to earn (its achievement comes only with a victory there), a challenge, or a climb above Ascension 0. The keys'
/// Recalls, burning elite and chest relic would only make that less likely.
pub fn keys_wanted(game: &Value) -> bool {
    let class = game["class"].text().to_uppercase();
    let mine = WINS.iter().find(|(c, _, _)| *c == class);
    let win_open = mine.is_some_and(|(_, win, _)| wanted(win));
    let heart_open = mine.is_none_or(|(_, _, plus)| wanted(plus));
    !following() || (heart_open && !(win_open || aim(game) != Aim::Plain || game["ascension_level"].int() > 0))
}

/// What a run is played for besides the win: a challenge an achievement still asks for, or nothing more. A challenge is judged
/// as the act 3 boss dies (AbstractMonster.onFinalBossVictoryLogic), whatever act 4 brings after.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    Plain,
    /// Common Sense: no Uncommon or Rare card in the deck
    CommonSense,
    /// Who Needs Relics?: one relic only (the starting one)
    OneRelic,
    /// Minimalist: five cards or fewer (every removal there is, no card but a few that carry a fight alone)
    Minimalist,
}

/// The challenges, in the order they are taken up: Minimalist only once the other two are held (it has the least hope).
pub const CHALLENGES: [(&str, Aim); 3] = [("COMMON_SENSE", Aim::CommonSense), ("ONE_RELIC", Aim::OneRelic), ("MINIMALIST", Aim::Minimalist)];

/// Cards a Minimalist run takes, by character (the game's names, upper case, words joined by "_"): ones that win fights
/// from a deck of five, drawn every turn.
#[rustfmt::skip]
pub const MINIMAL: &[(&str, &[&str])] = &[
    ("IRONCLAD", &["DEMON_FORM", "LIMIT_BREAK", "REAPER", "FEED", "OFFERING", "IMPERVIOUS", "INFLAME", "BLUDGEON", "WHIRLWIND", "SHRUG_IT_OFF",
                   "BATTLE_TRANCE", "BARRICADE", "ENTRENCH", "FLAME_BARRIER", "SPOT_WEAKNESS", "HEAVY_BLADE", "UPPERCUT", "CARNAGE", "METALLICIZE"]),
    ("THE_SILENT", &["WRAITH_FORM", "AFTER_IMAGE", "NOXIOUS_FUMES", "CATALYST", "DEADLY_POISON", "FOOTWORK", "ADRENALINE", "MALAISE", "PIERCING_WAIL",
                     "GLASS_KNIFE", "DIE_DIE_DIE", "BURST", "LEG_SWEEP", "BACKFLIP", "BLADE_DANCE", "ACCURACY", "INFINITE_BLADES", "BULLET_TIME"]),
    ("DEFECT", &["ECHO_FORM", "BIASED_COGNITION", "DEFRAGMENT", "GLACIER", "ELECTRODYNAMICS", "BUFFER", "CAPACITOR", "LOOP", "COOLHEADED",
                 "BALL_LIGHTNING", "COLD_SNAP", "HYPERBEAM", "METEOR_STRIKE", "SELF_REPAIR", "STORM", "CHARGE_BATTERY", "TURBO", "DOUBLE_ENERGY"]),
    ("WATCHER", &["RUSHDOWN", "MENTAL_FORTRESS", "TALK_TO_THE_HAND", "WALLOP", "RAGNAROK", "WISH", "OMNISCIENCE", "DEVA_FORM", "FASTING",
                  "TANTRUM", "INNER_PEACE", "BRILLIANCE", "LIKE_WATER", "DEVOTION", "EMPTY_FIST", "FLURRY_OF_BLOWS", "CUT_THROUGH_FATE"]),
];
/// A Minimalist run takes a card only once its deck is down to this many.
pub const MINIMAL_PICK_AT: usize = 6;
/// Relics that put cards in the deck (or copy one): not for a Minimalist run.
pub const ADDS_CARDS: &str = "calling_bell tiny_house necronomicon orrery dollys_mirror dolly_s_mirror cursed_key"; // (lower case: these ids are the second game's too, and its coverage audit counts the upper-case words in the code)

thread_local! {
    static SAID: RefCell<i64> = const { RefCell::new(0) }; // (the seed whose aim was last written to the log)
}

/// This run's aim (`game`: CommunicationMod's game state), by its seed: with n challenges still to earn, of every n + 1 runs one
/// is plain and each other takes one of them. A Daily Climb is played for its own win only.
pub fn aim(game: &Value) -> Aim {
    let seed = game["seed"].as_i64().unwrap_or(0);
    if !following() || seed == 0 || game["daily"].truthy() {
        return Aim::Plain;
    }
    // Who Needs Relics? for the Silent alone (2026-12-02: its runs reached the act 3 boss 3 times in 13, the others' 0 in 39)
    let silent = game["class"].text().is_empty() || game["class"].text().eq_ignore_ascii_case("THE_SILENT");
    let suits = |a: &Aim| *a != Aim::OneRelic || silent;
    // Minimalist once the character's other challenges are held, and in one run in four (it has the least hope)
    let later = wanted("COMMON_SENSE") || (wanted("ONE_RELIC") && silent);
    let open: Vec<Aim> = CHALLENGES.iter().filter(|(k, a)| wanted(k) && (*a != Aim::Minimalist || !later) && suits(a)).map(|(_, a)| *a).collect();
    // (plain runs three in four when a Minimalist is open, or the character's Heart win is still to earn: 2026-12-03, the Silent's
    // One Relic runs had won 0 of 65, its plain ones reached the Heart 10 times in 79, and its Heart win is two achievements more)
    let class = game["class"].text().to_uppercase();
    let heart_open = WINS.iter().any(|(c, _, plus)| *c == class && wanted(plus));
    let plain = if open.contains(&Aim::Minimalist) || heart_open { 3 } else { 1 };
    let slots: Vec<Aim> = std::iter::repeat_n(Aim::Plain, plain).chain(open).collect();
    let aim = slots[seed.rem_euclid(slots.len() as i64) as usize];
    if SAID.with(|s| s.replace(seed)) != seed && aim != Aim::Plain {
        crate::log_info!(LOG, "achievement run: {:?}", aim);
    }
    aim
}

/// The game's name for a card as MINIMAL has it ("Talk to the Hand+" -> TALK_TO_THE_HAND).
pub fn name_key(name: &str) -> String {
    name.trim_end_matches('+').to_uppercase().replace([' ', '-'], "_")
}

/// A card (CommunicationMod's) this run's aim will not have in the deck.
pub fn refuses_card(game: &Value, card: &Value) -> bool {
    match aim(game) {
        Aim::CommonSense => matches!(card["rarity"].text().to_uppercase().as_str(), "UNCOMMON" | "RARE"),
        Aim::Minimalist => {
            let class = game["class"].text().to_uppercase();
            let listed = MINIMAL.iter().any(|(c, cards)| *c == class && cards.contains(&name_key(&card["name"].text()).as_str()));
            !(listed && game["deck"].list().len() <= MINIMAL_PICK_AT)
        }
        _ => false,
    }
}

/// This run's aim will not have another relic.
pub fn refuses_relics(game: &Value) -> bool {
    aim(game) == Aim::OneRelic
}

/// This relic (its id, as key_of gives it) is not for this run's aim: any in a run with one relic; in a Minimalist run one that
/// brings cards.
pub fn refuses_relic(game: &Value, id: &str) -> bool {
    match aim(game) {
        Aim::OneRelic => true,
        Aim::Minimalist => ADDS_CARDS.split_whitespace().any(|r| r.eq_ignore_ascii_case(id)),
        _ => false,
    }
}

/// A Minimalist run keeps its gold for card removal: the Merchant's relics, potions and cards are not for it (cards it would take
/// aside, `refuses_card`).
pub fn saves_gold(game: &Value) -> bool {
    aim(game) == Aim::Minimalist
}

/// An event's option this run's aim would be broken by, from its words (the game's: every option that gives a relic says
/// "relic", the Book or the Golden Idol; trading one away keeps the count).
pub fn refuses_option(game: &Value, event_id: &str, text: &str) -> bool {
    let low = text.to_lowercase();
    match aim(game) {
        // (Neow's swap of the starting relic for a boss one is refused too: three runs in a row it gave Calling Bell, whose relic
        // screen then left no command but key/click, 2026-12-03)
        Aim::OneRelic => (low.contains("relic") || low.contains("obtain the book") || low.contains("obtain golden idol")) && !low.contains("lose this relic"),
        Aim::CommonSense => {
            ["rare", "colorless", "transform", "take and give"].iter().any(|w| low.contains(w)) || (event_id.contains("MATCH") && low.contains("play"))
        }
        // Nothing that adds a card (a curse, a copy, one to choose); at Neow only a removal while one is offered (when none is,
        // every option is refused and the event's own rule chooses).
        Aim::Minimalist => {
            let gains = low.contains("obtain") && !["relic", "potion", "gold", "max hp"].iter().any(|w| low.contains(w));
            gains || ["curse", "duplicate", "copy", "choose a card", "take and give"].iter().any(|w| low.contains(w))
                || (event_id.contains("NEOW") && !low.contains("remove")) || (event_id.contains("MATCH") && low.contains("play"))
        }
        Aim::Plain => false,
    }
}

/// Cards that make an achievement still to earn possible, by character (the game's id; "" for anyone): what a card reward or a
/// shop adds to such a card's worth (decks.rs' scale, where 3-4 is the bar for taking one and a fine card is 6-8).
#[rustfmt::skip]
pub const LEANS: &[(&str, &str, f64, &[&str])] = &[
    ("THE_SILENT", "CATALYST", 3.0, &["Catalyst"]),
    ("THE_SILENT", "CATALYST", 1.0, &["Deadly Poison", "Noxious Fumes", "Bouncing Flask", "Crippling Cloud", "Envenom"]),
    ("THE_SILENT", "NINJA", 1.5, &["Blade Dance", "Cloak and Dagger", "Storm of Steel", "Infinite Blades", "Accuracy"]),
    ("THE_SILENT", "INFINITY", 0.5, &["Blade Dance", "Storm of Steel", "After Image", "Acrobatics", "Prepared", "Tools of the Trade"]),
    ("DEFECT", "FOCUSED", 2.5, &["Defragment", "Biased Cognition", "Consume"]),
    ("DEFECT", "NEON", 1.5, &["Fusion", "Recursion"]),
    ("IRONCLAD", "JAXXED", 2.0, &["Limit Break", "Demon Form"]),
    ("IRONCLAD", "JAXXED", 0.5, &["Inflame", "Spot Weakness"]),
    ("IRONCLAD", "BARRICADED", 2.5, &["Barricade", "Entrench"]),
    ("IRONCLAD", "IMPERVIOUS", 1.0, &["Barricade", "Entrench", "Impervious", "Metallicize"]),
    ("IRONCLAD", "DONUT", 2.0, &["Feed"]),
    ("IRONCLAD", "PURITY", 1.0, &["Fiend Fire", "Corruption"]),
    ("WATCHER", "INFINITY", 1.0, &["Rushdown", "Tantrum", "Flurry of Blows", "Inner Peace", "Mental Fortress"]),
    ("", "POWERFUL", 0.5, &[
        "Inflame", "Metallicize", "Demon Form", "Barricade", "Feel No Pain", "Dark Embrace", "Corruption", "Rupture", "Juggernaut", "Combust", "Evolve",
        "Fire Breathing", "Brutality", "Berserk", "Noxious Fumes", "Footwork", "Infinite Blades", "Accuracy", "After Image", "Envenom", "A Thousand Cuts",
        "Caltrops", "Well-Laid Plans", "Wraith Form", "Tools of the Trade", "Defragment", "Capacitor", "Loop", "Static Discharge", "Storm", "Heatsinks",
        "Hello World", "Self Repair", "Buffer", "Echo Form", "Electrodynamics", "Machine Learning", "Creative AI", "Biased Cognition", "Mental Fortress",
        "Rushdown", "Like Water", "Nirvana", "Foresight", "Study", "Battle Hymn", "Devotion", "Establishment", "Fasting", "Master Reality", "Deva Form",
    ]),
];

/// What the achievements still to earn add to a card's worth for this character (`who`: the game's id, as IRONCLAD, or its name,
/// as The Ironclad; `name`: the card's, an upgrade's "+" and all), what the boss bench says of it (`bench`), and what fighting
/// this act's boss with it says on a card reward screen (rollout.rs). Nothing while the record is not followed (only the live bot
/// follows it).
pub fn lean(who: &str, name: &str) -> f64 {
    if !following() {
        return 0.0;
    }
    let rollout = super::rollout::shift(name);
    let (who, name) = (who.to_uppercase().replace(' ', "_"), name.trim_end_matches('+'));
    let fits = |c: &str| c.is_empty() || who == c || who == format!("THE_{c}");
    let held = held();
    let lean: f64 = LEANS.iter().filter(|(c, key, _, cards)| fits(c) && !held.contains(*key) && cards.contains(&name)).map(|(_, _, w, _)| w).sum();
    lean + bench(&who, name) + rollout
}

/// The boss bench's word on a card (scripts bosses/deckbench, the live decks against the act 2 and 3 bosses in the model): its
/// gain in fights won there over its pool's average, as rating points (bench_cards.json: names as `name_key` writes them, `who` as
/// lean normalises it). Mostly 0.1 a point of fights won, at most 1; eight of the Silent's at 0.5 a point, the act 2 and 3 benches'
/// mean, where the live record agreed (2026-12-03: its act 2 boss won 65% at A0 against the others' 69-74%; Leg Sweep +2.4/+8.8
/// points, Deadly Poison -3.2/-1.8, a Strike less +2.5/+2.9).
pub fn bench(who: &str, name: &str) -> f64 {
    static TABLE: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| serde_json::from_str(include_str!("bench_cards.json")).unwrap_or_default());
    let who = if who == "THE_SILENT" { who } else { who.trim_start_matches("THE_") };
    TABLE[who][name_key(name)].as_f64().unwrap_or(0.0)
}

/// Hold the attacks back (`stall`'s state: the hand's attacks unplayable), so that the last enemy of an ordinary fight lives on
/// while a scaling engine builds up to an achievement still to earn: Jaxxed (50 Strength) with Demon Form running, Barricaded
/// (999 Block) with Barricade running, Purity (three cards left) with Corruption, Focused (25 Focus) with Consume in the deck.
/// Only while the fight is safe: one enemy left whose blows this turn are under a quarter of
/// our HP, which is at half or more, and for at most STALL_ROUNDS rounds.
pub fn stall(state: &Value) -> Option<Value> {
    if let Some(saved) = save_donu(state) {
        return Some(saved);
    }
    if !following() || state["state_type"] != "monster" || !state["battle"]["is_play_phase"].truthy() || state["battle"]["round"].int() > STALL_ROUNDS {
        return None;
    }
    let player = &state["player"];
    let (hp, max_hp) = (player["hp"].int(), player["max_hp"].int().max(1));
    let enemies = crate::fight::battle::read_enemies(state);
    let held = held();
    let power = |id: &str| crate::fight::battle::power_amount(player, id);
    // (Purity: Corruption exhausts each Skill played, so with three Attacks or fewer the piles run down to them; Focused: Consume,
    // played again each time it comes round)
    let piles: Vec<&Value> = ["hand", "draw_pile", "discard_pile"].iter().flat_map(|p| player[*p].list()).collect();
    let kind = |t: &str| piles.iter().filter(|c| c["type"] == t).count();
    let growing = (!held.contains("JAXXED") && power("DEMON_FORM") > 0 && power("STRENGTH") < 50)
        || (!held.contains("BARRICADED") && power("BARRICADE") != 0 && player["block"].int() < 999) // (Barricade and Corruption show -1)
        || (!held.contains("PURITY") && power("CORRUPTION") != 0 && kind("Attack") <= 3 && piles.len() > 3 && kind("Skill") + kind("Power") > 0)
        || (!held.contains("FOCUSED") && (1..25).contains(&power("FOCUS")) && piles.iter().any(|c| name_key(&c["name"].text()) == "CONSUME"));
    if !growing || enemies.len() != 1 || 2 * hp < max_hp || 4 * enemies[0].incoming >= hp {
        return None;
    }
    let mut held_back = state.clone();
    for c in held_back["player"]["hand"].as_array_mut().into_iter().flatten() {
        if c["type"] == "Attack" {
            c["can_play"] = Value::Bool(false);
        }
    }
    Some(held_back)
}

pub const STALL_ROUNDS: i64 = 40;

/// Ooh Donut! (Feed's blow the one that kills Donu), while Feed is in the deck but not in hand. With Deca alive and Donu within
/// three Feeds, Donu is shown at 999 HP, so that the attacks go to Deca. Donu alone (and waiting safe, as `stall`): he is shown
/// with a Feed's blow less HP, so that the attacks take him down to it and no further, and no attack that could kill him by
/// itself is played; once he is down to it, the attacks wait for Feed. (2026-12-03: an Ironclad took Donu alone from 124 to 61
/// and then from 53 to dead with a Strike, Feed in the draw pile: the old hold began only within three Feeds.)
pub fn save_donu(state: &Value) -> Option<Value> {
    if !following() || held().contains("DONUT") || !state["battle"]["is_play_phase"].truthy() {
        return None;
    }
    let player = &state["player"];
    let is_feed = |c: &Value| name_key(&c["name"].text()) == "FEED";
    let piles: Vec<&Value> = ["hand", "draw_pile", "discard_pile"].iter().flat_map(|p| player[*p].list()).collect();
    if player["hand"].list().iter().any(|c| is_feed(c)) {
        return None; // (Feed in hand: fight_play kills with it when it can)
    }
    let up = piles.iter().filter(|c| is_feed(c)).map(|c| c["name"].text().ends_with('+') as i64).max()?;
    let power = |who: &Value, id: &str| crate::fight::battle::power_amount(who, id);
    let weak = if power(player, "WEAK") > 0 { 0.75 } else { 1.0 };
    let blow = ((10 + 2 * up + power(player, "STRENGTH")) as f64 * weak) as i64; // (the least Feed deals now)
    let enemies: Vec<_> = crate::fight::battle::read_enemies(state).into_iter().filter(|e| e.hp > 0).collect();
    let donu = enemies.iter().find(|e| e.entity_id.starts_with("DONU"))?;
    let left = donu.hp + donu.block;
    let alone = enemies.len() == 1;
    if !alone && left > 3 * blow {
        return None; // (Donu still high: nothing to save yet)
    }
    let (hp, max_hp) = (player["hp"].int(), player["max_hp"].int().max(1));
    if alone && (2 * hp < max_hp || 4 * donu.incoming >= hp) {
        return None; // (not safe to wait: finish it)
    }
    let raw_donu = state["battle"]["enemies"].list().iter().find(|e| e["entity_id"].text().starts_with("DONU")).cloned().unwrap_or_default();
    let vuln = if power(&raw_donu, "VULNERABLE") > 0 { 1.5 } else { 1.0 };
    let mut shown = state.clone();
    for e in shown["battle"]["enemies"].as_array_mut().into_iter().flatten() {
        if e["entity_id"].text().starts_with("DONU") {
            e["hp"] = Value::from(if alone { donu.hp - blow } else { 999 });
        }
    }
    for c in shown["player"]["hand"].as_array_mut().into_iter().flatten() {
        let info = crate::cards::parse(c);
        let reaches = info.r#type == "Attack" && (alone || info.aoe); // (with Deca alive, only a blow on all hits Donu)
        if reaches && (left <= blow || (info.damage * info.hits.max(1)) as f64 * vuln >= left as f64) {
            c["can_play"] = Value::Bool(false);
        }
    }
    Some(shown)
}

/// A card that earns an achievement still to earn the moment it is played, ahead of the planner's choice: Feed's killing blow
/// on Donu (Ooh Donut!), Catalyst taking an enemy's Poison to 99 (Catalyst), Entrench doubling our Block to 999 (Barricaded),
/// Limit Break to 50 Strength (Jaxxed); or the first of the Block cards that reach 99 Block this turn (Impervious).
pub fn fight_play(state: &Value) -> Option<crate::Action> {
    if !following() || !state["battle"]["is_play_phase"].truthy() {
        return None;
    }
    let held = held();
    let player = &state["player"];
    let energy = player["energy"].int();
    let hand: Vec<crate::cards::CardInfo> = player["hand"].list().iter().map(crate::cards::parse).collect();
    let ready = |key: &str| hand.iter().find(|c| c.key == key && c.playable && c.cost <= energy);
    let enemies = crate::fight::battle::read_enemies(state);
    let play = |c: &crate::cards::CardInfo, target: Option<&str>| {
        let mut params = serde_json::json!({"card_index": c.index});
        if let Some(id) = target {
            params["target"] = serde_json::json!(id);
        }
        crate::log_info!(LOG, "achievement play: {} {}", c.name, target.unwrap_or(""));
        Some(("play_card".to_string(), params))
    };
    if !held.contains("DONUT") {
        if let Some(feed) = ready("FEED") {
            if let Some(donu) = enemies.iter().find(|e| e.entity_id.starts_with("DONU") && e.hp > 0 && feed.damage * feed.hits.max(1) >= e.hp + e.block) {
                return play(feed, Some(&donu.entity_id));
            }
        }
    }
    if !held.contains("CATALYST") {
        if let Some(cat) = ready("CATALYST") {
            let times = if cat.name.ends_with('+') { 3 } else { 2 };
            if let Some(foe) = enemies.iter().filter(|e| e.hp > e.poison && e.poison * times >= 99).max_by_key(|e| e.poison) {
                return play(cat, Some(&foe.entity_id));
            }
        }
    }
    if !held.contains("BARRICADED") {
        if let Some(entrench) = ready("ENTRENCH") {
            if player["block"].int() * 2 >= 999 {
                return play(entrench, None);
            }
        }
    }
    if !held.contains("JAXXED") {
        if let Some(lb) = ready("LIMIT_BREAK") {
            if crate::fight::battle::power_amount(player, "STRENGTH") * 2 >= 50 {
                return play(lb, None);
            }
        }
    }
    if !held.contains("POWERFUL") {
        // Powerful: ten buffs at once. Those held now (none of the debuffs a player gets), and a new one for each Power card this
        // turn's energy pays for whose power is not held yet.
        let have: Vec<String> = player["status"].list().iter().map(|p| p["id"].text().to_uppercase()).filter(|id| !DEBUFFS.contains(&id.as_str())).collect();
        let mut powers: Vec<&crate::cards::CardInfo> = hand.iter().filter(|c| c.r#type == "Power" && c.playable && c.cost >= 0 && !have.contains(&power_of(&c.key))).collect();
        powers.sort_by_key(|c| c.cost);
        powers.dedup_by_key(|c| c.key.clone());
        let mut left = energy;
        let affordable: Vec<&&crate::cards::CardInfo> = powers.iter().filter(|c| c.cost <= left && { left -= c.cost; true }).collect();
        if have.len() + affordable.len() >= 10 && !affordable.is_empty() {
            return play(affordable[0], None);
        }
    }
    if !held.contains("IMPERVIOUS") {
        // Impervious: 99 Block within this turn's energy, the most Block a point first (Entrench, doubling, last).
        let mut blocks: Vec<&crate::cards::CardInfo> = hand.iter().filter(|c| c.block > 0 && c.playable && c.cost >= 0 && c.cost <= energy && c.key != "ENTRENCH").collect();
        blocks.sort_by(|a, b| (b.block * a.cost.max(1)).cmp(&(a.block * b.cost.max(1))));
        let (mut left, mut total, mut first) = (energy, player["block"].int(), None);
        for c in blocks {
            if c.cost <= left {
                (left, total) = (left - c.cost, total + c.block);
                first = first.or(Some(c));
            }
        }
        if hand.iter().any(|c| c.key == "ENTRENCH" && c.playable && c.cost <= left) {
            total *= 2;
        }
        if let (Some(c), true) = (first, total >= 99) {
            return play(c, None);
        }
    }
    None
}

/// The climb: every CLIMB_EVERY-th run (every QUIET_EVERY-th once no achievement has come for QUIET seconds) is played at the
/// highest ascension unlocked by the character with the lowest one (the user, 2026-12-03: "if the next steam achievement is not
/// anytime soon help even out all ascensions for all characters"; until then the Defect alone climbed, A10 to A13 for Ascend
/// 10 and 20).
pub const CLIMB_EVERY: i64 = 4;
pub const QUIET_EVERY: i64 = 2;
pub const QUIET: u64 = 3600;
/// Every run a climb with this character until it has this ascension unlocked (the user, 2026-12-03: "make the game play silent
/// only rounds till she hit a10").
pub const ONLY_UNTIL: (&str, i64) = ("THE_SILENT", 10);

/// No achievement for QUIET seconds (counted from when the record was first followed: the game writes the file at other times too).
pub fn quiet() -> bool {
    held(); // (brought up to date)
    RECORD.with(|r| r.borrow().as_ref().is_some_and(|r| r.grew.elapsed().as_secs() >= QUIET))
}

/// This run (`runs_finished` before it) is one to climb with, and the character for it: of `levels` (character id -> highest
/// ascension unlocked) the lowest, the first of CHARACTERS' order on a tie.
pub fn climb(runs_finished: i64, levels: &[(String, i64)]) -> Option<String> {
    let level = |who: &str| levels.iter().find(|(k, _)| k.eq_ignore_ascii_case(who)).map(|(_, v)| *v);
    if following() && level(ONLY_UNTIL.0).is_some_and(|l| l < ONLY_UNTIL.1) {
        return Some(ONLY_UNTIL.0.to_string());
    }
    let every = if quiet() { QUIET_EVERY } else { CLIMB_EVERY };
    if !following() || runs_finished.rem_euclid(every) != every - 1 {
        return None;
    }
    WINS.iter().filter_map(|(who, _, _)| level(who).map(|l| (l, who.to_string()))).min_by_key(|(l, _)| *l).map(|(_, who)| who)
}

/// Powers a player can hold that the game counts as debuffs (AbstractPower.PowerType.DEBUFF), not as one of Powerful's ten buffs.
#[rustfmt::skip]
pub const DEBUFFS: &[&str] = &["VULNERABLE", "WEAK", "WEAKENED", "FRAIL", "ENTANGLED", "CONFUSION", "CONFUSED", "HEX", "NO_DRAW", "DRAW_REDUCTION",
    "CONSTRICTED", "CONSTRICT", "LOSE_STRENGTH", "LOSE_DEXTERITY", "DEXLOSS", "ENERGY_DOWN", "WRAITH_FORM", "BIAS", "NO_BLOCK", "SHACKLED",
    "SURROUNDED", "FASTING", "BEAT_OF_DEATH", "WRATHNEXTTURNPOWER", "CHOKED", "CORPSE_EXPLOSION", "POISON", "SLOW", "LOCK_ON", "MARK"];

/// The power a Power card gives, by the card's key (most give one of the same name).
pub fn power_of(key: &str) -> String {
    let alias = [("INFLAME", "STRENGTH"), ("FOOTWORK", "DEXTERITY"), ("CALTROPS", "THORNS"), ("DEFRAGMENT", "FOCUS"), ("BIASED_COGNITION", "FOCUS"),
                 ("NOXIOUS_FUMES", "NOXIOUS_FUMES"), ("WELL_LAID_PLANS", "RETAIN"), ("A_THOUSAND_CUTS", "THOUSAND_CUTS")];
    alias.iter().find(|(k, _)| *k == key).map_or(key.to_string(), |(_, p)| p.to_string())
}

thread_local! {
    static DAILY_REFUSED: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}
// A refused Daily Climb is asked for again after this (the date may not be known yet, or the next day has come; a refusal costs
// only the one command before the run of our own).
const DAILY_AGAIN: Duration = Duration::from_secs(600);

/// The next run is to be today's Daily Climb (My Lucky Day still to earn): the game, through our mod, starts at most one a day
/// and refuses the rest (`daily_refused`).
pub fn daily_wanted() -> bool {
    wanted("LUCKY_DAY") && DAILY_REFUSED.with(|r| r.get()).is_none_or(|t| t.elapsed() >= DAILY_AGAIN)
}

/// The game would not start a Daily Climb now (today's is played, or the date is not known yet).
pub fn daily_refused() {
    DAILY_REFUSED.with(|r| r.set(Some(Instant::now())));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_record_decides_what_is_wanted() {
        let class = |c: &str| serde_json::json!({"class": c, "seed": 4}); // (a plain run for all but the Silent, see `aim`)
        assert!(!following() && !wanted("RUBY") && keys_wanted(&class("IRONCLAD"))); // (not followed: nothing changes)
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("STSAchievements");
        std::fs::write(&path, r#"{"RUBY": "true", "SLIME_BOSS": "true", "CHAMP": "false"}"#).unwrap();
        follow(path.clone());
        assert_eq!(held(), ["RUBY".to_string(), "SLIME_BOSS".to_string()].into_iter().collect());
        assert!(!wanted("RUBY") && wanted("CHAMP") && wanted("EMERALD"));
        assert!(keys_wanted(&class("IRONCLAD")) && !keys_wanted(&class("THE_SILENT")) && keys_wanted(&class("NOBODY")));
        let hearts = dir.path().join("hearts");
        std::fs::write(&hearts, r#"{"AMETHYST": "true", "AMETHYST_PLUS": "true", "RUBY": "true"}"#).unwrap();
        follow(hearts);
        assert!(!keys_wanted(&class("WATCHER")) && keys_wanted(&class("IRONCLAD"))); // (the Watcher's Heart is beaten: no keys)
        follow(path.clone());
        assert!(!keys_wanted(&serde_json::json!({"class": "IRONCLAD", "seed": 3})) && !keys_wanted(&serde_json::json!({"class": "IRONCLAD", "seed": 4, "ascension_level": 10})));
        // both challenges still to earn: seeds take turns at plain, Common Sense, Who Needs Relics?
        let game = |seed: i64| serde_json::json!({"seed": seed});
        assert_eq!([3, 4, 5, -1].map(|s| aim(&game(s))), [Aim::Plain, Aim::CommonSense, Aim::OneRelic, Aim::OneRelic]);
        assert_eq!(aim(&serde_json::json!({"seed": 4, "daily": true})), Aim::Plain);
        let as_who = |seed: i64, class: &str| aim(&serde_json::json!({"seed": seed, "class": class}));
        // (a Heart win still to earn: three plain slots, the Silent's Plain x3, Common Sense, One Relic, the Ironclad's no One Relic)
        assert_eq!([as_who(4, "THE_SILENT"), as_who(3, "IRONCLAD"), as_who(4, "IRONCLAD"), as_who(5, "IRONCLAD")], [Aim::OneRelic, Aim::CommonSense, Aim::Plain, Aim::Plain]);
        let rare = |r: &str| serde_json::json!({"rarity": r, "name": "Demon Form"});
        assert!(refuses_card(&game(4), &rare("UNCOMMON")) && refuses_card(&game(4), &rare("Rare")) && !refuses_card(&game(4), &rare("Common")) && !refuses_card(&game(3), &rare("Rare")));
        assert!(refuses_relics(&game(5)) && !refuses_relics(&game(4)) && !refuses_relics(&game(0)));
        assert!(refuses_option(&game(5), "GOLDEN_IDOL", "[Take] Obtain Golden Idol. Trigger a trap."));
        assert!(refuses_option(&game(5), "NEOW_EVENT", "Obtain a random common Relic") && refuses_option(&game(5), "NEOW_EVENT", "Lose your starting Relic Obtain a random boss Relic"));
        assert!(refuses_option(&game(4), "NEOW_EVENT", "Obtain a random rare Card") && refuses_option(&game(4), "GREMLIN_MATCH_GAME", "[Play] ..."));
        assert!(!refuses_option(&game(4), "NEOW_EVENT", "Obtain a random common Relic") && !refuses_option(&game(3), "GOLDEN_IDOL", "[Take] Obtain Golden Idol."));
        let own = |who: &str, name: &str| lean(who, name) - bench(&who.to_uppercase().replace(' ', "_"), name.trim_end_matches('+')); // (the achievements' part)
        assert_eq!((own("THE_SILENT", "Catalyst+"), own("The Silent", "Blade Dance"), own("The Ironclad", "Catalyst"), own("DEFECT", "Strike")), (3.0, 2.0, 0.0, 0.0));
        assert_eq!((own("The Ironclad", "Feed"), own("IRONCLAD", "Barricade")), (2.0, 4.0));
        assert_eq!((bench("THE_IRONCLAD", "Demon Form"), bench("IRONCLAD", "Demon Form"), bench("WATCHER", "Rushdown")), (1.0, 1.0, 0.0));
        std::fs::write(dir.path().join("STSAchievements"), r#"{"COMMON_SENSE": "true", "ONE_RELIC": "true", "CATALYST": "true"}"#).unwrap();
        follow(dir.path().join("STSAchievements"));
        // the other two held: Minimalist's turn, every other run
        let mini = |seed: i64, deck: usize| serde_json::json!({"seed": seed, "class": "IRONCLAD", "deck": vec![1; deck]});
        assert_eq!([3, 4, 5, 7].map(|s| aim(&game(s))), [Aim::Minimalist, Aim::Plain, Aim::Plain, Aim::Minimalist]);
        let card = |name: &str| serde_json::json!({"rarity": "RARE", "name": name});
        assert!(refuses_card(&mini(3, 7), &card("Demon Form+")) && !refuses_card(&mini(3, 6), &card("Demon Form+")) && refuses_card(&mini(3, 6), &card("Clash")));
        assert!(refuses_relic(&mini(3, 9), "calling_bell") && !refuses_relic(&mini(3, 9), "vajra") && saves_gold(&mini(3, 9)) && !saves_gold(&mini(4, 9)));
        assert!(refuses_option(&mini(3, 9), "NEOW_EVENT", "Choose a Card to obtain") && !refuses_option(&mini(3, 9), "NEOW_EVENT", "Remove 2 Cards"));
        assert!(refuses_option(&mini(3, 9), "GOLDEN_IDOL", "Become Cursed - Injury") && !refuses_option(&mini(3, 9), "GOLDEN_IDOL", "[Take] Obtain Golden Idol. Trigger a trap."));
        std::fs::write(dir.path().join("STSAchievements"), r#"{"COMMON_SENSE": "true", "ONE_RELIC": "true", "CATALYST": "true", "MINIMALIST": "true"}"#).unwrap();
        follow(dir.path().join("STSAchievements"));
        assert_eq!([3, 4, 5].map(|s| aim(&game(s))), [Aim::Plain; 3]);
        assert_eq!((own("THE_SILENT", "Catalyst"), own("THE_SILENT", "Noxious Fumes")), (0.0, 0.5)); // (Catalyst's lean gone, Powerful's left)
        let levels: Vec<(String, i64)> = [("IRONCLAD", 10), ("THE_SILENT", 9), ("DEFECT", 13), ("WATCHER", 10)].map(|(k, v)| (k.to_string(), v)).to_vec();
        assert_eq!((climb(3, &levels), climb(4, &levels)), (Some("THE_SILENT".to_string()), Some("THE_SILENT".to_string()))); // (ONLY_UNTIL)
        let even: Vec<(String, i64)> = [("IRONCLAD", 10), ("THE_SILENT", 10), ("DEFECT", 13), ("WATCHER", 10)].map(|(k, v)| (k.to_string(), v)).to_vec();
        assert_eq!((climb(3, &even), climb(4, &even)), (Some("IRONCLAD".to_string()), None)); // (a tie: the first of the four)
        assert!(daily_wanted());
        daily_refused();
        assert!(!daily_wanted());
        RECORD.with(|r| *r.borrow_mut() = None);
        assert_eq!(aim(&game(4)), Aim::Plain);
        assert_eq!(ALL.iter().collect::<BTreeSet<_>>().len(), 46);
    }

    #[test]
    fn a_card_that_earns_one_is_played_first() {
        use serde_json::json;
        let card = |i: i64, id: &str, name: &str, kind: &str, text: &str, target: &str| {
            json!({"index": i, "id": id, "name": name, "type": kind, "cost": "1", "description": text, "target_type": target, "can_play": true})
        };
        let hand = json!([card(0, "FEED", "Feed", "Attack", "Deal 12 damage. If Fatal, raise your Max HP by 3. Exhaust.", "AnyEnemy"),
                          card(1, "CATALYST", "Catalyst+", "Skill", "Triple an enemy's Poison. Exhaust.", "AnyEnemy"),
                          card(2, "ENTRENCH", "Entrench", "Skill", "Double your Block.", "Self")]);
        let foe = |id: &str, hp: i64, poison: i64| json!({"entity_id": id, "hp": hp, "max_hp": 250, "block": 0, "intents": [], "status": [{"id": "POISON", "amount": poison}]});
        let fight = |donu: i64, poison: i64, block: i64| {
            json!({"state_type": "boss", "battle": {"is_play_phase": true, "round": 5, "enemies": [foe("DECA_0", 90, poison), foe("DONU_1", donu, 0)]},
                   "player": {"energy": 3, "block": block, "hand": hand, "status": []}})
        };
        assert_eq!(fight_play(&fight(10, 40, 600)), None); // (not followed: nothing)
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("STSAchievements"), "{}").unwrap();
        follow(dir.path().join("STSAchievements"));
        let target = |a: Option<crate::Action>| a.map(|(_, p)| (p["card_index"].int(), p["target"].text()));
        assert_eq!(target(fight_play(&fight(10, 40, 600))), Some((0, "DONU_1".to_string()))); // Feed kills Donu
        assert_eq!(target(fight_play(&fight(30, 40, 600))), Some((1, "DECA_0".to_string()))); // 40 Poison tripled
        assert_eq!(target(fight_play(&fight(30, 20, 600))), Some((2, String::new()))); // 1,200 Block
        assert_eq!(fight_play(&fight(30, 20, 300)), None);
        let mut strong = fight(30, 20, 65);
        strong["player"]["hand"] = json!([card(0, "LIMIT_BREAK", "Limit Break", "Skill", "Double your Strength. Exhaust.", "Self"),
                                          card(1, "IMPERVIOUS", "Impervious", "Skill", "Gain 30 Block. Exhaust.", "Self"),
                                          card(2, "DEFEND_R", "Defend", "Skill", "Gain 5 Block.", "Self")]);
        assert_eq!(target(fight_play(&strong)), Some((1, String::new()))); // 65 + 30 + 5 Block
        strong["player"]["status"] = json!([{"id": "STRENGTH", "amount": 25}]);
        assert_eq!(target(fight_play(&strong)), Some((0, String::new()))); // 25 Strength doubled first
        let mut mighty = fight(30, 20, 0);
        mighty["player"]["status"] = json!(["STRENGTH", "DEXTERITY", "METALLICIZE", "BARRICADE", "RAGE", "VIGOR", "THORNS", "VULNERABLE", "BUFFER"].map(|id| json!({"id": id, "amount": 1})));
        mighty["player"]["hand"] = json!([card(0, "INFLAME", "Inflame", "Power", "Gain 2 Strength.", "Self"), card(1, "DEMON_FORM", "Demon Form", "Power", "At the start of your turn, gain 2 Strength.", "Self"),
                                          card(2, "JUGGERNAUT", "Juggernaut", "Power", "Whenever you gain Block, deal 5 damage to a random enemy.", "Self")]);
        assert_eq!(target(fight_play(&mighty)), Some((1, String::new()))); // 8 buffs (Vulnerable is none) and two new: Demon Form first
        mighty["player"]["energy"] = json!(1);
        assert_eq!(fight_play(&mighty), None);
        // the stall: Demon Form running, one weak enemy left, healthy: the attacks are held back
        let mut slow = fight(30, 20, 0);
        slow["state_type"] = json!("monster");
        slow["battle"]["enemies"] = json!([foe("JAW_WORM_0", 40, 0)]);
        slow["player"]["hp"] = json!(60);
        slow["player"]["max_hp"] = json!(80);
        slow["player"]["hand"] = json!([card(0, "STRIKE_R", "Strike", "Attack", "Deal 6 damage.", "AnyEnemy"), card(1, "DEFEND_R", "Defend", "Skill", "Gain 5 Block.", "Self")]);
        assert!(stall(&slow).is_none()); // (no engine)
        slow["player"]["status"] = json!([{"id": "DEMON_FORM", "amount": 2}, {"id": "STRENGTH", "amount": 8}]);
        let held = stall(&slow).unwrap();
        assert_eq!((held["player"]["hand"][0]["can_play"].clone(), held["player"]["hand"][1].get("can_play").cloned()), (json!(false), Some(json!(true))));
        slow["player"]["hp"] = json!(30);
        assert!(stall(&slow).is_none()); // (under half HP: finish it)
        slow["player"]["hp"] = json!(60);
        slow["player"]["status"] = json!([{"id": "CORRUPTION", "amount": -1}]);
        slow["player"]["draw_pile"] = json!([card(2, "SHRUG_IT_OFF", "Shrug It Off", "Skill", "Gain 8 Block.", "Self"), card(3, "BASH", "Bash", "Attack", "Deal 8 damage.", "AnyEnemy")]);
        assert!(stall(&slow).is_some()); // (Purity: four cards, two Skills to burn)
        slow["player"]["draw_pile"] = json!(["Strike", "Strike", "Strike"].map(|n| card(4, "STRIKE_R", n, "Attack", "Deal 6 damage.", "AnyEnemy")));
        assert!(stall(&slow).is_none()); // (four Attacks: Purity out of reach)
        // Donu saved for Feed: shown at 999 while Feed is in the draw pile
        let mut boss = fight(30, 20, 0);
        boss["player"]["hp"] = json!(60);
        boss["player"]["max_hp"] = json!(80);
        boss["player"]["hand"] = json!([card(0, "STRIKE_R", "Strike", "Attack", "Deal 6 damage.", "AnyEnemy")]);
        boss["player"]["draw_pile"] = json!([card(1, "FEED", "Feed", "Attack", "Deal 12 damage. If Fatal, raise your Max HP by 3. Exhaust.", "AnyEnemy")]);
        let saved = save_donu(&boss).unwrap();
        assert_eq!((saved["battle"]["enemies"][1]["hp"].int(), saved["player"]["hand"][0]["can_play"].clone()), (999, json!(true)));
        boss["battle"]["enemies"] = json!([foe("DONU_1", 124, 0)]);
        let alone = save_donu(&boss).unwrap(); // (Deca dead: taken down to a Feed's blow, 10, and no further)
        assert_eq!((alone["battle"]["enemies"][0]["hp"].int(), alone["player"]["hand"][0]["can_play"].clone()), (114, json!(true)));
        boss["battle"]["enemies"] = json!([foe("DONU_1", 6, 0)]);
        assert_eq!(save_donu(&boss).unwrap()["player"]["hand"][0]["can_play"], json!(false)); // (a Strike would kill him)
        boss["battle"]["enemies"] = json!([foe("DONU_1", 9, 0)]);
        assert_eq!(save_donu(&boss).unwrap()["player"]["hand"][0]["can_play"], json!(false)); // (within Feed's reach: wait for it)
        boss["player"]["hand"] = json!([card(0, "FEED", "Feed", "Attack", "Deal 12 damage. If Fatal, raise your Max HP by 3. Exhaust.", "AnyEnemy")]);
        assert!(save_donu(&boss).is_none()); // (Feed in hand: fight_play's)
        std::fs::write(dir.path().join("STSAchievements"), r#"{"DONUT": "true"}"#).unwrap();
        RECORD.with(|r| r.borrow_mut().as_mut().unwrap().looked = None);
        assert_eq!(target(fight_play(&fight(10, 40, 600))), Some((1, "DECA_0".to_string())));
        RECORD.with(|r| *r.borrow_mut() = None);
        assert_eq!(ALL.iter().collect::<BTreeSet<_>>().len(), 46);
    }
}

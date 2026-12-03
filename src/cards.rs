//! Card understanding from the text the game shows on the card. There is no card database on purpose: the bot reads the
//! rendered description, so it keeps working when the game adds or rebalances cards.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::base::{self, JsonExt};

/// `re.search(pattern, text, re.I)` with the pattern compiled once: the match's groups, if any.
macro_rules! search {
    ($pattern:literal, $text:expr) => {
        $crate::re!(concat!("(?i)", $pattern)).captures($text)
    };
}

/// `bool(re.search(pattern, text, re.I))`.
macro_rules! found {
    ($pattern:literal, $text:expr) => {
        $crate::re!(concat!("(?i)", $pattern)).is_match($text)
    };
}

/// `_int(pattern, text)` with the pattern compiled once.
macro_rules! int {
    ($pattern:literal, $text:expr) => {
        match search!($pattern, $text) {
            Some(m) => to_int(&m[1]),
            None => 0,
        }
    };
}

mod read;
mod worth;

use read::_parse;
pub use worth::{deck_value, is_known, upgrade_gain, _RARITY_CROWD};

/// `int(digits)` of what `\d+` matched.
fn to_int(digits: &str) -> i64 {
    digits.parse().unwrap_or(0)
}

/// An (energy, cards) or (Sadness, cards) pair as the original's tuples are written: a 2-list, and none as an empty list.
mod pair {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(p: &Option<(i64, i64)>, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(p.iter().flat_map(|&(a, b)| [a, b]))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<(i64, i64)>, D::Error> {
        Ok(match Option::<Vec<i64>>::deserialize(d)?.as_deref() {
            Some(&[a, b]) => Some((a, b)),
            _ => None,
        })
    }
}

crate::defaults! {
    /// What a card does, as read from its text. A plain value: `CardInfo { cost: 0, ..c.clone() }` for `dataclasses.replace(c, cost=0)`.
    /// `CardInfo::default()` is all zeros, empty and false but for `aim_times` (1) and `play_limit` (-1), the two defaults that are neither.
    /// As JSON: every field by name in this order, as `dataclasses.asdict` gave them (tests/golden/cards.json), but `intangible`.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct CardInfo {
        /// its place in the hand, as the game numbers it
        pub index: i64,
        /// as the game shows it, "+" for an upgraded card
        pub name: String,
        /// Attack, Skill, Power, Status, Curse
        pub r#type: String,
        /// energy; X-cost cards report -1
        pub cost: i64,
        /// Stars (the Regent's); -1: as many as we have
        pub star_cost: i64,
        /// per hit
        pub damage: i64,
        /// hits of `damage` each (1 for a card that deals none)
        pub hits: i64,
        /// "If the enemy is Vulnerable, hits twice."
        pub double_if_vulnerable: bool,
        /// hits every enemy
        pub aoe: bool,
        /// each hit lands on a random enemy
        pub random_target: bool,
        /// Block gained
        pub block: i64,
        /// Vulnerable applied, in turns (1 a point of energy on an X card)
        pub vulnerable: i64,
        /// Weak applied, in turns (as `vulnerable`)
        pub weak: i64,
        /// cards drawn
        pub draw: i64,
        /// energy gained when it is played
        pub energy_gain: i64,
        /// HP it costs us
        pub hp_loss: i64,
        /// it is aimed at one enemy
        pub needs_target: bool,
        /// the game lets it be played now
        pub playable: bool,
        /// the text says it can kill us outright ("... die.")
        pub deadly: bool,
        /// stops us gaining Block afterwards
        pub block_lock: bool,
        /// False when no effect could be parsed from the text
        pub known: bool,
        /// Strength we gain when it is played
        pub strength: i64,
        /// ... and keep after this turn
        pub strength_lasts: bool,
        /// "Enemy loses N Strength this turn."
        pub enemy_strength_loss: i64,
        /// ... or for good, without the "this turn" (Shared Fate, Resonance)
        pub enemy_strength_lasts: bool,
        /// card id without the upgrade mark, e.g. DEMON_FORM
        pub key: String,
        /// afflicted with Bound: only one such card can be played per turn
        pub bound: bool,
        // --- other characters' mechanics
        /// Poison applied (per application)
        pub poison: i64,
        /// ... only to an enemy that already has Poison (Bubble Bubble: nothing otherwise)
        pub poison_needs: bool,
        /// Doom applied
        pub doom: i64,
        /// Shivs (0-cost 4 damage cards) added to the hand
        pub shivs: i64,
        /// Stars gained (the Regent's second resource)
        pub star_gain: i64,
        /// damage added to the Sovereign Blade for the fight
        pub forge: i64,
        /// HP given to Osty, who takes hits for the Necrobinder
        pub summon: i64,
        /// Dexterity gained
        pub dexterity: i64,
        /// ... and kept after this turn
        pub dexterity_lasts: bool,
        /// orbs channeled, e.g. ["LIGHTNING", "FROST"] (the original: a tuple of names; empty for none)
        pub channel: Vec<String>,
        /// times the rightmost orb is evoked
        pub evoke: i64,
        /// energy gained next turn
        pub next_energy: i64,
        /// extra cards drawn next turn
        pub next_draw: i64,
        /// Block gained next turn
        pub next_block: i64,
        /// "Retain your Hand this turn": ["ANY"], or the Melodies it needs (Ki Rest: "If you have a Wah Melody or Cho Melody") (the original: a tuple of names; empty for none)
        pub keeps_hand: Vec<String>,
        /// "Enemy loses N HP." (ignores Block)
        pub enemy_hp_loss: i64,
        /// Souls added to the draw pile (each: draw 2 cards)
        pub souls: i64,
        /// times every orb is evoked (Shatter)
        pub evoke_all: i64,
        /// cannot be played right now only for want of energy or Stars
        pub short: bool,
        /// "Osty deals N damage": nothing happens while Osty is dead
        pub osty_attack: bool,
        /// Bone Shards: Osty dies, and with him the HP that stood in front of us
        pub osty_dies: bool,
        /// End of Days: enemies with as much Doom as HP die at once, not at the end of their turn
        pub doom_kills: bool,
        /// Debris (1 energy: Exhaust) it adds to our hand; -1: as many as the hand has room for (Crash Landing)
        pub debris: i64,
        /// other statuses it puts in our piles (Wild Strike's Wound, Fight Through's two, Overclock's Burn, Turbo's Void)
        pub junk: i64,
        /// Strength it gives the enemy for good (Fight Me: "The enemy gains 1 Strength")
        pub enemy_strength_gain: i64,
        /// HP it gives back when played (Not Yet)
        pub heal: i64,
        /// gone for the fight if it is still in the hand when the turn ends
        pub ethereal: bool,
        /// "End your turn." (Void Form), "Exhaust your Hand." (Fiend Fire, Stoke): nothing in the hand can be played after it
        pub ends_turn: bool,
        /// times it is played again by itself ("Replay 1": Sword Sage's Sovereign Blade, Hidden Gem, Transfigure)
        pub replay: i64,
        /// "You can only play 1 more card this turn." (Encore): cards allowed after it (-1: no limit)
        pub play_limit: i64 = -1,
        // --- the Fool's Arrows: a card that Shoots needs an Arrow not standing in an enemy, or it does nothing
        /// it Shoots an Arrow
        pub shoots: bool,
        /// "Aim affects this card 2 times" (Heavy Shot): the Aim in its text counts this often
        pub aim_times: i64 = 1,
        /// Aim gained ("Your next Arrow deals more damage"), per energy on an X card (Brace)
        pub aim: i64,
        /// Stretch gained ("The next time you gain Block from a card, gain additional Block")
        pub stretch: i64,
        /// Nail: "If the enemy is Impaled, Deal 20 damage ...": nothing otherwise
        pub impaled_only: bool,
        /// (energy, cards drawn) it adds when its target is Impaled (Bow Smack, Ki Hop) (the original: that pair, or the empty tuple: None here)
        #[serde(with = "pair")]
        pub on_impaled: Option<(i64, i64)>,
        /// Rain Shot: "Damage ALL other enemies equal to the damage dealt": the same again on each other enemy
        pub splash: bool,
        /// Blossom Shot: "gain Stretch equal to the damage dealt" (what its hits did, as Stretch)
        pub stretch_dealt: bool,
        /// takes our Arrow back out of its (Impaled) target: Uproot, Recall
        pub dislodge: bool,
        /// Wah Hammer: "Deals double damage to Impaled enemies"
        pub impaled_double: bool,
        /// Cho Firm: "If you have an Arrow, gain Block an additional time"
        pub arrow_block: bool,
        /// the Melodies playing it gives for the turn: the Wah, Cho and Ki in its name (the original: a tuple of names, in MELODIES' order)
        pub melody: Vec<String>,
        /// "Hits an additional time for each Melody you have" (its text counts those there are)
        pub melody_hits: bool,
        /// "Gain 5 Block for each Melody you have" (Harmonic Shield): Block a Melody
        pub melody_block: i64,
        /// Wah Blast: "If you have a Cho Melody or Ki Melody, hits twice" (the original: a tuple of names; empty for none)
        pub melody_twice: Vec<String>,
        /// Ki Verse: "The next (2) "Wah" or "Cho" card(s) you play this turn ... played an additional time" (before v0.114: "Wah", "Cho", or "Ki")
        pub verse: i64,
        /// the first game's Watcher: the stance the card puts her in (WRATH, CALM, DIVINITY, EXIT; games/sts1/stance.rs)
        pub stance: String,
        /// Simmering Fury: "At the start of your next turn, enter Wrath" (the next turn begins in it, as one ended in Wrath)
        pub wrath_next: bool,
        /// a Power's energy taken away at the start of every turn from now on (the first game's Fasting)
        pub energy_drain: i64,
        /// the first game's Watcher: Mantra gained (at 10 she enters Divinity)
        pub mantra: i64,
        /// the Fool's Sadness it puts in the hand when played (Sorrowful Strike 2, Mourning Blow itself), less those it turns into Joy
        pub sadness: i64,
        /// a Power's (Sadness, cards drawn) added at the start of every turn: Ennui (1, 2); Ecstasy's Joy (-1, 0) (fight/fool/sadness.rs) (the original: that pair, or the empty tuple: None here)
        #[serde(with = "pair")]
        pub sad_turn: Option<(i64, i64)>,
        /// the first game's Intangible gained ("Gain 2 Intangible": every hit takes 1 HP, this enemy turn and the next; Wraith Form, Apparition, Ghost in a Jar)
        #[serde(skip)]
        pub intangible: i64,
    }
}

impl CardInfo {
    /// An X-cost card (it spends all the energy there is).
    pub fn is_x(&self) -> bool {
        self.cost < 0
    }

    /// Damage over all its hits, before Strength and Vulnerable.
    pub fn total_damage(&self) -> i64 {
        self.damage * self.hits
    }
}

/// The Fool's three Melodies, in the order the original lists them.
pub(crate) const MELODIES: [&str; 3] = ["WAH", "CHO", "KI"];

/// The Fool's Melodies a card gives when played ("Wah Melody: activates if you played a "Wah" card this turn"): the words of its name.
pub fn melodies(name: &str) -> Vec<String> {
    let upper = name.to_uppercase();
    let words: Vec<&str> = crate::re!(r"[A-Z]+").find_iter(&upper).map(|m| m.as_str()).collect();
    MELODIES.iter().filter(|m| words.contains(m)).map(|m| m.to_string()).collect()
}

/// A card's name or id as the tables spell it: DEMON_FORM for "Demon Form+".
pub fn key_of(name: &str) -> String {
    crate::re!(r"[^A-Z0-9]+").replace_all(name.to_uppercase().trim_end_matches('+'), "_").trim_matches('_').to_string()
}

/// The energy a card costs as the game sends it (a number, a string of digits, "X": -1; anything else 0).
pub(crate) fn _cost(raw: &Value) -> i64 {
    match raw {
        Value::Null => 0,
        Value::Number(n) => match n.as_i64() {
            Some(n) => n.max(0),
            None => 0, // (a float reads "1.0": not an int)
        },
        Value::String(s) => {
            let s = s.trim();
            if s.to_uppercase() == "X" {
                return -1;
            }
            s.parse::<i64>().map(|n| n.max(0)).unwrap_or(0)
        }
        _ => 0,
    }
}

/// A starting Strike or Defend (any character's), by its id or else its name.
pub(crate) fn is_basic(card: &Value) -> bool {
    crate::re!(r"(?i)^(strike|defend)(_[a-z]+)?\n?$").is_match(&card["id"].or(&card["name"]).text())
}

/// A Status or Curse: a card that only takes up room.
pub(crate) fn is_junk(card: &Value) -> bool {
    matches!(base::str_of(&card["type"]).as_str(), "Status" | "Curse")
}

/// What sort of card this is to a deck whose turns run out of energy before they run out of cards (learn.rs keeps a
/// record of each): "energy" gives some, now or next turn; "free" is an attack that costs none; "draw" costs some and
/// brings cards and little else; "" for every other card (free Skills too).
pub fn kind(card: &Value) -> &'static str {
    let ctype = base::str_of(&card["type"]);
    if !matches!(ctype.as_str(), "Attack" | "Skill") {
        return "";
    }
    let info = parse(card);
    if (info.energy_gain != 0 || info.next_energy != 0) && info.play_limit < 0 {
        // (Encore's energy pays for one card)
        return "energy";
    }
    if info.cost == 0 && info.star_cost == 0 {
        return if ctype == "Attack" && info.total_damage() != 0 { "free" } else { "" };
    }
    let put = match search!(r"put (?:up to )?(a|\d+) cards? from your discard pile into your hand", &card["description"].text()) {
        None => 0,
        Some(m) if m[1].to_lowercase() == "a" => 1,
        Some(m) => to_int(&m[1]),
    };
    let draws = info.draw + 2 * info.souls + put;
    let does = info.total_damage() + info.doom + 3 * info.poison + 4 * info.shivs >= 8 || info.block >= 5;
    if draws >= 2 && !does {
        "draw"
    } else {
        ""
    }
}

thread_local! {
    static _PARSED: RefCell<HashMap<String, CardInfo>> = RefCell::new(HashMap::new());
    static _PARSED_KEY: RefCell<String> = const { RefCell::new(String::new()) };
}

/// One part of the key `parse` remembers a card by: its type and value, so that no two different cards read alike.
fn key_part(v: &Value, out: &mut String) {
    match v {
        Value::Null => out.push('n'),
        Value::Bool(b) => out.push(if *b { 't' } else { 'f' }),
        Value::Number(n) => {
            let _ = write!(out, "#{n}");
        }
        Value::String(s) => {
            let _ = write!(out, "s{}:", s.len());
            out.push_str(s);
        }
        Value::Array(a) => {
            let _ = write!(out, "[{}:", a.len());
            for x in a {
                key_part(x, out);
            }
        }
        Value::Object(m) => {
            let _ = write!(out, "{{{}:", m.len());
            for (k, x) in m {
                let _ = write!(out, "{}:", k.len());
                out.push_str(k);
                key_part(x, out);
            }
        }
    }
    out.push('\u{1f}');
}

/// What a card does, read from its text (memoised: the planner reads the same hand thousands of times a turn).
pub fn parse(card: &Value) -> CardInfo {
    _PARSED_KEY.with(|buffer| {
        let mut key = buffer.borrow_mut();
        key.clear();
        match card.get("index") {
            Some(index) => key_part(index, &mut key),
            None => key.push_str("#0\u{1f}"),
        }
        for field in ["id", "name", "type", "cost", "star_cost", "description", "target_type"] {
            key_part(&card[field], &mut key);
        }
        match card.get("can_play") {
            Some(can) => key_part(can, &mut key),
            None => key.push_str("t\u{1f}"),
        }
        key_part(&card["unplayable_reason"], &mut key);
        match &card["keywords"] {
            Value::Array(kws) => {
                let _ = write!(key, "({}:", kws.len());
                for k in kws {
                    if k.is_object() {
                        key.push('k');
                        key_part(&k["name"], &mut key);
                        key_part(&k["description"], &mut key);
                    } else {
                        key_part(k, &mut key);
                    }
                }
            }
            kws => key_part(kws, &mut key),
        }
        _PARSED.with(|parsed| {
            let mut parsed = parsed.borrow_mut();
            if let Some(info) = parsed.get(key.as_str()) {
                return info.clone();
            }
            if parsed.len() > 100_000 {
                parsed.clear();
            }
            let info = _parse(card);
            parsed.insert(key.clone(), info.clone());
            info
        })
    })
}

/// The card's key (`key_of`) from its id, or its name when it has none.
pub(crate) fn _card_key(card: &Value) -> String {
    key_of(&card["id"].or(&card["name"]).text())
}

/// Where a card goes in a line the planner tries: (rank, most damage first, hand order).
pub(crate) fn order_key(c: &CardInfo) -> (i64, i64, i64) {
    let rank = if c.ends_turn {
        9 // whatever else the turn can do comes before the card that ends it
    } else if c.r#type == "Power" || c.key == "FRANTIC_ESCAPE" || c.verse != 0 {
        0 // set-up first; an escape must not be left for energy that is gone; Ki Verse before the cards it plays twice
    } else if c.draw != 0 || c.energy_gain != 0 || c.star_gain != 0 {
        1 // what later cards are paid with comes first
    } else if c.vulnerable != 0 || (c.summon != 0 && !c.is_x()) || (c.doom != 0 && c.damage == 0) {
        2 // (a Summon before Osty's attacks: Unleash hits for his HP; Doom before what counts it)
    } else if c.damage != 0 && !c.is_x() {
        3
    } else if c.is_x() {
        4
    } else if c.block != 0 {
        5
    } else {
        6
    };
    (rank, -c.total_damage(), c.index)
}

#[cfg(test)]
mod tests;

//! Cards as the simulator holds them: a definition from a game's tables, and a copy in a deck or a fight.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use regex::{Captures, NoExpand, Regex};
use serde_json::{json, Map, Value};

use crate::cards::{parse, CardInfo};

/// The keywords a card can also carry in its text ("Exhaust.", "Ethereal. ..."): `_KEYWORD[k]` of the original.
fn _KEYWORD(keyword: &str) -> Option<&'static Regex> {
    // (the original's `$` also matches before a last newline: `\n?\z`)
    Some(match keyword {
        "Exhaust" => crate::re!(r"(?i)(?:^|[.!]\s*)Exhaust(?:\.|\n?\z)"),
        "Ethereal" => crate::re!(r"(?i)(?:^|[.!]\s*)Ethereal(?:\.|\n?\z)"),
        "Retain" => crate::re!(r"(?i)(?:^|[.!]\s*)Retain(?:\.|\n?\z)"),
        "Innate" => crate::re!(r"(?i)(?:^|[.!]\s*)Innate(?:\.|\n?\z)"),
        "Unplayable" => crate::re!(r"(?i)(?:^|[.!]\s*)Unplayable(?:\.|\n?\z)"),
        _ => return None,
    })
}

/// "Deal N damage", for the number shown.
fn _DEAL() -> &'static Regex {
    crate::re!(r"(?i)\b(deal)\s+\d+\s+damage")
}

/// "Deal damage equal to ...", shown as a number once it is known.
fn _DEAL_EQUAL() -> &'static Regex {
    crate::re!(r"(?i)\bdeal\s+damage\s+equal\s+to\s+[^.]*")
}

/// "Gain N Block", for the number shown.
fn _BLOCK() -> &'static Regex {
    crate::re!(r"(?i)\b(gain)\s+\d+\s+block")
}

/// A card as a game's tables define it, plain and upgraded.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct CardDef {
    /// The tables' key, also the card's id: POMMEL_STRIKE.
    pub(crate) key: String,
    pub(crate) name: String,
    /// Attack, Skill, Power, Status, Curse.
    pub(crate) r#type: String,
    /// -1: X; -2: unplayable.
    pub(crate) cost: i64,
    /// Basic, Common, Uncommon, Rare, Event, Status, Curse.
    pub(crate) rarity: String,
    /// It is played on one enemy.
    pub(crate) targeted: bool,
    pub(crate) text: String,
    pub(crate) text_up: String,
    pub(crate) cost_up: i64,
    /// The character whose pool it is in, or COLORLESS, STATUS, CURSE.
    pub(crate) color: String,
    /// Slay the Spire 2's Stars it costs, if any.
    pub(crate) star_cost: Option<i64>,
    pub(crate) star_cost_up: Option<i64>,
    /// Slay the Spire 2 lists Exhaust, Ethereal, Retain, Innate, Sly ... apart from the text.
    pub(crate) keywords: Vec<String>,
    pub(crate) keywords_up: Vec<String>,
}

/// (What tells two definitions apart nearly always; equality looks at every field.)
impl Hash for CardDef {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.key.hash(state);
        self.text.hash(state);
        self.text_up.len().hash(state);
        self.cost.hash(state);
        self.cost_up.hash(state);
    }
}

thread_local! {
    // info_of's results, for the base card and the upgraded one
    static INFO: RefCell<[HashMap<CardDef, Rc<CardInfo>>; 2]> = RefCell::new([HashMap::new(), HashMap::new()]);
}

/// What the card's printed text says (base numbers: the engine adds Strength and the rest itself).
fn info_of(d: &CardDef, up: bool) -> Rc<CardInfo> {
    if let Some(info) = INFO.with(|m| m.borrow()[up as usize].get(d).cloned()) {
        return info;
    }
    let kws = if up { &d.keywords_up } else { &d.keywords };
    let mut card = Map::new();
    card.insert("id".into(), json!(d.key));
    card.insert("name".into(), json!(d.name));
    card.insert("type".into(), json!(d.r#type));
    card.insert("cost".into(), json!(if d.cost == -1 { "X".to_string() } else { (if up { d.cost_up } else { d.cost }).max(0).to_string() }));
    card.insert("description".into(), json!(if up { &d.text_up } else { &d.text }));
    card.insert("target_type".into(), json!(target_type(d, up)));
    card.insert("star_cost".into(), json!(if up && d.star_cost_up.is_some() { d.star_cost_up } else { d.star_cost }));
    card.insert("keywords".into(), Value::Array(kws.iter().map(|k| json!({"name": k, "description": ""})).collect()));
    let info = Rc::new(parse(&Value::Object(card)));
    INFO.with(|m| m.borrow_mut()[up as usize].insert(d.clone(), info.clone()));
    info
}

/// AnyEnemy, AllEnemies or Self, as the game's card view has it.
fn target_type(d: &CardDef, up: bool) -> &'static str {
    if d.targeted {
        return "AnyEnemy";
    }
    if crate::re!(r"(?i)\ball enemies\b").is_match(if up { &d.text_up } else { &d.text }) {
        "AllEnemies"
    } else {
        "Self"
    }
}

/// `Card.view`'s keyword arguments.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ViewArgs {
    /// Its place in the list shown (the view's "index"), if it has one.
    pub(crate) index: Option<i64>,
    /// Damage a hit to show in the text instead of the printed number.
    pub(crate) damage: Option<i64>,
    /// Block to show in the text instead of the printed number.
    pub(crate) block: Option<i64>,
    /// It can be played now (the view's "can_play", unless the card is unplayable).
    pub(crate) playable: bool,
}

impl Default for ViewArgs {
    fn default() -> Self {
        ViewArgs { index: None, damage: None, block: None, playable: true }
    }
}

thread_local! {
    static UID: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// A copy of a card. `cost_fight`/`cost_turn` override the printed cost (Madness, Infernal Blade, Swivel).
///
/// the original tells cards apart by identity (`c in f.hand`, `f.hand.remove(c)`, `h is not c`, `id(c)`): here every card made
/// (`Card::new`, `copy`) gets its own `uid`, and `clone()` is another handle on the SAME card (the same `uid`).
#[derive(Clone, Debug)]
pub struct Card {
    pub(crate) uid: u64,
    pub(crate) d: Rc<CardDef>,
    /// Upgraded.
    pub up: bool,
    pub(crate) cost_fight: Option<i64>,
    pub(crate) cost_turn: Option<i64>,
    /// Damage or Block the card has grown by this fight (Rampage, Windmill Strike, Perseverance).
    pub bonus: i64,
    /// Turns it has been kept in the hand.
    pub(crate) retained: i64,
}

impl Card {
    /// A new card of `d` (`up`: upgraded), with a `uid` of its own.
    pub fn new(d: &Rc<CardDef>, up: bool) -> Card {
        let uid = UID.with(|u| {
            u.set(u.get() + 1);
            u.get()
        });
        Card { uid, d: d.clone(), up, cost_fight: None, cost_turn: None, bonus: 0, retained: 0 }
    }

    /// The card's id: POMMEL_STRIKE.
    pub fn key(&self) -> &str {
        &self.d.key
    }

    pub(crate) fn r#type(&self) -> &str {
        &self.d.r#type
    }

    /// Its name, with "+" when upgraded.
    pub(crate) fn name(&self) -> String {
        if self.up {
            format!("{}+", self.d.name)
        } else {
            self.d.name.clone()
        }
    }

    pub(crate) fn text(&self) -> &str {
        if self.up {
            &self.d.text_up
        } else {
            &self.d.text
        }
    }

    /// What its text says, as the planner parses it.
    pub(crate) fn info(&self) -> Rc<CardInfo> {
        info_of(&self.d, self.up)
    }

    pub(crate) fn printed_cost(&self) -> i64 {
        if self.up {
            self.d.cost_up
        } else {
            self.d.cost
        }
    }

    /// What it costs now: the printed cost, unless this turn or this fight sets another (-1: X; -2: unplayable).
    pub fn cost(&self) -> i64 {
        let base = self.printed_cost();
        if base < 0 {
            base
        } else {
            self.cost_turn.or(self.cost_fight).unwrap_or(base)
        }
    }

    pub(crate) fn star_cost(&self) -> Option<i64> {
        if self.up && self.d.star_cost_up.is_some() {
            self.d.star_cost_up
        } else {
            self.d.star_cost
        }
    }

    pub(crate) fn keywords(&self) -> &[String] {
        if self.up {
            &self.d.keywords_up
        } else {
            &self.d.keywords
        }
    }

    /// It carries the keyword, listed or in its text.
    pub(crate) fn has(&self, keyword: &str) -> bool {
        self.keywords().iter().any(|k| k == keyword) || _KEYWORD(keyword).is_some_and(|r| r.is_match(self.text()))
    }

    /// Another card like it (a new `uid`), keeping this fight's cost and growth.
    pub(crate) fn copy(&self) -> Card {
        let mut c = Card::new(&self.d, self.up);
        c.cost_fight = self.cost_fight;
        c.bonus = self.bonus;
        c
    }

    /// The card as the bot's state lists it; `damage`/`block`: the numbers the game shows for this moment of the fight.
    pub(crate) fn view(&self, args: ViewArgs) -> Value {
        let ViewArgs { index, damage, block, playable } = args;
        let cost = self.cost();
        let mut desc = self.text().to_string();
        if let (Some(damage), "Attack") = (damage, self.r#type()) {
            let n = damage.max(0);
            let equal = _DEAL_EQUAL().replace_all(&desc, NoExpand(&format!("Deal {n} damage"))).into_owned();
            desc = _DEAL().replace_all(&equal, |m: &Captures| format!("{} {n} damage", &m[1])).into_owned();
        }
        if let Some(block) = block {
            let n = block.max(0);
            desc = _BLOCK().replace_all(&desc, |m: &Captures| format!("{} {n} Block", &m[1])).into_owned();
        }
        let mut out = Map::new();
        out.insert("id".into(), json!(self.d.key));
        out.insert("name".into(), json!(self.name()));
        out.insert("type".into(), json!(self.r#type()));
        out.insert("cost".into(), json!(if cost == -1 { "X".to_string() } else { cost.max(0).to_string() }));
        out.insert("star_cost".into(), json!(self.star_cost()));
        out.insert("description".into(), json!(desc));
        out.insert("target_type".into(), json!(target_type(&self.d, self.up)));
        out.insert("can_play".into(), json!(playable && cost != -2));
        out.insert("is_upgraded".into(), json!(self.up));
        out.insert("rarity".into(), json!(self.d.rarity));
        if cost == -2 {
            out.insert("unplayable_reason".into(), json!("Unplayable"));
        }
        if !self.keywords().is_empty() {
            out.insert("keywords".into(), Value::Array(self.keywords().iter().map(|k| json!({"name": k, "description": ""})).collect()));
        }
        if let Some(index) = index {
            out.insert("index".into(), json!(index));
        }
        Value::Object(out)
    }
}

#[cfg(test)]
mod tests;

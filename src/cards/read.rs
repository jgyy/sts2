//! Reading what a card does from its text: the sentences that happen as it is played, and the numbers in them.

use serde_json::Value;

use super::{_card_key, _cost, melodies, to_int, CardInfo};
use crate::base::{self, JsonExt};

const _WORD_NUM: [(&str, i64); 2] = [("twice", 2), ("thrice", 3)];

/// A status a card puts in one of our piles: a dead draw for the rest of the fight (Debris, which can be played, is counted apart).
fn _JUNK_ADDED() -> &'static regex::Regex {
    crate::re!(r"(?i)\b(?:add|shuffle)\s+(a|an|\d+)\s+(?:wound|dazed|slimed|burn|void)s?\b[^.]*?\binto\s+your\s+(?:discard\s+pile|draw\s+pile|hand)")
}

/// Energy gained, as the game writes it: "Gain" and one icon per point, or a number and one icon ("Gain 4[icon]").
fn _icons(text: &str) -> i64 {
    if let Some(m) = search!(r"gain\s+(\d+)\s*\[[a-z_]*energy_icon\.png\]", text) {
        return to_int(&m[1]);
    }
    match search!(r"gain\s+((?:\[[a-z_]*energy_icon\.png\]\s*)+)", text) {
        Some(m) => _ENERGY_ICON().find_iter(&m[1]).count() as i64,
        None => 0,
    }
}

/// "Retain your Hand this turn": ["ANY"]; behind a Melody ("If you have a Wah Melody or Cho Melody, Retain ..."): those Melodies.
fn _keeps_hand(text: &str) -> Vec<String> {
    let Some(m) = search!(r"(?:if\s+you\s+have\s+([^,.]*?melody[^,.]*?),\s*)?retain\s+your\s+hand", text) else { return Vec::new() };
    match m.get(1).map(|g| g.as_str()).filter(|g| !g.is_empty()) {
        Some(needs) => crate::re!(r"(?i)(\w+)\s+melody").captures_iter(needs).map(|w| w[1].to_uppercase()).collect(),
        None => vec!["ANY".to_string()],
    }
}

/// Extra times the card plays itself: "Replay 2." in its own text, or the keyword alone (not "Sovereign Blade gains Replay 1.").
fn _replay(card: &Value, text: &str) -> i64 {
    if let Some(m) = search!(r"(?:^|[.\n]\s*)replay\s+(\d+)", text) {
        return to_int(&m[1]);
    }
    if found!(r"replay", text) {
        return 0;
    }
    for k in card["keywords"].list() {
        if k.is_object() && base::str_of(&k["name"]).to_lowercase() == "replay" {
            let times = int!(r"additional\s+(\d+)\s+times", &k["description"].text());
            return if times != 0 { times } else { 1 };
        }
    }
    0
}

/// Sentences about what happens later or only sometimes ("Whenever you gain Block, deal 6 damage ..."): not what the card does when played.
fn _LATER() -> &'static regex::Regex {
    crate::re!(r"(?i)^(whenever|every time|at the (start|end) of|next turn|if you|if your|if this|if fatal|the (first|next) time|this turn, your next)")
}

/// An energy icon as the card text shows it.
fn _ENERGY_ICON() -> &'static regex::Regex {
    crate::re!(r"(?i)\[[a-z_]*energy_icon\.png\]")
}

/// `re.split(r"(?<=[.!?])\s+", text)`: the text cut at the white space that follows a full stop, "!" or "?".
fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut start, mut prev) = (0, ' ');
    let mut chars = text.char_indices().peekable();
    while let Some((i, ch)) = chars.next() {
        if ch.is_whitespace() && matches!(prev, '.' | '!' | '?') {
            let mut end = i + ch.len_utf8();
            while let Some(&(j, next)) = chars.peek() {
                if !next.is_whitespace() {
                    break;
                }
                end = j + next.len_utf8();
                chars.next();
            }
            out.push(&text[start..i]);
            start = end;
        }
        prev = ch;
    }
    out.push(&text[start..]);
    out
}

/// The part of a card's text that happens as it is played.
pub(super) fn immediate_text(text: &str) -> String {
    let mut keep: Vec<&str> = Vec::new();
    for sentence in sentences(text) {
        let s = sentence.trim();
        if s.is_empty() || _LATER().is_match(s) {
            continue;
        }
        // "Gain 12 Block. Whenever you are attacked this turn, deal 4 damage back."
        keep.push(if keep.is_empty() {
            s
        } else {
            match crate::re!(r"(?i),?\s+(?:whenever|if you|if your)\b").find(s) {
                Some(m) => &s[..m.start()],
                None => s,
            }
        });
    }
    keep.join(" ")
}

/// What a card does, read from its text (`parse` without the memo).
pub(super) fn _parse(card: &Value) -> CardInfo {
    let (full_text, ctype, target) = (card["description"].text(), card["type"].text(), card["target_type"].text());
    let full_text = full_text.as_str();
    // A Power does nothing the moment it is played; its text is all "later".
    let mut text = if ctype == "Power" { String::new() } else { immediate_text(full_text) };
    // "If the enemy is Impaled, ..." (the Fool's Arrow stands in it): Nail does nothing without one; Bow Smack's energy and Ki Hop's draw come only with one.
    let (mut impaled_only, mut on_impaled) = (false, (0, 0));
    let cut = match search!(r"if\s+the\s+enemy\s+is\s+impaled,?\s*((?:\[[^\]]*\]|[^.])*)\.?", &text) {
        // (an icon's ".png" is not the end)
        Some(m) => {
            if found!(r"deal\s+\d+\s+damage|\bapply\b|\bdislodge\b", &m[1]) {
                impaled_only = true; // (Uproot: "Dislodge and apply 3 Vulnerable"; Recall: "Dislodge and put a card ...")
                None
            } else {
                on_impaled = (_icons(&m[1]), int!(r"draw\s+(\d+)\s+card", &m[1]));
                Some(m.get_match().range())
            }
        }
        None => None,
    };
    if let Some(range) = cut {
        text.replace_range(range, "");
    }
    // "Aim affects this card 2 times" (Heavy Shot) is one hit with the Aim counted twice, not 2 hits; so is the first game's Heavy Blade's Strength.
    let mut aim_times = 1;
    let cut = search!(r"(aim|strength)\s+affects\s+this\s+card\s+(?:(\d+)\s+times?|twice)\.?", &text).map(|m| {
        aim_times = if m[1].to_lowercase() == "aim" { m.get(2).map(|n| to_int(n.as_str())).unwrap_or(2) } else { 1 };
        m.get_match().range()
    });
    if let Some(range) = cut {
        text.replace_range(range, "");
    }
    let text = text.as_str();
    // "Next turn, gain 4 Block." is read separately below, not as this turn's.
    // (and "At the start of your next turn, ..." as next turn's too: Simmering Fury's 2 cards)
    let next_text = if ctype == "Power" { String::new() } else { sentences(full_text).into_iter().filter(|x| found!(r"^\s*(?:next turn|at the start of your next turn)\b", x)).collect::<Vec<_>>().join(" ") };
    let next_text = next_text.as_str();
    let mut damage = int!(r"deals?\s+(\d+)\s+damage", text);
    if damage == 0 {
        damage = int!(r"\(deals\s+(\d+)\s+damage\)", text); // (or "Deal damage equal to your Block. (Deals 14 damage)")
    }
    let (mut hits, mut double_if_vulnerable) = (1, false);
    if damage != 0 {
        let mut plain = text.to_string(); // (a conditional second hit must not count as an unconditional one)
        if let Some(m) = crate::re!(r"(?i)if\s+the\s+enemy\s+is\s+vulnerable,?\s+hits\s+twice\.?").find(text) {
            double_if_vulnerable = true;
            plain.replace_range(m.range(), "");
        }
        hits = int!(r"(\d+)\s+times", &plain);
        if hits == 0 {
            hits = 1;
        }
        // Only where it counts the hits (Debilitate: "Vulnerable and Weak are twice as effective" is one hit).
        if found!(r"(?:damage[^.]*|\bhits?\s+)\btwice\b", &plain) {
            hits = _WORD_NUM[0].1;
        }
        if found!(r"(?:damage[^.]*|\bhits?\s+)\bthrice\b", &plain) {
            hits = _WORD_NUM[1].1;
        }
    }
    if let Some(m) = search!(r"\(hits\s+(\d+)\s+times?\)", full_text) {
        if damage != 0 {
            // "Deal 5 damage for each Skill in your Hand. (Hits 2 times)"
            hits = to_int(&m[1]);
            if hits == 0 {
                damage = 0;
            }
        }
    }
    let mut block = int!(r"gain\s+(\d+)\s+block", text);
    if block != 0 && found!(r"gain\s+\d+\s+block\s+twice", text) {
        block *= _WORD_NUM[0].1; // "Gain 5 Block twice" (Cho Limbs): two gains of 5, read as one
    }
    let melody_block = if found!(r"block\s+for\s+each\s+melody", text) { block } else { 0 };
    if let Some(m) = search!(r"\(gain\s+(\d+)\s+block\)", text) {
        block = to_int(&m[1]); // "Gain 5 Block for each Melody you have. (Gain 0 Block)": what it gives now
    }
    if block == 0 && damage != 0 && found!(r"gain\s+block\s+equal\s+to\s+(?:the\s+)?damage\s+dealt", text) {
        block = damage * hits; // Fisticuffs
    }
    let mut vulnerable = int!(r"apply\s+(\d+)\s+vulnerable", text);
    if vulnerable == 0 {
        vulnerable = int!(r"(\d+)\s+(?:weak\s+and\s+)?vulnerable", text);
    }
    let mut weak = int!(r"apply\s+(\d+)\s+weak", text);
    if weak == 0 {
        weak = int!(r"(\d+)\s+(?:vulnerable\s+and\s+)?weak", text);
    }
    let mut draw = int!(r"draw\s+(\d+)\s+card", text);
    if draw == 0 {
        draw = found!(r"draw\s+a\s+card", text) as i64;
    }
    let mut energy_gain = _icons(text); // the game writes energy as icons, one per point
    if energy_gain == 0 {
        energy_gain = int!(r"gain\s+(\d+)\s+energy", text);
    }
    if found!(r"when this card is exhausted,\s*gain", text) {
        energy_gain = 0; // Drum of Battle: playing it only draws; the energy comes if something Exhausts it
    }
    let hp_loss = int!(r"lose\s+(\d+)\s+hp", text);
    let stat_text = if ctype == "Power" && !_LATER().is_match(full_text.trim()) { full_text } else { text };

    /// (Strength or Dexterity gained, whether it is kept after this turn).
    fn stat(m: Option<regex::Captures>) -> (i64, bool) {
        match m {
            Some(m) => (to_int(&m[1]), m.get(2).is_none()),
            None => (0, false),
        }
    }

    let (mut strength, mut strength_lasts) = stat(search!(r"gain\s+(\d+)\s+strength(\s+this\s+turn)?", stat_text));
    let (dexterity, dexterity_lasts) = stat(search!(r"gain\s+(\d+)\s+dexterity(\s+this\s+turn)?", stat_text));
    // "Lose 2 Strength." as the price of the card (Friendship, Shared Fate): for the rest of the fight.
    if strength == 0 {
        if let Ok(Some(m)) = crate::fre!(r"(?i)(?:^|\.\s+)lose\s+(\d+)\s+strength\b(?!\s+this\s+turn)").captures(stat_text) {
            (strength, strength_lasts) = (-to_int(&m[1]), true);
        }
    }
    let mut enemy_strength_loss = int!(r"enem(?:y|ies)\s+loses?\s+(\d+)\s+strength", text);
    let enemy_strength_lasts = enemy_strength_loss != 0 && !found!(r"enem(?:y|ies)\s+loses?\s+\d+\s+strength\s+this\s+turn", text);
    // "X" amounts on an X-cost card (Malaise: "Enemy loses X Strength. Apply X Weak."): 1 per energy spent.
    if found!(r"enem(?:y|ies)\s+loses?\s+X\s+strength", text) {
        enemy_strength_loss = 1;
    }
    if weak == 0 {
        weak = found!(r"apply\s+X\s+weak", text) as i64;
    }
    if vulnerable == 0 {
        vulnerable = found!(r"apply\s+X\s+vulnerable", text) as i64;
    }
    let times = int!(r"poison\s+to\s+a\s+random\s+enemy\s+(\d+)\s+times", text);
    let poison = int!(r"apply\s+(\d+)\s+poison", text) * if times != 0 { times } else { 1 };
    let poison_needs = poison != 0 && found!(r"if\s+the\s+enemy\s+has\s+poison", text);
    let mut doom = int!(r"apply\s+(\d+)\s+doom", text);
    if doom == 0 && found!(r"apply\s+doom\s+equal\s+to\s+damage\s+dealt", text) {
        doom = int!(r"deals?\s+(\d+)\s+damage", text); // Blight Strike: as much Doom as it hits for
    }
    let shivs = int!(r"add\s+(\d+)\s+(?:\w+\s+)?shivs?\s+into\s+your\s+hand", text); // ("2 Inky Shivs" too: Blade of Ink)
    let heal = int!(r"\bheal\s+(\d+)\s+hp", text);
    let star_gain = match search!(r"gain\s+(\d+)?\s*((?:\[star_icon\.png\]\s*)+)", text) {
        Some(m) => match m.get(1) {
            Some(n) => to_int(n.as_str()),
            None => m[2].matches("star_icon").count() as i64,
        },
        None => 0,
    };
    let (forge, summon) = (int!(r"forge\s+(\d+)", text), int!(r"summon\s+(\d+)", text));
    let mut channel: Vec<String> = Vec::new();
    for m in crate::re!(r"(?i)channel\s+(\d+)\s+(lightning|frost|dark|plasma|glass)").captures_iter(text) {
        for _ in 0..to_int(&m[1]) {
            channel.push(m[2].to_uppercase());
        }
    }
    if channel.is_empty() {
        if let Some(m) = search!(r"channel\s+X\s+(lightning|frost|dark|plasma|glass)", text) {
            channel = vec![m[1].to_uppercase()]; // Tempest: one per energy spent
        }
    }
    // "Evoke your rightmost Orb twice." / "... 4 times."
    let evoke = if found!(r"\bevoke\s+your", text) {
        if found!(r"evoke[^.]*twice", text) {
            2
        } else {
            match int!(r"evoke[^.]*?(\d+)\s+times", text) {
                0 => 1,
                n => n,
            }
        }
    } else {
        0
    };
    let evoke_all = match search!(r"\bevoke\s+all\s+(?:of\s+)?your\s+orbs(\s+twice)?", text) {
        Some(m) => {
            if m.get(1).is_some() {
                2
            } else {
                1
            }
        }
        None => 0,
    };
    let (next_energy, next_draw, next_block) = (_icons(next_text), int!(r"draw\s+(\d+)\s+cards?", next_text), int!(r"gain\s+(\d+)\s+block", next_text));
    let enemy_hp_loss = int!(r"enemy\s+loses\s+(\d+)\s+hp", text);
    let mut souls = int!(r"add\s+(\d+)\s+souls?", text);
    if souls == 0 {
        souls = found!(r"add\s+a\s+soul", text) as i64;
    }
    let aoe = target == "AllEnemies" || found!(r"all\s+enemies", text);
    let random_target = found!(r"random\s+enemy", text);
    let (aim, stretch) = (int!(r"gain\s+(\d+)\s+aim", text), int!(r"gain\s+(\d+)\s+stretch", text));
    let mantra = int!(r"gain\s+(\d+)\s+mantra", text);
    let intangible = int!(r"gain\s+(\d+)\s+intangible", full_text); // (at once, a Power too: Wraith Form)
    let stance = match search!(r"\benter\s+(wrath|calm|divinity)\b", text) {
        Some(m) => m[1].to_uppercase(),
        None => {
            if found!(r"\bexit\s+your\s+stance\b", text) {
                "EXIT".to_string()
            } else {
                String::new()
            }
        }
    };
    let known = [damage, block, vulnerable, weak, draw, energy_gain, strength, enemy_strength_loss, poison, doom, shivs, aim, stretch, melody_block, impaled_only as i64]
        .iter()
        .chain([star_gain, forge, summon, dexterity, channel.len() as i64, evoke, evoke_all, next_energy, next_draw, next_block, enemy_hp_loss, souls, heal, !stance.is_empty() as i64, mantra].iter())
        .any(|x| *x != 0);
    let can_play = card.get("can_play").map(|c| c.truthy()).unwrap_or(true);
    let keywords = card["keywords"].list();
    let name = card["name"].or(&card["id"]);
    CardInfo {
        index: card["index"].int(),
        name: if name.truthy() { base::str_of(name) } else { "?".to_string() },
        r#type: ctype.clone(),
        cost: _cost(&card["cost"]),
        star_cost: if card["star_cost"].is_null() || card["star_cost"].as_str() == Some("") { 0 } else { _cost(&card["star_cost"]) },
        key: _card_key(card),
        damage,
        hits,
        double_if_vulnerable,
        aoe,
        random_target,
        block,
        vulnerable,
        weak,
        draw,
        energy_gain,
        hp_loss,
        known,
        strength,
        strength_lasts,
        enemy_strength_loss,
        enemy_strength_lasts,
        poison,
        poison_needs,
        doom,
        shivs,
        star_gain,
        forge,
        summon,
        dexterity,
        dexterity_lasts,
        channel,
        evoke,
        evoke_all,
        next_energy,
        next_draw,
        next_block,
        enemy_hp_loss,
        souls,
        heal,
        needs_target: target == "AnyEnemy",
        playable: can_play,
        deadly: found!(r"\bdie\b", full_text),
        block_lock: found!(r"(cannot|can't|can not)\s+gain\s+(any\s+)?block", full_text),
        osty_attack: found!(r"\bOsty\b[^.]*\bdeals\b|if\s+Osty\s+is\s+alive", full_text),
        // (Hex: "Hexed")
        ethereal: crate::re!(r"\bEthereal\b").is_match(full_text) || keywords.iter().any(|k| k.is_object() && matches!(base::str_of(&k["name"]).to_lowercase().as_str(), "ethereal" | "hexed")),
        ends_turn: found!(r"(?:^|\.\s*)(?:end\s+your\s+turn|exhaust\s+your\s+hand)\.", full_text),
        replay: _replay(card, full_text),
        play_limit: if found!(r"only\s+play\s+\d+\s+more\s+card", full_text) { int!(r"you\s+can\s+only\s+play\s+(\d+)\s+more\s+cards?\s+this\s+turn", full_text) } else { -1 },
        shoots: found!(r"\bshoot\s+(?:an?|\d+|x)\s+arrows?\b", text),
        aim_times,
        aim,
        stretch,
        impaled_only,
        on_impaled: if on_impaled != (0, 0) { Some(on_impaled) } else { None },
        splash: found!(r"damage\s+all\s+other\s+enemies\s+equal\s+to\s+the\s+damage\s+dealt", text),
        stretch_dealt: found!(r"gain\s+stretch\s+equal\s+to\s+the\s+damage\s+dealt", text),
        dislodge: found!(r"\bdislodge\b", text),
        impaled_double: found!(r"double\s+damage\s+to\s+impaled", text),
        arrow_block: found!(r"if\s+you\s+have\s+an\s+arrow,\s*gain\s+block\s+an\s+additional\s+time", full_text), // ("If you ..." is not in `text`)
        melody: melodies(&card["name"].text()),
        melody_block,
        keeps_hand: _keeps_hand(full_text),
        melody_hits: found!(r"additional\s+time\s+for\s+each\s+melody", text),
        melody_twice: match crate::re!(r"(?i)if\s+you\s+have\s+an?\s+[^,.]*melody[^,.]*,\s*hits\s+twice").find(full_text) {
            Some(m) => crate::re!(r"(?i)(\w+)\s+melody").captures_iter(m.as_str()).map(|w| w[1].to_uppercase()).collect(),
            None => Vec::new(),
        },
        energy_drain: if ctype == "Power" { int!(r"gain\s+(\d+)\s+less\s+energy\s+at\s+the\s+start\s+of\s+(?:your|each)\s+turn", full_text) } else { 0 },
        stance,
        wrath_next: found!(r"\bnext\s+turn,\s*enter\s+wrath\b", next_text),
        verse: match search!(r"the\s+next\s+(?:(\d+)\s+)?\W*wah\W+(?:or\s+\W*)?cho\W*(?:,?\s*or\s+\W*ki\W*)?\s*cards?\s+you\s+play\s+this\s+turn\s+(?:is|are)\s+played\s+an\s+additional\s+time", full_text) {
            Some(m) => m.get(1).map(|n| to_int(n.as_str())).unwrap_or(1),
            None => 0,
        },
        // (Sacrifice: "he dies")
        osty_dies: found!(r"\b(?:Osty|he)\s+dies", full_text),
        doom_kills: found!(r"kill\s+enemies\s+with\s+at\s+least\s+as\s+much\s+Doom", full_text),
        debris: if found!(r"fill\s+your\s+hand\s+with\s+debris", text) {
            -1
        } else {
            match int!(r"add\s+(\d+)\s+debris", text) {
                0 => found!(r"add\s+a\s+debris", text) as i64,
                n => n,
            }
        },
        junk: if !matches!(ctype.as_str(), "Power" | "Status" | "Curse") { _JUNK_ADDED().captures_iter(full_text).map(|m| _count(&m[1])).sum() } else { 0 },
        enemy_strength_gain: int!(r"\bthe\s+enem(?:y|ies)\s+gains?\s+(\d+)\s+strength", full_text),
        bound: keywords.iter().any(|k| k.is_object() && base::str_of(&k["name"]).to_lowercase() == "bound"),
        short: !can_play && card["unplayable_reason"].truthy() && base::str_of(&card["unplayable_reason"]).split(',').all(|r| matches!(r.trim(), "EnergyCostTooHigh" | "StarCostTooHigh")),
        mantra,
        sadness: _sadness(text),
        sad_turn: if ctype == "Power" { _sad_turn(full_text) } else { None },
        intangible,
    }
}

/// A count as card texts write it: "a" or "an" for 1, else the digits.
fn _count(word: &str) -> i64 {
    if matches!(word.to_lowercase().as_str(), "a" | "an") {
        1
    } else {
        to_int(word)
    }
}

/// Sadness a played card puts in the hand ("Add 2 Sadness into your Hand", "Transform this into Sadness and return it to your
/// Hand"), less what it turns into Joy ("Transform 1 random Sadness in your Hand into Joy").
fn _sadness(text: &str) -> i64 {
    if !text.to_lowercase().contains("sadness") {
        return 0;
    }
    let mut added: i64 = crate::re!(r"(?i)add\s+(\d+|an?)\s+sadness\s+(?:in)?to\s+your\s+hand").captures_iter(text).map(|m| _count(&m[1])).sum();
    added += found!(r"transform\s+this\s+into\s+sadness", text) as i64;
    added - crate::re!(r"(?i)transform\s+(\d+)\s+random\s+sadness\s+in\s+your\s+hand\s+into\s+joy").captures_iter(text).map(|m| to_int(&m[1])).sum::<i64>()
}

/// A Power's (Sadness, extra cards drawn) at the start of every turn: Ennui (1, 2), Ecstasy (-1, 0); None for the rest.
fn _sad_turn(text: &str) -> Option<(i64, i64)> {
    if let Some(m) = search!(r"at\s+the\s+start\s+of\s+your\s+turn,\s*add\s+(\d+|an?)\s+sadness\s+to\s+your\s+hand(?:\s+and\s+draw\s+(\d+)\s+additional\s+cards?)?", text) {
        return Some((_count(&m[1]), m.get(2).map(|n| to_int(n.as_str())).unwrap_or(0)));
    }
    if let Some(m) = search!(r"at\s+the\s+start\s+of\s+your\s+turn,\s*transform\s+(\d+)\s+random\s+sadness\s+in\s+your\s+hand\s+into\s+joy", text) {
        return Some((-to_int(&m[1]), 0));
    }
    None
}

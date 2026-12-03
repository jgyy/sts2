//! What the turn and the deck hold beyond the enemies: losses the turn brings, draws, energy, limits on plays, set-up cards.

use super::*;

/// Damage we take at the end of our turn while the Strangler lives.
pub fn constrict(player: &Value) -> i64 {
    _stacks(player, "CONSTRICT")
}

/// HP we lose this turn if we do nothing more.
pub fn expected_loss(state: &Value) -> i64 {
    let player = &state["player"];
    let incoming: i64 = read_enemies(state).iter().map(|e| e.incoming + e.fuse).sum();
    0.max(incoming - player["block"].int() - end_of_turn_block(player) - osty_hp(player))
}

/// Turns until the Sandpit swallows us (None when there is none).
pub fn _sandpit(state: &Value) -> Option<i64> {
    std::iter::once(&state["player"]).chain(state["battle"]["enemies"].list()).find_map(|c| _shown(c, "SANDPIT", 1))
}

/// Chance that the next hand holds no Frantic Escape (from the piles as they are), and a hand a few turns on (from the whole deck).
pub fn _escape_odds(player: &Value, hand_draw: i64) -> (f64, f64) {
    let is_escape = |c: &&Value| c["name"].text().starts_with("Frantic Escape");

    /// No Escape among d cards drawn from n that hold k of them.
    fn none(n: i64, k: i64, d: i64) -> f64 {
        if n <= 0 || d <= 0 {
            return 1.0;
        }
        let d = d.min(n);
        let mut p = 1.0;
        for i in 0..d {
            p *= fmax(0.0, (n - k - i) as f64 / (n - i) as f64);
        }
        p
    }

    let Some(draw) = player["draw_pile"].as_array() else { return (0.3, 0.3) };
    let later: Vec<&Value> = player["discard_pile"].list().iter().chain(player["hand"].list()).collect();
    let (n, k) = (draw.len() as i64, draw.iter().filter(is_escape).count() as i64);
    let (m, j) = (later.len() as i64, later.iter().copied().filter(is_escape).count() as i64);
    let next_hand = if n >= hand_draw {
        none(n, k, hand_draw)
    } else {
        // the pile runs out: the rest of the hand comes from the reshuffled discards
        none(n, k, n) * none(m, j, hand_draw - n)
    };
    let usual = if n + m >= hand_draw { none(n + m, k + j, hand_draw) } else { 0.3 };
    (next_hand, fmax(usual, 0.05))
}

/// (cards we are cycling through this fight: hand, draw and discard piles; how many of them are dead weight).
pub fn deck_count(player: &Value) -> (i64, i64) {
    let piles: Vec<&Value> = ["hand", "draw_pile", "discard_pile"].iter().flat_map(|pile| player[*pile].list()).collect();
    if !player["draw_pile"].is_array() {
        return (piles.len() as i64 + player["draw_pile_count"].int() + player["discard_pile_count"].int(), 0);
    }
    let dead = |c: &&&Value| {
        let text = c["description"].text();
        crate::re!(r"(?i)\bunplayable\b").is_match(&text) || text.trim() == "Exhaust."
    };
    (piles.len() as i64, piles.iter().filter(dead).count() as i64)
}

/// What `added` more dead cards in the deck cost over the rest of the fight, in damage: each takes a card's place in a hand, every shuffle.
pub fn junk_cost(fight: &str, round_no: i64, deck: (i64, i64), added: i64) -> f64 {
    let (cards, junk) = deck;
    let turns = 1.max(by_fight(fight, [10, 6, 4]) - round_no);
    let size = 10.max(cards + added);
    added as f64 * (turns as f64 * 5.0 / size as f64) * 3.0 * (1.0 + 2.0 * (junk + added) as f64 / size as f64)
}

/// Block a relic gives when the turn ends without any (Orichalcum).
pub fn _bare_block(player: &Value) -> i64 {
    player["relics"].list().iter().find_map(|r| crate::re!(r"(?i)end your turn without block, gain (\d+) block").captures(&r["description"].text()).map(|m| m[1].parse::<i64>().unwrap_or(0))).unwrap_or(0)
}

/// What drawing a card is worth right now, from what is left to draw: (points if free, share that cost energy, points per energy).
pub fn _draw_worth(player: &Value) -> (f64, f64, f64) {
    let mut pile: Vec<&Value> = player["draw_pile"].list().iter().collect();
    if pile.len() < 3 {
        pile.extend(player["discard_pile"].list()); // it is about to be shuffled back in
    }
    if pile.len() < 3 {
        return (2.0, 0.0, 0.0);
    }
    let mut free = 0.0;
    let mut paid: Vec<f64> = Vec::new();
    for c in &pile {
        let text = c["description"].text();
        if crate::re!(r"(?i)\bunplayable\b").is_match(&text) {
            continue;
        }
        let info = parse(c);
        let mut worth = 1.2 * info.total_damage() as f64 * (if info.aoe { 1.4 } else { 1.0 }) + info.block as f64 + 2.0 * ((info.vulnerable > 0) as i64 as f64) + 1.5 * info.draw as f64;
        if !info.known {
            worth = 3.0;
        }
        if info.cost == 0 && info.star_cost <= 0 {
            free += worth;
        } else {
            paid.push(worth / 1.max(if info.is_x() { 2 } else { info.cost }) as f64);
        }
    }
    let n = pile.len() as f64;
    (free / n, paid.len() as f64 / n, if paid.is_empty() { 0.0 } else { base::fsum(paid.iter().copied()) / paid.len() as f64 })
}

/// Damage the next Wither does if still in the hand when the turn ends: 3 a level ("Wither+2" does 9); Aeonglass adds a level every third round.
pub fn _next_wither(player: &Value, round_no: i64) -> i64 {
    let mut level = 0.max(base::floordiv(round_no - 1, 3));
    for pile in ["hand", "draw_pile", "discard_pile", "exhaust_pile"] {
        for c in player[pile].list() {
            if let Some(n) = _wither_level(&c["name"].text()) {
                level = level.max(n);
            }
        }
    }
    3 * (level + 1)
}

/// What each card played costs in Withers still to come, in points: a sixth of what one does as it comes round again with the deck.
pub fn _wither_bill(player: &Value, round_no: i64, wither_hp: i64) -> f64 {
    let count = |p: &str| {
        let shown = &player[format!("{p}_count").as_str()];
        if shown.truthy() {
            shown.int()
        } else {
            player[p].list().len() as i64
        }
    };
    let deck = player["hand"].list().len() as i64 + count("draw_pile") + count("discard_pile");
    let again = fmin(1.5, 1.max(WITHER_FIGHT.get() - round_no) as f64 / fmax(3.0, deck as f64 / 5.0)); // times it comes round again
    again * (2.5 * (wither_hp + 3) as f64 + 6.0) / 6.0
}

/// How many more cards we may play this turn, when something limits it.
pub fn cards_left_this_turn(state: &Value) -> Option<i64> {
    let player = &state["player"];
    let played = state["_plays_this_turn"].int();
    let mut limits: Vec<i64> = Vec::new();
    if _has_power(player, "RINGING") {
        // "You can only play 1 card this turn."
        limits.push(1);
    }
    if _has_power(player, "SLOTH") {
        // "You cannot play more than 3 cards each turn." (by the number on the power: a card played twice counts twice)
        limits.push(played + 3 - 0.max(_shown(player, "SLOTH", 0).unwrap_or(0)));
    }
    for c in player["hand"].list().iter().chain(player["relics"].list()) {
        // (a relic too: Velvet Choker, 6 a turn)
        if let Some(m) = crate::re!(r"(?i)cannot play more than (\d+) cards").captures(&c["description"].text()) {
            limits.push(m[1].parse::<i64>().unwrap_or(0));
        }
    }
    let mut left: Vec<i64> = limits.iter().map(|n| 0.max(n - played)).collect();
    // The first game's Time Eater counts every card we play (Time Warp, kept from turn to turn): the 12th ends our turn.
    left.extend(state["battle"]["enemies"].list().iter().filter_map(|e| _shown(e, "TIME_WARP", 0)).map(|warp| 12 - 0.max(warp)));
    // "You can only play 1 more card this turn": the game counts it down, 1 then 0
    if let Some(encore) = _shown(player, "ENCORE", 1) {
        left.push(0.max(encore));
    }
    left.into_iter().min()
}

/// (Energy the next hand can spend beyond what it will have already, what each card kept in the hand adds to that): five cards
/// of the draw pile at their mean cost (X and over 3 as 3, Unplayable as 0) against the energy coming. None before a Ringing turn.
pub fn next_room(state: &Value) -> (f64, f64) {
    let player = &state["player"];
    for e in state["battle"]["enemies"].list() {
        if RINGERS.contains(&_kind(&base::str_of(&e["entity_id"])).as_str()) && e["intents"].list().iter().any(|i| _str_of(i, "type").to_lowercase().contains("debuff")) {
            return (-99.0, 0.0);
        }
    }
    let mut pile: Vec<&Value> = player["draw_pile"].list().iter().collect();
    if pile.len() < 5 {
        pile.extend(player["discard_pile"].list()); // (shuffled back in before the hand is drawn)
    }
    if pile.is_empty() {
        return (99.0, 1.0); // (no piles in the state: every energy counts)
    }

    let cost = |c: &&Value| -> f64 {
        if crate::re!(r"(?i)\bunplayable\b").is_match(&c["description"].text()) {
            return 0.0;
        }
        let n = if c["cost"].truthy() { base::str_of(&c["cost"]) } else { "0".to_string() };
        if !n.is_empty() && n.chars().all(|ch| ch.is_ascii_digit()) {
            fmin(3.0, n.parse::<f64>().unwrap_or(3.0))
        } else {
            3.0
        }
    };

    let per = base::fsum(pile.iter().map(cost)) / pile.len() as f64;
    let draws = 5 + 0.max(power_amount(player, "DRAW_CARDS_NEXT_TURN")) - 0.max(power_amount(player, "MIND_ROT")); // ("Draw 1 fewer card each turn")
    let have = _int_or(&player["max_energy"], 3) + 0.max(power_amount(player, "ENERGY_NEXT_TURN"));
    let mut caps: Vec<i64> = if _has_power(player, "SLOTH") { vec![3] } else { vec![] }; // (the Knowledge Demon's: "You cannot play more than 3 cards each turn")
    caps.extend(player["relics"].list().iter().filter_map(|r| crate::re!(r"(?i)cannot play more than (\d+) cards").captures(&r["description"].text()).map(|m| m[1].parse::<i64>().unwrap_or(0))));
    if let Some(&cap) = caps.iter().min() {
        if draws >= cap {
            // The plays a turn allows are used up by what it draws: a Retained hand adds no play, it only stands in for a card drawn.
            return (cap as f64 * per - have as f64, 0.0);
        }
    }
    (draws as f64 * per - have as f64, per)
}

/// What `gained` energy next turn is worth, in damage, with `kept` cards retained in the hand (next_room's `room`).
pub fn next_energy_worth(gained: i64, room: (f64, f64), kept: i64) -> f64 {
    let usable = fmin(gained as f64, fmax(0.0, room.0 + kept as f64 * room.1));
    NEXT_ENERGY.get() * usable + SPARE_ENERGY.get() * (gained as f64 - usable)
}

/// Void Form ("The first 2 cards you play each turn are free to play"): how many of the next cards cost nothing (a cost on show: none).
pub fn free_plays(state: &Value) -> i64 {
    let player = &state["player"];
    let costly = |c: &Value| {
        let cost = if c["cost"].truthy() { base::str_of(&c["cost"]) } else { "0".to_string() };
        !matches!(cost.trim(), "0" | "X")
    };
    if player["hand"].list().iter().any(costly) {
        return 0;
    }
    0.max(_stacks(player, "VOID_FORM") - state["_plays_this_turn"].int())
}

/// What playing a Power is worth in an ordinary fight: from the table, else a guess from its cost; in a long fight, not less than crowd.rs says.
pub fn _power_worth(c: &CardInfo, long_fight: bool) -> f64 {
    let worth = match POWER_VALUE.get(c.key.as_str()) {
        Some(w) => *w,
        None => 5.0 + 2.0 * c.cost.max(0) as f64,
    };
    let crowd = if long_fight { crowd_rating(&c.key) } else { None };
    match crowd {
        None => worth,
        Some(crowd) => fmax(worth, 2.5 * c.cost.max(1) as f64 + 2.0 * (crowd - 4.0)),
    }
}

/// A card worth playing with nobody to aim at (the enemy is gone for the turn and comes back): whatever lasts, and draws while energy is left.
pub fn _set_up(playable: &[CardInfo], energy: i64) -> Option<Action> {
    let mut best: Option<&CardInfo> = None;
    let mut best_worth = 0.0;
    for c in playable {
        if c.needs_target || c.r#type == "Status" || c.r#type == "Curse" || c.deadly || c.block_lock || (c.is_x() && energy <= 0) {
            continue;
        }
        let (x, cost) = if c.is_x() { (energy, energy) } else { (1, c.cost) };
        let b = |flag: bool| flag as i64 as f64;
        let mut worth = if c.r#type == "Power" { _power_worth(c, true) } else { 0.0 };
        worth += (4.0 * c.channel.len() as f64 + c.summon as f64 + 1.5 * c.souls as f64) * x as f64 + 0.5 * c.forge as f64 + 2.5 * c.star_gain as f64;
        worth += 4.0 * c.strength as f64 * b(c.strength_lasts) + 3.5 * c.dexterity as f64 * b(c.dexterity_lasts) - ENERGY_DRAIN.get() * c.energy_drain as f64;
        worth += 5.0 * c.next_energy as f64 + 1.5 * c.next_draw as f64 + 0.8 * c.next_block as f64;
        if energy - cost > 0 || c.energy_gain != 0 {
            worth += 1.0 * c.draw as f64 + 2.0 * c.energy_gain as f64;
        }
        worth -= 3.0 * c.hp_loss as f64;
        worth /= cost as f64 + 0.5;
        if worth > best_worth {
            best = Some(c);
            best_worth = worth;
        }
    }
    best.map(|c| ("play_card".to_string(), json!({"card_index": c.index})))
}

/// Beating Remnant: "You cannot lose more than 20 HP in a single turn." (0: no such relic)
pub fn loss_cap(player: &Value) -> i64 {
    player["relics"].list().iter().find_map(|r| crate::re!(r"(?i)cannot lose more than (\d+) HP in a single turn").captures(&r["description"].text()).map(|m| m[1].parse::<i64>().unwrap_or(0))).unwrap_or(0)
}

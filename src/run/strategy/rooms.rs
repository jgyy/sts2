//! Rooms between fights: rewards, card rewards, rest sites, shops and treasure chests.

use super::*;

// ------------------------------------------------------------------ rewards
/// No room for a potion: the belt is full, or a relic (Sozu) forbids potions (and the shop would sell one for nothing).
pub(super) fn _belt_full(player: &Value) -> bool {
    for relic in player["relics"].list() {
        if relic["description"].text().to_lowercase().contains("no longer obtain potions") {
            return true;
        }
    }
    player["potions"].list().len() as i64 >= slots(player)
}

/// `int(player.get("max_potion_slots") or 3)`.
fn slots(player: &Value) -> i64 {
    if player["max_potion_slots"].truthy() {
        player["max_potion_slots"].int()
    } else {
        3
    }
}

/// The rewards screen: every reward claimed (highest index first), less the card rewards skipped there and potions with no
/// room (a better one takes the place of the least on a full belt), then on.
pub fn rewards(state: &Value, mem: &mut Memory) -> Vec<Action> {
    let r = &state["rewards"];
    let player = &state["player"];
    let belt_full = _belt_full(player);
    let mut skips_left = mem.card_skips.get(&_where(state)).copied().unwrap_or(0);
    let mut out: Vec<Action> = Vec::new();
    // Highest index first so earlier indices stay valid.
    for item in sorted_by(r["items"].list().iter().cloned(), |i| -index_of(i), false) {
        let kind = base::str_of(&item["type"]);
        if kind == "potion" && belt_full {
            // A potion better than the least on the belt: pour that one away (twice a room at most, so a failed discard cannot loop).
            let held = player["potions"].list();
            let worst = base::min_by_key(held.iter(), |p| boss_worth(p));
            let full = held.len() as i64 >= slots(player); // (and not Sozu, which lets none be taken)
            if let (true, Some(worst)) = (full, worst) {
                if boss_worth(&item) >= boss_worth(worst) + POTION_SWAP && mem.potion_swaps.get(&_where(state)).copied().unwrap_or(0) < 2 {
                    crate::log_debug!(LOG, "potion: {} poured away for {}", base::str_of(&worst["name"]), base::str_of(&item["potion_name"]));
                    out.push(act_("discard_potion", json!({"slot": worst["slot"].int()})));
                }
            }
            continue;
        }
        if kind == "card" && skips_left > 0 {
            skips_left -= 1;
            continue;
        }
        out.push(act_("claim_reward", json!({"index": index_of(&item)})));
    }
    out.push(act_("proceed", json!({})));
    out
}

/// A card reward: the cards by what they add to this deck, best first, skipped when the best falls short of `reward_bar`
/// (a card offered mid-fight is never skipped: the one the turn makes most of).
pub fn card_reward(state: &Value, mem: &mut Memory) -> Vec<Action> {
    let cr = &state["card_reward"];
    let cards = cr["cards"].list();
    let act = as_int(&state["run"]["act"]);
    let who = state["player"]["character"].text();

    let worth = |c: &Value| -> f64 {
        let mut v = deck_value(c) + deck_fit(c, &mem.deck, act, mem.max_energy);
        if let Some(stats) = &mem.card_stats {
            v += stats.borrow_mut().shift(&who, &base::str_of(&c["name"]), Some(_kind(c)));
        }
        v += model_shift(&who, &c["name"].text()) + crate::games::sts1::achieve::lean(&who, &c["name"].text());
        // The starter deck cannot kill anything quickly: an attack first (deck_fit sees to it once the deck is known).
        if mem.deck.is_empty() && act == Some(1) && mem.deck_size < 18 && base::str_of(&c["type"]) == "Attack" && v > 0.0 {
            v += 0.8;
        }
        v
    };

    let mut ranked = sorted_by(cards.iter().cloned(), worth, true);
    let select = |ranked: &[Value]| -> Vec<Action> { ranked.iter().map(|c| act_("select_card_reward", json!({"card_index": index_of(c)}))).collect() };
    if cr["in_combat"].truthy() {
        // A card a potion (or Discovery) offers in a fight is for this fight only: the one the turn makes most of, never none (2026-11-25:
        // the Silent drank an Attack Potion on round 1 of Donu and Deca and skipped all three for "need 4.0").
        ranked = afflictions::offered(&ranked, &state["_fight_state"]);
        if LOG.enabled(Level::Debug) {
            crate::log_debug!(LOG, "card offer in a fight: {}", ranked.iter().map(|c| base::str_of(&c["name"])).collect::<Vec<_>>().join(", "));
        }
        let mut out = select(&ranked);
        out.push(act_("skip_card_reward", json!({})));
        return out;
    }
    let threshold = reward_bar(mem.deck_size, act);
    if LOG.enabled(Level::Debug) {
        let shown: Vec<String> = ranked.iter().map(|c| format!("{} {:.1}", base::str_of(&c["name"]), worth(c))).collect();
        crate::log_debug!(LOG, "card reward (deck {}, need {:.1}): {}", mem.deck_size, threshold, shown.join(", "));
    }
    let take = select(&ranked);
    let skip: Vec<Action> = vec![act_("skip_card_reward", json!({}))];
    if !ranked.is_empty() && worth(&ranked[0]) >= threshold {
        return [take, if get_or_true(cr, "can_skip") { skip } else { vec![] }].concat();
    }
    [skip, take].concat()
}

// ---------------------------------------------------------------- rest site
/// The rest site just before a boss heals below this share of Max HP (act 2 bosses lose ground even from 85-97%).
const HEAL_BELOW: [(i64, f64); 2] = [(1, 0.85), (2, 0.95)];
/// Cards that deal damage a deck needs before Girya's Strength beats an upgrade.
const LIFT_HITTERS: i64 = 5;

/// A rest site: rest or upgrade by what leaves the way to the boss better off (relic options, Recall for the Ruby Key).
pub fn rest_site(state: &Value, mem: &mut Memory) -> Vec<Action> {
    note_ease(state);
    let rs = &state["rest_site"];
    let opts: Vec<Value> = rs["options"].list().iter().filter(|o| get_or_true(o, "is_enabled")).cloned().collect();
    let (player, hp_now, max_hp) = _vitals(state);
    let hp = hp_now as f64 / max_hp as f64;
    // Rest or upgrade: whichever leaves the way to the boss better off (without the map, a rule of thumb; HEAL_BELOW before a boss).
    let act = as_int(&state["run"]["act"]);
    let full = act.and_then(|act| HEAL_BELOW.iter().find(|(a, _)| *a == act)).map_or(0.95, |(_, share)| *share);
    let boss_next = mem.boss_next || modes::of(&state["run"]) == "blitz"; // (Blitz has no map: its rest site leads to the boss)
    let mut heal_first = hp < if boss_next { full } else { 0.6 };
    let node = if mem.map_nodes.is_empty() { None } else { mem.map_at.and_then(|at| mem.map_nodes.get(&at)) };
    if node.is_some_and(|node| base::str_of(&node["type"]) == "RestSite" && node["children"].truthy()) {
        let args = (max_hp, player["gold"].int(), act.unwrap_or(1));
        let mut budget = MAX_PATHS;
        let smith = _upgrade_worth(Some(args.2)) + best_onward(&mem.map_nodes, mem.map_at, &[], hp_now as f64, args.0, args.1, args.2, &mut budget);
        let healed = hp_now as f64 + REST_HEAL * max_hp as f64;
        let healed = if healed < max_hp as f64 { healed } else { max_hp as f64 };
        let mut budget = MAX_PATHS;
        let rest = best_onward(&mem.map_nodes, mem.map_at, &[], healed, args.0, args.1, args.2, &mut budget);
        // Below half HP the path values hardly tell 6 HP from 40 (no boss is won under 30%): heal then, and before a boss.
        heal_first = hp < 0.5 || (rest > smith && hp < 0.95) || (boss_next && hp < full);
        crate::log_debug!(LOG, "rest site at {}/{}: rest {:.1}, upgrade {:.1}", hp_now, max_hp, rest, smith);
    }
    let keys_first = EMERALD_HOLD.get() > 0.0;
    let burning_next = keys_first && node.is_some_and(|node| node["children"].list().iter().filter_map(pair).any(|k| mem.map_nodes.get(&k).is_some_and(|n| n["type"] == "EmeraldElite")));
    heal_first = heal_first || (burning_next && hp < EMERALD_REST.get());

    let rank = |o: &Value| -> f64 {
        let oid = o["id"].or(&o["name"]).text().to_lowercase();
        if oid.contains("rest") || oid.contains("heal") {
            return if heal_first { 10.0 } else { 1.0 };
        }
        if oid.contains("smith") || oid.contains("upgrade") {
            return 5.0;
        }
        if oid == "recall" {
            // The first game's Ruby Key, offered only while it is missing (games/sts1/keys.rs): over an upgrade, and over a rest
            // while healthy enough (not before the boss, nor the burning elite)
            return if keys_first && RUBY_NOW.get() > 0.0 && hp >= RUBY_NOW.get() && !boss_next && !burning_next { 11.0 } else { 5.5 };
        }
        // A relic's option beats the upgrade: Girya's Lift (Strength, for a deck that hits), Shovel's Dig, Pumpkin Candle's Kindle.
        if oid.contains("lift") {
            let hitters = mem.deck.iter().map(_parse).filter(|c| c.damage > 0 && !c.osty_attack).count() as i64;
            return if mem.deck.is_empty() || hitters >= LIFT_HITTERS { 6.0 } else { 4.0 };
        }
        if oid.contains("dig") || oid.contains("kindle") {
            return 6.0;
        }
        3.0
    };

    let out: Vec<Action> = sorted_by(opts, rank, true).iter().map(|o| act_("choose_rest_option", json!({"index": index_of(o)}))).collect();
    let proceed = vec![act_("proceed", json!({}))];
    if rs["can_proceed"].truthy() {
        [proceed, out].concat()
    } else {
        [out, proceed].concat()
    }
}

// --------------------------------------------------------------------- shop
/// What a card removal is worth less in acts 1 and 2 under the `cards_first` setting.
const REMOVAL_EARLY: [(i64, f64); 2] = [(1, 3.5), (2, 1.5)];
/// A shop relic wanted less than this (a fair card) is bought only with 200 Gold to spare.
const RELIC_BAR: f64 = 5.0;
/// Gold a Merchant does not get while Seal of Gold is held (3 a turn for an energy: a boss fight is 10 to 15 turns).
const SEAL_RESERVE: i64 = 45;
/// What the Fake Merchant's relics are worth next to a real one at 7, by what their text does over a run (Snecko Eye???: confusion for nothing).
#[rustfmt::skip]
const _FAKES: [(&str, f64); 9] = [("FAKE_ANCHOR", 5.0), ("FAKE_ORICHALCUM", 4.0), ("FAKE_HAPPY_FLOWER", 3.5), ("FAKE_VENERABLE_TEA_SET", 3.0), ("FAKE_BLOOD_VIAL", 3.0), ("FAKE_LEES_WAFFLE", 3.0),
    ("FAKE_MANGO", 2.5), ("FAKE_STRIKE_DUMMY", 1.5), ("FAKE_SNECKO_EYE", -1.0)];

/// A shop item's card as a card reward lists it (`card_name` -> `name`, ...).
pub(super) fn _shop_card(item: &Value) -> Value {
    let mut card = serde_json::Map::new();
    for k in ["id", "name", "type", "cost", "star_cost", "rarity", "description"] {
        card.insert(k.to_string(), item[format!("card_{k}").as_str()].clone());
    }
    Value::Object(card)
}

/// A shop (`key`: the state's key for it, "shop", or "fake_merchant" for the Fake Merchant's): what is worth its price and
/// affordable, most wanted first, then on. (the original's default: `key` "shop".)
pub fn shop(state: &Value, mem: &mut Memory, key: &str) -> Vec<Action> {
    let mut s = &state[key];
    if key == "fake_merchant" {
        s = &s["shop"];
    }
    if s["error"].truthy() {
        return vec![];
    }
    let player = &state["player"];
    let gold = player["gold"].int();
    let belt_full = _belt_full(player);
    let (act, floor) = _where(state);
    let relics = player["relics"].list();
    if relics.iter().any(|r| r["description"].text().to_lowercase().contains("everything he sells")) {
        // Lord's Parasol empties the shelf by itself and a purchase of ours meanwhile crashes the game: buy nothing, leave when it is done.
        let looks = match mem.parasol {
            Some((a, f, looks)) if (a, f) == (act, floor) => looks + 1,
            _ => 1,
        };
        mem.parasol = Some((act, floor, looks));
        return if looks > 8 || !s["items"].list().iter().any(|i| get_or_true(i, "is_stocked")) { vec![act_("proceed", json!({}))] } else { vec![] };
    }
    let reserve = if relics.iter().any(|r| base::str_of(&r["id"]) == "SEAL_OF_GOLD") { SEAL_RESERVE } else { 0 };
    let debug = LOG.enabled(Level::Debug);
    let mut scored: Vec<(f64, &Value)> = Vec::new();
    let mut shelf: Vec<String> = Vec::new(); // (for the log: what was on offer, what it cost and what we made of it)
    for item in s["items"].list() {
        let price = match item.get("price") {
            Some(price) => price.int(),
            None => item["cost"].int(),
        };
        if !get_or_true(item, "is_stocked") {
            continue;
        }
        let cat = base::str_of(&item["category"]);
        let mut rated: Option<f64> = None; // (a card's rating, for the log, when it is under the bar and so not wanted)
        let want: f64;
        if cat == "card_removal" {
            // From 150 Gold a removal has to beat the relics on the shelf, and early in a run the cards too (`cards_first`).
            let base = if price <= 125 { 9.0 } else { 7.6 - (price - 100) as f64 / 100.0 };
            want = base - knob("cards_first") * act.and_then(|act| REMOVAL_EARLY.iter().find(|(a, _)| *a == act)).map_or(0.0, |(_, less)| *less);
        } else if cat == "relic" {
            // By what the relic does for this deck (relicworth.rs); one worth less than a fair card only out of plenty.
            let relic_id = item["relic_id"].text();
            let mut w = 8.0 - price as f64 / 200.0 + relic_worth(&relic_id, &mem.deck, act, player["hp"].int(), player["max_hp"].int());
            w = if w >= RELIC_BAR || gold - price >= 200 { w } else { -1.0 };
            if relic_id.starts_with("FAKE_") {
                // The Fake Merchant's copies do a fraction of what their names promise, for the same gold a real Merchant takes.
                w = _FAKES.iter().find(|(k, _)| *k == relic_id).map_or(2.0, |(_, v)| *v);
                w = if w >= 3.5 || gold - price >= 200 { w } else { -1.0 };
            }
            want = w;
        } else if cat == "card" {
            let card = _shop_card(item);
            let mut v = deck_value(&card) + deck_fit(&card, &mem.deck, act, mem.max_energy) + crate::games::sts1::achieve::lean(&player["character"].text(), &card["name"].text());
            if let Some(stats) = &mem.card_stats {
                // (what our own runs say of the card and of its kind, as at a card reward)
                v += stats.borrow_mut().shift(&player["character"].text(), &base::str_of(&item["card_name"]), Some(_kind(&card)));
            }
            v += model_shift(&player["character"].text(), &item["card_name"].text());
            // Only cards that make the deck better, and more freely when rich.
            let bar = if gold - price >= 200 {
                4.0
            } else if mem.deck_size < BIG_DECK {
                4.5
            } else {
                5.5
            };
            (want, rated) = (if v >= bar { v } else { -1.0 }, Some(v));
        } else if cat == "potion" {
            // Within reach of a boss (potions.SAVE_FLOORS, and all of act 3) a potion is the best thing gold buys.
            let boss_next = saving(&state["run"]) || floor.is_some_and(|floor| floor > boss_floors(&state["run"])[1]);
            if belt_full {
                want = -1.0;
            } else if boss_next {
                // Before a removal while the belt holds fewer than two, and the one worth most at that boss first.
                let base = if player["potions"].list().len() < 2 { 9.5 } else { 7.0 };
                let more = boss_worth(item) / 60.0;
                want = base + if more < 1.0 { more } else { 1.0 };
            } else {
                want = if gold - price >= 60 { 2.0 } else { -1.0 };
            }
        } else if cat == "blitz" {
            want = modes::blitz_worth(item, &mem.deck, player["hp"].int(), player["max_hp"].int(), slots(player) - player["potions"].list().len() as i64);
            rated = Some(want);
        } else {
            want = -1.0;
        }
        let can = match item.get("can_afford") {
            Some(x) => x.truthy(),
            None => price <= gold,
        };
        let afford = can && (reserve == 0 || gold - price >= reserve);
        if debug {
            let name = item["card_name"].or(&item["relic_name"]).or(&item["potion_name"]).or(&item["blitz_type"]).text();
            shelf.push(format!("{} {} {}{} [{:.1}]", cat, name, price, if afford { "" } else { "!" }, rated.unwrap_or(want)).replace("  ", " "));
        }
        if want > 0.0 && afford {
            scored.push((want, item));
        }
    }
    if debug {
        let shown = format!("{} {}: {}", where_repr(state), gold, shelf.join(", "));
        if shown != mem.logged_shop {
            mem.logged_shop = shown;
            crate::log_debug!(LOG, "shop (gold {}, potions {} of {}): {}", gold, player["potions"].list().len(), slots(player), shelf.join(", "));
        }
    }
    base::sort_by_key(&mut scored, |t| -t.0);
    let mut out: Vec<Action> = scored.iter().map(|(_, i)| act_("shop_purchase", json!({"index": index_of(i)}))).collect();
    out.push(act_("proceed", json!({})));
    out
}

/// A treasure chest: its relics, then on (nothing while it is still opening).
pub fn treasure(state: &Value, _mem: &mut Memory) -> Vec<Action> {
    let t = &state["treasure"];
    let relics = t["relics"].list();
    if relics.is_empty() && !t["can_proceed"].truthy() {
        return vec![]; // chest still opening
    }
    let mut out: Vec<Action> = relics.iter().map(|r| act_("claim_treasure_relic", json!({"index": index_of(r)}))).collect();
    out.push(act_("proceed", json!({})));
    out
}

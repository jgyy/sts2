//! Blitz in the model runs (`sim run --game sts2 --ascension N --set blitz=1`): Slay the Spire 2's short mode, three
//! acts of eight fixed floors (an Ancient, Monster, Monster, Shop, Elite, Treasure, Rest, Boss) with five ascensions of
//! its own and no gold. Read off the live logs, 2026-11-29: A1 starts at 80% HP, A2 has two potion slots, A3 meets the
//! monsters' A8 HP, A4 their A9 blows, A5 adds Ascender's Bane; an act's first monster is from the weak pool and its second is not; the run
//! opens with 3 cards of 10 to add; the shop is three free picks of six entries; the treasure is two relics.

use std::collections::BTreeSet;

use serde_json::json;

use crate::base::JsonExt;
use crate::run::strategy;
use crate::sim::cards::Card;
use crate::sim::content::{common, sts2::CARD_ODDS};
use crate::sim::run::{view_at, Run};

/// An act's rooms after its Ancient, in order.
const ROOMS: [&str; 7] = ["Monster", "Monster", "Shop", "Elite", "Treasure", "RestSite", "Boss"];

/// The shop's entries and how often each was on the shelf (live, 11-28/29: 958 entries in 160 fresh shops).
#[rustfmt::skip]
const OFFERS: [(&str, f64); 20] = [("Potions", 71.0), ("EnchantedCardReward", 70.0), ("RandomUpgrades", 66.0), ("CardRewards", 66.0), ("UpgradedCardReward", 65.0),
    ("CardTransform", 63.0), ("CardEnchant", 63.0), ("CardRemoval", 62.0), ("Relic", 60.0), ("CardUpgrade", 59.0), ("ColorlessCardReward", 54.0), ("UpgradedRareCard", 42.0),
    ("TwoMoreChoices", 38.0), ("RareCardReward", 38.0), ("Glam", 31.0), ("TwoRelics", 29.0), ("PrismaticCardReward", 26.0), ("CardRewardOfEachRarity", 24.0),
    ("FullHealAndMaxHp", 23.0), ("UpgradedRareCardReward", 16.0)];
/// Entries that always add a curse to the deck (live: 6 kinds in 1,152 entries, none of the others ever).
const CURSED: [&str; 6] = ["TwoRelics", "TwoMoreChoices", "Glam", "CardRewardOfEachRarity", "UpgradedRareCardReward", "FullHealAndMaxHp"];

/// The standard ascension whose monsters a Blitz level meets.
pub fn foe_asc(level: i64) -> i64 {
    match level {
        ..=2 => 0,
        3 => 8,
        _ => 9,
    }
}

/// The run's start at its Blitz level: less HP from A1, two potion slots from A2, Ascender's Bane from A5.
pub fn setup(run: &mut Run) {
    if run.asc >= 1 {
        run.hp = run.max_hp * 4 / 5;
    }
    if run.asc >= 2 {
        run.potions.truncate(2);
    }
    if run.asc >= 5 {
        run.deck.push((run.game.make)("ASCENDERS_BANE", false));
    }
}

/// Neow's Blitz gift: three cards of ten to add to the deck.
pub fn start(run: &mut Run) {
    let own = (run.game.pool)(&run.character);
    let offered = common::offer(run, &own, 10, &CARD_ODDS(), "elite", 0.0);
    let cards: Vec<_> = offered.iter().enumerate().map(|(i, c)| view_at(c, i)).collect();
    let state = run.screen("card_select", ("card_select", json!({"screen_type": "select", "prompt": "Choose 3 cards to add to your Deck.", "cards": cards, "preview_showing": false, "can_confirm": false, "can_cancel": false})));
    (run.mem.select_key, run.mem.selected) = (String::new(), BTreeSet::new());
    let picks: Vec<usize> = strategy::card_select(&state, &mut run.mem).iter().filter(|(a, _)| a == "select_card").map(|(_, p)| p["index"].int() as usize).take(3).collect();
    for i in picks {
        run.add_card(offered[i].clone());
    }
}

/// One act: the Ancient's floor (act_start met it), then the fixed rooms.
pub fn act(run: &mut Run) -> bool {
    run.floor += 1;
    for kind in ROOMS {
        run.floor += 1;
        run.digest.push(format!("M{}", &kind[..2]));
        if !run.room(kind) {
            return false;
        }
    }
    (run.game.boss_won)(run);
    true
}

/// The treasure room: two relics.
pub fn treasure(run: &mut Run) {
    for _ in 0..2 {
        let rid = (run.game.random_relic)(run, true);
        run.gain_relic(&rid);
    }
}

/// The shop: six entries drawn by how often each is on the shelf, three of them taken for free as the bot chooses
/// (Two More Choices gives one more pick).
pub fn shop(run: &mut Run) {
    run.log_add("shops", 1);
    let mut pool = OFFERS.to_vec();
    let mut stock: Vec<&str> = Vec::new();
    while stock.len() < 6 {
        let mut r = run.rng.random() * pool.iter().map(|o| o.1).sum::<f64>();
        let at = pool.iter().position(|o| {
            r -= o.1;
            r < 0.0
        });
        stock.push(pool.remove(at.unwrap_or(pool.len() - 1)).0);
    }
    let mut picks = 3;
    while picks > 0 {
        let shown: Vec<_> = stock.iter().enumerate().map(|(i, t)| json!({"index": i, "category": "blitz", "blitz_type": t, "cursed": CURSED.contains(t), "price": 0, "cost": 0, "can_afford": true, "is_stocked": true})).collect();
        let state = run.screen("shop", ("shop", json!({"items": shown, "can_proceed": true})));
        let Some(mut at) = strategy::shop(&state, &mut run.mem, "shop").iter().find(|(a, _)| a == "shop_purchase").map(|(_, p)| p["index"].int() as usize) else { return };
        if run.knobs.contains_key("blitz_random_shop") {
            at = run.rng.choice_index(stock.len()); // (what modes::blitz_worth was measured from)
        }
        let kind = stock.remove(at);
        picks += if kind == "TwoMoreChoices" { 1 } else { -1 };
        take(run, kind);
        run.log_push("bought", json!(kind));
        run.digest.push(format!("B{kind}"));
    }
}

/// What a shop entry gives (enchantments and Glam, which the model has not, as an upgrade).
fn take(run: &mut Run, kind: &str) {
    let g = run.game.clone();
    if CURSED.contains(&kind) {
        let curse = (g.random_curse)(run);
        run.deck.push(curse);
    }
    let own = (g.pool)(&run.character);
    let rares = |run: &mut Run, n: i64| common::offer(run, &own, n, &CARD_ODDS(), "boss", 0.0);
    let upgraded = |mut cards: Vec<Card>| {
        cards.iter_mut().for_each(|c| c.up = true);
        cards
    };
    match kind {
        "Relic" | "TwoRelics" => {
            for _ in 0..1 + (kind == "TwoRelics") as usize {
                let rid = (g.random_relic)(run, false);
                run.gain_relic(&rid);
            }
        }
        "Potions" => {
            for _ in 0..2 {
                let p = (g.random_potion)(run);
                run.add_potion(p);
            }
        }
        "CardRewards" | "EnchantedCardReward" | "UpgradedCardReward" => {
            for _ in 0..1 + (kind == "CardRewards") as usize {
                let offered = (g.card_choices)(run, "monster");
                run.card_reward(if kind == "UpgradedCardReward" { upgraded(offered) } else { offered }, true);
            }
        }
        "RareCardReward" | "UpgradedRareCardReward" => {
            let offered = rares(run, 3);
            run.card_reward(if kind == "RareCardReward" { offered } else { upgraded(offered) }, true);
        }
        "UpgradedRareCard" => {
            let card = upgraded(rares(run, 1)).remove(0);
            run.add_card(card);
        }
        "CardRewardOfEachRarity" => {
            let mut offered = Vec::new();
            for rarity in ["Common", "Uncommon", "Rare"] {
                let like: Vec<_> = own.iter().filter(|d| d.rarity == rarity).cloned().collect();
                if !like.is_empty() {
                    offered.push(Card::new(run.rng.choice(&like), false));
                }
            }
            run.card_reward(offered, true);
        }
        "ColorlessCardReward" | "PrismaticCardReward" => {
            let offered = common::offer(run, &(g.colorless)(), 3, &CARD_ODDS(), "monster", 0.0);
            run.card_reward(offered, true);
        }
        "CardUpgrade" | "CardEnchant" | "Glam" => {
            run.upgrade_one();
        }
        "RandomUpgrades" => {
            for _ in 0..2 {
                let fresh: Vec<u64> = run.deck.iter().filter(|c| !c.up && !matches!(c.r#type(), "Status" | "Curse")).map(|c| c.uid).collect();
                if !fresh.is_empty() {
                    let uid = *run.rng.choice(&fresh);
                    run.deck.iter_mut().filter(|c| c.uid == uid).for_each(|c| c.up = true);
                }
            }
        }
        "CardRemoval" => {
            run.remove_one();
        }
        "CardTransform" => {
            if let Some(old) = run.choose_from_deck("transform", "Choose a card to Transform.", None) {
                run.take_card(&old);
                let new = (g.card_choices)(run, "monster").remove(0);
                run.add_card(new);
            }
        }
        "FullHealAndMaxHp" => {
            run.max_hp += 6;
            run.hp = run.max_hp;
        }
        _ => {}
    }
}

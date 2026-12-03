//! The Watcher's cards, as the planner reads them (notation: ironclad.rs). What a stance does is worked out in stance.rs.

use indexmap::IndexMap;
use std::sync::OnceLock;

#[rustfmt::skip]
static CARDS_ROWS: &[(&str, &str)] = &[
    ("STRIKE_P", "Deal 6(9) damage."), ("DEFEND_P", "Gain 5(8) Block."), ("ERUPTION", "Deal 9 damage. Enter Wrath."), ("VIGILANCE", "Gain 8(12) Block. Enter Calm."),
    // commons
    ("BOWLING_BASH", "Deal 7(10) damage for each enemy in combat."), ("CONSECRATE", "Deal 5(8) damage to ALL enemies."), ("CRESCENDO", "Retain. Enter Wrath. Exhaust."),
    ("CRUSH_JOINTS", "Deal 8(10) damage. If the last card played this combat was a Skill, apply 1(2) Vulnerable."), ("CUT_THROUGH_FATE", "Scry 2(3). Deal 7(9) damage. Draw 1 card."), ("EMPTY_BODY", "Gain 7(10) Block. Exit your Stance."),
    ("EMPTY_FIST", "Deal 9(14) damage. Exit your Stance."), ("EVALUATE", "Gain 6(10) Block. Shuffle an Insight into your draw pile."), ("FLURRY_OF_BLOWS", "Deal 4(6) damage."), ("FLYING_SLEEVES", "Retain. Deal 4(6) damage twice."),
    ("FOLLOW_UP", "Deal 7(11) damage. If the last card played this combat was an Attack, gain 1 Energy."), ("HALT", "Gain 3(4) Block. If you are in Wrath, gain 9(14) additional Block."), ("JUST_LUCKY", "Scry 1(2). Gain 2(3) Block. Deal 3(4) damage."),
    ("PRESSURE_POINTS", "Apply 8(11) Mark. ALL enemies lose HP equal to their Mark."), ("PROSTRATE", "Gain 2(3) Mantra. Gain 4 Block."), ("PROTECT", "Retain. Gain 12(16) Block."),
    ("SASH_WHIP", "Deal 8(10) damage. If the last card played this combat was an Attack, apply 1(2) Weak."), ("TRANQUILITY", "Retain. Enter Calm. Exhaust."), ("THIRD_EYE", "Gain 7(9) Block. Scry 3(5)."),
    // uncommons
    ("BATTLE_HYMN", "At the start of each turn, add a Smite into your hand."), ("CARVE_REALITY", "Deal 6(10) damage. Add a Smite into your hand."), ("COLLECT", "Put an Miracle+ into your hand at the start of your next X turns. Exhaust."),
    ("CONCLUDE", "Deal 12(16) damage to ALL enemies. End your turn."), ("DECEIVE_REALITY", "Gain 4(7) Block. Add a Safety into your hand."), ("EMPTY_MIND", "Draw 2(3) cards. Exit your Stance."),
    ("FASTING", "Gain 3(4) Strength. Gain 3(4) Dexterity. Gain 1 less Energy at the start of each turn."), ("FEAR_NO_EVIL", "Deal 8(11) damage. If the enemy intends to Attack, enter Calm."),
    ("FOREIGN_INFLUENCE", "Choose 1 of 3 Attacks of any color to add into your hand. Exhaust."), ("FORESIGHT", "At the start of your turn, Scry 3(4)."), ("INDIGNATION", "If you are in Wrath, apply 3(5) Vulnerable to ALL enemies, otherwise enter Wrath."),
    ("INNER_PEACE", "If you are in Calm, draw 3(4) cards, otherwise Enter Calm."), ("LIKE_WATER", "At the end of your turn, if you are in Calm, gain 5(7) Block."),
    ("MEDITATE", "Put 1(2) card from your discard pile into your hand and Retain it. Enter Calm. End your turn."), ("MENTAL_FORTRESS", "Whenever you switch Stances, gain 4(6) Block."), ("NIRVANA", "Whenever you Scry, gain 3(4) Block."),
    ("PERSEVERANCE", "Retain. Gain 5(7) Block. Whenever this card is Retained, increase its Block by 2(3)."), ("PRAY", "Gain 3(4) Mantra. Shuffle an Insight into your draw pile."),
    ("REACH_HEAVEN", "Deal 10(15) damage. Shuffle a Through Violence into your draw pile."), ("RUSHDOWN", "Whenever you enter Wrath, draw 2 cards."), ("SANCTITY", "Gain 6(9) Block. If the last card played this combat was a Skill, draw 2 cards."),
    ("SANDS_OF_TIME", "Retain. Deal 20(26) damage. Whenever this card is Retained, lower its cost by 1."), ("SIGNATURE_MOVE", "Can only be played if this is the only Attack in your hand. Deal 30(40) damage."),
    ("SIMMERING_FURY", "At the start of your next turn, enter Wrath and draw 2(3) cards."), ("STUDY", "At the end of your turn, shuffle an Insight into your draw pile."), ("SWIVEL", "Gain 8(11) Block. The next Attack you play costs 0."),
    ("TALK_TO_THE_HAND", "Deal 5(7) damage. Whenever you attack this enemy, gain 2(3) Block. Exhaust."), ("TANTRUM", "Deal 3 damage 3(4) times. Enter Wrath. Shuffle this card into your draw pile."),
    ("WALLOP", "Deal 9(12) damage. Gain Block equal to unblocked damage dealt."), ("WAVE_OF_THE_HAND", "Whenever you gain Block this turn, apply 1(2) Weak to ALL enemies."),
    ("WEAVE", "Deal 4(6) damage. Whenever you Scry, return this from the discard pile to your hand."), ("WHEEL_KICK", "Deal 15(20) damage. Draw 2 cards."),
    ("WINDMILL_STRIKE", "Retain. Deal 7(10) damage. Whenever this card is Retained, increase its damage by 4(5)."), ("WORSHIP", "Gain 5 Mantra. Exhaust.||Retain. Gain 5 Mantra."), ("WREATH_OF_FLAME", "Your next Attack deals 5(8) additional damage."),
    // rares
    ("ALPHA", "Shuffle a Beta into your draw pile. Exhaust."), ("BLASPHEMY", "Enter Divinity. Die next turn. Exhaust."), ("BRILLIANCE", "Deal 12(16) damage. Deals additional damage for all Mantra gained this combat."),
    ("CONJURE_BLADE", "Shuffle an Expunger into your draw pile. Exhaust."), ("DEUS_EX_MACHINA", "Unplayable. When you draw this card, add 2(3) Miracles into your hand and Exhaust."),
    ("DEVA_FORM", "Ethereal. At the start of your turn, gain Energy and increase this gain by 1."), ("DEVOTION", "At the start of your turn, gain 2(3) Mantra."), ("ESTABLISHMENT", "Whenever a card is Retained, lower its cost by 1."),
    ("JUDGMENT", "If the enemy has 30(40) or less HP, set their HP to 0."), ("LESSON_LEARNED", "Deal 10(13) damage. If Fatal, Upgrade a random card in your deck. Exhaust."), ("MASTER_REALITY", "Whenever a card is created during combat, Upgrade it."),
    ("OMNISCIENCE", "Choose a card in your draw pile. Play the chosen card twice and Exhaust it. Exhaust."), ("RAGNAROK", "Deal 5(6) damage to a random enemy 5(6) times."), ("SCRAWL", "Draw cards until your hand is full. Exhaust."),
    ("SPIRIT_SHIELD", "Gain 3(4) Block for each card in your hand."), ("VAULT", "Take an extra turn after this one. End your turn. Exhaust."), ("WISH", "Choose one: Gain 6(8) Plated Armor, 3(4) Strength, or 25(30) Gold. Exhaust."),
];

/// `CARDS`, in the order of its rows.
#[allow(non_snake_case)]
pub(crate) fn CARDS() -> &'static IndexMap<&'static str, &'static str> {
    static TABLE: OnceLock<IndexMap<&'static str, &'static str>> = OnceLock::new();
    TABLE.get_or_init(|| CARDS_ROWS.iter().copied().collect())
}

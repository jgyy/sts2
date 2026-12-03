//! The Defect's cards, as the planner reads them ("6(9)": 6, or 9 once upgraded; "a||b": text a, or b upgraded).

use indexmap::IndexMap;
use std::sync::OnceLock;

#[rustfmt::skip]
static CARDS_ROWS: &[(&str, &str)] = &[
    ("STRIKE_B", "Deal 6(9) damage."), ("DEFEND_B", "Gain 5(8) Block."), ("ZAP", "Channel 1 Lightning."), ("DUALCAST", "Evoke your rightmost Orb twice."),
    // commons
    ("BALL_LIGHTNING", "Deal 7(10) damage. Channel 1 Lightning."), ("BARRAGE", "Deal 4(6) damage for each Channeled Orb."), ("BEAM_CELL", "Deal 3(4) damage. Apply 1(2) Vulnerable."), ("CHARGE_BATTERY", "Gain 7(10) Block. Next turn, gain 1 Energy."),
    ("CLAW", "Deal 3(5) damage. Increase the damage of ALL Claw cards by 2 this combat."), ("COLD_SNAP", "Deal 6(9) damage. Channel 1 Frost."), ("COMPILE_DRIVER", "Deal 7(10) damage. Draw 1 card for each unique Orb you have."),
    ("COOLHEADED", "Channel 1 Frost. Draw 1(2) card."), ("GO_FOR_THE_EYES", "Deal 3(4) damage. If the enemy intends to attack, apply 1(2) Weak."),
    ("HOLOGRAM", "Gain 3(5) Block. Put a card from your discard pile into your hand. Exhaust.||Gain 5 Block. Put a card from your discard pile into your hand."), ("LEAP", "Gain 9(12) Block."),
    ("REBOUND", "Deal 9(12) damage. Put the next card you play this turn on top of your draw pile."), ("RECURSION", "Evoke your rightmost Orb. Then Channel the Orb that was just Evoked."),
    ("STACK", "Gain Block equal to the number of cards in your discard pile."), ("STEAM_BARRIER", "Gain 6(8) Block. Decrease this card's Block by 1 this combat."), ("STREAMLINE", "Deal 15(20) damage. Reduce this card's cost by 1 this combat."),
    ("SWEEPING_BEAM", "Deal 6(9) damage to ALL enemies. Draw 1 card."), ("TURBO", "Gain 2(3) Energy. Add a Void into your discard pile."),
    // uncommons
    ("AGGREGATE", "Gain 1 Energy for every 4(3) cards in your draw pile."), ("AUTO_SHIELDS", "If you have no Block, gain 11(15) Block."), ("BLIZZARD", "Deal damage equal to 2(3) times the number of Frost Channeled this combat to ALL enemies."),
    ("BOOT_SEQUENCE", "Innate. Gain 10(13) Block. Exhaust."), ("BULLSEYE", "Deal 8(11) damage. Apply 2(3) Lock-On."), ("CAPACITOR", "Gain 2(3) Orb slots."), ("CHAOS", "Channel 1(2) random Orb."), ("CHILL", "Channel 1 Frost for each enemy in combat. Exhaust."),
    ("CONSUME", "Gain 2(3) Focus. Lose 1 Orb slot."), ("DARKNESS", "Channel 1 Dark."), ("DEFRAGMENT", "Gain 1(2) Focus."), ("DOOM_AND_GLOOM", "Deal 10(14) damage to ALL enemies. Channel 1 Dark."), ("DOUBLE_ENERGY", "Double your Energy. Exhaust."),
    ("EQUILIBRIUM", "Gain 13(16) Block. Retain your hand this turn."), ("FORCE_FIELD", "Costs 1 less Energy for each Power card played this combat. Gain 12(16) Block."),
    ("FTL", "Deal 5(6) damage. If you have played less than 3(4) cards this turn, draw 1 card."), ("FUSION", "Channel 1 Plasma."), ("GENETIC_ALGORITHM", "Gain 1 Block. When played, permanently increase this card's Block by 2(3). Exhaust."),
    ("GLACIER", "Gain 7(10) Block. Channel 2 Frost."), ("HEATSINKS", "Whenever you play a Power card, draw 1(2) card."), ("HELLO_WORLD", "At the start of your turn, add a random Common card into your hand."),
    ("LOOP", "At the start of your turn, trigger the passive ability of your rightmost Orb 1(2) time."), ("MELTER", "Remove all Block from an enemy. Deal 10(14) damage."), ("OVERCLOCK", "Draw 2(3) cards. Add a Burn into your discard pile."),
    ("RECYCLE", "Exhaust a card. Gain Energy equal to its cost."), ("REINFORCED_BODY", "Gain 7(9) Block X times."), ("REPROGRAM", "Lose 1(2) Focus. Gain 1(2) Strength. Gain 1(2) Dexterity."), ("RIP_AND_TEAR", "Deal 7(9) damage to a random enemy twice."),
    ("SCRAPE", "Deal 7(10) damage. Draw 3(4) cards. Discard all cards drawn this way that do not cost 0."), ("SELF_REPAIR", "At the end of combat, heal 7(10) HP."), ("SKIM", "Draw 3(4) cards."),
    ("STATIC_DISCHARGE", "Whenever you receive unblocked attack damage, Channel 1(2) Lightning."), ("STORM", "Whenever you play a Power card, Channel 1 Lightning."), ("SUNDER", "Deal 24(32) damage. If this kills an enemy, gain 3 Energy."),
    ("TEMPEST", "Channel X Lightning. Exhaust."), ("WHITE_NOISE", "Add a random Power card into your hand. It costs 0 this turn. Exhaust."),
    // rares
    ("ALL_FOR_ONE", "Deal 10(14) damage. Put all cost 0 cards from your discard pile into your hand."), ("AMPLIFY", "This turn, your next 1(2) Power is played twice."), ("BIASED_COGNITION", "Gain 4(5) Focus. At the start of each turn, lose 1 Focus."),
    ("BUFFER", "Prevent the next 1(2) time you would lose HP."), ("CORE_SURGE", "Deal 11(15) damage. Gain 1 Artifact. Exhaust."), ("CREATIVE_AI", "At the start of your turn, add a random Power card into your hand."),
    ("ECHO_FORM", "Ethereal. The first card you play each turn is played twice.||The first card you play each turn is played twice."), ("ELECTRODYNAMICS", "Lightning now hits ALL enemies. Channel 2(3) Lightning."),
    ("FISSION", "Remove all your Orbs. Gain 1 Energy and draw 1 card for each Orb removed. Exhaust."), ("HYPERBEAM", "Deal 26(34) damage to ALL enemies. Lose 3 Focus."), ("MACHINE_LEARNING", "At the start of your turn, draw 1 additional card."),
    ("METEOR_STRIKE", "Deal 24(30) damage. Channel 3 Plasma."), ("MULTI_CAST", "Evoke your rightmost Orb X times."), ("RAINBOW", "Channel 1 Lightning. Channel 1 Frost. Channel 1 Dark. Exhaust."),
    ("REBOOT", "Shuffle all of your cards into your draw pile, then draw 4(6) cards. Exhaust."), ("SEEK", "Choose 1(2) card from your draw pile and place it into your hand. Exhaust."),
    ("THUNDER_STRIKE", "Deal 7(9) damage to a random enemy for each Lightning Channeled this combat."),
];

/// `CARDS`, in the order of its rows.
#[allow(non_snake_case)]
pub(crate) fn CARDS() -> &'static IndexMap<&'static str, &'static str> {
    static TABLE: OnceLock<IndexMap<&'static str, &'static str>> = OnceLock::new();
    TABLE.get_or_init(|| CARDS_ROWS.iter().copied().collect())
}

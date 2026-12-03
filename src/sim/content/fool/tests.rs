//! The Fool's rules played out in a model fight.

use super::*;
use crate::scripts::audit::simcards;
use crate::sim::content;

fn fight() -> Fight {
    let g = content::content("sts2");
    let mut f = simcards::fight(&g, "sts2", "FOOL").unwrap();
    f.hand.clear();
    f.foes[0].hp = 200;
    f.foes[0].max_hp = 200;
    f
}

fn give(f: &mut Fight, key: &str) -> i64 {
    let c = super::super::sts2::make(key, false);
    f.hand.push(c);
    (f.hand.len() - 1) as i64
}

fn eid(f: &Fight) -> String {
    f.foes[0].eid.clone()
}

#[test]
fn a_shot_stands_in_its_target_until_three_hits_and_yah_pays_once() {
    let _g = crate::games::playing("sts2");
    let mut f = fight();
    assert_eq!((f.pw.val("_ARROWS"), f.pw.val("AIM")), (1, 6), "the Song Bow's Aim");
    f.pw.put("YAH", 1);
    let e = eid(&f);
    let at = give(&mut f, "FOOLISH_SHOT");
    f.play(at, Some(&e));
    assert_eq!((f.foes[0].hp, f.foes[0].powers.val("IMPALED"), free(&f), f.pw.val("AIM")), (200 - 21, 3, 0, 0));
    let at = give(&mut f, "FOOLISH_SHOT");
    let energy = f.energy;
    f.play(at, Some(&e));
    assert_eq!((f.foes[0].hp, f.energy), (200 - 21, energy - 1), "no Arrow free: nothing");
    for n in [2, 1] {
        let at = give(&mut f, "STRIKE_FOOL");
        f.play(at, Some(&e));
        assert_eq!(f.foes[0].powers.val("IMPALED"), n);
    }
    let energy = f.energy;
    let at = give(&mut f, "STRIKE_FOOL");
    f.play(at, Some(&e));
    assert_eq!((free(&f), f.energy, f.pw.val("_YAH_DONE")), (1, energy - 1 + 1, 1), "the third hit: the Arrow back, Yah!'s energy");
    let state = f.state();
    assert_eq!((state["player"]["arrows_free"].as_i64(), state["_dislodged"].as_bool()), (Some(1), Some(true)));
}

#[test]
fn melodies_pay_once_and_count_for_the_cards_that_read_them() {
    let _g = crate::games::playing("sts2");
    let mut f = fight();
    f.pw.put("SONG_PATH", 5);
    f.pw.put("MOTIF", 1);
    f.draw.extend((0..5).map(|_| super::super::sts2::make("DEFEND_FOOL", false)));
    let e = eid(&f);
    let at = give(&mut f, "CHO_FIRM");
    let held = f.hand.len();
    f.play(at, None);
    assert_eq!((f.block, f.hand.len()), (5 + 5 + 5, held), "Cho Firm twice with an Arrow free, Song Path, Motif's card");
    let at = give(&mut f, "CHO_BARBS");
    f.play(at, None);
    assert_eq!(f.block, 15 + 8, "Cho again: no new Melody");
    let at = give(&mut f, "RHYTHM_STRIKE");
    let view = &f.state()["player"]["hand"][at as usize]["description"];
    assert!(view.as_str().unwrap().ends_with("(Hits 2 times)"), "{view}");
    f.play(at, Some(&e));
    assert_eq!(f.foes[0].hp, 200 - 8);
}

#[test]
fn stretch_goes_on_the_first_block_and_sadness_is_made_and_kept() {
    let _g = crate::games::playing("sts2");
    let mut f = fight();
    f.pw.put("ALL_IS_WELL", 4);
    let e = eid(&f);
    let at = give(&mut f, "DEEP_STRETCH");
    f.play(at, None);
    assert!(f.state()["player"]["hand"].as_array().unwrap().is_empty() || f.pw.val("STRETCH") == 7);
    let at = give(&mut f, "DEFEND_FOOL");
    f.play(at, None);
    let at = give(&mut f, "DEFEND_FOOL");
    f.play(at, None);
    assert_eq!(f.block, 5 + 7 + 5);
    let at = give(&mut f, "SORROWFUL_STRIKE");
    f.play(at, Some(&e));
    let at = give(&mut f, "VITRIOL");
    f.play(at, Some(&e));
    assert_eq!((f.hand.iter().filter(|h| h.key() == "SADNESS").count(), f.pw.val("_SAD_MADE"), f.block), (3, 3, 17 + 12));
    let at = give(&mut f, "ANGUISH");
    let hp = f.foes[0].hp;
    f.play(at, Some(&e));
    assert_eq!(hp - f.foes[0].hp, 24);
    f.player_turn_end();
    assert_eq!(f.hand.iter().filter(|h| h.key() == "SADNESS").count(), 3, "Retained");
}

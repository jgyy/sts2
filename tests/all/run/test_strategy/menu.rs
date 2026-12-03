//! Which character to play, and at what ascension.

use super::*;

fn strings(names: &[&str]) -> Vec<String> {
    names.iter().map(|s| s.to_string()).collect()
}

fn table<V: Clone>(rows: &[(&str, V)]) -> IndexMap<String, V> {
    rows.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

/// `strategy.choose_character(setting, unlocked, runs_finished, max_ascension, epochs, recent=recent)`.
fn choose(setting: &str, who: &[&str], run: i64, levels: Option<&[(&str, i64)]>, epochs: Option<&IndexMap<String, String>>, recent: Option<&[&str]>) -> Option<String> {
    let levels = levels.map(table);
    let recent = recent.map(strings);
    strategy::choose_character(setting, &strings(who), run, levels.as_ref(), epochs, recent.as_deref())
}

fn some(name: &str) -> Option<String> {
    Some(name.to_string())
}

#[test]
fn test_auto_plays_the_character_with_the_lowest_ascension() {
    let pick = |asc: &[(&str, i64)]| choose("auto", &["IRONCLAD", "SILENT", "DEFECT"], 0, Some(asc), None, None);
    assert_eq!(pick(&[("IRONCLAD", 2), ("SILENT", 1), ("DEFECT", 2)]), some("SILENT"));
    assert!([some("SILENT"), some("DEFECT")].contains(&pick(&[("IRONCLAD", 1)])));
    // never played counts as 0
}

#[test]
fn test_embarks_at_the_highest_unlocked_ascension() {
    let mut s = character_select(&[("IRONCLAD", false), ("SILENT", false), ("DEFECT", true)]);
    let mut mem = Memory { max_ascension: table(&[("IRONCLAD", 4), ("SILENT", 3)]), ..Memory::new() };
    assert_eq!(strategy::menu(&s, &mut mem, "auto")[0], act("menu_select", json!({"option": "SILENT"})));
    mem.character_selected = true;
    assert_eq!(strategy::menu(&s, &mut mem, "auto")[0], act("set_ascension", json!({"level": 3})));
    s["ascension"] = json!(3);
    assert_eq!(strategy::menu(&s, &mut mem, "auto")[0], act("menu_select", json!({"option": "confirm"})));
    // The levels are not on screen yet (just after picking the character): hold off, do not embark at ascension 0.
    (s["ascension"], s["max_ascension"]) = (json!(0), json!(0));
    mem.ascension_waits = 0;
    assert_eq!(strategy::menu(&s, &mut mem, "auto")[0], act("menu_select", json!({"option": "SILENT"})));
    // A mod without the patch never shows them: give up waiting and embark.
    s.as_object_mut().unwrap().shift_remove("ascension");
    s.as_object_mut().unwrap().shift_remove("max_ascension");
    let first: Vec<Action> = (0..25).map(|_| strategy::menu(&s, &mut mem, "auto").remove(0)).collect();
    assert_eq!(first[24], act("menu_select", json!({"option": "confirm"})));
}

#[test]
fn test_a_pinned_ascension_is_played_by_every_character_in_turn() {
    let mut s = character_select(&[("IRONCLAD", false), ("SILENT", false)]);
    let recent = strings(&["The Silent", "The Ironclad", "The Silent"]);
    let mut mem = Memory { max_ascension: table(&[("IRONCLAD", 10), ("SILENT", 9)]), pin_ascension: Some(0), recent, ..Memory::new() };
    // The Silent is a level behind, but the levels do not count: the Ironclad played longest ago.
    assert_eq!(strategy::menu(&s, &mut mem, "auto")[0], act("menu_select", json!({"option": "IRONCLAD"})));
    mem.character_selected = true;
    (s["ascension"], s["max_ascension"]) = (json!(10), json!(10));
    assert_eq!(strategy::menu(&s, &mut mem, "auto")[0], act("set_ascension", json!({"level": 0})));
    s["ascension"] = json!(0);
    assert_eq!(strategy::menu(&s, &mut mem, "auto")[0], act("menu_select", json!({"option": "confirm"})));
    // The level is not on screen yet: wait for it rather than embark on whatever the game remembers.
    s.as_object_mut().unwrap().shift_remove("ascension");
    assert_eq!(strategy::menu(&s, &mut mem, "auto")[0], act("menu_select", json!({"option": "IRONCLAD"})));
    // A level not unlocked yet: the highest one below it.
    (mem.pin_ascension, s["ascension"], s["max_ascension"]) = (Some(5), json!(0), json!(3));
    assert_eq!(strategy::menu(&s, &mut mem, "auto")[0], act("set_ascension", json!({"level": 3})));
    // Only the standard game is played.
    let menu = json!({"state_type": "menu", "menu_screen": "singleplayer", "options": ["standard", "blitz", "dread"]});
    assert_eq!(strategy::menu(&menu, &mut mem, "auto"), [act("menu_select", json!({"option": "standard"}))]);
}

#[test]
fn test_auto_rotates_among_the_lowest_by_who_played_longest_ago() {
    let ids = ["IRONCLAD", "THE_SILENT", "DEFECT"];
    let levels = [("IRONCLAD", 0), ("THE_SILENT", 0), ("DEFECT", 3)];
    let recent = ["The Silent", "The Ironclad", "The Defect", "The Silent"];
    assert_eq!(choose("auto", &ids, 7, Some(&levels), None, Some(&recent)), some("IRONCLAD")); // (the Silent played last)
    assert_eq!(choose("auto", &ids, 7, Some(&levels), None, Some(&[&recent[..], &["The Ironclad"]].concat())), some("THE_SILENT"));
    assert_eq!(choose("auto", &[&ids[..], &["WATCHER"]].concat(), 7, Some(&levels), None, Some(&recent)), some("WATCHER")); // never played: first
    assert_eq!(choose("auto", &ids, 7, Some(&[("IRONCLAD", 2), ("THE_SILENT", 0), ("DEFECT", 3)]), None, Some(&recent)), some("THE_SILENT"));
    // lowest still first
}

#[test]
fn test_auto_and_random_draw_among_the_lowest_ascension_only() {
    let who = ["IRONCLAD", "SILENT", "REGENT", "NECROBINDER"];
    let levels = [("IRONCLAD", 1), ("SILENT", 2), ("REGENT", 1), ("NECROBINDER", 1)];
    let set = |names: &[&str]| -> BTreeSet<Option<String>> { names.iter().map(|n| some(n)).collect() };
    for setting in ["auto", "random"] {
        let seen: BTreeSet<Option<String>> = (0..60).map(|run| choose(setting, &who, run, Some(&levels), None, None)).collect();
        assert_eq!(seen, set(&["IRONCLAD", "REGENT", "NECROBINDER"])); // never the Silent, everyone else in turn
                                                                       // The menu asks on every poll: the answer must not change during one run.
        assert_eq!((0..20).map(|_| choose(setting, &who, 7, Some(&levels), None, None)).collect::<BTreeSet<_>>().len(), 1);
        // The game's "Random" tile is not a character, whatever level it shows.
        let with_tile = [&who[..], &["RANDOM_CHARACTER"]].concat();
        assert!(!(0..60).map(|run| choose(setting, &with_tile, run, Some(&levels), None, None)).any(|c| c == some("RANDOM_CHARACTER")));
        let regent_low = [("IRONCLAD", 1), ("SILENT", 2), ("REGENT", 0), ("NECROBINDER", 1)];
        assert_eq!((0..20).map(|run| choose(setting, &who, run, Some(&regent_low), None, None)).collect::<BTreeSet<_>>(), set(&["REGENT"]));
    }
}

#[test]
fn test_a_run_is_played_at_the_top_level_even_with_epochs_left() {
    let epochs = table(&[("IRONCLAD4_EPOCH", "Revealed".to_string()), ("IRONCLAD7_EPOCH", "NotObtained".to_string())]);
    let mut mem = Memory { max_ascension: table(&[("IRONCLAD", 3)]), epochs, character_selected: true, ..Memory::new() };
    assert_eq!(strategy::menu(&character_select(&[("IRONCLAD", false)]), &mut mem, "IRONCLAD")[0], act("set_ascension", json!({"level": 3})));
}

#[test]
fn test_auto_plays_the_characters_that_still_owe_an_epoch() {
    let who = ["IRONCLAD", "SILENT", "REGENT", "NECROBINDER", "DEFECT"];
    let mut epochs: IndexMap<String, String> = who.iter().map(|x| (format!("{x}7_EPOCH"), "Revealed".to_string())).collect();
    for k in ["DEFECT7_EPOCH", "NECROBINDER7_EPOCH", "RELIC1_EPOCH"] {
        epochs.insert(k.to_string(), "NotObtained".to_string());
    }
    let set = |names: &[&str]| -> BTreeSet<Option<String>> { names.iter().map(|n| some(n)).collect() };
    // The Ironclad is a level behind, but has nothing of its own left to earn.
    let mut levels = [("IRONCLAD", 1), ("SILENT", 2), ("REGENT", 2), ("NECROBINDER", 2), ("DEFECT", 2)];
    assert_eq!((0..60).map(|run| choose("auto", &who, run, Some(&levels), Some(&epochs), None)).collect::<BTreeSet<_>>(), set(&["NECROBINDER", "DEFECT"]));
    // Among those that owe one, the lowest ascension still goes first.
    levels[4].1 = 1;
    assert_eq!((0..20).map(|run| choose("auto", &who, run, Some(&levels), Some(&epochs), None)).collect::<BTreeSet<_>>(), set(&["DEFECT"]));
    // All earned: back to evening out the levels.
    levels[4].1 = 2;
    let earned: IndexMap<String, String> = epochs.keys().map(|k| (k.clone(), "Revealed".to_string())).collect();
    assert_eq!((0..20).map(|run| choose("auto", &who, run, Some(&levels), Some(&earned), None)).collect::<BTreeSet<_>>(), set(&["IRONCLAD"]));
}

#[test]
fn test_one_character_can_be_put_first() {
    let mut epochs = table(&[("IRONCLAD7_EPOCH", "NotObtained".to_string()), ("REGENT4_EPOCH", "NotObtained".to_string())]);
    let (who, levels) = (["IRONCLAD", "REGENT"], [("IRONCLAD", 1)]);
    assert_eq!(choose("auto", &who, 0, Some(&levels), Some(&epochs), None), some("REGENT"));
    assert_eq!(choose("auto:ironclad", &who, 0, Some(&levels), Some(&epochs), None), some("IRONCLAD"));
    epochs.insert("IRONCLAD7_EPOCH".into(), "Revealed".into()); // done: back to the usual order
    assert_eq!(choose("auto:ironclad", &who, 0, Some(&levels), Some(&epochs), None), some("REGENT"));
}

#[test]
fn test_character_choice() {
    let unlocked = ["IRONCLAD", "SILENT", "REGENT"];
    assert_eq!(choose("silent", &unlocked, 0, None, None, None), some("SILENT"));
    assert_eq!(choose("DEFECT", &unlocked, 0, None, None, None), some("IRONCLAD"));
    assert_eq!((0..4).map(|n| choose("cycle", &unlocked, n, None, None, None)).collect::<Vec<_>>(), [some("IRONCLAD"), some("SILENT"), some("REGENT"), some("IRONCLAD")]);
}

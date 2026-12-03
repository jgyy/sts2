//! The map, rest sites and events.

use super::*;

#[test]
fn test_map_avoids_elite_when_hurt_and_takes_it_when_healthy() {
    let m = json!({"next_options": [opt(0, 0, 1, "Elite"), opt(1, 1, 1, "Monster")], "nodes": [node(0, 1, "Elite", &[]), node(1, 1, "Monster", &[])]});
    let (hurt, healthy) = (base("map", json!({"hp": 30, "act": 2, "map": m})), base("map", json!({"hp": 80, "act": 2, "map": m}))); // (early act 1 elites are avoided regardless)
    assert_eq!(*first(&strategy::map_screen(&hurt, &mut Memory::new())), json!({"index": 1}));
    assert_eq!(*first(&strategy::map_screen(&healthy, &mut Memory::new())), json!({"index": 0}));
}

#[test]
fn test_map_looks_ahead() {
    let m = json!({"next_options": [opt(0, 0, 1, "Monster"), opt(1, 1, 1, "Monster")],
                   "nodes": [node(0, 1, "Monster", &[(0, 2)]), node(1, 1, "Monster", &[(1, 2)]), node(0, 2, "Monster", &[]), node(1, 2, "Treasure", &[])]});
    assert_eq!(*first(&strategy::map_screen(&base("map", json!({"map": m})), &mut Memory::new())), json!({"index": 1}));
}

#[test]
fn test_badly_hurt_an_elite_is_never_the_way_on_while_there_is_another() {
    // 14 of 76 HP in act 2: both roads are dead on paper (-67.1 and -72.2), and the elite's relic and the rest site
    // behind it tipped it. The Unknown room is a fight one time in five; the elite always is.
    let nodes = [node(2, 10, "Elite", &[(2, 11)]), node(3, 10, "Unknown", &[(3, 11)]), node(2, 11, "RestSite", &[(2, 12)]), node(3, 11, "Monster", &[(2, 12)]), node(2, 12, "Monster", &[(2, 13)]), node(2, 13, "Boss", &[])];
    let opts = [opt(0, 2, 10, "Elite"), opt(1, 3, 10, "Unknown")];
    let mut state = base("map", json!({"hp": 14, "max_hp": 76, "act": 2, "map": {"next_options": opts, "nodes": nodes}}));
    let _k = learn::with_knobs(&[("elite_worth", 6.0)]);
    assert_eq!(*first(&strategy::map_screen(&state, &mut Memory::new())), json!({"index": 1}));
    {
        let _floor = strategy::ELITE_FLOOR.set(0.0);
        assert_eq!(*first(&strategy::map_screen(&state, &mut Memory::new())), json!({"index": 0}));
        // (what the values alone said)
    }
    state["map"]["next_options"] = json!(opts[..1]); // no other way: the elite it is
    assert_eq!(*first(&strategy::map_screen(&state, &mut Memory::new())), json!({"index": 0}));
}

#[test]
fn test_route_keeps_enough_health_for_the_boss() {
    // An elite right before the boss costs more than its relic is worth, even from full health. With a rest site in between
    // an act 1 elite (20 HP) is paid for: from 80% HP up a boss is beaten as often as from full. An act 2 elite (27 HP)
    // needs two, and nothing pays for one met badly hurt.
    fn pick(hp: i64, mid: &str, act: i64) -> i64 {
        let mids: Vec<&str> = mid.split('+').collect();
        let mut nodes = vec![node(0, 12, "Elite", &[(0, 13)]), node(1, 12, "Monster", &[(0, 13)])];
        nodes.extend(mids.iter().enumerate().map(|(n, kind)| node(0, 13 + n as i64, kind, &[(0, 14 + n as i64)])));
        nodes.push(node(0, 13 + mids.len() as i64, "Boss", &[]));
        let route = json!({"next_options": [opt(0, 0, 12, "Elite"), opt(1, 1, 12, "Monster")], "nodes": nodes});
        first_index(&strategy::map_screen(&base("map", json!({"hp": hp, "act": act, "map": route})), &mut Memory::new()))
    }

    assert_eq!(pick(80, "Unknown", 1), 1);
    {
        let _k = learn::with_knobs(&[("elite_worth", 6.0)]); // (the worth in force; at 2.5 the monster and an upgrade win in act 1)
        assert_eq!(pick(80, "RestSite", 1), 0);
    }
    assert_eq!(pick(60, "RestSite", 1), 1);
    assert_eq!(pick(80, "RestSite", 2), 1);
    {
        let _k = learn::with_knobs(&[("elite_worth", 4.0)]); // (since the act 2 curve, 18.2 against 18.3 at 2.5)
        assert_eq!(pick(80, "RestSite+RestSite", 2), 0);
    }
    assert_eq!(pick(40, "RestSite+RestSite", 1), 1);
    assert_eq!(strategy::boss_odds(0.9, 1), strategy::boss_odds(1.0, 1));
    assert!(strategy::boss_odds(0.8, 1) > 2.0 * strategy::boss_odds(0.6, 1) - 0.1);
    assert!(strategy::boss_odds(0.6, 1) > strategy::boss_odds(0.5, 1));
    // The last boss has only been beaten from 95% HP up: there, 85% is a third of the way to nothing.
    assert_eq!(strategy::boss_odds(0.96, 3), 1.0);
    assert!(strategy::boss_odds(0.85, 3) < 0.6);
    assert!(strategy::boss_odds(0.7, 3) < 0.25);
    let fight_or_rest = ([("Monster", 12), ("RestSite", 13), ("Boss", 14)], [("RestSite", 12), ("RestSite", 13), ("Boss", 14)]);
    assert!(path_value(&fight_or_rest.1, 50.0, 80, 0, 3) > path_value(&fight_or_rest.0, 50.0, 80, 0, 3) + 3.0);
}

#[test]
fn test_rest_heals_when_low_or_before_the_boss_and_smiths_when_healthy() {
    let s = rest(60, &["REST", "SMITH"], json!({})); // 75%
    assert_eq!(first_index(&strategy::rest_site(&s, &mut Memory::new())), 1);
    assert_eq!(first_index(&strategy::rest_site(&s, &mut Memory { boss_next: true, ..Memory::new() })), 0);
    assert_eq!(*first(&strategy::rest_site(&rest(30, &["rest", "smith"], json!({})), &mut Memory::new())), json!({"index": 0}));
    assert_eq!(*first(&strategy::rest_site(&rest(78, &["rest", "smith"], json!({})), &mut Memory::new())), json!({"index": 1}));
}

#[test]
fn test_avoids_elites_early_in_act_one_and_notes_the_boss() {
    let mut nodes = vec![node(0, 2, "Elite", &[(0, 3)]), node(1, 2, "Monster", &[(0, 3)]), node(0, 3, "Boss", &[])];
    let mut s = base("map", json!({"hp": 80, "map": {"next_options": [opt(0, 0, 2, "Elite"), opt(1, 1, 2, "Monster")], "nodes": nodes}}));
    let mut mem = Memory::new();
    assert_eq!(first_index(&strategy::map_screen(&s, &mut mem)), 1);
    assert!(mem.boss_next);
    // Later on an elite is fine, as long as there are rest sites enough before the boss.
    nodes.truncate(2);
    nodes.extend([node(0, 3, "RestSite", &[(0, 4)]), node(0, 4, "RestSite", &[(0, 5)]), node(0, 5, "Boss", &[])]);
    s["map"]["nodes"] = json!(nodes);
    s["run"]["act"] = json!(2);
    {
        let _k = learn::with_knobs(&[("elite_worth", 4.0)]); // where the learner values a relic that much
        assert_eq!(first_index(&strategy::map_screen(&s, &mut mem)), 0);
    }
    // At a low worth it is not: a bad fight there means meeting the boss short of full HP.
    let _k = learn::with_knobs(&[("elite_worth", 1.5)]);
    assert_eq!(first_index(&strategy::map_screen(&s, &mut mem)), 1);
}

#[test]
fn test_a_badly_hurt_bot_rests_even_when_the_path_says_smith() {
    // Act 3 at 6 of 109 HP, the boss next: the path values came out small, so the flat Smith bonus beat healing.
    let (s, mut mem) = (rest(6, &["REST", "SMITH"], json!({"max_hp": 109, "act": 3})), boss_after(1, 13, 3));
    let _k = learn::with_knobs(&[("upgrade_worth", 2.5)]); // the setting the learner usually picks
    assert_eq!(first_index(&strategy::rest_site(&s, &mut mem)), 0);
}

#[test]
fn test_an_upgrade_counts_the_same_in_act_one_whatever_the_setting() {
    // Act 1 lost 20 runs in 86 with the upgrade at 2.5 and 16 in 143 at 4.0; from act 2 on the lower worth got past the
    // boss oftener. So the setting only speaks from act 2.
    fn value(act: i64, worth: f64) -> f64 {
        let _k = learn::with_knobs(&[("upgrade_worth", worth)]); // (too healthy to rest: the upgrade is taken)
        path_value(&[("RestSite", 9), ("Monster", 10), ("Boss", 16)], 76.0, 80, 100, act)
    }

    assert_eq!(value(1, 2.5), value(1, 4.0));
    approx(value(2, 4.0) - value(2, 2.5), 1.5);
}

#[test]
fn test_heals_before_a_boss_when_below_ninety_percent() {
    // Act 2 at 61 of 75 HP, the boss next: a flat upgrade bonus beat the heal (the 19% of HP a rest gives is worth
    // little to the path model), and the bot entered the boss at 81%. Before a boss, rest.
    let (mut s, mut mem) = (rest(61, &["REST", "SMITH"], json!({"max_hp": 75, "act": 2})), boss_after(0, 14, 3));
    let _k = learn::with_knobs(&[("upgrade_worth", 2.5)]);
    assert_eq!(first_index(&strategy::rest_site(&s, &mut mem)), 0);
    // From 85% HP up the act 1 boss is beaten as often as from full: upgrade then.
    (s["player"]["hp"], s["run"]["act"]) = (json!(66), json!(1));
    assert_eq!(first_index(&strategy::rest_site(&s, &mut mem)), 1);
    // ... but not before the act 2 boss (85-97% HP won 0.88 as often as 97%+) or the last.
    for act in [2, 3] {
        s["run"]["act"] = json!(act);
        assert_eq!(first_index(&strategy::rest_site(&s, &mut mem)), 0, "{act}");
    }
    (s["player"]["hp"], s["run"]["act"]) = (json!(72), json!(2)); // 96%: upgrade
    assert_eq!(first_index(&strategy::rest_site(&s, &mut mem)), 1);
}

#[test]
fn test_event_avoids_fatal_and_cursed_options() {
    let ev = json!({"options": [{"index": 0, "title": "Grab", "description": "Obtain a relic. Lose 50 HP."}, {"index": 1, "title": "Pray", "description": "Gain 30 gold."},
                                {"index": 2, "title": "Take", "description": "Obtain a relic. Gain a Curse.", "is_locked": true}]});
    let acts = strategy::event(&base("event", json!({"hp": 20, "event": ev})), &mut Memory::new());
    assert_eq!(*first(&acts), json!({"index": 1}));
    assert!(!acts.contains(&act("choose_event_option", json!({"index": 2}))));
}

//! Exercise conversation, orders and trade through normal terminal keys.

use super::*;
use crt_core::community::{CommunityCatalog, Duty, NpcAction, QuestStatus};

fn community() -> &'static CommunityCatalog {
    populated_catalog().0.community_catalog().unwrap()
}

fn neighbors(templates: &[&str]) -> Session<'static> {
    neighbors_of(community(), templates)
}

fn neighbors_of(catalog: &CommunityCatalog, templates: &[&str]) -> Session<'static> {
    neighbors_on(5, catalog, templates)
}

/// The column beside the map is as high as the map. A test that reads it needs
/// more than the usual five rows.
fn neighbors_on(rows: usize, catalog: &CommunityCatalog, templates: &[&str]) -> Session<'static> {
    let mut game = campaign(None).mission;
    let (data, _) = populated_catalog();
    let map: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": vec!["....."; rows], "fill_ter":"t_floor"
    }))
    .unwrap();
    let mut world = World::new(map.build(data).unwrap(), Point { x: 2, y: 2 }).unwrap();
    let mut profile = game.character().unwrap().clone();
    profile.skills.insert("survival".into(), 1);
    // Strong enough to beat the hide of a huge boomer bare-handed. A resident
    // who rolls their blows cannot be counted on to finish it off.
    profile.stats.strength = 20;
    world.set_survivor(profile.survivor(data)).unwrap();
    world.enable_training(&profile).unwrap();
    world.enable_needs().unwrap();
    world.enable_community(catalog).unwrap();
    for (&template, dir) in
        templates
            .iter()
            .zip([Direction::East, Direction::South, Direction::West])
    {
        world
            .spawn_npc(template, world.player().neighbor(dir).unwrap())
            .unwrap();
    }
    game.world = world;
    Session::new(game)
}

/// Select the second neighbor, accept a real BN job and confirm that the
/// quest reward and learned recipe match when replaying only paid inputs.
#[test]
fn mission_handover_uses_the_selected_npc_and_survivor_skills() {
    let mut game = neighbors(&["survivor_camper", "NPC_evac_shelter_survivor"]);
    game.mission
        .world
        .place_item_by_id(Point { x: 2, y: 3 }, "cattail_stalk", 20)
        .unwrap();
    let initial = game.mission.clone();
    game.replay("\" ]m").unwrap();
    screens(&game, |lang, screen| {
        for label in [
            "2/2",
            "cattail stalk",
            lang.text("의뢰", "Mission"),
            lang.text("일시 정지", "PAUSED"),
        ] {
            assert!(screen.contains(label), "{screen}");
        }
    });
    game.replay("jka.\"]c.").unwrap();
    let report = game.mission.community_report().unwrap();
    assert_eq!(report.id, 2);
    assert_eq!(report.learned, ["cattail_jelly"]);
    assert_eq!(
        game.mission
            .world
            .npc(2)
            .unwrap()
            .quest
            .as_ref()
            .unwrap()
            .status,
        QuestStatus::Completed
    );
    assert_eq!(game.mission.world.elapsed_moves(), 200);
    let mut replay = Session::new(initial);
    replay.replay(game.commands()).unwrap();
    assert_eq!(replay.mission.community_report(), Some(report));
    assert!(replay.mission.world.learned_from_npcs("cattail_jelly"));
}

/// A rejected purchase must cost nothing. Sell a physical battery,
/// earn mission credit and buy from the same NPC's finite inventory.
#[test]
fn trade_changes_the_selected_stock_and_credit_once() {
    let mut game = neighbors(&["NPC_homeless_broker"]);
    let (data, _) = populated_catalog();
    let item = "light_disposable_cell";
    let battery = game
        .mission
        .world
        .give_starting_item(data.item_kind(item).unwrap())
        .unwrap();
    game.mission
        .world
        .place_item_by_id(Point { x: 3, y: 2 }, "slime_scrap", 6)
        .unwrap();
    let initial = game.mission.clone();
    game.replay("\"b").unwrap();
    assert!(game.key('.').is_err());
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    game.key('s').unwrap();
    screens(&game, |lang, screen| {
        assert!(screen.contains(lang.text("판매", "Sell")), "{screen}");
        assert!(
            screen.contains(lang.text("소형 일회용 배터리", "light disposable battery")),
            "{screen}"
        );
    });
    game.replay(".\"a.\"c.\"b").unwrap();
    assert!(game.mission.world.instance(battery).is_none());
    let npc = game.mission.world.npc(1).unwrap();
    let before = npc.credit;
    let price = game.mission.world.npc_buy_price(1, item).unwrap();
    let index = game
        .community
        .goods(&game.mission.world, npc)
        .iter()
        .position(|row| row.name == item)
        .unwrap();
    game.replay(&format!("{}.", index + 1)).unwrap();
    let npc = game.mission.world.npc(1).unwrap();
    assert_eq!(npc.credit, before - price);
    assert_eq!(npc.stock[item], 1);
    let mut replay = Session::new(initial);
    replay.replay(game.commands()).unwrap();
    assert_eq!(replay.mission.world.npc(1).unwrap(), npc);
}

/// A guard cannot settle without following first. A successful donation
/// consumes just one serving and increases stores at the new camp.
#[test]
fn settlement_orders_and_donation_affect_the_local_camp() {
    let mut game = neighbors(&["NPC_homeless_broker"]);
    let (data, _) = populated_catalog();
    let meal = game
        .mission
        .world
        .give_starting_item(data.item_kind("apple").unwrap())
        .unwrap();
    game.replay("\"t").unwrap();
    assert!(game.key('.').is_err());
    game.replay("f.\"t.\"d").unwrap();
    let before = game.mission.world.camp().unwrap().food_kcal;
    screens(&game, |lang, screen| {
        assert!(screen.contains(lang.text("사과", "apple")), "{screen}")
    });
    game.key('.').unwrap();
    assert_eq!(game.mission.world.camp().unwrap().food_kcal, before + 95);
    assert!(game.mission.world.instance(meal).is_none());
    assert_eq!(game.mission.world.npc(1).unwrap().duty, Duty::Settled);
    game.replay("\"g.").unwrap();
    assert_eq!(game.mission.world.npc(1).unwrap().duty, Duty::Guard);
}

/// Hostile or absent survivors cannot open a trade. The empty panel
/// remains closable and forged selections never survive validation.
#[test]
fn empty_and_hostile_dialogue_positions_are_checked() {
    let mut game = neighbors(&["bandit"]);
    game.key('"').unwrap();
    assert!(game.community.valid(&game.mission, game.mode));
    assert!(game.key('b').is_err());
    let mut invalid = game.community.clone();
    invalid.npc = usize::MAX;
    assert!(!invalid.valid(&game.mission, game.mode));
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("우호적인 생존자", "friendly survivor")),
            "{screen}"
        )
    });
    game.key('"').unwrap();
    assert!(game.community.valid(&game.mission, game.mode));
    assert!(game.commands().is_empty());
}

/// Read three real job types through the standard mission panel. The
/// translated verb and the target must fit both supported terminal sizes, and
/// Korean `Goal::Visit` places the destination before `방문` (#232).
#[test]
fn group_visit_and_named_contacts_use_concrete_goals() {
    for (giver, ko, en, target) in [
        ("isherwood_carlos", "한 종류", "One type", "anvil"),
        (
            "isherwood_barry",
            "dairy farm 방문",
            "Visit dairy farm",
            "dairy farm",
        ),
        ("isherwood_chris", "대화", "Talk to", "Barry Isherwood"),
        ("old_guard_rep", "처치", "Eliminate", "cabin"),
    ] {
        let mut s = neighbors(&[giver]);
        s.replay("\"m").unwrap();
        screens(&s, |lang, screen| {
            assert!(
                screen.contains(lang.text(ko, en)) && screen.contains(target),
                "{screen}"
            );
            assert!(screen.contains(lang.text("A 수락", "A accept")), "{screen}");
        });
        assert_eq!(s.mission.world.elapsed_moves(), 0);
    }
}

/// Display the route, fan-out and required action in both locales through
/// the real conversation menu, without accepting or paying for a mission.
#[test]
fn field_assignment_displays_the_original_hunt_and_eastern_site() {
    let (data, maps) = populated_catalog();
    let mut s = Session::new(
        Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            quest_giver: Some("isherwood_jesse"),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    s.replay("\"m").unwrap();
    screens(&s, |lang, screen| {
        for text in [lang.text("동쪽", "East"), "wolf", "forest"] {
            assert!(screen.contains(text), "{text} missing in {screen}");
        }
    });
    assert_eq!(s.mission.world.elapsed_moves(), 0);
}

/// Inspect two neighbors in the regular talk menu. Only the trapped one
/// shows a web and its speed penalty, including on the smaller terminal.
#[test]
fn resident_webs_are_visible_only_on_the_selected_neighbor() {
    use crt_core::{Calendar, FieldKind};
    let mut game = neighbors(&["survivor_camper", "NPC_evac_shelter_survivor"]);
    let w = &mut game.mission.world;
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_environment(Calendar::default(), 42).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_web_fields().unwrap();
    w.enable_resident_webs().unwrap();
    w.add_field(w.npc(1).unwrap().position, FieldKind::Web, 3)
        .unwrap();
    game.key('"').unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("무소속", "No Faction")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("거미줄에 덮임 ×3   속도 -30", "Webbed ×3   Speed -30")),
            "{screen}"
        );
    });
    game.key(']').unwrap();
    screens(&game, |lang, screen| {
        assert!(screen.contains("2/2"), "{screen}");
        assert!(!screen.contains(lang.text("거미줄", "Webbed")), "{screen}");
    });
}

/// Stand the neighbors around the survivor and kill a huge boomer in the
/// northeast. Its bile lands on every square beside it.
fn burst_boomer(templates: &[&str]) -> Session<'static> {
    burst_boomer_after(neighbors(templates), |_| ())
}

/// The same after `prepare`, which sees every rule and the living boomer.
fn burst_boomer_after(
    mut game: Session<'static>,
    prepare: impl FnOnce(&mut World),
) -> Session<'static> {
    let w = &mut game.mission.world;
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_environment(crt_core::Calendar::default(), 42)
        .unwrap();
    w.enable_lifecycle(42).unwrap();
    w.enable_death_effects().unwrap();
    w.spawn_monster(Point { x: 3, y: 1 }, "mon_boomer_huge")
        .unwrap();
    // Any hit kills a boomer on its last hit point.
    let mut weak = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    weak["zones"][0]["monsters"][0]["hp"] = serde_json::json!(1);
    w.restore_snapshot(&serde_json::from_value(weak).unwrap(), |_| unreachable!())
        .unwrap();
    prepare(w);
    // Take a seed with which the swings kill soon. After a miss a resident
    // who rolls their blows may miss too, and the boomer walks away.
    while w.kills() == 0 {
        w.apply(crt_core::Action::Step(Direction::NorthEast));
    }
    game
}

/// The sign on one square of the text map, counted from the survivor.
fn sign_at(game: &Session, screen: &str, at: Point) -> Option<char> {
    let here = game.mission.world.player();
    let grid: Vec<Vec<char>> = screen.lines().map(|line| line.chars().collect()).collect();
    // The sidebar, which also uses an @, starts after three blanks.
    let (row, col) = screen.lines().enumerate().find_map(|(y, line)| {
        let map = line.split("   ").next()?;
        Some((y, map.chars().position(|c| c == '@')?))
    })?;
    // A wide screen leaves one column between two squares.
    let step = if grid[row].get(col + 1) == Some(&' ') {
        2
    } else {
        1
    };
    let col = (col + step * usize::from(at.x)).checked_sub(step * usize::from(here.x))?;
    let row = (row + usize::from(at.y)).checked_sub(here.y.into())?;
    grid.get(row)?.get(col).copied()
}

/// The bile of a huge boomer covers the square of a neighbor. Like a monster,
/// the resident stands above it: a green N for a friend and a red X for an
/// enemy, who would otherwise strike from a square that looks empty. The
/// square without a resident still shows the bile.
#[test]
fn a_resident_is_drawn_above_the_bile_on_the_square() {
    for (template, sign, tint) in [("survivor_camper", 'N', MINT), ("bandit", 'X', DANGER)] {
        let game = burst_boomer(&[template]);
        let w = &game.mission.world;
        let at = w.player().neighbor(Direction::East).unwrap();
        let free = w.player().neighbor(Direction::North).unwrap();
        assert_eq!(w.npc_at(at).unwrap().hostile, sign == 'X');
        for p in [at, free] {
            assert_eq!(w.shown_field(p).unwrap().0, crt_core::FieldKind::Bile);
            assert!(w.harmful_field(p));
        }
        screens(&game, |_, screen| {
            assert_eq!(sign_at(&game, screen, at), Some(sign), "{screen}");
            assert_eq!(sign_at(&game, screen, free), Some('%'), "{screen}");
        });
        let view = View {
            language: Language::En,
            color: true,
        };
        let frame = view.frame(&game, 80, 24);
        assert!(frame.contains(&view.paint(tint, sign)), "{frame}");
    }
}

/// Aim a grenade across a neighbor, throw it and let another resident step on
/// it. The dots of the flight path and the lit charge leave both visible, as
/// they do with monsters. The time to the blast stays below the map.
#[test]
fn a_resident_is_drawn_above_a_flight_path_and_a_lit_charge() {
    let mut game = neighbors(&["survivor_camper"]);
    let w = &mut game.mission.world;
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    let here = w.player();
    let neighbor = here.neighbor(Direction::East).unwrap();
    let beyond = neighbor.neighbor(Direction::East).unwrap();
    let grenade = w.map().catalog().item_kind("grenade").unwrap();
    let grenade = w.give_starting_item(grenade).unwrap();
    game.replay(&format!(";{grenade}@")).unwrap();
    while game.aim.unwrap().target.x < beyond.x {
        game.key('d').unwrap();
    }
    assert_eq!(game.aim.unwrap().target, beyond);
    screens(&game, |_, screen| {
        assert_eq!(sign_at(&game, screen, beyond), Some('X'), "{screen}");
        assert_eq!(sign_at(&game, screen, neighbor), Some('N'), "{screen}");
    });
    game.key('.').unwrap();
    let w = &mut game.mission.world;
    let charge = w.active_explosives()[0].position;
    assert_ne!(charge, neighbor);
    screens(&game, |_, screen| {
        assert_eq!(sign_at(&game, screen, charge), Some('^'), "{screen}");
    });
    let w = &mut game.mission.world;
    w.spawn_npc("survivor_camper", charge).unwrap();
    screens(&game, |lang, screen| {
        assert_eq!(sign_at(&game, screen, charge), Some('N'), "{screen}");
        assert!(
            screen.contains(lang.text("^ 폭발까지", "^ Blast in")),
            "{screen}"
        );
    });
}

/// A huge boomer dies beside one of two neighbors. The talk menu names the
/// bile on that one with the seconds left, and nothing on the other.
#[test]
fn resident_bile_is_visible_only_on_the_soiled_neighbor() {
    let mut game = burst_boomer(&["survivor_camper", "NPC_evac_shelter_survivor"]);
    game.key('"').unwrap();
    screens(&game, |lang, screen| {
        for text in [
            lang.text("담즙에 눈멂 2", "Bile blindness 2"),
            lang.text("빛나는 점액 2", "Glowing goo 2"),
        ] {
            assert!(screen.contains(text), "{text} missing in {screen}");
        }
    });
    game.key(']').unwrap();
    screens(&game, |lang, screen| {
        assert!(screen.contains("2/2"), "{screen}");
        assert!(!screen.contains(lang.text("담즙", "Bile")), "{screen}");
    });
}

/// Wrap a patient with asthma in a web, then burst a boomer beside them. The
/// talk menu must name the web, both effects of the bile and the trait at the
/// same time, because each one alone used to hide the others. The keys of the
/// menu still fit on the smallest screen.
#[test]
fn a_resident_shows_every_state_at_once() {
    let (catalog, owner) = community()
        .with_mission("MISSION_GET_INHALER", None)
        .unwrap();
    let game = neighbors_of(&catalog, &[owner.as_str()]);
    let mut game = burst_boomer_after(game, |w| {
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_web_fields().unwrap();
        w.enable_resident_webs().unwrap();
        w.enable_mission_events(None).unwrap();
        w.enable_mission_rewards().unwrap();
        w.interact_npc(1, NpcAction::Accept).unwrap();
        let at = w.npc(1).unwrap().position;
        w.add_field(at, crt_core::FieldKind::Web, 3).unwrap();
    });
    game.key('"').unwrap();
    screens(&game, |lang, screen| {
        for text in [
            lang.text("거미줄에 덮임 ×3   속도 -30", "Webbed ×3   Speed -30"),
            lang.text("담즙에 눈멂 2", "Bile blindness 2"),
            lang.text("빛나는 점액 2", "Glowing goo 2"),
            lang.text("특성 Asthmatic", "Traits Asthmatic"),
            lang.text("A 수락", "A accept"),
        ] {
            assert!(screen.contains(text), "{text} missing in {screen}");
        }
    });
}

/// Stand beside a bandit. The column beside the map names him with his state
/// and square instead of claiming that nothing is there, also with bile in the
/// eyes of the survivor. A friend is no threat, and the blinded survivor
/// learns nothing of a second bandit two squares away.
#[test]
fn a_hostile_resident_in_view_is_named_beside_the_map() {
    let nobody = |lang: Language| lang.text("보이는 몬스터 없음", "No monsters in view");
    for burst in [false, true] {
        for template in ["bandit", "survivor_camper"] {
            let mut game = neighbors_on(17, community(), &[template]);
            if burst {
                game = burst_boomer_after(game, |w| {
                    w.enable_senses(Default::default()).unwrap();
                    w.enable_advanced_tactics().unwrap();
                    w.enable_combat_effects().unwrap();
                });
            }
            let w = &mut game.mission.world;
            if burst {
                let far = w.spawn_npc("thug", Point { x: 2, y: 4 }).unwrap();
                assert!(!w.can_see(w.npc(far).unwrap().position));
            }
            let npc = w.npc(1).unwrap().clone();
            screens(&game, |lang, screen| {
                assert_eq!(screen.contains(nobody(lang)), !npc.hostile, "{screen}");
                let name = format!("X {}", npc.name);
                assert_eq!(screen.contains(&name), npc.hostile, "{screen}");
                let state = format!("{}   HP {}", lang.text("적대적", "Hostile"), npc.hp);
                assert_eq!(screen.contains(&state), npc.hostile, "{screen}");
            });
        }
    }
}

/// With a monster in view as well, both are named: neither hides the other.
#[test]
fn a_hostile_resident_and_a_monster_are_both_named_beside_the_map() {
    let mut game = neighbors_on(17, community(), &["bandit"]);
    let w = &mut game.mission.world;
    w.spawn_monster(Point { x: 0, y: 2 }, "mon_boomer").unwrap();
    let name = w.npc(1).unwrap().name.clone();
    screens(&game, |lang, screen| {
        let place = lang.text("동 1", "E 1");
        assert!(screen.contains(&format!("X {name}  {place}")), "{screen}");
        let place = lang.text("서 2", "W 2");
        assert!(screen.contains(&format!("boomer  {place}")), "{screen}");
    });
}

/// The conversation screen first shows how a resident greets the player. After
/// a reply it follows the open topic, in both languages and both sizes.
#[test]
fn a_resident_says_the_line_of_the_open_topic() {
    use crt_core::community::NpcAction;
    let plea = "Please, help me.";
    let mut game = neighbors(&["refugee_beggar1"]);
    let wave = crt_core::Wave::CURRENT;
    game.mission.world.enable_wave(wave).unwrap();
    game.replay("\"i").unwrap();
    screens(&game, |_, screen| {
        assert!(screen.contains(plea), "{screen}")
    });
    let w = &mut game.mission.world;
    w.interact_npc(1, NpcAction::Open).unwrap();
    let replies = w.conversation(1).unwrap().replies;
    let question = replies
        .iter()
        .position(|r| r.text == "What are you doing here?");
    w.interact_npc(1, NpcAction::Reply(question.unwrap()))
        .unwrap();
    let line = w.conversation(1).unwrap().line;
    let start: String = line.split(' ').take(3).collect::<Vec<_>>().join(" ");
    screens(&game, |_, screen| {
        assert!(
            screen.contains(&start) && !screen.contains(plea),
            "{start} in {screen}"
        );
    });
}

/// Read the real BN inquiry and failure via paid actions and the ordinary
/// menu. Opening and scrolling the conversation must never reapply a phase.
#[test]
fn mission_events_select_the_current_dialogue_stage() {
    let mut session = neighbors(&["NPC_evac_shelter_survivor"]);
    session.mission.world.enable_mission_events(None).unwrap();
    let script = session.mission.world.npc_quest(1).unwrap().events.clone();
    session.replay("\"a.\"m").unwrap();
    assert_eq!(
        session.mission.community_report().unwrap().message,
        script.accepted
    );
    screens(&session, |_, screen| {
        assert!(screen.contains("Got those cattail stalks yet?"), "{screen}")
    });
    assert_eq!(session.mission.world.elapsed_moves(), 100);
    session.replay("x.\"m").unwrap();
    assert_eq!(
        session.mission.community_report().unwrap().message,
        script.failure
    );
    screens(&session, |_, screen| {
        assert!(screen.contains(&script.failure), "{screen}")
    });
    assert_eq!(session.mission.world.elapsed_moves(), 200);
}

/// A patient who asks for an inhaler has asthma, and the bartender who got his
/// yeast can sell brandy. The talk menu names the first trait. The second only
/// tracks a conversation: BN never displays it, so no id may reach the player.
#[test]
fn a_resident_shows_the_names_of_traits_but_no_internal_ones() {
    for (job, paid, id, name) in [
        ("MISSION_GET_INHALER", None, "ASTHMA", Some("Asthmatic")),
        (
            "MISSION_RANCH_BARTENDER_2",
            Some(("yeast", 20)),
            "NPC_BRANDY",
            None,
        ),
    ] {
        let (catalog, owner) = community().with_mission(job, None).unwrap();
        let mut game = neighbors_of(&catalog, &[owner.as_str()]);
        let w = &mut game.mission.world;
        w.enable_mission_events(None).unwrap();
        w.enable_mission_rewards().unwrap();
        w.interact_npc(1, NpcAction::Accept).unwrap();
        if let Some((item, count)) = paid {
            w.place_item_by_id(Point { x: 1, y: 1 }, item, count)
                .unwrap();
            w.interact_npc(
                1,
                NpcAction::Complete {
                    skills: Default::default(),
                },
            )
            .unwrap();
        }
        assert!(w.mission_rewards().unwrap().residents[&1]
            .traits
            .contains(id));
        game.key('"').unwrap();
        screens(&game, |lang, screen| {
            assert!(!screen.contains(id), "{screen}");
            let label = lang.text("특성", "Traits");
            match name {
                Some(name) => assert!(screen.contains(&format!("{label} {name}")), "{screen}"),
                None => assert!(!screen.contains(label), "{screen}"),
            }
        });
    }
}

/// The mission panel names the actual BN bakery at both supported widths.
#[test]
fn mission_rewards_show_danas_map_target_in_both_languages() {
    let mut game = neighbors(&["refugee_DanaNunez"]);
    let world = &mut game.mission.world;
    world.enable_mission_events(None).unwrap();
    world.enable_mission_rewards().unwrap();
    game.replay("\"a.\"m").unwrap();
    screens(&game, |_, screen| {
        assert!(
            screen.contains("Dana's family sourdough starter ×1 @ bakery"),
            "{screen}"
        )
    });
}

/// The starting job is visible next to a resident and without one. Both
/// languages retain the real destination and the direction to walk.
#[test]
fn mission_sites_show_scenario_separately_from_the_nearest_resident() {
    for templates in [&["NPC_evac_shelter_survivor"][..], &[]] {
        let mut game = neighbors(templates);
        game.mission
            .world
            .start_scenario_mission("MISSION_DOG_LOVER")
            .unwrap();
        game.replay("\"").unwrap();
        screens(&game, |lang, screen| {
            assert!(
                screen.contains(lang.text("시작 임무", "Starting mission")),
                "{screen}"
            );
            assert!(screen.contains(lang.text("동쪽", "East")), "{screen}");
            assert!(screen.contains("pet supply store"), "{screen}");
        });
    }
}

/// Open the journal first on the marked hunt map, then in the pet shop
/// beyond it. Neither a field action nor a stale direction may hide a job.
#[test]
fn opening_hunt_and_visit_show_both_destinations_after_travel() {
    use crt_core::overmap::{Building, RegionCoord};
    let (data, maps) = populated_catalog();
    let hunt = "MISSION_KILL_NEMESIS";
    let visit = "MISSION_DOG_LOVER";
    let rules = community().with_scenario_hunt(hunt).unwrap();
    let mut game = neighbors_of(&rules, &[]);
    let world = &mut game.mission.world;
    world.start_scenario_mission(hunt).unwrap();
    world.start_profession_mission(visit).unwrap();
    world.enable_mission_events(None).unwrap();
    world.enable_mission_rewards().unwrap();
    let campaign = game.mission.campaign.as_mut().unwrap();
    for (x, id) in [(1, hunt), (2, visit)] {
        let mut route = Building::mission_route(data, maps, &rules, id, 42).unwrap();
        campaign
            .field_route
            .insert(RegionCoord::new(x, 0), route.remove(0).into());
    }
    // Entering a destination on turn zero is part of setup. Real travel
    // has already spent time when the player reaches the first exit.
    game.key('.').unwrap();
    assert!(game.mission.world.elapsed_moves() > 0);
    for (x, directions) in [
        (1, [("현재 구역", "Here"), ("동쪽", "East")]),
        (2, [("서쪽", "West"), ("완료", "Complete")]),
    ] {
        let pos = RegionCoord::new(x, 0);
        let building = &game.mission.campaign.as_ref().unwrap().field_route[&pos];
        let world = &mut game.mission.world;
        world
            .enter_zone_at(
                &pos.zone_id(),
                Some(building.fresh(0).unwrap()),
                building.gate(Direction::West).unwrap(),
            )
            .unwrap();
        world.populate_residents(building.sections(0), 42).unwrap();
        game.key('"').unwrap();
        screens(&game, |lang, screen| {
            let title = lang.text("시작 임무", "Starting mission");
            let goals: Vec<_> = screen.lines().filter(|line| line.contains(title)).collect();
            assert_eq!(goals.len(), 2, "{screen}");
            for (line, (ko, en)) in goals.into_iter().zip(directions) {
                assert!(line.contains(lang.text(ko, en)), "{screen}");
            }
            assert!(!screen.contains(hunt), "{screen}");
        });
        game.key('"').unwrap();
    }
}

/// The cabin uses a special name instead of its section ID. Inspect it in
/// both languages and check that accepting the offer opens the eastern exit.
#[test]
fn mission_encounters_panel_names_the_cabin_before_opening_the_route() {
    let (data, maps) = populated_catalog();
    let mut s = Session::new(
        Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            quest_id: Some("MISSION_INVESTIGATE_CULT"),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    assert!(s.mission.region_exit(Direction::East).is_none());
    s.replay("\"m").unwrap();
    screens(&s, |lang, screen| {
        for text in [
            lang.text("동쪽", "East"),
            "etched human skull",
            "Strange Cabin",
        ] {
            assert!(screen.contains(text), "{text} missing in {screen}");
        }
    });
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    s.replay("a.").unwrap();
    assert!(s.mission.region_exit(Direction::East).is_some());
}

/// Show the multi-section office name and requested item before acceptance,
/// including the minimum-width Korean and English quest panels.
#[test]
fn office_tower_panel_names_the_accounts_and_the_real_building() {
    let (data, maps) = populated_catalog();
    let mut s = Session::new(
        Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            quest_id: Some("MISSION_GET_RECORD_ACCOUNTING"),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    s.replay("\"m").unwrap();
    screens(&s, |lang, screen| {
        for text in [
            lang.text("동쪽", "East"),
            "corporate accounting ledger",
            "office_tower",
        ] {
            assert!(screen.contains(text), "{text} missing in {screen}");
        }
    });
    assert_eq!(s.mission.world.elapsed_moves(), 0);
}

/// A neighbor who judges a danger says so in the talk menu: a zombie or a fire
/// beside them in a game of this release, one second passes and the note is
/// read in both languages on both terminal sizes.
#[test]
fn a_neighbor_in_danger_says_so_in_the_talk_menu() {
    for (fire, ko, en) in [
        (false, "교전 중", "Fighting"),
        (true, "불을 피하는 중", "Avoiding fire"),
    ] {
        let mut game = neighbors(&["survivor_camper"]);
        let w = &mut game.mission.world;
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_environment(crt_core::Calendar::default(), 42)
            .unwrap();
        let at = w.npc(1).unwrap().position;
        let beside = Point {
            x: at.x + 1,
            y: at.y,
        };
        if fire {
            w.add_field(beside, crt_core::FieldKind::Fire, 1).unwrap();
        } else {
            w.spawn_monster(beside, "mon_zombie").unwrap();
        }
        w.advance_time(100).unwrap();
        game.key('"').unwrap();
        screens(&game, |lang, screen| {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        });
    }
}

/// A fleeing resident shows the remaining flee seconds in the talk menu and
/// "Fleeing" instead of "Hostile" in the threat list, in both languages and on
/// both terminal sizes. Ten hulks make even an unarmed resident run.
#[test]
fn a_fleeing_resident_shows_fleeing_in_talk_and_threats() {
    use crt_core::community::ResidentMood;
    for template in ["survivor_camper", "bandit"] {
        let (data, _) = populated_catalog();
        let map: MapSpec = serde_json::from_value(serde_json::json!({
            "rows": vec!["......"; 17], "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut world = World::new(map.build(data).unwrap(), Point { x: 1, y: 8 }).unwrap();
        world.enable_wave(crt_core::Wave::CURRENT).unwrap();
        world.set_survivor(Survivor::new(data)).unwrap();
        world.enable_injuries().unwrap();
        world.enable_combat().unwrap();
        world
            .enable_environment(crt_core::Calendar::default(), 42)
            .unwrap();
        world.enable_community(community()).unwrap();
        world.spawn_npc(template, Point { x: 2, y: 8 }).unwrap();
        for x in [4, 5] {
            for y in 6..11 {
                world
                    .spawn_monster(Point { x, y }, "mon_zombie_hulk")
                    .unwrap();
            }
        }
        world.advance_time(100).unwrap();
        let Some(ResidentMood::Fleeing(left)) = world.resident_mood(1) else {
            panic!("{template} did not flee: {:?}", world.resident_mood(1));
        };
        let hp = world.npc(1).unwrap().hp;
        let mut mission = campaign(None).mission;
        mission.world = world;
        let mut game = Session::new(mission);
        if template == "survivor_camper" {
            game.key('"').unwrap();
            screens(&game, |lang, screen| {
                let note = format!(
                    "{} {left}{}",
                    lang.text("도망침", "Fleeing"),
                    lang.text("초", "s")
                );
                assert!(screen.contains(&note), "{note} missing in {screen}");
            });
        } else {
            screens(&game, |lang, screen| {
                let state = format!("{}   HP {hp}", lang.text("도망침", "Fleeing"));
                assert!(screen.contains(&state), "{state} missing in {screen}");
                assert!(!screen.contains(lang.text("적대적", "Hostile")), "{screen}");
            });
        }
    }
}

/// The list of goods of a shop says when new goods come, in both languages and
/// sizes, and the JSON of the menu has the moves. A resident without a shop
/// shows neither. Two shops of the game stand beside the survivor.
#[test]
fn the_goods_of_a_shop_show_the_time_to_the_next_delivery() {
    let templates = ["ranch_scrapper_1", "NPC_evac_shelter_survivor"];
    let mut game = neighbors(&[]).mission;
    game.world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    for (template, dir) in templates
        .into_iter()
        .zip([Direction::East, Direction::South])
    {
        let at = game.world.player().neighbor(dir).unwrap();
        game.world.spawn_npc(template, at).unwrap();
    }
    game.world.advance_time(400).unwrap();
    let mut game = Session::new(game);
    game.replay("\"b").unwrap();
    screens(&game, |lang, screen| {
        let line = lang.text("다음 입고까지 2일 23시간", "Next delivery in 2d 23h");
        assert!(screen.contains(line), "{screen}");
        assert!(screen.contains("> 1 "), "{screen}");
    });
    assert_eq!(game.community_info()["restock_in"], 25_919_600);
    for (moves, ko, en) in [
        (24_000_000, "5시간 19분", "5h 19m"),
        (1_915_000, "1분", "1m"),
    ] {
        game.mission.world.advance_time(moves).unwrap();
        screens(&game, |lang, screen| {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        });
    }
    game.key(']').unwrap();
    game.key('b').unwrap();
    screens(&game, |lang, screen| {
        let label = lang.text("다음 입고", "Next delivery");
        assert!(!screen.contains(label), "{screen}");
    });
    assert!(game.community_info().get("restock_in").is_none());
}

/// The draft of a deal shows the totals, the limits of the resident, what it
/// refuses and the keys, in both languages and at both sizes.
#[test]
fn a_deal_shows_totals_limits_and_refusal() {
    let mut game = campaign(None);
    game.replay("ws\"s1").unwrap();
    screens(&game, |lang, screen| {
        for label in [
            lang.text("줌 2625¢", "You give 2625¢"),
            lang.text("외상 한도 0¢", "Trust limit 0¢"),
            lang.text("갚을 한도 0¢", "Can owe you 0¢"),
            lang.text("여유", "Room"),
            "[1]  2625¢ #12 ×1",
            lang.text(". 확정", ". confirm"),
        ] {
            assert!(screen.contains(label), "{label} {screen}");
        }
        let words = screen.split_whitespace().collect::<Vec<_>>().join(" ");
        let lost = lang.text("나머지는 사라집니다.", "The rest is lost.");
        assert!(words.contains(lost), "{screen}");
        assert!(
            !screen.contains(lang.text(".을 다시", "Press . again")),
            "{screen}"
        );
    });
    game.key('.').unwrap();
    screens(&game, |lang, screen| {
        let words = screen.split_whitespace().collect::<Vec<_>>().join(" ");
        let again = lang.text("거래하려면 .을 다시 누르세요.", "Press . again to trade.");
        assert!(words.contains(again), "{screen}");
    });
}

/// Checks resident shooting UI: a visible shot report shows gun, ammo, and
/// path in both languages and sizes, and an unseen shooter hides gun and path.
#[test]
fn resident_shot_log_shows_and_hides_gun_and_path() {
    use crt_core::{AttackPath, AttackSource, Combatant, Gunshot, HitResult};
    let setup = |pos| {
        let mut game = neighbors(&[]).mission;
        game.world.enable_wave(crt_core::Wave::CURRENT).unwrap();
        if game.world.injuries().is_none() {
            game.world.enable_injuries().unwrap();
        }
        if !game.world.combat_enabled() {
            game.world.enable_combat().unwrap();
        }
        game.world
            .spawn_npc("NPC_evac_shelter_survivor", pos)
            .unwrap();
        game
    };
    for unseen in [false, true] {
        let pos = neighbors(&[])
            .mission
            .world
            .player()
            .neighbor(Direction::East)
            .unwrap();
        let game = setup(pos);
        let mut snap: serde_json::Value =
            serde_json::to_value(game.world.snapshot().unwrap()).unwrap();
        let aim = pos.neighbor(Direction::East).unwrap();
        let report = serde_json::json!({
            "attacker": Combatant::Resident(1),
            "defender": Combatant::Player,
            "attack_roll": 500,
            "dodge_roll": 100,
            "source": AttackSource::Projectile,
            "result": HitResult::Hit,
            "part": crt_core::BodyPart::Torso,
            "retaliation": false,
            "unseen_attacker": unseen,
            "damage": [],
            "trajectory": AttackPath {
                gun: Some(Gunshot {
                    attack: "DEFAULT".into(),
                    weapon: "glock_19".into(),
                    ammo: "9mm".into(),
                }),
                origin: pos,
                aim: Some(aim),
                path: vec![aim],
                landing: aim,
            },
        });
        snap["combat"]["report"] = serde_json::json!({"attacks": [report], "armor": []});
        let mut fresh = setup(pos);
        fresh
            .world
            .restore_snapshot(&serde_json::from_value(snap).unwrap(), |_| unreachable!())
            .unwrap();
        let mut session = Session::new(fresh);
        session.key('?').unwrap();
        screens(&session, |lang, screen| {
            let gun_line = lang.text("총기", "Gun");
            let path_line = lang.text("투사체 경로", "Shot path");
            if unseen {
                assert!(!screen.contains(gun_line), "{screen}");
                assert!(!screen.contains(path_line), "{screen}");
            } else {
                assert!(screen.contains(gun_line), "{screen}");
                assert!(screen.contains("glock_19"), "{screen}");
                assert!(screen.contains("9mm"), "{screen}");
                assert!(screen.contains(path_line), "{screen}");
            }
        });
    }
}

/// Neutral residents in the nearby creatures list (`V`) must read "Ignoring"
/// / "무시" (matching BN `npc_attitude_name`) rather than "Neighbor" / "이웃".
#[test]
fn neutral_npc_in_nearby_creatures_is_labeled_ignoring() {
    let game = neighbors(&["NPC_evac_shelter_survivor"]);
    let mut menu = crate::controls::PanelMenu {
        id: crate::controls::look::LIST_ITEMS.id.into(),
        ..Default::default()
    };
    menu.nearby_tab = Some(crate::controls::look::NearbyTab::Creatures);
    for lang in [Language::Ko, Language::En] {
        let panel = crate::view::look::list(&game, &menu, lang);
        let text = panel
            .rows
            .iter()
            .flat_map(|row| row.cells.iter())
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(text.contains(lang.text("무시", "Ignoring")), "{text}");
        assert!(!text.contains(lang.text("이웃", "Neighbor")), "{text}");
    }
}

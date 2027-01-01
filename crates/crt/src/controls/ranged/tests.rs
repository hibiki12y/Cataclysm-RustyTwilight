use super::*;
use crate::{
    client::{
        tests::{assert_same, checkout, shelter, Table},
        Button, Command, Input,
    },
    controls::{
        gear_testing::{check_frames, give, reload},
        panels::tests::stocked,
    },
    mission::{CampaignRules, Start},
    view::{snapshot::Snapshot, Language},
};
use crt_core::{character::CharacterOptions, AttackSource, Combatant, Outcome, Survivor};

fn equipped(kit: &[&str]) -> (Session<'static>, Vec<u64>) {
    let mut game = shelter();
    let ids: Vec<_> = kit.iter().map(|name| give(&mut game, name)).collect();
    game.mission.world.replace_starting_weapon(ids[0]).unwrap();
    (game, ids)
}

fn button(game: &Session, key: char) -> Option<Command> {
    Language::En
        .choices(game)
        .into_iter()
        .find(|row| row.key == Some(key))
        .map(|row| row.pick)
}

fn vacant(world: &World, steps: u16) -> Point {
    Direction::ALL
        .into_iter()
        .filter_map(|dir| (0..steps).try_fold(world.player(), |p, _| p.neighbor(dir)))
        .find(|&at| {
            world.map().standing_cost(at).is_some()
                && world.npc_at(at).is_none()
                && world.vehicle_at(at).is_none()
                && !world.monsters().iter().any(|m| m.position == at)
                && world.can_see(at)
        })
        .unwrap()
}

fn select_square(game: &mut Session<'static>, table: &mut Table) -> Point {
    let target = vacant(&game.mission.world, 1);
    game.key('*').unwrap();
    table.done(
        Command::Click {
            x: target.x,
            y: target.y,
            button: Button::Primary,
        },
        game,
    );
    assert_eq!(game.aim.unwrap().target, target);
    target
}

/// A real dog lover's pets stay available to the pointer. Neither the sights
/// nor the throwing cursor may pick them when cycling in either direction.
#[test]
fn pets_are_manual_targets_only() {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        name: Some("Kim".into()),
        scenario: "evacuee".into(),
        profession: "dog_lover".into(),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let start = Start {
        campaign: true,
        scenario_world: true,
        frontier_spawns: Some(false),
        seed: Some(42),
        character: Some(&options),
        survivor: Some(Survivor::new(data)),
        combat: true,
        ranged: true,
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    let rock = give(&mut game, "rock");
    let world = &mut game.mission.world;
    let dog = world
        .monsters()
        .iter()
        .find(|m| m.bn_friendly() && world.can_see_monster(m))
        .unwrap()
        .position;
    let enemy = vacant(world, 2);
    world.spawn_monster(enemy, "mon_zombie").unwrap();
    let mut table = Table::new(&game);
    for thrown in [None, Some(rock)] {
        game.begin_aim(thrown).unwrap();
        assert_eq!(game.aim.unwrap().target, enemy);
        table.done(
            Command::Click {
                x: dog.x,
                y: dog.y,
                button: Button::Primary,
            },
            &mut game,
        );
        assert_eq!(game.aim.unwrap().target, dog);
        for key in [']', '[', ']'] {
            table.press(Input::Char(key), &mut game);
            assert_eq!(
                game.aim.unwrap(),
                AimCursor {
                    target: enemy,
                    thrown,
                    reach: false,
                    offset: None,
                }
            );
        }
        game.key('*').unwrap();
        assert!(game.aim.is_none());
    }
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// What: scenario auto-targeting skips creatures beyond gun or throw range,
/// and throw snapshots omit firearm recoil while exposing `max_range` (#389).
/// Why: `targets()` only range-filtered reach weapons and hostile NPCs, and
/// `build_aim_info()` computed `target_recoil` for throws. How: place a
/// monster past `rock` throw range in a scenario world, start throwing aim,
/// and verify the cursor stays in range with `recoil: None` and `max_range`.
#[test]
fn scenario_aim_and_throw_skip_out_of_range_targets_and_throw_recoil() {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        name: Some("Range".into()),
        scenario: "evacuee".into(),
        profession: "unemployed".into(),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let mut game = Session::new(
        Start {
            campaign: true,
            scenario_world: true,
            frontier_spawns: Some(false),
            seed: Some(42),
            character: Some(&options),
            survivor: Some(Survivor::new(data)),
            combat: true,
            ranged: true,
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    let rock = give(&mut game, "rock");
    let throw_max = game.mission.world.throw_range(rock).unwrap();
    let here = game.mission.world.player();
    let far = Direction::ALL
        .into_iter()
        .filter_map(|dir| (0..=throw_max.saturating_add(4)).try_fold(here, |p, _| p.neighbor(dir)))
        .find(|&at| game.mission.world.map().standing_cost(at).is_some())
        .unwrap();
    game.mission.world.spawn_monster(far, "mon_zombie").unwrap();
    game.begin_aim(Some(rock)).unwrap();
    let cursor = game.aim.unwrap();
    let dist = here
        .x
        .abs_diff(cursor.target.x)
        .max(here.y.abs_diff(cursor.target.y));
    assert!(
        dist <= throw_max,
        "auto-targeted beyond throw range: {cursor:?}"
    );
    let snap = Snapshot::for_web(
        &game,
        crate::client::status::Status::default(),
        Language::En,
    );
    let aim = snap.aim.expect("aim snapshot");
    assert_eq!(aim.recoil, None);
    assert_eq!(aim.max_range, Some(throw_max));
    game.key('*').unwrap();
}

/// An approaching zombie outranks a nearby rabbit. Cycle through both from
/// the survivor square and check wraparound in each direction.
#[test]
fn scenario_cycle_prefers_hostiles_over_nearer_wildlife() {
    let mut game = shelter();
    let world = &mut game.mission.world;
    let rabbit = vacant(world, 1);
    let zombie = vacant(world, 2);
    world.spawn_monster(rabbit, "mon_rabbit").unwrap();
    world.spawn_monster(zombie, "mon_zombie").unwrap();
    // The fire key asks for a gun first; the sight itself does not.
    game.begin_aim(None).unwrap();
    assert_eq!(game.aim.unwrap().target, zombie);
    for (key, target) in [(']', rabbit), (']', zombie), ('[', rabbit), ('[', zombie)] {
        game.key(key).unwrap();
        assert_eq!(game.aim.unwrap().target, target);
    }
    game.key('0').unwrap();
    game.key('[').unwrap();
    assert_eq!(game.aim.unwrap().target, rabbit);
    game.key('0').unwrap();
    game.key(']').unwrap();
    assert_eq!(game.aim.unwrap().target, zombie);
}

/// Old campaigns recorded free cursor moves relative to the closest animal.
/// The same replay must still start on the rabbit, even with a zombie nearby.
#[test]
fn campaign_replay_keeps_its_original_cursor_origin() {
    let mut game = stocked(CampaignRules::pinned());
    game.replay(":*").unwrap();
    let mut copy = reload(&game);
    assert_same(&game, &copy, "loaded campaign sight");
    let offset = game.commands().len();
    let world = &game.mission.world;
    assert!(world.scenario_origin().is_none());
    let rabbit = vacant(world, 1);
    let zombie = vacant(world, 2);
    // These two test actors are absent from the generated valley. Add
    // them to both sessions after restoring the real campaign checkpoint.
    for session in [&mut game, &mut copy] {
        session.key('*').unwrap();
        let world = &mut session.mission.world;
        world.spawn_monster(rabbit, "mon_rabbit").unwrap();
        world.spawn_monster(zombie, "mon_zombie").unwrap();
    }
    game.replay("*").unwrap();
    assert_eq!(game.aim.unwrap().target, rabbit);
    game.key(']').unwrap();
    assert_eq!(game.aim.unwrap().target, zombie);
    game.key('+').unwrap();
    assert_eq!(game.mission.world.aim_target(), Some(zombie));
    game.key('*').unwrap();
    copy.replay(&game.commands()[offset..]).unwrap();
    assert_eq!(copy.mission.world.aim_target(), Some(zombie));
    assert_same(&game, &copy, "replayed campaign aim");
}

/// A paid aim may leave an empty square in recoil history. A bystander
/// arriving there must never become the next automatic target.
#[test]
fn reopening_the_sight_revalidates_the_previous_square() {
    let (mut game, _) = equipped(&["glock_19", "glockmag", "9mm"]);
    game.key(':').unwrap();
    let mut table = Table::new(&game);
    let old = select_square(&mut game, &mut table);
    game.key('+').unwrap();
    assert_eq!(game.mission.world.aim_target(), Some(old));
    game.key('*').unwrap();
    let world = &mut game.mission.world;
    let id = world.spawn_npc("survivor_camper", old).unwrap();
    assert!(!world.npc(id).unwrap().hostile);
    let enemy = vacant(world, 1);
    world.spawn_monster(enemy, "mon_zombie").unwrap();
    game.key('*').unwrap();
    assert_eq!(game.aim.unwrap().target, enemy);
    game.key(']').unwrap();
    assert_eq!(game.aim.unwrap().target, enemy);
}

/// Aim through a runner's first step on clear floor. A following trigger
/// press must not fire at whoever steps into the runner's vacated square.
#[test]
fn paid_aim_does_not_keep_a_vacated_target() {
    use crt_core::MOVES_PER_TURN;
    let (mut game, _) = equipped(&["glock_19", "glockmag", "9mm"]);
    game.key(':').unwrap();
    let world = &mut game.mission.world;
    let partial = (world.elapsed_moves() % u64::from(MOVES_PER_TURN)) as u32;
    if partial != 0 {
        world.advance_time(MOVES_PER_TURN - partial).unwrap();
    }
    // Southern benches in some shelter layouts change the runner's timing.
    let step = world.player().neighbor(Direction::South).unwrap();
    let old = step.neighbor(Direction::South).unwrap();
    let zone = world.active_zone().to_owned();
    for at in [step, old] {
        world.place_test_terrain(&zone, at, "t_floor").unwrap();
    }
    let clear = |at| {
        world.map().standing_cost(at) == Some(2)
            && world.vehicle_at(at).is_none()
            && world.npc_at(at).is_none()
            && !world.monsters().iter().any(|m| m.position == at)
            && world.can_see(at)
    };
    // The resident northwest of the player is next to a runner placed
    // two squares north. It would attack the resident instead of moving.
    assert!(clear(step) && clear(old));
    assert!(world
        .npcs()
        .filter(|n| n.zone == world.active_zone())
        .all(|n| n
            .position
            .x
            .abs_diff(old.x)
            .max(n.position.y.abs_diff(old.y))
            > 1));
    world.spawn_monster(old, "mon_zombie_runner").unwrap();
    let runner = world.monsters().iter().find(|m| m.position == old).unwrap();
    let id = world.monster_row_id(runner);
    // At speed 105 the runner has not yet earned a full step after 90
    // moves. Cross the turn on a paid aim and check the same actor.
    world.advance_time(MOVES_PER_TURN - 10).unwrap();
    game.key('*').unwrap();
    assert_eq!(game.aim.unwrap().target, old);
    let before = game.mission.world.elapsed_moves();
    let cost = game.mission.world.shot_preview(old).unwrap().aim_cost;
    assert_eq!(cost, 10);
    game.key('+').unwrap();
    let world = &mut game.mission.world;
    assert_eq!(
        world.elapsed_moves(),
        before + u64::from(world.elapsed_cost(cost))
    );
    assert_eq!(world.monster_position(id), Some(step));
    assert_eq!(game.aim.unwrap().target, world.player());
    world.spawn_npc("survivor_camper", old).unwrap();
    let rounds = world.wielded_ranged().unwrap().rounds;
    game.key('.').unwrap();
    assert_eq!(game.mission.world.wielded_ranged().unwrap().rounds, rounds);
}

/// Enter, right-click and the canonical fire key all ask before a shot.
/// Declining or taking the default must leave even the cursor and replay intact.
#[test]
fn firing_at_a_neutral_resident_requires_consent() {
    let (mut game, _) = equipped(&["glock_19", "glockmag", "9mm"]);
    game.key(':').unwrap();
    let mut table = Table::new(&game);
    let target = game
        .mission
        .world
        .player()
        .neighbor(Direction::NorthWest)
        .unwrap();
    let id = game.mission.world.npc_at(target).unwrap().id;
    assert!(!game.mission.world.npc(id).unwrap().hostile);
    game.key('*').unwrap();
    let click = |button| Command::Click {
        x: target.x,
        y: target.y,
        button,
    };
    table.done(click(Button::Primary), &mut game);
    table.done(click(Button::Primary), &mut game);
    assert_eq!(game.aim.unwrap().target, target);
    assert!(game.question.is_none());
    let before = reload(&game);
    let moves = game.mission.world.elapsed_moves();
    for (fire, decline) in [
        (Command::Press { key: Input::Enter }, Input::Enter),
        (click(Button::Secondary), Input::Esc),
        (Command::Key { key: '.' }, Input::Char('n')),
        (Command::Key { key: 'C' }, Input::Char('n')),
    ] {
        table.done(fire, &mut game);
        assert!(game.question.is_some());
        check_frames(&game, |language| {
            let npc = game.mission.world.npc(id).unwrap();
            let name = language.resident_name(&game.mission.world, &npc.name);
            let prompt = Snapshot::new(&game, Default::default(), language)
                .question
                .unwrap();
            let expected = if language.korean() {
                format!("정말로 {name}을(를) 공격하시겠습니까?")
            } else {
                format!("Really attack {name}?")
            };
            assert_eq!(prompt.title, expected);
            assert_eq!(
                prompt.hint,
                language.text("Enter 키를 누르면 취소합니다.", "Enter cancels.")
            );
            assert_eq!(prompt.answers[1].pick, Command::Answer { yes: false });
            vec![expected, prompt.hint.into()]
        });
        assert_same(&game, &before, "the question is not saved");
        table.press(decline, &mut game);
        assert!(game.question.is_none());
        assert_eq!(game.aim, before.aim);
        assert_same(&game, &before, "declined shot");
        let world = &game.mission.world;
        assert_eq!(world.elapsed_moves(), moves);
        assert_eq!(world.wielded_ranged().unwrap().rounds, 15);
        assert!(!world.npc(id).unwrap().hostile);
    }
    table.press(Input::Enter, &mut game);
    let mut restored = reload(&game);
    assert!(restored.question.is_none());
    assert_eq!(restored.aim, before.aim);
    table.press(Input::Enter, &mut restored);
    assert!(restored.question.is_some());
    table.press(Input::Char('Y'), &mut restored);
    assert!(restored.question.is_none());
    let world = &restored.mission.world;
    assert_eq!(world.wielded_ranged().unwrap().rounds, 14);
    assert!(world.elapsed_moves() > moves);
    assert!(world.npc(id).unwrap().hostile);
    let mut replay = equipped(&["glock_19", "glockmag", "9mm"]).0;
    replay.replay(restored.commands()).unwrap();
    assert_same(&restored, &replay, "replay does not ask again");
}

/// Old blocked shots can survive at the tail of a save. Reopen and replay
/// each old sight key without granting permission or spending any moves.
#[test]
fn older_neutral_aimed_shots_stay_blocked_on_replay() {
    let kit = ["glock_19", "glockmag", "9mm"];
    for key in ['z', 'c', 'p'] {
        let (mut game, _) = equipped(&kit);
        game.key(':').unwrap();
        let mut table = Table::new(&game);
        let target = game
            .mission
            .world
            .player()
            .neighbor(Direction::NorthWest)
            .unwrap();
        game.key('*').unwrap();
        table.done(
            Command::Click {
                x: target.x,
                y: target.y,
                button: Button::Primary,
            },
            &mut game,
        );
        let moves = game.mission.world.elapsed_moves();
        game.key(key).unwrap();
        assert_eq!(game.mission.last, Some((Outcome::Blocked, 0)));
        assert!(game.commands().ends_with(key));
        assert_eq!(game.mission.world.elapsed_moves(), moves);
        assert_eq!(game.mission.world.wielded_ranged().unwrap().rounds, 15);
        assert!(!game.mission.world.npc_at(target).unwrap().hostile);
        assert_same(&game, &reload(&game), "saved blocked shot");
        let mut replay = equipped(&kit).0;
        replay.replay(game.commands()).unwrap();
        assert_same(&game, &replay, "replayed blocked shot");
    }
}

/// All three sights are trigger presses. A mere aim stays free of prompts,
/// and accepting an aimed shot must fire once in the original sight mode.
#[test]
fn neutral_aimed_shots_only_fire_after_yes() {
    let kit = ["glock_19", "glockmag", "9mm"];
    for (label, key) in [('a', 'z'), ('c', 'c'), ('p', 'p')] {
        let (mut game, _) = equipped(&kit);
        game.key(':').unwrap();
        let mut table = Table::new(&game);
        let target = game
            .mission
            .world
            .player()
            .neighbor(Direction::NorthWest)
            .unwrap();
        let id = game.mission.world.npc_at(target).unwrap().id;
        game.key('*').unwrap();
        table.done(
            Command::Click {
                x: target.x,
                y: target.y,
                button: Button::Primary,
            },
            &mut game,
        );
        table.done(Command::Key { key: '+' }, &mut game);
        assert!(game.question.is_none());
        assert_eq!(game.aim.unwrap().target, target);
        let choice = button(&game, label).unwrap();
        let before = game.commands().to_owned();
        let moves = game.mission.world.elapsed_moves();
        for yes in [false, true] {
            table.done(choice.clone(), &mut game);
            assert!(game.question.is_some());
            assert_eq!(game.commands(), before);
            assert_eq!(game.mission.world.elapsed_moves(), moves);
            assert_eq!(game.mission.world.wielded_ranged().unwrap().rounds, 15);
            assert!(!game.mission.world.npc(id).unwrap().hostile);
            table.done(Command::Answer { yes }, &mut game);
        }
        assert_eq!(game.mission.last.unwrap().0, Outcome::Fired);
        assert_eq!(game.mission.world.wielded_ranged().unwrap().rounds, 14);
        assert!(game.mission.world.npc(id).unwrap().hostile);
        assert!(game.commands().ends_with(&format!("!{key}")));
        let mut replay = equipped(&kit).0;
        replay.replay(game.commands()).unwrap();
        assert_same(&game, &replay, "confirmed aimed shot");
    }
}

/// Confirming one resident does not authorize shooting past another one.
/// A stale answer after a cursor change must not be applied to a new square.
#[test]
fn consent_is_limited_to_the_selected_resident() {
    let (mut game, _) = equipped(&["glock_19", "glockmag", "9mm"]);
    game.key(':').unwrap();
    let mut table = Table::new(&game);
    let world = &mut game.mission.world;
    let near = world.player().neighbor(Direction::South).unwrap();
    let far = near.neighbor(Direction::South).unwrap();
    let bystander = world.spawn_npc("survivor_camper", near).unwrap();
    let selected = world.spawn_npc("survivor_camper", far).unwrap();
    game.key('*').unwrap();
    table.done(
        Command::Click {
            x: far.x,
            y: far.y,
            button: Button::Primary,
        },
        &mut game,
    );
    let moves = game.mission.world.elapsed_moves();
    table.press(Input::Enter, &mut game);
    assert!(game.question.is_some());
    game.aim.as_mut().unwrap().target = near;
    table.done(Command::Answer { yes: true }, &mut game);
    assert_eq!(game.mission.world.elapsed_moves(), moves);
    assert_eq!(game.mission.world.wielded_ranged().unwrap().rounds, 15);
    game.aim.as_mut().unwrap().target = far;
    table.done(Command::Key { key: 'c' }, &mut game);
    assert!(game.question.is_some());
    table.done(Command::Answer { yes: true }, &mut game);
    let world = &game.mission.world;
    assert_eq!(world.elapsed_moves(), moves);
    assert_eq!(world.wielded_ranged().unwrap().rounds, 15);
    assert!(!world.npc(bystander).unwrap().hostile);
    assert!(!world.npc(selected).unwrap().hostile);
}

/// The original campaign cursor also targets residents. Exercise its literal
/// fire key with a real carried rock so saying no cannot drop or throw it.
#[test]
fn a_neutral_throw_requires_consent_outside_scenarios() {
    let mut game = stocked(CampaignRules::default());
    let mut table = Table::new(&game);
    let rock = give(&mut game, "rock");
    let world = &mut game.mission.world;
    assert!(world.scenario_origin().is_none());
    let target = vacant(world, 1);
    let id = world.spawn_npc("survivor_camper", target).unwrap();
    game.begin_aim(Some(rock)).unwrap();
    let cursor = AimCursor {
        target,
        thrown: Some(rock),
        reach: false,
        offset: None,
    };
    game.aim = Some(cursor);
    let moves = game.mission.world.elapsed_moves();
    for yes in [false, true] {
        table.done(Command::Key { key: '.' }, &mut game);
        assert!(game.question.is_some());
        assert_eq!(game.aim, Some(cursor));
        assert_eq!(game.mission.world.elapsed_moves(), moves);
        assert!(!game.mission.world.npc(id).unwrap().hostile);
        assert!(game.mission.world.can_throw(rock));
        table.done(Command::Answer { yes }, &mut game);
    }
    assert_eq!(game.mission.last.unwrap().0, Outcome::Thrown);
    assert!(!game.mission.world.can_throw(rock));
    assert!(game.mission.world.npc(id).unwrap().hostile);
}

/// A hostile resident must be the same person under the cursor, in the
/// localized HUD and at the actual destination of the shot.
#[test]
fn hostile_resident_is_a_live_projectile_target() {
    let (mut game, _) = equipped(&["glock_19", "glockmag", "9mm"]);
    game.key(':').unwrap();
    let world = &mut game.mission.world;
    let at = vacant(world, 1);
    let id = world.spawn_npc("thug", at).unwrap();
    assert!(world.npc(id).unwrap().hostile);
    game.key('*').unwrap();
    assert_eq!(game.aim.unwrap().target, at);
    let npc = game.mission.world.npc(id).unwrap();
    for language in [Language::En, Language::Ko] {
        let aim = Snapshot::new(&game, Default::default(), language)
            .aim
            .unwrap();
        assert_eq!(
            aim.target_name.as_deref(),
            Some(language.resident_name(&game.mission.world, &npc.name))
        );
        assert_eq!(aim.target_hp, Some(npc.hp));
        assert!(!aim.blocked);
    }
    // Misses are legal. Vary only the combat rolls until an actual wound
    // proves this actor can be struck through the ordinary fire command.
    for seed in 0..16 {
        let mut shot = Session::new(game.mission.clone());
        shot.mission.world.seed_combat(seed);
        shot.replay("*.").unwrap();
        let world = &shot.mission.world;
        if world.combat_report().is_some_and(|report| {
            report.attacks.iter().any(|attack| {
                attack.source == AttackSource::Projectile
                    && attack.attacker == Combatant::Player
                    && attack.defender == Combatant::Resident(id)
                    && attack.damage.iter().any(|row| row.dealt > 0)
            })
        }) {
            assert_eq!(world.ranged_report().unwrap().target, at);
            return;
        }
    }
    panic!("no shot damaged the selected resident");
}

/// Actual browser commands pick the advertised aim modes. The precise key
/// must fire instead of saving, and the replay must reproduce each shot.
#[test]
fn aimed_shots_resume_and_replay_as_the_chosen_sight_mode() {
    let kit = ["glock_19", "glockmag", "9mm"];
    for (label, key) in [('a', 'z'), ('c', 'c'), ('p', 'p')] {
        let (mut game, _) = equipped(&kit);
        game.key(':').unwrap();
        let mut table = Table::new(&game);
        let target = select_square(&mut game, &mut table);
        assert_eq!(button(&game, 'o'), None);
        assert!(game.key('o').is_err());
        let mut copy = reload(&game);
        assert_same(&game, &copy, "cursor before aimed shot");
        let choice = button(&copy, label).unwrap();
        assert_eq!(choice, Command::Key { key });
        let start = copy.mission.world.elapsed_moves();
        let trigger = copy.mission.world.shot_preview(target).unwrap().move_cost;
        let trigger = copy.mission.world.elapsed_cost(trigger);
        table.done(choice, &mut copy);
        assert_eq!(copy.mode, Mode::Move);
        assert_eq!(copy.mission.last.unwrap().0, Outcome::Fired);
        assert_eq!(copy.mission.world.wielded_ranged().unwrap().rounds, 14);
        assert_eq!(copy.mission.world.ranged_report().unwrap().target, target);
        assert!(copy.mission.world.elapsed_moves() - start > u64::from(trigger));
        assert!(copy.commands().ends_with(key));
        assert_same(&copy, &reload(&copy), "fired checkpoint");
        let mut replay = equipped(&kit).0;
        replay.replay(copy.commands()).unwrap();
        assert_same(&copy, &replay, "aimed shot replay");
    }
}

/// Switching ammo leaves bow aiming, opens the physical arrow picker and
/// consumes no arrow until the next shot. Reopen the menu through a checkpoint.
#[test]
fn bow_switch_ammo_picks_a_real_pack_without_firing() {
    let (mut game, ids) = equipped(&["shortbow", "arrow_wood", "arrow_wood"]);
    let mut table = Table::new(&game);
    let target = select_square(&mut game, &mut table);
    let before = game.commands().to_owned();
    let choice = button(&game, 'o').unwrap();
    assert_eq!(choice, Command::Key { key: 'o' });
    table.done(choice, &mut game);
    assert_eq!(game.panel().unwrap().id, "default-ammo");
    assert!(game.aim.is_none());
    assert_eq!(game.commands(), before);
    let mut game = reload(&game);
    let rounds = game.mission.world.loose_rounds(ids[2]).unwrap();
    game.pick("default-ammo", ids[2], '.').unwrap();
    assert_eq!(game.mission.world.preferred_ammo(ids[0]), Some(ids[2]));
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert_eq!(game.mission.world.loose_rounds(ids[2]), Some(rounds));
    let mut game = reload(&game);
    assert_eq!(select_square(&mut game, &mut table), target);
    let shot = button(&game, 'p').unwrap();
    table.done(shot, &mut game);
    assert_eq!(game.mission.last.unwrap().0, Outcome::Fired);
    assert_eq!(game.mission.world.loose_rounds(ids[2]), Some(rounds - 1));
    assert_eq!(game.mission.world.loose_rounds(ids[1]), Some(rounds));
}

/// The historic cursor 'a' is still west. A throw has neither shooting modes
/// nor a default-ammunition prompt, even if the survivor also holds a bow.
#[test]
fn old_cursor_routes_and_throwing_keep_their_own_controls() {
    let (mut game, ids) = equipped(&["shortbow", "arrow_wood", "rock"]);
    game.begin_aim(Some(ids[2])).unwrap();
    let before = game.aim.unwrap();
    game.key('a').unwrap();
    assert_eq!(
        game.aim.unwrap().target,
        before.target.neighbor(Direction::West).unwrap()
    );
    game.key('d').unwrap();
    assert_eq!(game.aim.unwrap(), before);
    for key in ['a', 'c', 'p', 'o'] {
        assert_eq!(button(&game, key), None);
    }
    for key in ['z', 'c', 'p', 'o'] {
        assert!(game.key(key).is_err());
    }
    assert_eq!(game.aim.unwrap(), before);
    let commands = game.commands().to_owned();
    game.key('d').unwrap();
    game.key('0').unwrap();
    assert_eq!(game.aim.unwrap().target, game.mission.world.player());
    assert_eq!(game.commands(), commands);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// A shelter with this long weapon in the hands and a zombie on a square that
/// is on none of the eight straight lines.
fn long_weapon(kind: &str) -> (Session<'static>, Point) {
    let mut game = equipped(&[kind]).0;
    let world = &mut game.mission.world;
    let here = world.player();
    let at = (0..25)
        .map(|n| Point {
            x: here.x + n % 5 - 2,
            y: here.y + n / 5 - 2,
        })
        .find(|&at| {
            let (dx, dy) = (at.x.abs_diff(here.x), at.y.abs_diff(here.y));
            dx.min(dy) == 1
                && dx.max(dy) == 2
                && world.can_see(at)
                && world.reach_line(at).stop.is_none()
                && world.reach_line(at).meets.is_none()
                && world.spawn_monster(at, "mon_zombie").is_ok()
        })
        .unwrap();
    (game, at)
}

/// What: `/`, the fire key and Tab strike a zombie a knight's move away.
/// Why: BN aims a long weapon with the cursor of the guns, and CRT asked for
/// one of eight directions.
/// How: open the cursor, look at both screens and strike.
/// The replay and Tab give the same game.
#[test]
fn a_long_weapon_aims_at_any_square() {
    let (mut game, at) = long_weapon("pike");
    for key in ['/', '*'] {
        game.key(key).unwrap();
        let cursor = AimCursor {
            target: at,
            thrown: None,
            reach: true,
            offset: None,
        };
        assert_eq!(game.aim, Some(cursor));
        assert!(game.commands().is_empty());
        // There is nothing to aim, to load or to switch.
        for key in ['m', 'o', '+', ':', 'z'] {
            assert!(game.key(key).is_err(), "{key}");
        }
        check_frames(&game, |language| {
            vec![language.text("공격 · 일시 정지", "REACH · PAUSED").into()]
        });
        let seen = Snapshot::new(&game, Default::default(), Language::En);
        let aim = serde_json::to_value(&seen).unwrap()["aim"].clone();
        assert_eq!(aim["distance"], 2, "{aim}");
        assert!(aim.get("recoil").is_none() && aim.get("ammo").is_none());
        if key == '/' {
            game.key('*').unwrap();
            assert_eq!(game.mode, Mode::Move);
        }
    }
    game.key('.').unwrap();
    let (outcome, cost) = game.mission.last.unwrap();
    assert!(
        matches!(outcome, Outcome::Hit | Outcome::Missed),
        "{outcome:?}"
    );
    assert!(cost > 0);

    let mut replay = long_weapon("pike").0;
    replay.replay(game.commands()).unwrap();
    assert_same(&game, &replay, "the replay finds the square");
    let mut tab = long_weapon("pike").0;
    Table::new(&tab).done(
        Command::Action {
            id: "autoattack".into(),
        },
        &mut tab,
    );
    assert_same(&game, &tab, "Tab strikes the nearest enemy");
}

/// What: a long weapon asks before it strikes a peaceful resident, and tells
/// that a square is too far away.
/// Why: BN asks "Really attack %s?" for the chosen target of a reach attack.
/// How: point at the broker beside the survivor, save and open the game, say
/// no and then yes. Point four squares away with a pike of reach three.
#[test]
fn a_long_weapon_asks_before_it_strikes_a_resident() {
    let mut game = equipped(&["pike"]).0;
    let mut table = Table::new(&game);
    let here = game.mission.world.player();
    let target = here.neighbor(Direction::NorthWest).unwrap();
    let id = game.mission.world.npc_at(target).unwrap().id;
    table.press(Input::Char('*'), &mut game);
    let start = game.aim.unwrap().target;
    assert_eq!(start, here, "no enemy to begin with");
    table.done(
        Command::Click {
            x: target.x,
            y: target.y,
            button: Button::Primary,
        },
        &mut game,
    );
    let mut game = reload(&game);
    assert_eq!(game.aim.unwrap().target, target);
    assert!(game.aim.unwrap().reach);
    for (answer, agreed) in [(Input::Enter, false), (Input::Char('Y'), true)] {
        let moves = game.mission.world.elapsed_moves();
        table.press(Input::Enter, &mut game);
        assert!(game.question.is_some());
        table.press(answer, &mut game);
        assert_eq!(game.mission.world.elapsed_moves() > moves, agreed);
        assert_eq!(game.mission.world.npc(id).unwrap().hostile, agreed);
    }
    let mut replay = equipped(&["pike"]).0;
    replay.replay(game.commands()).unwrap();
    assert_same(&game, &replay, "the agreed blow");
    assert_same(&game, &reload(&game), "saved after the blow");

    let mut game = equipped(&["pike"]).0;
    let far = Point {
        x: here.x + 4,
        ..here
    };
    game.key('/').unwrap();
    game.aim.as_mut().unwrap().target = far;
    game.key('.').unwrap();
    assert_eq!(game.mission.last, Some((Outcome::OutOfRange, 0)));
}

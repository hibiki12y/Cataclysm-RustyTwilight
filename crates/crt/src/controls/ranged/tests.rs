use super::*;
use crate::{
    client::{
        tests::{assert_same, checkout, shelter, Table},
        Button, Command, Input,
    },
    controls::{
        gear_testing::{give, reload},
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
                    thrown
                }
            );
        }
        game.key('*').unwrap();
        assert!(game.aim.is_none());
    }
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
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
    let clear = |at| {
        world.map().standing_cost(at) == Some(2)
            && world.vehicle_at(at).is_none()
            && world.npc_at(at).is_none()
            && !world.monsters().iter().any(|m| m.position == at)
            && world.can_see(at)
    };
    // The resident northwest of the player is next to a runner placed
    // two squares north. It would attack the resident instead of moving.
    let step = world.player().neighbor(Direction::South).unwrap();
    let old = step.neighbor(Direction::South).unwrap();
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
            Some(language.resident_name(&npc.name))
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

use super::*;
use crate::{Combatant, Outcome, MOVES_PER_TURN};
use std::sync::Arc;

/// Fight east across a real seam where the survivor has x = -1 on the
/// target map. Check fractional move credit against actual attacks so a
/// turn on the parked map cannot also pay the same monster a second time.
#[test]
fn scenario_edge_melee_uses_one_clock_and_the_targets_original_slot() -> Result<()> {
    let (mut initial, maps) = shelter(42)?;
    initial.enable_injuries()?;
    initial.enable_combat()?;
    initial.enable_lifecycle(42)?;
    let mut w = initial.clone();
    w.apply(Action::Wait);
    let shelter = w.player();
    w.player = Point { x: LAST, y: 60 };
    // Birth slots are local to a map. A namesake at the shelter must
    // survive the other area's death, including across both reloads.
    let local_slot = w.spawn_tutorial_zombie(shelter)?;
    w.draw_native_neighbor(maps, East)?;
    w.travel_native_horizontal(East)?;
    let id = w.active_zone().to_owned();
    let at = [North, South]
        .into_iter()
        .filter_map(|dir| w.player.neighbor(dir))
        .find(|&p| {
            w.map.standing_cost(p).is_some()
                && w.zone_map("bn/start")
                    .unwrap()
                    .standing_cost(Point { x: LAST, y: p.y })
                    .is_some()
        })
        .context("two consecutive open rows")?;
    let slot = w.spawn_tutorial_zombie(at)?;
    assert_eq!(local_slot, slot);
    w.travel_native_horizontal(West)?;
    w.player.y = at.y;
    let here = w.player;
    assert!(w.scenario_melee_target(East));
    assert_ne!(w.native_exit(East).map(|(p, _)| p), Some(here));
    let before = w.elapsed_moves;
    let mut legacy = w.clone();
    legacy.wave = Wave::of_release("0.209.0");
    assert_eq!(legacy.apply(Action::Step(East)), Outcome::Blocked);
    assert_eq!(legacy.elapsed_moves, before);
    let actor = |w: &World<'_>| {
        let m = w.zones.parked[&id]
            .monsters
            .iter()
            .find(|m| m.spawn_index() == slot)
            .unwrap();
        (m.stats, m.credit)
    };
    let (stats, credit) = actor(&w);
    // Isolate the otherwise-empty-map fast path on a copy. Keep every
    // generated spawn on both sides of the real checkpoint below.
    let mut waiting = w.clone();
    waiting.zombies.clear();
    let mut stepped = waiting.clone();
    waiting.advance_wait(60 * MOVES_PER_TURN)?;
    for _ in 0..60 {
        let partial = stepped.elapsed_moves % u64::from(MOVES_PER_TURN);
        stepped.advance_wait(MOVES_PER_TURN - partial as u32)?;
        if stepped.survivor_fought() {
            break;
        }
    }
    assert!(waiting.survivor_fought());
    assert_eq!(waiting.elapsed_moves, stepped.elapsed_moves);
    assert_eq!(waiting.combat_report(), stepped.combat_report());
    assert_eq!(actor(&waiting), actor(&stepped));
    w.apply(Action::Wait);
    let budget = credit + u64::from(stats.speed) * (w.elapsed_moves - before);
    let cost = u64::from(stats.attack_cost) * u64::from(MOVES_PER_TURN);
    let blows = w
        .combat_report()
        .into_iter()
        .flat_map(|r| &r.attacks)
        .filter(|r| {
            matches!(&r.attacker, Combatant::Monster(id) if id == "mon_zombie")
                && r.defender == Combatant::Player
        })
        .count();
    assert_eq!(blows as u64, budget / cost);
    assert_eq!(actor(&w).1, budget % cost);
    let zone = Arc::make_mut(w.zones.parked.get_mut(&id).unwrap());
    let enemy = zone
        .monsters
        .iter_mut()
        .find(|m| m.spawn_index() == slot)
        .unwrap();
    enemy.hp = 1;
    let loot = enemy.death_loot().to_vec();
    assert!(!loot.is_empty(), "the fixture must actually exercise drops");
    let saved = w.snapshot()?;
    let mut resumed = initial.clone();
    resumed.redraw_native_areas(&saved, maps)?;
    resumed.restore_snapshot(&saved, |_| unreachable!())?;
    for _ in 0..32 {
        let result = w.apply(Action::Step(East));
        assert_eq!(result, resumed.apply(Action::Step(East)));
        assert_eq!(w.combat_report(), resumed.combat_report());
        assert_eq!(w.elapsed_moves, resumed.elapsed_moves);
        assert_eq!(w.player(), here);
        if result == Outcome::Killed {
            break;
        }
        assert_eq!(result, Outcome::Missed);
    }
    assert_eq!(w.kills(), 1);
    assert!(!w.scenario_melee_target(East));
    assert!(w.monster_index(local_slot).is_some());
    assert!(w.corpses().all(|c| c.slot != slot));
    let saved = w.snapshot()?;
    let mut after = initial;
    after.redraw_native_areas(&saved, maps)?;
    after.restore_snapshot(&saved, |_| unreachable!())?;
    assert!(after.monster_index(local_slot).is_some());
    after.travel_native_horizontal(East)?;
    assert_eq!(after.player(), at);
    assert_eq!(after.active_zone(), id);
    assert!(after.corpses().any(|c| c.slot == slot && c.position == at));
    for (kind, count) in loot {
        assert!(after
            .items_at(at)
            .iter()
            .any(|&(item, n)| item == kind && n >= u32::from(count)));
    }
    Ok(())
}

fn blast_shelter(settlement: bool) -> Result<(World<'static>, &'static MapLibrary)> {
    let (mut world, maps) = shelter(42)?;
    let noon = Calendar::new(15, 12, 30)?;
    world.enable_injuries()?;
    world.enable_combat()?;
    world.enable_ranged()?;
    if settlement {
        world.enable_settlement(noon)?;
    }
    world.enable_environment(noon, 7)?;
    world.enable_lifecycle(42)?;
    world.enable_death_effects()?;
    world.enable_death_spawns()?;
    world.enable_death_blasts()?;
    world.enable_senses(noon)?;
    Ok((world, maps))
}

/// Put the robot among the original spawns, before the first action. A
/// freshly built copy will supply the same native spawn table on reload.
fn explosive_neighbor(settlement: bool) -> Result<(World<'static>, String, Point)> {
    let (mut world, maps) = blast_shelter(settlement)?;
    let hammer = world.map.catalog().item_kind("hammer_sledge").unwrap();
    let weapon = world.give_starting_item(hammer)?;
    world.wield_starting_item(weapon)?;
    world.player = Point { x: LAST, y: 60 };
    world.draw_native_neighbor(maps, East)?;
    let (id, at) = world.scenario_neighbor(East).context("eastern neighbor")?;
    world
        .with_parked_area(&id, |w| w.spawn_monster(at, "mon_hazmatbot"))
        .unwrap()?;
    world.initialize_sky();
    Ok((world, id, at))
}

/// The blast is beside the survivor but far from the other map's reentry
/// square. Check the six body hits, both sound origins and a live charge
/// at the same *local* coordinates as the robot, then reload all of them.
#[test]
fn scenario_edge_death_blast_hits_the_real_survivor_and_preserves_their_map() -> Result<()> {
    use crate::{AttackSource, BodyPart, FieldKind};
    for settlement in [true, false] {
        let (mut initial, id, at) = explosive_neighbor(settlement)?;
        let here = initial.player;
        let reserved = initial.zones.parked[&id].player;
        assert!(reserved.y.abs_diff(at.y) > 10);
        assert_eq!(initial.remembered(reserved), None);
        let mut w = initial.clone();
        let area = Arc::make_mut(w.zones.parked.get_mut(&id).unwrap());
        area.monsters
            .iter_mut()
            .find(|m| m.position == at)
            .unwrap()
            .hp = 1;
        let kind = w.map.catalog().item_kind("dynamite").unwrap();
        let stats = w.explosion_stats(kind).context("dynamite fuse")?;
        w.arm_explosive("dynamite".into(), at, stats, None);
        let fuse = w.active_explosives()[0].clone();
        assert_eq!(w.apply(Action::Step(East)), Outcome::Killed);
        assert_eq!(w.active_zone(), "bn/start");
        assert_eq!(w.player(), here);
        assert_eq!(w.zones.parked[&id].player, reserved);
        assert_eq!(w.remembered(reserved), None);
        assert_eq!(w.active_explosives(), &[fuse]);
        let hits = w
            .combat_report()
            .unwrap()
            .attacks
            .iter()
            .filter(|hit| hit.source == AttackSource::Blast && hit.defender == Combatant::Player)
            .collect::<Vec<_>>();
        assert_eq!(hits.len(), BodyPart::MAIN.len());
        for part in BodyPart::MAIN {
            let hit = hits
                .iter()
                .find(|hit| hit.part == Some(part))
                .context("missing blast wound")?;
            assert_eq!(hit.attacker, Combatant::Monster("mon_hazmatbot".into()));
            let range = if part.is_vital() { 15..=30 } else { 22..=37 };
            assert!(range.contains(&hit.damage[0].raw));
        }
        assert_eq!(w.field_at(at, FieldKind::Smoke), 0);
        if settlement {
            assert_ne!(w.field_at(here, FieldKind::Smoke), 0);
        }
        let saved = w.snapshot()?;
        let json = serde_json::to_value(&saved)?;
        let zones = &json["senses"]["zones"];
        let remote = zones[&id]["sounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["position"] == serde_json::json!(at) && n["volume"].as_u64().unwrap() > 90)
            .context("blast missing from the robot's map")?;
        let volume = remote["volume"].as_u64().unwrap();
        let local = zones["bn/start"]["sounds"].as_array().unwrap();
        assert!(local
            .iter()
            .any(|n| n["position"] == serde_json::json!(here) && n["volume"] == volume - 3));
        assert!(!local
            .iter()
            .any(|n| n["position"] == serde_json::json!(at) && n["volume"] == volume));
        initial.restore_snapshot(&saved, |_| unreachable!())?;
        assert_eq!(initial.player(), here);
        assert_eq!(initial.active_explosives(), w.active_explosives());
        assert_eq!(initial.sound_at(here), w.sound_at(here));
        assert_eq!(initial.remembered(reserved), None);
        assert_eq!(initial.combat_report(), w.combat_report());
        assert_eq!(initial.apply(Action::Wait), w.apply(Action::Wait));
        assert_eq!(initial.active_explosives(), w.active_explosives());
        assert_eq!(initial.sound_at(here), w.sound_at(here));
    }
    Ok(())
}

/// A fragmenting charge just west of zero must push the survivor east
/// along their own floor. An intact rock between the two stops both waves.
#[test]
fn scenario_edge_blast_checks_cover_and_flings_on_the_survivors_map() -> Result<()> {
    use crate::{AttackSource, BodyPart, Cell, DamageType, ExplosionStats, FieldKind};

    let (mut initial, maps) = blast_shelter(true)?;
    let mut w = initial.clone();
    w.apply(Action::Wait);
    let here = Point { x: 0, y: 60 };
    w.player = here;
    w.draw_native_neighbor(maps, West)?;
    let (id, center) = w.scenario_neighbor(West).context("western neighbor")?;
    assert_eq!(center, Point { x: LAST, ..here });
    let data = w.map.catalog();
    let tile = |name| Cell {
        terrain: data.terrain(name).unwrap(),
        furniture: None,
    };
    let beyond = center.neighbor(West).unwrap();
    let landing = here.neighbor(East).unwrap();
    for point in [center, beyond] {
        w.edit_floor(&id, point, tile("t_dirt"))?;
    }
    for point in [here, landing] {
        w.edit_floor("bn/start", point, tile("t_dirt"))?;
    }
    w.refresh_senses();
    // This bystander is two squares from the survivor. A rock hides the
    // victim from that side even when the reserved square offers a view.
    let slot = w
        .with_parked_area(&id, |west| west.spawn_tutorial_zombie(beyond))
        .unwrap()?;
    let blast = ExplosionStats {
        fragment_type: DamageType::Stab,
        fragment_damage: 3,
        fragment_range: 4,
        ..ExplosionStats::pressure(25, 9)
    };
    let mut blocked = w.clone();
    blocked.edit_floor(&id, center, tile("t_rock"))?;
    // Apply both blast rules to the identical rock and bystander.
    let mut simple = blocked.clone();
    simple.settlement = None;
    let victim = Combatant::Monster("mon_zombie".into());
    let bystander = |w: &World<'_>| {
        w.zones.parked[&id]
            .monsters
            .iter()
            .find(|m| m.spawn_index() == slot)
            .unwrap()
            .hp
    };
    for mut blocked in [blocked, simple] {
        blocked
            .with_edge_combat(&id, |west| west.fired_blast(beyond, blast, true))
            .unwrap();
        assert_eq!(blocked.player(), here);
        assert_eq!(blocked.field_at(here, FieldKind::Fire), 0);
        assert!(bystander(&blocked) < bystander(&w));
        assert!(blocked
            .combat_report()
            .into_iter()
            .flat_map(|report| &report.attacks)
            .all(|hit| hit.defender != Combatant::Player && hit.defender != victim));
    }

    let reserved = w.zones.parked[&id].player;
    w.with_edge_combat(&id, |west| west.fired_blast(center, blast, true))
        .unwrap();
    w.touch_parked_area(&id);
    assert_eq!(w.player(), landing);
    assert_eq!(w.zones.parked[&id].player, reserved);
    assert_ne!(w.field_at(here, FieldKind::Fire), 0);
    let attacks = &w.combat_report().unwrap().attacks;
    assert!(attacks
        .iter()
        .any(|hit| hit.source == AttackSource::Blast && hit.defender == victim));
    assert!(attacks.iter().any(|hit| {
        hit.defender == victim
            && hit
                .trajectory
                .as_ref()
                .is_some_and(|path| path.origin == beyond)
    }));
    let blast_hits = attacks
        .iter()
        .filter(|hit| hit.defender == Combatant::Player && hit.source == AttackSource::Blast)
        .collect::<Vec<_>>();
    assert_eq!(blast_hits.len(), BodyPart::MAIN.len() * 2);
    assert!(blast_hits[..BodyPart::MAIN.len()]
        .iter()
        .all(|hit| hit.damage[0].kind == DamageType::Stab));
    assert!(blast_hits[BodyPart::MAIN.len()..]
        .iter()
        .all(|hit| hit.damage[0].kind == DamageType::Bash));
    assert!(attacks
        .iter()
        .any(|hit| hit.trajectory.as_ref().is_some_and(|path| {
            hit.defender == Combatant::Player && path.origin == here && path.landing == landing
        })));
    let saved = w.snapshot()?;
    initial.redraw_native_areas(&saved, maps)?;
    initial.restore_snapshot(&saved, |_| unreachable!())?;
    assert_eq!(initial.player(), landing);
    assert_eq!(initial.combat_report(), w.combat_report());
    assert_eq!(
        initial.field_at(here, FieldKind::Fire),
        w.field_at(here, FieldKind::Fire)
    );
    Ok(())
}

/// A pet on the first square of the next area is no target either. It has to
/// change places over the border, also after a save, and an ally that cannot
/// move has to stop the step without a blow. Use the same border as above.
#[test]
fn a_friend_across_the_border_changes_places() -> Result<()> {
    let (mut initial, maps) = shelter(42)?;
    initial.enable_senses(Calendar::new(0, 12, 30)?)?;
    initial.enable_injuries()?;
    initial.enable_combat()?;
    initial.enable_monster_tactics()?;
    initial.enable_advanced_tactics()?;
    initial.enable_lifecycle(42)?;
    let mut w = initial.clone();
    w.apply(Action::Wait);
    w.player = Point { x: LAST, y: 60 };
    w.draw_native_neighbor(maps, East)?;
    w.travel_native_horizontal(East)?;
    let id = w.active_zone().to_owned();
    let at = [North, South]
        .into_iter()
        .filter_map(|dir| w.player.neighbor(dir))
        .find(|&p| {
            w.map.standing_cost(p).is_some()
                && w.zone_map("bn/start")
                    .unwrap()
                    .standing_cost(Point { x: LAST, y: p.y })
                    .is_some()
        })
        .context("two consecutive open rows")?;
    w.zombies.retain(|m| m.position != at);
    w.spawn_tutorial_zombie(at)?;
    // An animal charmed for an hour, as a save allows.
    let charmed = w.elapsed_moves + 3600 * 100;
    let dog = w.zombies.iter_mut().find(|m| m.position == at).unwrap();
    dog.timers.friendly_until = Some(charmed);
    w.travel_native_horizontal(West)?;
    w.player.y = at.y;
    w.invalidate_visibility();
    let here = w.player;
    w.zombies.retain(|m| m.position != here);
    assert!(!w.scenario_melee_target(East));
    assert_eq!(w.native_exit(East).map(|(p, _)| p), Some(here));

    // The same dog as an enemy is still a target, and one that BN calls
    // neutral is asked about first.
    let mut enemy = w.clone();
    let area = Arc::make_mut(enemy.zones.parked.get_mut(&id).unwrap());
    let dog = area.monsters.iter_mut().find(|m| m.position == at).unwrap();
    dog.timers.friendly_until = None;
    assert!(enemy.scenario_melee_target(East));
    let cow = enemy.map.catalog().monster_definition("mon_cow").unwrap();
    let mut neutral = enemy.clone();
    let area = Arc::make_mut(neutral.zones.parked.get_mut(&id).unwrap());
    let dog = area.monsters.iter_mut().find(|m| m.position == at).unwrap();
    dog.definition = Some(cow);
    dog.timers.state.mood = None;
    neutral.invalidate_visibility();
    for (game, asked) in [(&w, false), (&enemy, false), (&neutral, true)] {
        let edges = game.gaze().scenario_edges(maps);
        let mut warnings = edges
            .iter()
            .filter_map(|square| game.edge_step_warning(square));
        let neutral = warnings.any(|why| matches!(why, crate::StepWarning::Neutral));
        assert_eq!(neutral, asked, "{} squares", edges.len());
    }

    let mut stuck = w.clone();
    let area = Arc::make_mut(stuck.zones.parked.get_mut(&id).unwrap());
    let dog = area.monsters.iter_mut().find(|m| m.position == at).unwrap();
    let turret = stuck
        .map
        .catalog()
        .monster_definition("mon_turret")
        .unwrap();
    dog.definition = Some(turret);
    assert!(!stuck.scenario_melee_target(East));
    assert_ne!(stuck.native_exit(East).map(|(p, _)| p), Some(here));
    let before = stuck.elapsed_moves;
    assert_eq!(stuck.apply(Action::Step(East)), Outcome::Blocked);
    assert_eq!((stuck.elapsed_moves, stuck.player()), (before, here));
    let why = |w: &World<'_>| w.edge_friend_in_the_way(East).map(|(_, fixed)| fixed);
    assert_eq!(
        (why(&w), why(&enemy), why(&stuck)),
        (None, None, Some(true))
    );

    let home = w.active_zone().to_owned();
    w.take_news();
    w.travel_native_horizontal(East)?;
    assert_eq!((w.player(), w.active_zone()), (at, id.as_str()));
    assert!(w.zombies.iter().all(|m| m.position != at));
    let told = w.take_news();
    assert!(told
        .iter()
        .any(|n| matches!(n, crate::WorldNews::Friend(_))));
    // Open a save made right after the crossing and one a turn later.
    for wait in [false, true] {
        if wait {
            w.apply(Action::Wait);
        }
        let saved = w.snapshot()?;
        let mut after = initial.clone();
        after.redraw_native_areas(&saved, maps)?;
        after.restore_snapshot(&saved, |_| unreachable!())?;
        for game in [&w, &after] {
            let parked = &game.zones.parked[&home].monsters;
            let mut all = game.zombies.iter().chain(parked);
            let dog = all.find(|m| game.befriended(m)).context("the dog")?;
            assert_eq!((dog.kind.id(), dog.hp), ("mon_zombie", dog.stats.hp));
            assert!(wait || dog.position == here);
        }
    }
    Ok(())
}

/// What: cross-border reach strikes hit zombies at distance 2-3 (straight and
/// diagonal) across a scenario seam, preserve the target's spawn slot and
/// corpse on the parked map across snapshot reload, and stay gated before
/// `COMBAT_EDGE_REACH`.
/// Why: BN treats scenario seams as seamless space for reach weapons; CRT
/// previously clamped the reach cursor to the active map.
/// How: draw an eastern neighbor, wield a pike at the border, check
/// `signed_line` parity, gate refusal on 0.256.0, straight & diagonal kills,
/// reload, and barrier stops on both sides of the seam.
#[test]
fn scenario_edge_reach_strikes_across_border_and_respects_gate_and_barriers() -> Result<()> {
    // 1. signed_line matches Point::line_to across all octants.
    let origin = Point { x: 20, y: 20 };
    for dy in -4i16..=4 {
        for dx in -4i16..=4 {
            let to = Point {
                x: (20 + dx) as u16,
                y: (20 + dy) as u16,
            };
            let expected: Vec<[i32; 2]> = origin
                .line_to(to)
                .map(|p| [i32::from(p.x), i32::from(p.y)])
                .collect();
            let got: Vec<[i32; 2]> = crate::world::combat::signed_line(
                [i32::from(origin.x), i32::from(origin.y)],
                [i32::from(to.x), i32::from(to.y)],
            )
            .collect();
            assert_eq!(got, expected, "dx={dx} dy={dy}");
        }
    }

    let (mut initial, maps) = shelter(42)?;
    let noon = Calendar::new(15, 12, 30)?;
    initial.enable_injuries()?;
    initial.enable_combat()?;
    initial.enable_ranged()?;
    initial.enable_settlement(noon)?;
    initial.enable_senses(noon)?;
    initial.enable_lifecycle(42)?;
    let pike = initial.map.catalog().item_kind("pike").unwrap();
    let pike_id = initial.give_starting_item(pike)?;
    initial.wield_starting_item(pike_id)?;
    let mut w = initial.clone();
    w.apply(Action::Wait);
    let shelter_pos = w.player();
    w.player = Point { x: LAST, y: 60 };
    let local_slot = w.spawn_tutorial_zombie(shelter_pos)?;
    w.draw_native_neighbor(maps, East)?;
    w.travel_native_horizontal(East)?;
    let east_id = w.active_zone().to_owned();
    // Pick an open target row and clear a 3-tile corridor across the seam.
    let target_y = 60u16;
    let far_east = Point { x: 2, y: target_y };
    let mid_east = Point { x: 1, y: target_y };
    let edge_east = Point { x: 0, y: target_y };
    for p in [
        edge_east,
        mid_east,
        far_east,
        Point {
            x: 1,
            y: target_y - 1,
        },
    ] {
        w.lay_terrain(p, "t_dirt")?;
    }
    let far_slot = w.spawn_tutorial_zombie(far_east)?;
    let diag_target = Point {
        x: 1,
        y: target_y - 1,
    };
    let diag_slot = w.spawn_tutorial_zombie(diag_target)?;
    w.travel_native_horizontal(West)?;
    for x in [LAST - 1, LAST] {
        w.lay_terrain(Point { x, y: target_y }, "t_dirt")?;
        w.lay_terrain(Point { x, y: target_y - 1 }, "t_dirt")?;
    }
    w.player = Point {
        x: LAST,
        y: target_y,
    };
    let here = w.player;
    assert_eq!(w.reach(), 3);

    // Pre-gate refusal (0.255.0).
    let mut legacy = w.clone();
    legacy.wave = Wave::of_release("0.255.0");
    assert_eq!(legacy.reach_neighbor_at([3, 0]), None);
    let before = legacy.elapsed_moves;
    assert_eq!(
        legacy.apply(Action::ReachOffset {
            offset: [3, 0],
            resident: None,
        }),
        Outcome::OutOfRange
    );
    assert_eq!(legacy.elapsed_moves, before);

    // Clear sight & target listing at offset [3, 0] and [2, -1].
    assert_eq!(
        w.reach_neighbor_at([3, 0]),
        Some((east_id.clone(), far_east))
    );
    assert!(w.weapon_reaches_offset([3, 0]));
    assert!(w.weapon_reaches_offset([2, -1]));
    let listed = w.edge_reach_targets();
    assert!(listed.iter().any(|&(off, _)| off == [3, 0]), "{listed:?}");
    assert!(listed.iter().any(|&(off, _)| off == [2, -1]), "{listed:?}");

    // Kill the diagonal zombie at [2, -1] (distance 2) across the border.
    {
        let area = Arc::make_mut(w.zones.parked.get_mut(&east_id).unwrap());
        area.monsters
            .iter_mut()
            .find(|m| m.spawn_index() == diag_slot)
            .unwrap()
            .hp = 1;
    }
    let mut diag_killed = false;
    for _ in 0..32 {
        let out = w.apply(Action::ReachOffset {
            offset: [2, -1],
            resident: None,
        });
        assert_eq!(w.player(), here);
        assert_eq!(w.active_zone(), "bn/start");
        if out == Outcome::Killed {
            diag_killed = true;
            break;
        }
        assert!(matches!(out, Outcome::Missed | Outcome::Hit), "{out:?}");
    }
    assert!(diag_killed);
    assert!(w.monster_index(local_slot).is_some());

    // Source-side wall stops the blow before crossing the border.
    let mut src_wall = w.clone();
    src_wall.player = Point {
        x: LAST - 1,
        y: target_y,
    };
    src_wall.lay_terrain(
        Point {
            x: LAST,
            y: target_y,
        },
        "t_brick_wall",
    )?;
    assert!(matches!(
        src_wall.reach_line_offset([3, 0]).stop,
        Some(crate::ShotStop::Obstacle(p)) if p == Point { x: LAST, y: target_y }
    ));
    let before = src_wall.elapsed_moves;
    assert_eq!(
        src_wall.apply(Action::ReachOffset {
            offset: [3, 0],
            resident: None,
        }),
        Outcome::StruckBarrier
    );
    assert!(src_wall.elapsed_moves > before);

    // Target-side wall stops the blow inside the east neighbor.
    let mut dst_wall = w.clone();
    dst_wall
        .with_parked_area(&east_id, |ew| ew.lay_terrain(mid_east, "t_brick_wall"))
        .unwrap()?;
    let before = dst_wall.elapsed_moves;
    assert_eq!(
        dst_wall.apply(Action::ReachOffset {
            offset: [3, 0],
            resident: None,
        }),
        Outcome::StruckBarrier
    );
    assert!(dst_wall.elapsed_moves > before);
    // far_slot must be unharmed behind the target-side wall.
    assert!(dst_wall.zones.parked[&east_id]
        .monsters
        .iter()
        .any(|m| m.spawn_index() == far_slot && m.hp > 0));

    // Kill the straight zombie at [3, 0], save, reload, and verify corpse slot on east neighbor.
    {
        let area = Arc::make_mut(w.zones.parked.get_mut(&east_id).unwrap());
        area.monsters
            .iter_mut()
            .find(|m| m.spawn_index() == far_slot)
            .unwrap()
            .hp = 1;
    }
    let mut far_killed = false;
    for _ in 0..32 {
        let out = w.apply(Action::ReachOffset {
            offset: [3, 0],
            resident: None,
        });
        assert_eq!(w.player(), here);
        if out == Outcome::Killed {
            far_killed = true;
            break;
        }
        assert!(matches!(out, Outcome::Missed | Outcome::Hit), "{out:?}");
    }
    assert!(far_killed);
    let saved = w.snapshot()?;
    let mut after = initial;
    after.redraw_native_areas(&saved, maps)?;
    after.restore_snapshot(&saved, |_| unreachable!())?;
    assert!(after.monster_index(local_slot).is_some());
    after.travel_native_horizontal(East)?;
    assert_eq!(after.active_zone(), east_id);
    assert!(after
        .corpses()
        .any(|c| c.slot == far_slot && c.position == far_east));
    assert!(after
        .corpses()
        .any(|c| c.slot == diag_slot && c.position == diag_target));
    Ok(())
}

/// What: a peaceful resident across a scenario border requires explicit
/// confirmation, turns hostile after the blow, and computes reach distance
/// from the survivor rather than the parked reentry square.
/// Why: BN prompts before attacking a peaceful NPC and evaluates reach combat
/// against the true cross-border distance.
/// How: spawn a peaceful broker at offset `[2, 0]` in the east neighbor,
/// verify refusal without `resident: Some(id)`, then strike with consent.
#[test]
fn scenario_edge_reach_peaceful_resident_requires_consent_and_angers() -> Result<()> {
    let (mut initial, maps) = shelter(42)?;
    let noon = Calendar::new(15, 12, 30)?;
    initial.enable_injuries()?;
    initial.enable_combat()?;
    initial.enable_ranged()?;
    initial.enable_settlement(noon)?;
    initial.enable_senses(noon)?;
    let community = initial.map.catalog().community_catalog()?;
    initial.enable_community(community)?;
    let pike = initial.map.catalog().item_kind("pike").unwrap();
    let pike_id = initial.give_starting_item(pike)?;
    initial.wield_starting_item(pike_id)?;
    let mut w = initial;
    w.apply(Action::Wait);
    w.player = Point { x: LAST, y: 60 };
    w.draw_native_neighbor(maps, East)?;
    w.travel_native_horizontal(East)?;
    let east_id = w.active_zone().to_owned();
    let target = Point { x: 1, y: 60 };
    w.lay_terrain(Point { x: 0, y: 60 }, "t_dirt")?;
    w.lay_terrain(target, "t_dirt")?;
    let npc_id = w.spawn_npc("NPC_homeless_broker", target)?;
    w.travel_native_horizontal(West)?;
    w.lay_terrain(Point { x: LAST, y: 60 }, "t_dirt")?;
    w.player = Point { x: LAST, y: 60 };

    assert_eq!(w.non_enemy_target_offset([2, 0]), Some(npc_id));
    let before = w.elapsed_moves;
    assert_eq!(
        w.apply(Action::ReachOffset {
            offset: [2, 0],
            resident: None,
        }),
        Outcome::Blocked
    );
    assert_eq!(w.elapsed_moves, before);
    assert!(!w.npc(npc_id).unwrap().hostile);
    let out = w.apply(Action::ReachOffset {
        offset: [2, 0],
        resident: Some(npc_id),
    });
    assert_ne!(out, Outcome::Blocked);
    assert_ne!(out, Outcome::OutOfRange);
    assert!(w.npc(npc_id).unwrap().hostile);
    assert_eq!(w.active_zone(), "bn/start");
    assert_eq!(w.npc(npc_id).unwrap().zone, east_id);
    Ok(())
}

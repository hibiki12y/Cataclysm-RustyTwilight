//! Replay the deaths measured in tests/rusty_twilight/detonation_test.cpp
//! on open ground, behind cover and next to other exploding monsters.
use super::*;
use crate::{
    random::Random, Action, AttackSource, BodyPart, Calendar, Combatant, Direction, ExplosionStats,
    FieldKind, Survivor,
};

/// Center of the clearing. The survivor stands out of reach of any blast.
pub(super) const CENTER: Point = Point { x: 11, y: 11 };
const SIDE: u16 = 23;

/// A square relative to the center.
pub(super) fn at(dx: i16, dy: i16) -> Point {
    Point {
        x: CENTER.x.checked_add_signed(dx).unwrap(),
        y: CENTER.y.checked_add_signed(dy).unwrap(),
    }
}

pub(super) struct Arena<'t> {
    pub player: Point,
    /// Terrain and furniture that differ from bare dirt.
    pub tiles: &'t [(Point, &'t str, Option<&'t str>)],
    pub blasts: bool,
    /// Without this rule a field only hurts, and never ignites or slows.
    pub hazards: bool,
    pub seed: u64,
}

impl Default for Arena<'_> {
    fn default() -> Self {
        Self {
            player: Point { x: 1, y: 1 },
            tiles: &[],
            blasts: true,
            hazards: true,
            seed: 5,
        }
    }
}

impl Arena<'_> {
    /// Enable the rules in the order of a new campaign.
    pub fn world(&self) -> World<'static> {
        let data = checkout();
        let cells = (0..SIDE)
            .flat_map(|y| (0..SIDE).map(move |x| Point { x, y }))
            .map(|p| {
                let (terrain, furniture) = self
                    .tiles
                    .iter()
                    .find(|(q, _, _)| *q == p)
                    .map_or(("t_dirt", None), |&(_, t, f)| (t, f));
                Cell {
                    terrain: data.terrain(terrain).unwrap(),
                    furniture: furniture.map(|id| data.furniture(id).unwrap()),
                }
            })
            .collect();
        let mut w = World::new(Map::from_cells(data, SIDE, SIDE, cells), self.player).unwrap();
        let noon = Calendar::new(0, 12, 30).unwrap();
        w.seed_combat(42);
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_settlement(noon).unwrap();
        w.enable_environment(noon, 7).unwrap();
        w.enable_thermoregulation().unwrap();
        if self.hazards {
            w.enable_hazard_fields().unwrap();
        }
        w.enable_lifecycle(self.seed).unwrap();
        w.enable_death_effects().unwrap();
        w.enable_death_spawns().unwrap();
        if self.blasts {
            w.enable_death_blasts().unwrap();
        }
        w.enable_senses(noon).unwrap();
        w
    }

    pub fn with(&self, actors: &[(&str, Point)]) -> World<'static> {
        let mut w = self.world();
        for &(id, p) in actors {
            w.spawn_monster(p, id).unwrap();
        }
        w
    }
}

pub(super) fn total(w: &World, kind: FieldKind) -> u16 {
    (0..SIDE)
        .flat_map(|y| (0..SIDE).map(move |x| Point { x, y }))
        .map(|p| u16::from(w.field_at(p, kind)))
        .sum()
}

/// Health of the monster on a square, or None after it died.
fn hp(w: &World, p: Point) -> Option<u16> {
    w.monsters().iter().find(|m| m.position == p).map(|m| m.hp)
}

fn state(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// The exploding monsters of the capture, the damage at one to four
/// squares and the volume of the blast.
const SOURCES: [(&str, [u16; 4], u8); 4] = [
    ("mon_hazmatbot", [30, 15, 15, 0], 120),
    ("mon_spawn_raptor_unstable", [10, 5, 0, 0], 100),
    ("mon_uafv_xm246e1", [50, 25, 25, 0], 140),
    ("mon_turret_searchlight", [20, 10, 0, 0], 110),
];

/// Repeat the native capture: one row of unarmored zombies and a fifth one
/// behind a wall. Only the tank breaks the wall and reaches it. The volume
/// is min(damage + 90, 191), and the result must survive a reload.
#[test]
fn pressure_follows_the_size_distance_and_cover_of_the_capture() {
    let shelter = at(0, -2);
    for (id, damage, volume) in SOURCES {
        let setup = || {
            Arena {
                tiles: &[(at(0, -1), "t_wall", None)],
                ..Arena::default()
            }
            .with(&[
                (id, CENTER),
                ("mon_zombie", at(1, 0)),
                ("mon_zombie", at(2, 0)),
                ("mon_zombie", at(3, 0)),
                ("mon_zombie", at(4, 0)),
                ("mon_zombie", shelter),
            ])
        };
        let mut w = setup();
        assert!(w.kill_monster(0));
        for (d, loss) in (1..=4).zip(damage) {
            assert_eq!(hp(&w, at(d, 0)), Some(80 - loss), "{id} at {d}");
        }
        let breach = id == "mon_uafv_xm246e1";
        assert_eq!(hp(&w, shelter), Some(if breach { 55 } else { 80 }));
        assert_eq!(
            w.map().at(at(0, -1)).unwrap().terrain.id,
            if breach {
                "t_rock_floor_no_roof"
            } else {
                "t_wall"
            },
            "{id}"
        );
        assert!(w.field_at(CENTER, FieldKind::Smoke) > 0);
        assert_eq!((w.kills(), w.corpses().count()), (1, 0), "{id}");
        let sounds = state(&w)["senses"]["zones"]["valley"]["sounds"].clone();
        assert_eq!(sounds.as_array().unwrap().last().unwrap()["volume"], volume);
        resume(setup(), &w);
    }
}

/// A blast hits every main body part of the survivor once: 50 to 100% of
/// the pressure on the torso and head, 75 to 125% on the limbs. The report
/// must name the monster that exploded.
#[test]
fn an_adjacent_survivor_is_hit_on_every_part_by_the_dead_monster() {
    let setup = || {
        Arena {
            player: at(-1, 0),
            ..Arena::default()
        }
        .with(&[("mon_hazmatbot", CENTER)])
    };
    let mut w = setup();
    assert!(w.kill_monster(0));
    for part in BodyPart::MAIN {
        let row = w.injuries().unwrap().part(part);
        let range = if part.is_vital() { 15..=30 } else { 22..=37 };
        assert!(range.contains(&(row.max_hp - row.hp)), "{part:?}");
    }
    let attacks = &w.combat_report().unwrap().attacks;
    assert_eq!(attacks.len(), BodyPart::MAIN.len());
    assert!(attacks.iter().all(|a| a.source == AttackSource::Blast
        && a.attacker == Combatant::Monster("mon_hazmatbot".into())
        && a.defender == Combatant::Player));
    resume(setup(), &w);
}

/// A copy in which this strike kills. Only the combat rolls differ, so no
/// time passes and nobody else has moved before the blow lands.
fn first_kill(
    start: &World<'static>,
    strike: impl Fn(&mut World<'static>) -> Outcome,
) -> World<'static> {
    (1..100)
        .find_map(|n| {
            let mut w = start.clone();
            w.combat_state().rolls = Random(n);
            (strike(&mut w) == Outcome::Killed).then_some(w)
        })
        .expect("no roll kills the target")
}

/// The survivor strikes an unstable raptor with four HP left in each body
/// part, and its blast kills the attacker. The second raptor still explodes in
/// its turn and hurts the zombie beyond it. The dead survivor must load again
/// unchanged and cannot act any more.
#[test]
fn a_survivor_killed_by_a_death_blast_can_be_loaded() {
    let id = "mon_spawn_raptor_unstable";
    let setup = || {
        Arena {
            player: at(-1, 0),
            ..Arena::default()
        }
        .with(&[(id, CENTER), (id, at(2, 0)), ("mon_zombie", at(4, 0))])
    };
    let mut w = setup();
    w.hurt_all(80);
    w.zombies[0].hp = 1;
    w.zombies[1].hp = 1;
    let w = first_kill(&w, |w| w.apply(Action::Step(Direction::East)));
    assert_eq!((w.hp(), w.kills()), (0, 1));
    assert_eq!(w.monsters().len(), 1);
    assert_eq!(hp(&w, at(4, 0)), Some(75));
    let mut w = resume(setup(), &w);
    let before = w.elapsed_moves();
    assert_eq!(w.apply(Action::Wait), Outcome::Blocked);
    assert_eq!((w.hp(), w.elapsed_moves()), (0, before));
}

/// A spinning strike hits the raptor first and both armored zombies after it.
/// If the raptor's blast kills the survivor, the other two strikes must not
/// happen. A survivor who lives through the blast finishes all three.
#[test]
fn a_fatal_blast_ends_a_spinning_strike() {
    let spin = checkout().technique("SPIN").unwrap();
    for (wounds, strikes) in [(0, 3), (80, 1)] {
        let mut w = Arena {
            player: at(-1, 0),
            ..Arena::default()
        }
        .with(&[
            ("mon_spawn_raptor_unstable", CENTER),
            ("mon_zombie_armored", at(-1, -1)),
            ("mon_zombie_armored", at(-1, 1)),
        ]);
        w.hurt_all(wounds);
        w.zombies[0].hp = 1;
        let w = first_kill(&w, |w| {
            w.strike_with_technique(0, Some(spin), 0, Some(&mut 0), false, None)
        });
        assert_eq!(w.hp() == 0, wounds > 0);
        let attacks = &w.combat_report().unwrap().attacks;
        let by_hand = attacks.iter().filter(|a| a.attacker == Combatant::Player);
        assert_eq!(by_hand.count(), strikes, "{wounds}");
    }
}

/// Pull the trigger of a machine gun once, for four rounds, at a raptor on the
/// next square. If the raptor's blast kills the shooter, the gun must keep the
/// rounds it has not fired. With the same rolls, a healthy shooter fires all.
#[test]
fn a_fatal_blast_stops_the_rest_of_a_burst() {
    let mut start = Arena {
        player: at(-1, 0),
        ..Arena::default()
    }
    .with(&[("mon_spawn_raptor_unstable", CENTER)]);
    start.zombies[0].hp = 1;
    start.enable_ranged().unwrap();
    start.prepare_gun_mods().unwrap();
    start.prepare_advanced_gun_mods().unwrap();
    start.prepare_burst_fire().unwrap();
    let give = |w: &mut World, id| {
        let kind = checkout().item_kind(id).unwrap();
        w.give_starting_item(kind).unwrap()
    };
    let gun = give(&mut start, "m249");
    start.wield_starting_item(gun).unwrap();
    give(&mut start, "belt223");
    give(&mut start, "223");
    start.reload().unwrap();
    let loaded = start.wielded_ranged().unwrap().rounds;
    let shoot = |wounds, n| {
        let mut w = start.clone();
        w.hurt_all(wounds);
        w.ranged.as_mut().unwrap().rolls = Random(n);
        assert_eq!(w.apply(Action::Shoot(CENTER)), Outcome::Fired);
        let burst = w.ranged_report().unwrap().burst.clone().unwrap();
        assert_eq!(burst.requested, 4);
        let left = w.wielded_ranged().unwrap().rounds;
        assert_eq!(left, loaded - burst.fired);
        (w, burst.fired)
    };
    let (n, w) = (1..100)
        .find_map(|n| {
            let (w, fired) = shoot(80, n);
            (fired == 1).then_some((n, w))
        })
        .expect("the first round never ended the burst");
    assert!(w.hp() == 0 && w.monsters().is_empty());
    let (w, fired) = shoot(0, n);
    assert!(w.hp() > 0 && w.monsters().is_empty());
    assert_eq!(fired, 4);
}

/// BN penetrates 0.4 points of armor, which truncation turns into the full
/// integer value: int(30 - 10.6) is 19 for the soldier. The older rules
/// counted only 40% of the armor and must keep doing so on replay.
#[test]
fn whole_armor_stops_pressure_only_under_the_new_rules() {
    let actors = [
        ("mon_hazmatbot", CENTER),
        ("mon_zombie_soldier", at(1, 0)),
        ("mon_zombie_kevlar_1", at(-1, 0)),
        ("mon_zombie_soldier", at(2, 0)),
    ];
    let lost = |w: &World| -> Vec<_> {
        actors[1..]
            .iter()
            .map(|&(id, p)| checkout().monster_definition(id).unwrap().hp - hp(w, p).unwrap())
            .collect()
    };
    let mut w = Arena::default().with(&actors);
    assert!(w.kill_monster(0));
    assert_eq!(lost(&w), [19, 6, 4]);
    resume(Arena::default().with(&actors), &w);
    for (blasts, expected) in [(true, [19, 6, 4]), (false, [25, 20, 10])] {
        let arena = Arena {
            blasts,
            ..Arena::default()
        };
        let mut w = arena.with(&actors);
        w.zombies.remove(0);
        w.blast_with_rider(CENTER, ExplosionStats::pressure(30, 3), 0, None);
        assert_eq!(lost(&w), expected);
    }
}

/// Each raptor stands two squares from the next one, so the first death can
/// only reach the last raptor through the second. Every death is recorded
/// once, only the first belongs to the survivor, and a dead source is never
/// a target of its own wave.
#[test]
fn chained_blasts_credit_each_death_once() {
    let id = "mon_spawn_raptor_unstable";
    let row = [(id, CENTER), (id, at(2, 0)), (id, at(4, 0))];
    let witness = ("mon_zombie", at(6, 0));
    let setup = || {
        let mut w = Arena::default().with(&[row[0], row[1], row[2], witness]);
        for m in &mut w.zombies[1..3] {
            m.hp = 1;
        }
        w
    };
    let mut w = setup();
    assert_eq!(w.finish_strike(0, u32::MAX), Outcome::Killed);
    assert_eq!(w.monsters().len(), 1);
    assert_eq!(hp(&w, witness.1), Some(75));
    assert_eq!(w.monsters()[0].spawn_index, 3);
    assert_eq!(w.kills(), 1);
    let attacks = &w.combat_report().unwrap().attacks;
    assert_eq!(attacks.len(), 3);
    assert!(attacks
        .iter()
        .all(|a| a.attacker == Combatant::Monster(id.into())));
    let fates = &state(&w)["lifecycle"]["zones"]["valley"]["changed"];
    for (slot, losses) in [("0", Value::Null), ("1", json!(1)), ("2", json!(1))] {
        assert_eq!(fates[slot]["dead"], true);
        assert_eq!(fates[slot]["mount_losses"], losses, "slot {slot}");
    }
    resume(setup(), &w);
}

/// The worm dies in the wave of the raptor and splits. Its young appear on
/// tiles the wave has yet to visit and must stay unhurt.
#[test]
fn a_death_wave_spares_the_young_it_releases() {
    let setup = || {
        let mut w = Arena::default().with(&[
            ("mon_spawn_raptor_unstable", CENTER),
            ("mon_worm", at(1, 0)),
        ]);
        w.zombies[1].hp = 1;
        w
    };
    let mut w = setup();
    assert!(w.kill_monster(0));
    assert_eq!(w.monsters().len(), 2);
    assert!(w
        .monsters()
        .iter()
        .all(|m| m.kind.id() == "mon_halfworm" && m.hp == m.max_hp()));
    resume(setup(), &w);
}

/// Without room for the loot the death does not happen, so there may be no
/// blast, smoke, noise or broken wall either. The retry matches a first try.
#[test]
fn blocked_loot_cancels_the_blast() {
    let setup = || {
        let mut w = Arena {
            tiles: &[(at(0, -1), "t_wall", None)],
            ..Arena::default()
        }
        .with(&[("mon_uafv_xm246e1", CENTER), ("mon_zombie", at(1, 0))]);
        w.zombies[0].loot = vec![(checkout().item_kind("rock").unwrap(), 1)];
        w
    };
    let mut w = setup();
    let mut first = w.clone();
    let available = std::mem::replace(&mut w.items.last_id, u64::MAX);
    let before = state(&w);
    assert!(!w.kill_monster(0));
    assert_eq!(state(&w), before);
    w.items.last_id = available;
    assert!(w.kill_monster(0) && first.kill_monster(0));
    assert_eq!(state(&w), state(&first));
    assert_eq!(hp(&w, at(1, 0)), Some(30));
}

/// The searchlight aims with processors in its inventory, and BN deletes
/// every processor on its square when it dies. Other loot and a processor
/// on the next square stay. Older campaigns keep dropping them.
#[test]
fn a_searchlight_takes_its_processors_with_it() {
    for blasts in [true, false] {
        let arena = Arena {
            blasts,
            ..Arena::default()
        };
        let kind = |id| checkout().item_kind(id).unwrap();
        let mut w = arena.with(&[("mon_turret_searchlight", CENTER)]);
        w.zombies[0].loot = vec![(kind("processor"), 3), (kind("rock"), 2)];
        w.place_item_by_id(CENTER, "processor", 1).unwrap();
        w.place_item_by_id(at(1, 0), "processor", 1).unwrap();
        assert!(w.kill_monster(0));
        let left = |p, id| -> u32 {
            objects(&w, id)
                .iter()
                .filter(|it| it.position == Some(p))
                .map(|it| u32::from(it.count))
                .sum()
        };
        assert_eq!(left(CENTER, "processor"), if blasts { 0 } else { 4 });
        assert_eq!(left(at(1, 0), "processor"), 1);
        assert_eq!(left(CENTER, "rock"), 2);
    }
}

/// The six shipped monsters with these death functions, so that a data
/// change cannot silently remove one. The tank also has BROKEN and must
/// leave its wreck and its loose shells beside the blast.
#[test]
fn every_shipped_burst_is_resolved_from_the_data() {
    use crate::catalog::DeathBurst::{Fireball, Gasoline, Pressure};
    let found: std::collections::BTreeMap<_, _> = checkout()
        .monster_definitions()
        .filter_map(|def| Some((def.id.as_str(), def.death_burst()?)))
        .collect();
    let pressure = |damage, radius| Pressure(ExplosionStats::pressure(damage, radius));
    assert_eq!(
        found,
        [
            ("mon_gas_zombie", Gasoline),
            ("mon_hazmatbot", pressure(30, 3)),
            ("mon_spawn_raptor_unstable", pressure(10, 2)),
            ("mon_turret_searchlight", pressure(20, 2)),
            ("mon_uafv_xm246e1", pressure(50, 3)),
            ("mon_zombie_flamer", Fireball),
        ]
        .into()
    );
    let mut w = Arena::default().with(&[("mon_uafv_xm246e1", CENTER)]);
    assert!(w.kill_monster(0));
    item(&w, "broken_uafv_xm246e1");
    assert_eq!(w.loose_rounds(item(&w, "120mm_usable_heat")), Some(25));
}

/// A campaign from v0.205 has no `blast_rules`. The exploding monsters keep
/// their bodies and hurt nobody, and neither kind of save can be loaded
/// under the other rules. The rules can only be chosen before play starts.
#[test]
fn older_campaigns_keep_bodies_and_get_no_blast() {
    for (id, _, _) in SOURCES {
        let old = Arena {
            blasts: false,
            ..Arena::default()
        };
        let actors = [(id, CENTER), ("mon_zombie", at(1, 0))];
        let mut w = old.with(&actors);
        assert!(w.kill_monster(0));
        assert_eq!(hp(&w, at(1, 0)), Some(80));
        assert_eq!(total(&w, FieldKind::Smoke), 0);
        let wreck = id == "mon_uafv_xm246e1";
        assert_eq!(w.corpses().count(), usize::from(!wreck), "{id}");
        assert!(state(&w)["lifecycle"].get("blast_rules").is_none());
        resume(old.with(&actors), &w);
        let new = Arena::default().with(&actors);
        for (snapshot, mut world) in [
            (w.snapshot().unwrap(), new.clone()),
            (new.snapshot().unwrap(), old.with(&actors)),
        ] {
            let err = world
                .restore_snapshot(&snapshot, |_| unreachable!())
                .unwrap_err();
            assert_eq!(
                err.root_cause().to_string(),
                "monster lifecycle rules changed"
            );
        }
        // A forged marker does not turn the old body into a legal one.
        let mut forged = state(&w);
        forged["lifecycle"]["blast_rules"] = state(&new)["lifecycle"]["blast_rules"].clone();
        let forged = serde_json::from_value(forged).unwrap();
        let result = new.clone().restore_snapshot(&forged, |_| unreachable!());
        assert_eq!(result.is_err(), !wreck, "{id}: {result:?}");
    }
    let mut changed = state(&Arena::default().world());
    changed["lifecycle"]["blast_rules"] = json!(0);
    let changed = serde_json::from_value(changed).unwrap();
    assert!(Arena::default()
        .world()
        .restore_snapshot(&changed, |_| unreachable!())
        .is_err());
    let mut late = Arena {
        blasts: false,
        ..Arena::default()
    }
    .world();
    late.advance_time(100).unwrap();
    assert!(late.enable_death_blasts().is_err());
    assert!(Arena::default().world().enable_death_blasts().is_err());
    assert!(yard(checkout(), "mon_zombie", true)
        .enable_death_blasts()
        .is_err());
}

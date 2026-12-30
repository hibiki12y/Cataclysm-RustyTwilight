//! BN `mattack::boomer_glow`: the bile of a huge boomer blinds for longer
//! than that of an ordinary one and leaves goo that glows.
use super::{
    effects::CombatCondition,
    named::{always, declared, AttackText, Handles, NamedAttack, Performed, Plan, Turn},
    World,
};
use crate::{
    world::{combat::Target, death::seeps_through, gates},
    BodyPart, FieldKind,
};

const RANGE: u16 = 3;
/// Strength of the bile against what covers the eyes.
const STRENGTH: u16 = 5;

pub(super) const BOOMER_GLOW: NamedAttack = NamedAttack {
    handles: Handles::Id("BOOMER_GLOW"),
    wave: gates::COMBAT_GLOWING_BILE,
    name: AttackText::new("담즙", "bile"),
    accepts: always,
    cooldown: declared,
    prepare,
    perform,
    switches_off: false,
    memory: None,
};

fn prepare(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let from = world.zombies[world.monster_index(turn.slot)?].position;
    let foe = turn.foe?;
    let square = world.target_square(foe)?;
    (world.environment.is_some()
        && world.combat_effects_enabled()
        && world.distance_to(from, square) <= RANGE
        && world.sees(from, square))
    .then_some(Plan {
        cost: 250,
        target: Some(foe),
        square: Some(square),
    })
}

fn perform(world: &mut World<'_>, turn: &Turn<'_>, plan: &Plan) -> Performed {
    let (Some(index), Some(foe), Some(square)) =
        (world.monster_index(turn.slot), plan.target, plan.square)
    else {
        return Performed::No;
    };
    let said = Performed::Saying(AttackText::new(
        "%s(이)가 담즙을 뱉어냈다!",
        "The %s spews bile!",
    ));
    let mut last = world.zombies[index].position;
    for p in last.line_to(square) {
        // The wall of a turned vehicle takes the bile instead of the square.
        if let Some(walls) = world.vehicle_corner(last, p) {
            let wall = walls[world.combat_state().rolls.below(2) as usize];
            world.place_field_area(FieldKind::Bile, vec![(wall, 3)]);
            return said;
        }
        let solid = world.map.standing_cost(p).is_none() || world.vehicle_obstacle(p);
        world.place_field_area(FieldKind::Bile, vec![(p, if solid { 3 } else { 1 })]);
        if solid {
            return said;
        }
        last = p;
    }
    let dodge = match foe {
        Target::Player if world.uncanny_evade(turn.now) => return said,
        Target::Player => {
            let buffs = world.martial_bonuses(world.weapon(), turn.now);
            world.survivor_avoidance(turn.now, &buffs)
        }
        Target::Resident(id) => world.resident_agility(id, turn.now),
        // Neither the bile nor the goo does anything to a monster in BN.
        _ => return said,
    };
    let mut rolls = world.combat_state().rolls;
    let landed = lands(dodge, &mut rolls);
    let sealing = |part| match foe {
        Target::Resident(id) => world.resident_sealing(id, part),
        _ => world.sealing(part),
    };
    let stuck = [
        (
            CombatCondition::Blinded,
            landed && seeps_through(STRENGTH, sealing(BodyPart::Eyes), &mut rolls),
        ),
        (
            CombatCondition::Glowing,
            landed && world.goo_sticks(sealing, &mut rolls),
        ),
    ];
    world.combat_state().rolls = rolls;
    for (kind, _) in stuck.into_iter().filter(|&(_, stuck)| stuck) {
        match foe {
            Target::Resident(id) => world.soil_resident(id, kind),
            _ => world.inflict(kind, turn.now, kind.burst_seconds()),
        }
    }
    // BN calls on_dodge for the bile that lands.
    if landed && foe == Target::Player {
        world.dodge_bile(index, turn.now);
    }
    said
}

/// `rng( 0, 10 ) > dodge || one_in( dodge )`.
fn lands(dodge: f32, rolls: &mut crate::random::Random) -> bool {
    rolls.below(11) as f32 > dodge || dodge < 2.0 || rolls.below(dodge as u64) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        world::{
            combat::line_of_fire::tests::{at, field, load, save},
            rules::Wave,
        },
        Point,
    };

    const HOME: Point = Point { x: 13, y: 10 };
    const BROKER: &str = "NPC_homeless_broker";

    fn spray(w: &mut World<'_>, foe: Target) -> Option<Performed> {
        let def = w.monster_definition(w.zombies[0].kind).unwrap();
        let attack = &def.tactics.declared["BOOMER_GLOW"];
        let turn = Turn {
            slot: w.zombies[0].slot(),
            now: w.elapsed_moves,
            foe: Some(foe),
            attack,
        };
        let plan = prepare(w, &turn)?;
        assert_eq!(plan.cost, 250);
        Some(perform(w, &turn, &plan))
    }

    /// What: a huge boomer blinds and marks the survivor or a resident three
    /// squares away, and the bile stains the way.
    /// Why: its attack had no rule, while its death already did all of this.
    /// How: 40 seeds for each target give every result, and the save opens.
    #[test]
    fn a_huge_boomer_sprays_glowing_bile() {
        let play = |seed, resident: bool| {
            let start = || {
                let mut w = field(Some(Wave::CURRENT), HOME, seed);
                w.spawn_monster(at(16, 10), "mon_boomer_huge").unwrap();
                w
            };
            let mut w = start();
            let id = w.spawn_npc(BROKER, at(16, 13)).unwrap();
            let foe = if resident {
                Target::Resident(id)
            } else {
                Target::Player
            };
            assert!(matches!(spray(&mut w, foe), Some(Performed::Saying(_))));
            let way = if resident { at(16, 12) } else { at(14, 10) };
            assert_eq!(w.field_at(way, FieldKind::Bile), 1);
            let seen = [CombatCondition::Blinded, CombatCondition::Glowing].map(|kind| {
                if resident {
                    w.resident_conditions(id).contains_key(&kind)
                } else {
                    w.combat_conditions().contains_key(&kind)
                }
            });
            let saved = save(&w);
            assert_eq!(save(&load(start(), &saved).unwrap()), saved);
            seen
        };
        for resident in [false, true] {
            let seen: Vec<_> = (0..40).map(|seed| play(seed, resident)).collect();
            for i in [0, 1] {
                assert!(seen.iter().any(|s| s[i]), "{resident} {i}");
            }
            // The broker is too slow to dodge.
            assert!(resident || seen.iter().any(|s| !s[0]));
        }
    }

    /// What: the bile goes three squares far and stops at a wall.
    /// Why: BN asks for the range and then stains the wall.
    /// How: aim from four squares, and in line with a wall that rises between.
    #[test]
    fn the_bile_has_a_range_and_stops_at_a_wall() {
        let mut w = field(Some(Wave::CURRENT), HOME, 1);
        w.spawn_monster(at(17, 10), "mon_boomer_huge").unwrap();
        assert_eq!(spray(&mut w, Target::Player), None);
        w.zombies[0].position = at(16, 10);
        assert!(spray(&mut w, Target::Player).is_some());

        let mut w = field(Some(Wave::CURRENT), HOME, 1);
        w.enable_settlement(crate::Calendar::new(15, 12, 30).unwrap())
            .unwrap();
        w.spawn_monster(at(16, 10), "mon_boomer_huge").unwrap();
        w.lay_terrain(at(14, 10), "t_window").unwrap();
        assert!(spray(&mut w, Target::Player).is_some());
        assert_eq!(w.field_at(at(14, 10), FieldKind::Bile), 3);
        assert_eq!(w.field_at(HOME, FieldKind::Bile), 0);
        assert!(w.combat_conditions().is_empty());
    }

    /// What: a game of an older release does not get the attack.
    /// Why: its replays must give the same result.
    /// How: ask the registry in both games.
    #[test]
    fn older_games_have_no_spray() {
        let known = |release: Option<&str>| {
            let wave = release.map_or(Wave::CURRENT, |r| Wave::of_release(r).unwrap());
            let mut w = field(Some(wave), HOME, 1);
            w.spawn_monster(at(16, 10), "mon_boomer_huge").unwrap();
            let before = w.elapsed_moves;
            for _ in 0..30 {
                w.apply(crate::Action::Wait);
                if w.combat_conditions()
                    .contains_key(&CombatCondition::Glowing)
                {
                    return true;
                }
            }
            assert!(w.elapsed_moves > before);
            false
        };
        assert!(known(None));
        assert!(!known(Some("0.211.0")));
    }
}

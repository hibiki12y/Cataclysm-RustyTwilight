//! Monster spells whose whole effect chain is written out here: creatures that
//! are called for a while, the beam of a mi-go slaver, the darkness of a
//! lepidopterid and the pulse of a signal tree. As in BN, none takes moves.

use super::{
    distance,
    named::{declared, AttackText, Handles, NamedAttack, Performed, Plan, Turn},
    robots::trace_line,
    spellcasting::{call_sites, roll_count},
    swarm::ZONE_MONSTER_CAP,
    World,
};
use crate::{
    catalog::{AttackDeclaration, FieldKind, MonsterSpell},
    world::{ailments::Dose, combat::Target, gates, magic::phantom},
    Catalog, Point, SpawnKind, Spell,
};

/// Creatures that leave when their time is over.
pub(super) const CALL: NamedAttack = NamedAttack {
    handles: Handles::Actor("spell"),
    wave: gates::COMBAT_TIMED_SUMMONS,
    name: AttackText::new("소환", "Summoning"),
    accepts: |data, _, attack| {
        cast_of(data, attack).is_some_and(|(spell, _)| {
            phantom(spell).is_some_and(|id| data.spawn_enabled(SpawnKind::Monster, id))
                && call_line(&spell.id).is_some()
        })
    },
    cooldown: declared,
    prepare: prepare_call,
    perform: perform_call,
    switches_off: false,
    memory: None,
};

/// Attacks on the survivor with more than one effect.
pub(super) const CAST: NamedAttack = NamedAttack {
    handles: Handles::Actor("spell"),
    wave: gates::COMBAT_MONSTER_SPELLS,
    name: AttackText::new("주문", "Spell"),
    accepts: |data, _, attack| {
        cast_of(data, attack).is_some_and(|(spell, _)| {
            script(&spell.id).is_some_and(|s| s.extras.iter().all(|id| data.spell(id).is_some()))
        })
    },
    cooldown: declared,
    prepare: prepare_cast,
    perform: perform_cast,
    switches_off: false,
    memory: None,
};

fn cast_of<'a>(data: &'a Catalog, attack: &AttackDeclaration) -> Option<(&'a Spell, MonsterSpell)> {
    let cast = MonsterSpell::read(attack).ok()?;
    Some((data.spell(&cast.spell_id)?, cast))
}

/// BN `monster_message` of the spells that call creatures for a while.
fn call_line(spell: &str) -> Option<AttackText> {
    let (ko, en) = match spell {
        "zombie_supply_sergeant_summoning" => (
            "행보관 좀비가 격노에 차 으르렁거리자, 망자 부대가 운집합니다!",
            "The zombie sergeant gargles with rage, and spectral troops begin to gather around!",
        ),
        "zombie_foreman_summoning" => (
            "감독관 좀비가 쩌렁쩌렁하게 소리치며 삿대질하자, 망령 노동자들이 몰려듭니다!",
            "The zombie foreman shouts and points, and spectral workers begin to gather around!",
        ),
        "spell_kraken_boss_summon" => (
            "크라켄의 촉수가 물 밖으로 솟아나옵니다!",
            "The kraken's tentacles rise out of the water!",
        ),
        "anomaly_clone" => (
            "주변에 PE-025-X의 복제본이 현현합니다!",
            "Copies of PE-025-X manifest around it!",
        ),
        _ => return None,
    };
    Some(AttackText::new(ko, en))
}

fn prepare_call(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let foe = turn.foe?;
    let (_, cast) = cast_of(world.map.catalog(), turn.attack)?;
    let square = if cast.hit_self {
        world.zombies[world.monster_index(turn.slot)?].position
    } else {
        world.target_square(foe)?
    };
    // BN checks neither range nor sight for a summoning.
    (world.living_monsters() < ZONE_MONSTER_CAP).then_some(Plan {
        cost: 0,
        target: Some(foe),
        square: Some(square),
    })
}

/// BN `spell_effect::summon`: each creature takes a random free square and
/// rolls its own time.
fn perform_call(world: &mut World<'_>, turn: &Turn<'_>, plan: &Plan) -> Performed {
    let data = world.map.catalog();
    let Some((spell, cast)) = cast_of(data, turn.attack) else {
        return Performed::No;
    };
    let (Some(center), Some(index)) = (plan.square, world.monster_index(turn.slot)) else {
        return Performed::No;
    };
    let caller = world.zombies[index].kind.id().to_owned();
    let Some(def) = phantom(spell).and_then(|id| data.monster_definition(id)) else {
        return Performed::No;
    };
    let mut sites = call_sites(world, center, spell.radius(cast.level), def);
    for _ in 0..roll_count(world, spell, cast.level) {
        if sites.is_empty() || world.living_monsters() >= ZONE_MONSTER_CAP {
            break;
        }
        let rolls = &mut world.combat_state().rolls;
        let p = sites.swap_remove(rolls.below(sites.len() as u64) as usize);
        let seconds = roll_seconds(world, spell, cast.level);
        world.call_phantom(p, &caller, spell, cast.level, seconds);
    }
    match call_line(&spell.id) {
        Some(line) if world.sees(world.player, center) => Performed::Saying(line),
        _ => Performed::Yes,
    }
}

/// BN `spell::duration_turns`.
fn roll_seconds(world: &mut World<'_>, spell: &Spell, level: u8) -> u64 {
    let (lo, hi) = spell.duration_span(level);
    let more = if hi > lo {
        world.combat_state().rolls.below(hi - lo + 1)
    } else {
        0
    };
    (lo + more) / 100
}

/// One spell of [`CAST`]: its line in BN, the spells that BN casts after it
/// and what it does.
struct Script {
    /// `%s` stands for the attacker.
    line: AttackText,
    extras: &'static [&'static str],
    play: fn(&mut World<'_>, &Turn<'_>, &Spell, u8),
}

fn script(spell: &str) -> Option<Script> {
    Some(match spell {
        "mi-go_slaver_beam" => Script {
            line: AttackText::new(
                "%s(이)가 당신에게 미고 노예상 광선(을)를 시전합니다!",
                "The %s casts mi-go slaver beam at you!",
            ),
            extras: &[BEAM_PAIN, BEAM_STAMINA],
            play: slaver_beam,
        },
        "spell_mothman_ninja_vanish" => Script {
            line: AttackText::new(
                "%s에게서 기어오는 어둠이 뻗어나옵니다!",
                "Creeping darkness radiates from the %s!",
            ),
            extras: &[VANISH_JUMP],
            play: vanish,
        },
        "signal_tree_emission" => Script {
            line: AttackText::new(
                "신호목의 잔가지가 깜빡거리며 눈부신 맥동을 내뿜습니다!",
                "The signal tree's branches flicker and let off a dazzling pulse!",
            ),
            extras: &[PULSE_HEALING],
            play: signal_pulse,
        },
        _ => return None,
    })
}

const BEAM_PAIN: &str = "pain_damage_mi-go_slaver_beam";
const BEAM_STAMINA: &str = "stamina_damage_mi-go_slaver_beam";
const VANISH_JUMP: &str = "spell_mothman_ninja_vanish_teleport";
const PULSE_HEALING: &str = "signal_tree_emission_healing";

fn prepare_cast(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let (spell, cast) = cast_of(world.map.catalog(), turn.attack)?;
    let at = world.zombies[world.monster_index(turn.slot)?].position;
    let near = distance(at, world.player) <= spell.range(cast.level);
    (turn.foe == Some(Target::Player) && near && world.sees(at, world.player)).then_some(Plan {
        cost: 0,
        target: turn.foe,
        square: Some(world.player),
    })
}

fn perform_cast(world: &mut World<'_>, turn: &Turn<'_>, _: &Plan) -> Performed {
    let Some((spell, cast)) = cast_of(world.map.catalog(), turn.attack) else {
        return Performed::No;
    };
    let Some(script) = script(&spell.id) else {
        return Performed::No;
    };
    (script.play)(world, turn, spell, cast.level);
    Performed::Saying(script.line)
}

/// BN `add_effect_to_target` for the survivor.
fn afflict(world: &mut World<'_>, id: &str, seconds: u64, now: u64) {
    if !world.ailments_enabled() {
        return;
    }
    let dose = Dose {
        id,
        seconds: seconds as u32,
        ..Dose::default()
    };
    // An immune survivor or another effect can keep it away.
    let _ = world.dose_at(dose, now.min(world.elapsed_moves) / 100);
}

/// Daze, then BN's `recover_energy` with amounts below zero.
fn slaver_beam(world: &mut World<'_>, turn: &Turn<'_>, spell: &Spell, level: u8) {
    let seconds = roll_seconds(world, spell, level);
    afflict(world, "dazed", seconds, turn.now);
    let data = world.map.catalog();
    let loss = |id| {
        data.spell(id)
            .map_or(0, |s| s.power(level).0.unsigned_abs())
    };
    let numb = world.native_modifier_active_at("narcosis", world.elapsed_moves / 100);
    if !numb && !world.has_mutation("NOPAIN") {
        world.add_pain(loss(BEAM_PAIN) as u16);
    }
    if let Some(survivor) = world.survivor.as_mut() {
        survivor.stamina = survivor.stamina.saturating_sub(loss(BEAM_STAMINA));
    }
}

/// The squares of a blast around `center` that no wall hides.
fn blast(world: &World<'_>, center: Point, radius: u16) -> Vec<Point> {
    world
        .nearby_squares(center, radius)
        .filter(|&p| p == center || world.distance_to(center, p) <= radius && world.sees(center, p))
        .collect()
}

/// BN `spell::create_field` on each square.
fn cast_field(world: &mut World<'_>, spell: &Spell, level: u8, squares: &[Point]) {
    let row = spell.row();
    let Some(kind) = row["field_id"].as_str().and_then(FieldKind::from_id) else {
        return;
    };
    let chance = row["field_chance"].as_u64().unwrap_or(1).max(1);
    let intensity = row["min_field_intensity"].as_u64().unwrap_or(1) as u8;
    let mut cells = Vec::new();
    for &p in squares {
        if world.combat_state().rolls.below(chance) == 0 {
            let age = roll_seconds(world, spell, level) as i64;
            cells.push((p, intensity, -age));
        }
    }
    world.cast_fields(kind, &cells);
}

/// Darkness that blinds, and the caster is gone.
fn vanish(world: &mut World<'_>, turn: &Turn<'_>, spell: &Spell, level: u8) {
    let squares = blast(world, world.player, spell.radius(level));
    cast_field(world, spell, level, &squares);
    let seconds = roll_seconds(world, spell, level);
    afflict(world, "blind", seconds, turn.now);
    let Some(jump) = world.map.catalog().spell(VANISH_JUMP) else {
        return;
    };
    let Some(index) = world.monster_index(turn.slot) else {
        return;
    };
    let (near, extra) = (jump.range(level), jump.radius(level));
    let origin = world.zombies[index].position;
    let def = world.zombies[index].definition;
    // BN rolls an angle and a distance until the square is open. A creature
    // there keeps the caster where it is.
    let ring: Vec<Point> = world
        .nearby_squares(origin, near + extra)
        .filter(|&p| {
            let (dx, dy) = (p.x.abs_diff(origin.x), p.y.abs_diff(origin.y));
            let far = u64::from(dx).pow(2) + u64::from(dy).pow(2);
            let (min, max) = (u64::from(near), u64::from(near + extra) + 1);
            (min * min..max * max).contains(&far) && world.can_monster_stand(def, p)
        })
        .collect();
    if ring.is_empty() {
        return;
    }
    let p = ring[world.combat_state().rolls.below(ring.len() as u64) as usize];
    if world.free_square(p) {
        world.zombies[index].position = p;
        world.invalidate_visibility();
    }
}

/// A line of dazzling light that also heals the leeches near its end.
fn signal_pulse(world: &mut World<'_>, turn: &Turn<'_>, spell: &Spell, level: u8) {
    let Some(index) = world.monster_index(turn.slot) else {
        return;
    };
    let mut squares = Vec::new();
    for p in trace_line(world.zombies[index].position, world.player) {
        squares.push(p);
        if world.map.standing_cost(p).is_none() {
            break;
        }
    }
    cast_field(world, spell, level, &squares);
    let Some(healing) = world.map.catalog().spell(PULSE_HEALING) else {
        return;
    };
    let kinds = healing.row()["targeted_monster_ids"].as_array();
    let area = blast(world, world.player, healing.radius(level));
    let (most, least) = healing.power(level);
    let (least, most) = (least.unsigned_abs(), most.unsigned_abs());
    for i in 0..world.zombies.len() {
        let m = &world.zombies[i];
        let fits = kinds.is_some_and(|ids| ids.iter().any(|id| id == m.kind.id()));
        if !fits || m.hp == 0 || !area.contains(&m.position) {
            continue;
        }
        let rolls = &mut world.combat_state().rolls;
        let gain = least + rolls.below(u64::from(most.saturating_sub(least)) + 1) as u32;
        let m = &mut world.zombies[i];
        m.hp = m.hp.saturating_add(gain as _).min(m.max_hp());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        world::{magic::Summon, tactics::spellcasting::tests::data},
        Action, Calendar, MapSpec, Survivor, Wave,
    };
    use serde_json::{json, Value};

    const HERE: Point = Point { x: 4, y: 24 };

    /// A floor of 60 by 48 squares with the survivor at [`HERE`], one caster
    /// and a wall on each of `walls`.
    fn field(caster: &str, at: Point, walls: &[Point]) -> World<'static> {
        let mut rows = vec![vec![b'.'; 60]; 48];
        for w in walls {
            rows[usize::from(w.y)][usize::from(w.x)] = b'#';
        }
        let rows: Vec<_> = rows
            .into_iter()
            .map(|r| String::from_utf8(r).unwrap())
            .collect();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": rows, "fill_ter": "t_floor", "terrain": {"#": "t_wall"}
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        let noon = Calendar::new(0, 12, 30).unwrap();
        w.enable_senses(noon).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
        w.enable_environment(noon, 42).unwrap();
        w.enable_settlement(noon).unwrap();
        w.enable_lifecycle(42).unwrap();
        w.spawn_monster(at, caster).unwrap();
        w
    }

    /// Play the spell of the first monster through its rule.
    fn cast(w: &mut World<'_>) -> Option<Performed> {
        let slot = w.zombies[0].slot();
        let def = data().monster_definition(w.zombies[0].kind.id()).unwrap();
        let mut spells = def.tactics.declared.values();
        let attack = spells
            .find(|a| a.actor.as_deref() == Some("spell"))
            .unwrap();
        let rule = crate::world::tactics::named::rule(data(), def, attack).unwrap();
        let turn = Turn {
            slot,
            now: w.elapsed_moves,
            foe: Some(Target::Player),
            attack,
        };
        let plan = (rule.prepare)(w, &turn)?;
        assert_eq!(plan.cost, 0);
        Some((rule.perform)(w, &turn, &plan))
    }

    fn saved(w: &World<'_>) -> Value {
        serde_json::to_value(w.snapshot().unwrap()).unwrap()
    }

    /// The end of the first called creature in a save.
    fn until(save: &mut Value) -> Option<&mut Value> {
        if save.get("caller").is_some() {
            return save.get_mut("until");
        }
        match save {
            Value::Array(rows) => rows.iter_mut().find_map(until),
            Value::Object(rows) => rows.values_mut().find_map(until),
            _ => None,
        }
    }

    fn load(w: &mut World<'_>, save: Value) -> anyhow::Result<()> {
        let save = serde_json::from_value(save)?;
        w.restore_snapshot(&save, |_| anyhow::bail!("no other zones"))
    }

    /// What: a supply sergeant calls two to five soldiers that a save keeps
    /// and that are gone after 25 to 50 seconds. Why: in BN they are phantoms
    /// with a time of their own, and a save must neither lose them nor give
    /// them more time. How: call them beside a walled-in survivor, load the
    /// save, wait with both worlds, and try a save with a longer time.
    #[test]
    fn a_sergeant_calls_troops_for_less_than_a_minute() {
        let at = Point { x: 40, y: 24 };
        let ring: Vec<Point> = (3..=5)
            .flat_map(|x| (23..=25).map(move |y| Point { x, y }))
            .filter(|&p| p != HERE)
            .collect();
        let start = || field("mon_zombie_supply_sergeant", at, &ring);
        let mut w = start();
        assert_eq!(cast(&mut w), Some(Performed::Yes), "nobody saw it");
        let troops = w.zombies.len() - 1;
        assert!((2..=5).contains(&troops), "{troops}");
        for m in &w.zombies[1..] {
            assert_eq!(m.kind.id(), "mon_zombie_soldier_minion");
            assert!(distance(m.position, at) <= 2);
            assert!((2_500..=5_000).contains(&m.summon_until().unwrap()));
        }
        let mut copy = start();
        load(&mut copy, saved(&w)).unwrap();
        assert_eq!(saved(&copy), saved(&w));

        let mut long = saved(&w);
        *until(&mut long).unwrap() = json!(5_100);
        assert!(load(&mut start(), long).is_err());

        for world in [&mut w, &mut copy] {
            for _ in 0..24 {
                world.apply(Action::Wait);
            }
            assert_eq!(world.zombies.len(), troops + 1);
            for _ in 24..51 {
                world.apply(Action::Wait);
            }
            assert_eq!(world.zombies.len(), 1);
        }
        assert_eq!(saved(&copy), saved(&w));
    }

    /// What: saves from before the called creatures load without a change.
    /// Why: the caller is a new field of a record that refuses fields it does
    /// not know. How: read the record of a hologram as an older version wrote
    /// it, and a save of a sergeant that has called nobody yet and has no
    /// clock for the spell.
    #[test]
    fn older_saves_without_a_caller_still_load() {
        let old = json!({
            "friendly": true, "spell": "", "decoy": "north",
            "level": 0, "cast_at": 100, "until": 6100
        });
        let read: Summon = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(serde_json::to_value(&read).unwrap(), old);

        let start = || field("mon_zombie_supply_sergeant", Point { x: 40, y: 24 }, &[]);
        let save = saved(&start());
        assert!(!save.to_string().contains("caller"));
        let mut w = start();
        load(&mut w, save.clone()).unwrap();
        assert_eq!(saved(&w), save);
    }

    /// What: the beam of a slaver dazes, hurts and tires the survivor within
    /// 16 squares. Why: BN's beam does no damage, and its two follow-up spells
    /// do the rest at the level of the beam. How: cast at 17 squares and at 16.
    #[test]
    fn a_slaver_beam_dazes_and_tires() {
        let mut far = field("mon_mi_go_slaver", Point { x: 21, y: 24 }, &[]);
        assert_eq!(cast(&mut far), None);
        let mut w = field("mon_mi_go_slaver", Point { x: 20, y: 24 }, &[]);
        let (hp, pain) = (w.hp, w.injuries().unwrap().pain());
        let stamina = w.survivor.unwrap().stamina;
        assert!(matches!(cast(&mut w), Some(Performed::Saying(_))));
        assert_eq!(w.hp, hp);
        assert_eq!(w.injuries().unwrap().pain(), pain + 50);
        assert_eq!(w.survivor.unwrap().stamina, stamina - 2_000);
        let daze = w.native_modifiers().find(|e| e.id == "dazed").unwrap();
        assert_eq!(daze.remaining_moves, 700);
    }

    /// What: a lepidopterid beside the survivor blinds it, fills the place
    /// with shadow and is about 20 squares away. Why: BN casts the jump as a
    /// follow-up spell. How: cast once and look, then load the save.
    #[test]
    fn a_lepidopterid_leaves_darkness_behind() {
        let start = || field("mon_mothman", Point { x: 5, y: 24 }, &[]);
        let mut w = start();
        assert!(matches!(cast(&mut w), Some(Performed::Saying(_))));
        assert!(w.dazzled());
        assert_eq!(w.field_at(HERE, FieldKind::Shadow), 1);
        assert_eq!(w.field_at(Point { x: 10, y: 24 }, FieldKind::Shadow), 1);
        assert_eq!(w.field_at(Point { x: 11, y: 24 }, FieldKind::Shadow), 0);
        let gone = w.zombies[0].position;
        let (dx, dy) = (gone.x.abs_diff(5), gone.y.abs_diff(24));
        let far = u32::from(dx).pow(2) + u32::from(dy).pow(2);
        assert!((400..441).contains(&far), "{gone:?}");
        let mut copy = start();
        load(&mut copy, saved(&w)).unwrap();
        assert_eq!(saved(&copy), saved(&w));
    }

    /// What: a signal tree lights the line to the survivor and heals a leech
    /// blossom near its end, but not one far away. Why: BN heals at most four
    /// squares from the target, and only the two kinds that the spell names.
    /// How: hurt two blossoms and a zombie and cast once.
    #[test]
    fn a_signal_tree_dazzles_and_heals_blossoms() {
        let mut w = field("mon_leech_radio", Point { x: 24, y: 24 }, &[]);
        let near = Point { x: 6, y: 26 };
        w.spawn_monster(near, "mon_leech_blossom").unwrap();
        w.spawn_monster(Point { x: 24, y: 30 }, "mon_leech_blossom")
            .unwrap();
        w.spawn_monster(Point { x: 6, y: 22 }, "mon_zombie")
            .unwrap();
        for m in &mut w.zombies[1..] {
            m.hp = 30;
        }
        assert!(matches!(cast(&mut w), Some(Performed::Saying(_))));
        let hp: Vec<_> = w.zombies[1..].iter().map(|m| m.hp).collect();
        assert!((40..=50).contains(&hp[0]), "{hp:?}");
        assert_eq!(hp[1..], [30, 30]);
        let lit = (4..24)
            .filter(|&x| w.field_at(Point { x, y: 24 }, FieldKind::Dazzling) == 1)
            .count();
        assert!((4..=16).contains(&lit), "{lit}");
        assert_eq!(w.field_at(Point { x: 24, y: 24 }, FieldKind::Dazzling), 0);
    }
}

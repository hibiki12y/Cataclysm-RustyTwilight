//! Monster spells whose whole effect chain is written out here: creatures that
//! are called for a while, jumps, and beams, blasts and healing that act on
//! a target or the caster. As in BN, none takes moves.

use super::{
    distance,
    effects::CombatCondition,
    named::{declared, AttackText, Handles, NamedAttack, Performed, Plan, Turn},
    robots::trace_line,
    spellcasting::{brood, call_brood, call_sites, roll_count},
    swarm::ZONE_MONSTER_CAP,
    World,
};
use crate::{
    catalog::{AttackDeclaration, FieldKind, MonsterSpell},
    world::{
        ailments::Dose,
        combat::{Impact, Target},
        community::ResidentAil,
        conditions::MonsterCondition,
        death::KillCredit,
        gates,
        magic::phantom,
    },
    AttackReport, BodyPart, Catalog, Combatant, DamageType, DamageUnit, Point, SpawnKind, Spell,
};

/// Creatures that leave when their time is over, and jumps of the caster.
pub(super) const CALL: NamedAttack = NamedAttack {
    handles: Handles::Actor("spell"),
    wave: gates::COMBAT_TIMED_SUMMONS,
    name: AttackText::new("소환", "Summoning"),
    accepts: |data, _, attack| {
        cast_of(data, attack).is_some_and(|(spell, _)| {
            let extras = spell.row()["extra_effects"].as_array().map_or(0, Vec::len);
            let known = |s: &Spell| {
                jumps(s)
                    || phantom(s)
                        .or(brood(s))
                        .is_some_and(|id| data.spawn_enabled(SpawnKind::Monster, id))
            };
            call_line(&spell.id).is_some()
                && known(spell)
                && data.spell_extras(spell).filter(|s| known(s)).count() == extras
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

fn jumps(spell: &Spell) -> bool {
    spell.row()["effect"] == "teleport_random"
}

/// BN `monster_message` of the spells of [`CALL`].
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
        "spell_mutant_elfa" => (
            "엘프-A 돌연변이가 주변의 자연 속으로 사라지고, 빈 자리에 나무로부터 깨어난 분노한 수호자가 나타납니다!",
            "The elf-a mutant vanishes into the nature around it, and an angry protector appears from the woodwork!",
        ),
        "spell_mutant_medical" => (
            "돌연변이의 눈을 꿰뚫어본다는 느낌이 들고, 악몽 같은 환각이 나타납니다!",
            "You suddenly feel as if you're seeing through the mutant's eyes, and nightmarish figures appear!",
        ),
        "spell_mutant_medical_summon" => (
            "형상이 사라졌다가 다시 나타납니다!",
            "The figure vanishes and reappears!",
        ),
        "spell_shade_boss_summon" => (
            "형상이 느닷없이 사라지더니 분열합니다!",
            "The figure suddenly disappears and multiplies!",
        ),
        "spell_ghost_in_the_machine_blink" => (
            "%s(이)가 전기 구름으로 변합니다!",
            "The %s flickers into a cloud of static!",
        ),
        "summon_task_force" => (
            "복수의 그림자가 당신 주변에 나타나 당신을 돕습니다!",
            "Vengeful shades appear around you, coming to your aid!",
        ),
        _ => return None,
    };
    Some(AttackText::new(ko, en))
}

fn prepare_call(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let foe = turn.foe?;
    let (spell, cast) = cast_of(world.map.catalog(), turn.attack)?;
    let square = if cast.hit_self {
        world.zombies[world.monster_index(turn.slot)?].position
    } else {
        world.target_square(foe)?
    };
    // BN checks neither range nor sight for a summoning.
    (jumps(spell) || world.living_monsters() < ZONE_MONSTER_CAP).then_some(Plan {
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
    let seen = world.sees(world.player, center);
    for part in std::iter::once(spell).chain(data.spell_extras(spell)) {
        if jumps(part) {
            jump(world, turn.slot, part, cast.level);
        } else if brood(part).is_some() {
            call_brood(world, &caller, center, part, cast.level);
        } else {
            call_phantoms(world, &caller, center, part, cast.level);
        }
    }
    match call_line(&spell.id) {
        Some(line) if seen => Performed::Saying(line),
        _ => Performed::Yes,
    }
}

fn call_phantoms(world: &mut World<'_>, caller: &str, center: Point, spell: &Spell, level: u8) {
    let data = world.map.catalog();
    let Some(def) = phantom(spell).and_then(|id| data.monster_definition(id)) else {
        return;
    };
    let mut sites = call_sites(world, center, spell.radius(level), def);
    for _ in 0..roll_count(world, spell, level) {
        if sites.is_empty() || world.living_monsters() >= ZONE_MONSTER_CAP {
            break;
        }
        let rolls = &mut world.combat_state().rolls;
        let p = sites.swap_remove(rolls.below(sites.len() as u64) as usize);
        let seconds = roll_seconds(world, spell, level);
        world.call_phantom(p, caller, spell, level, seconds);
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
        "conjoiner_heal" => Script {
            line: AttackText::new(
                "주변의 좀비들이 기이할 정도로 빠르게 재생합니다.",
                "Nearby zombies regenerate abnormally quickly.",
            ),
            extras: &[],
            play: mend_allies,
        },
        "feral_pa_boss_time_dilation" => Script {
            line: AttackText::new(
                "이성을 잃은 중장갑 바이오닉 특수부대원이 시간 지연 바이오닉을 작동시켜 폭발적인 속도로 움직입니다!",
                "The feral activates its time dilation bionic, and suddenly moves with a burst of speed!",
            ),
            extras: &[],
            play: dilate_time,
        },
        "fpf_boss_shockwave" => Script {
            line: AttackText::new(
                "이성을 잃은 지휘관으로부터 위력적인 에너지 폭발이 뿜어져나옵니다!",
                "A powerful energy blast emanates from the feral!",
            ),
            extras: &[SHOCKWAVE_JUMP],
            play: shockwave,
        },
        "spell_mutant_alpha" => Script {
            line: AttackText::new(
                "돌연변이와 눈을 마주치자, 상대에게 홀딱 반해버릴 것만 같습니다...",
                "The mutant stares straight into your eyes, and you can't help but feel drawn towards it...",
            ),
            extras: &[],
            play: push,
        },
        "spell_mutant_elfa_decoy" => Script {
            line: AttackText::new(
                "\"왜 날 공격하는거야? 그저 자연과 함께 살고 싶을 뿐인데!\" 라며 당신의 머릿속에 울려퍼지는 천둥같은 목소리",
                "A booming voice echoes through your mind: \"Why do you attack me? I only wish to live in communion with nature!\"",
            ),
            extras: &[],
            play: push,
        },
        "spell_radiant_triffid_boss_blind" => Script {
            line: AttackText::new(
                "트리피드가 빛을 집어삼켜 눈부신 광선을 뿜어냅니다!",
                "The triffid seems to suck in the light and emits a blinding ray!",
            ),
            extras: &[SUNLIGHT_HEALING],
            play: blinding_sunlight,
        },
        "deafening_howl" => Script {
            line: AttackText::new(
                "뼛속까지 시리는 비명을 들었다!",
                "You heard a soul-chilling shriek!",
            ),
            extras: &[],
            play: |world, turn, _, _| world.noise(mark(world, turn), u8::MAX, turn.now),
        },
        "spell_ghost_in_the_machine_static_bolt" => Script {
            line: AttackText::new(
                "%s(이)가 당신을 향해 전기 화살을 쏘아냅니다!",
                "The %s fires a crackling bolt of static at you!",
            ),
            extras: &[],
            play: static_bolt,
        },
        _ => return None,
    })
}

const SHOCKWAVE_JUMP: &str = "fpf_boss_shockwave_teleport";
const SUNLIGHT_HEALING: &str = "spell_radiant_triffid_boss_heal";
const BEAM_PAIN: &str = "pain_damage_mi-go_slaver_beam";
const BEAM_STAMINA: &str = "stamina_damage_mi-go_slaver_beam";
const VANISH_JUMP: &str = "spell_mothman_ninja_vanish_teleport";
const PULSE_HEALING: &str = "signal_tree_emission_healing";

fn prepare_cast(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let (spell, cast) = cast_of(world.map.catalog(), turn.attack)?;
    let at = world.zombies[world.monster_index(turn.slot)?].position;
    if cast.hit_self {
        return turn.foe.map(|foe| Plan {
            cost: 0,
            target: Some(foe),
            square: Some(at),
        });
    }
    // BN asks for the range of attacks alone, not of pushes and noises.
    let aimed = spell.row()["effect"]
        .as_str()
        .is_some_and(|effect| effect.ends_with("_attack"));
    let foe = turn
        .foe
        .filter(|&foe| foe == Target::Player || at_everybody(world))?;
    let square = world.target_square(foe)?;
    let near = !aimed || distance(at, square) <= spell.range(cast.level);
    (near && world.sees(at, square)).then_some(Plan {
        cost: 0,
        target: Some(foe),
        square: Some(square),
    })
}

fn perform_cast(world: &mut World<'_>, turn: &Turn<'_>, plan: &Plan) -> Performed {
    let Some((spell, cast)) = cast_of(world.map.catalog(), turn.attack) else {
        return Performed::No;
    };
    let Some(script) = script(&spell.id) else {
        return Performed::No;
    };
    let Some(at) = plan.square else {
        return Performed::No;
    };
    let seen = world.sees(world.player, at);
    (script.play)(world, turn, spell, cast.level);
    if seen {
        Performed::Saying(script.line)
    } else {
        Performed::Yes
    }
}

/// Games before this rule cast at the survivor alone.
fn at_everybody(world: &World<'_>) -> bool {
    world.in_wave(gates::COMBAT_SPELL_TARGETS)
}

/// The square that the spell is cast at.
fn mark(world: &World<'_>, turn: &Turn<'_>) -> Point {
    turn.foe
        .filter(|_| at_everybody(world))
        .and_then(|foe| world.target_square(foe))
        .unwrap_or(world.player)
}

/// BN `Creature::attitude_to` between two monsters is friendly.
fn allied(world: &World<'_>, a: &crate::Monster<'_>, b: &crate::Monster<'_>) -> bool {
    let tame = |m: &crate::Monster<'_>| m.attitude(world.player) == crate::MonsterAttitude::Friend;
    let faction = |m: &crate::Monster<'_>| {
        let def = world.monster_definition(m.kind);
        def.map_or(String::new(), |d| d.default_faction.clone())
    };
    tame(a) == tame(b)
        && (tame(a)
            || world
                .map
                .catalog()
                .faction_relation(&faction(a), &faction(b))
                == crate::FactionRelation::Friendly)
}

/// Whom a spell with the target `hostile` strikes on these squares: everyone
/// but the caster and its friends. A tame caster also spares the residents
/// that do not fight the survivor.
fn victims(world: &World<'_>, turn: &Turn<'_>, area: &[Point]) -> Vec<Target> {
    if !at_everybody(world) {
        return vec![Target::Player];
    }
    let Some(caster) = world.monster_index(turn.slot).map(|i| &world.zombies[i]) else {
        return Vec::new();
    };
    let tame = caster.attitude(world.player) == crate::MonsterAttitude::Friend;
    let player = (!tame && area.contains(&world.player)).then_some(Target::Player);
    let people = world
        .npcs()
        .filter(|n| n.alive() && n.zone == world.active_zone() && area.contains(&n.position))
        .filter(|n| n.hostile || !tame)
        .map(|n| Target::Resident(n.id));
    let monsters = world
        .zombies
        .iter()
        .filter(|m| m.hp > 0 && area.contains(&m.position))
        .filter(|m| m.slot() != turn.slot && !allied(world, caster, m))
        .map(|m| Target::Monster(m.slot()));
    player.into_iter().chain(people).chain(monsters).collect()
}

/// Blindness of BN `add_effect_to_target`.
fn dim(world: &mut World<'_>, target: Target, seconds: u64, now: u64) {
    match target {
        Target::Player => afflict(world, "blind", seconds, now),
        Target::Resident(id) => {
            world.soil_resident_for(id, CombatCondition::Blinded, seconds);
        }
        Target::Monster(slot) => {
            // A game without the states of monsters has nothing to add.
            let _ = world.afflict_monster(slot, MonsterCondition::Blind, seconds as u32, 1);
        }
        Target::Vehicle { .. } => {}
    }
}

/// BN `add_effect_to_target` for the survivor.
pub(super) fn afflict(world: &mut World<'_>, id: &str, seconds: u64, now: u64) {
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
/// A daze does nothing to a monster, and it has no pain or stamina to lose.
fn slaver_beam(world: &mut World<'_>, turn: &Turn<'_>, spell: &Spell, level: u8) {
    let seconds = roll_seconds(world, spell, level);
    let data = world.map.catalog();
    let loss = |id| {
        data.spell(id)
            .map_or(0, |s| s.power(level).0.unsigned_abs())
    };
    match victims(world, turn, &[mark(world, turn)])[..] {
        [Target::Player] => afflict(world, "dazed", seconds, turn.now),
        [Target::Resident(id)] => {
            world.afflict_resident(id, ResidentAil::Dazed, seconds as u32);
            return world.feel_resident_pain(id, loss(BEAM_PAIN) as u16);
        }
        _ => return,
    }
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

/// Shadow around the target that blinds the enemies in it.
fn darken(world: &mut World<'_>, turn: &Turn<'_>, spell: &Spell, level: u8) {
    let squares = blast(world, mark(world, turn), spell.radius(level));
    cast_field(world, spell, level, &squares);
    for target in victims(world, turn, &squares) {
        let seconds = roll_seconds(world, spell, level);
        dim(world, target, seconds, turn.now);
    }
}

/// Darkness that blinds, and the caster is gone.
fn vanish(world: &mut World<'_>, turn: &Turn<'_>, spell: &Spell, level: u8) {
    darken(world, turn, spell, level);
    if let Some(away) = world.map.catalog().spell(VANISH_JUMP) {
        jump(world, turn.slot, away, level);
    }
}

/// BN `teleport_random` of the caster.
fn jump(world: &mut World<'_>, slot: usize, spell: &Spell, level: u8) {
    let Some(index) = world.monster_index(slot) else {
        return;
    };
    let (near, extra) = (spell.range(level), spell.radius(level));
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

/// A roll between the two powers of a healing spell.
fn mending(world: &mut World<'_>, spell: &Spell, level: u8) -> u32 {
    let (a, b) = spell.power(level);
    let (a, b) = (a.unsigned_abs(), b.unsigned_abs());
    let rolls = &mut world.combat_state().rolls;
    a.min(b) + rolls.below(u64::from(a.abs_diff(b)) + 1) as u32
}

fn heal(world: &mut World<'_>, turn: &Turn<'_>, index: usize, gain: u32) {
    let m = &mut world.zombies[index];
    m.hp = m.hp.saturating_add(gain as _).min(m.max_hp());
    let line = AttackText::new(
        "%s의 상처가 저절로 봉합됩니다!",
        "The %s's wounds are closing up!",
    );
    world.notice_about(turn, index, line);
}

/// Heal the caster's side near the target, but not the caster itself.
fn mend_allies(world: &mut World<'_>, turn: &Turn<'_>, spell: &Spell, level: u8) {
    let area = blast(world, mark(world, turn), spell.radius(level));
    let Some(index) = world.monster_index(turn.slot) else {
        return;
    };
    let allies: Vec<_> = (0..world.zombies.len())
        .filter(|&i| {
            let m = &world.zombies[i];
            i != index
                && m.hp > 0
                && area.contains(&m.position)
                && allied(world, &world.zombies[index], m)
        })
        .collect();
    for i in allies {
        let gain = mending(world, spell, level);
        heal(world, turn, i, gain);
    }
}

/// BN `mod_moves` on the caster.
fn dilate_time(world: &mut World<'_>, turn: &Turn<'_>, spell: &Spell, level: u8) {
    if let Some(index) = world.monster_index(turn.slot) {
        world.zombies[index].credit += u64::from(spell.power(level).0.unsigned_abs());
    }
}

/// Fire and a stun around the caster, which is gone afterwards.
fn shockwave(world: &mut World<'_>, turn: &Turn<'_>, spell: &Spell, level: u8) {
    let Some(index) = world.monster_index(turn.slot) else {
        return;
    };
    let caster = world.zombies[index].kind.id().to_owned();
    let area = blast(world, world.zombies[index].position, spell.radius(level));
    let struck = victims(world, turn, &area)
        .into_iter()
        .filter(|&target| target != Target::Player || area.contains(&world.player));
    for target in struck.collect::<Vec<_>>() {
        let amount = roll_count(world, spell, level) as u16;
        let unit = DamageUnit {
            kind: DamageType::Heat,
            amount,
            penetration: 0,
        };
        let by = Combatant::Monster(caster.clone());
        match target {
            Target::Player => world.monster_spell_hit_player(&caster, spell, unit),
            Target::Resident(id) => {
                let mut report = AttackReport::landed(by, Combatant::Resident(id));
                report.part = Some(BodyPart::Torso);
                world.hit_resident(id, report, Impact::ordinary(&[unit]));
            }
            Target::Monster(slot) => {
                let Some(i) = world.monster_index(slot) else {
                    continue;
                };
                let report = AttackReport::landed(by, world.combatant(target));
                world.resolve_creature_damage(i, report, Impact::ordinary(&[unit]));
            }
            Target::Vehicle { .. } => {}
        }
        let seconds = roll_seconds(world, spell, level);
        let seconds = u16::try_from(seconds).unwrap_or(u16::MAX);
        match target {
            Target::Player => world.inflict_if_active(CombatCondition::Dazed, turn.now, seconds),
            Target::Resident(id) => {
                world.afflict_resident(id, ResidentAil::Stunned, seconds.into());
            }
            Target::Monster(slot) => {
                if let Some(i) = world.monster_index(slot) {
                    let until = turn.now + u64::from(seconds) * 100;
                    let m = &mut world.zombies[i];
                    m.timers.stunned_until = m.stunned_until().max(until);
                }
            }
            Target::Vehicle { .. } => {}
        }
    }
    if let Some(away) = world.map.catalog().spell(SHOCKWAVE_JUMP) {
        jump(world, turn.slot, away, level);
    }
}

/// BN `directed_push`: away from the caster, or towards it below zero. A wall
/// on the way hurts by the distance that is left.
fn push(world: &mut World<'_>, turn: &Turn<'_>, spell: &Spell, level: u8) {
    let Some(index) = world.monster_index(turn.slot) else {
        return;
    };
    let (from, here) = (world.zombies[index].position, mark(world, turn));
    let (dx, dy) = (
        i32::from(here.x) - i32::from(from.x),
        i32::from(here.y) - i32::from(from.y),
    );
    let gap = dx.abs().max(dy.abs());
    if gap == 0 {
        return;
    }
    let power = spell.power(level).0;
    let steps = if power < 0 {
        power.abs().min(gap)
    } else {
        power
    };
    // Rounded to the nearest square.
    let along = |start: u16, d: i32, k: i32| {
        let part = (2 * d * k * power.signum() + gap).div_euclid(2 * gap);
        u16::try_from(i32::from(start) + part).ok()
    };
    let way: Vec<_> = (1..=steps)
        .map_while(|k| {
            Some(Point {
                x: along(here.x, dx, k)?,
                y: along(here.y, dy, k)?,
            })
        })
        .collect();
    match victims(world, turn, &[here])[..] {
        [Target::Player] => {
            let (left, wall) = world.drag_survivor(&way);
            if wall {
                world.hurt_all(4 * left as i32);
            }
        }
        [target] => drag_other(world, target, &way),
        _ => {}
    }
}

/// [`push`] for a monster or a resident, who stop at the first square that
/// they cannot stand on. A wall hurts a monster by ten and each main part of
/// a person by four for every square that is left.
fn drag_other(world: &mut World<'_>, target: Target, way: &[Point]) {
    let Some(from) = world.target_square(target) else {
        return;
    };
    if world.vehicle_at(from).is_some() {
        return;
    }
    let def = match target {
        Target::Monster(slot) => world
            .monster_index(slot)
            .and_then(|i| world.zombies[i].definition),
        _ => None,
    };
    let free = |p: Point| world.can_monster_stand(def, p) && world.free_square(p);
    let moved = way.iter().take_while(|&&p| free(p)).count();
    let left = way.len() - moved;
    let to = moved.checked_sub(1).map_or(from, |last| way[last]);
    let wall = way
        .get(moved)
        .is_some_and(|&p| world.map.standing_cost(p).is_none());
    match target {
        Target::Monster(slot) => {
            let Some(i) = world.monster_index(slot) else {
                return;
            };
            world.zombies[i].position = to;
            if to != from {
                world.enter_monster_web(i);
            }
            world.invalidate_visibility();
            if let Some(i) = world.monster_index(slot).filter(|_| wall) {
                let mut blasts = Default::default();
                world.strike_as(i, 10 * left as u32, KillCredit::Other, &mut blasts);
                blasts.resolve(world);
            }
        }
        Target::Resident(id) => {
            if to != from {
                world.npc_mut(id).position = to;
                world.enter_resident_web(id);
            }
            for part in BodyPart::MAIN.into_iter().filter(|_| wall) {
                world.hurt_part(id, part, 4 * left as u16);
            }
        }
        Target::Player | Target::Vehicle { .. } => {}
    }
}

/// Shadow and blindness for the target, and light for the caster.
fn blinding_sunlight(world: &mut World<'_>, turn: &Turn<'_>, spell: &Spell, level: u8) {
    darken(world, turn, spell, level);
    let light = world.map.catalog().spell(SUNLIGHT_HEALING);
    if let (Some(light), Some(index)) = (light, world.monster_index(turn.slot)) {
        let gain = mending(world, light, level);
        heal(world, turn, index, gain);
    }
}

/// A cloud of static at the target, or before a wall on the way.
fn static_bolt(world: &mut World<'_>, turn: &Turn<'_>, spell: &Spell, level: u8) {
    let Some(index) = world.monster_index(turn.slot) else {
        return;
    };
    let start = world.zombies[index].position;
    let way = trace_line(start, mark(world, turn));
    let open = way
        .into_iter()
        .take_while(|&p| world.map.standing_cost(p).is_some());
    let end = open.last().unwrap_or(start);
    let squares = blast(world, end, spell.radius(level));
    cast_field(world, spell, level, &squares);
}

/// A line of dazzling light that also heals the leeches near its end.
fn signal_pulse(world: &mut World<'_>, turn: &Turn<'_>, spell: &Spell, level: u8) {
    let Some(index) = world.monster_index(turn.slot) else {
        return;
    };
    let mut squares = Vec::new();
    for p in trace_line(world.zombies[index].position, mark(world, turn)) {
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
    let area = blast(world, mark(world, turn), healing.radius(level));
    for i in 0..world.zombies.len() {
        let m = &world.zombies[i];
        let fits = kinds.is_some_and(|ids| ids.iter().any(|id| id == m.kind.id()));
        if !fits || m.hp == 0 || !area.contains(&m.position) {
            continue;
        }
        let gain = mending(world, healing, level);
        heal(world, turn, i, gain);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::{
        world::{magic::Summon, tactics::spellcasting::tests::data},
        Action, Calendar, MapSpec, Survivor, Wave,
    };
    use serde_json::{json, Value};

    const HERE: Point = Point { x: 4, y: 24 };

    /// A street of 60 by 48 squares with the survivor at [`HERE`], one caster
    /// and a wall on each of `walls`.
    pub(in crate::world::tactics) fn field(
        caster: &str,
        at: Point,
        walls: &[Point],
    ) -> World<'static> {
        field_of(Wave::CURRENT, caster, at, walls)
    }

    fn field_of(wave: Wave, caster: &str, at: Point, walls: &[Point]) -> World<'static> {
        let mut rows = vec![vec![b'.'; 60]; 48];
        for w in walls {
            rows[usize::from(w.y)][usize::from(w.x)] = b'#';
        }
        let rows: Vec<_> = rows
            .into_iter()
            .map(|r| String::from_utf8(r).unwrap())
            .collect();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": rows, "fill_ter": "t_pavement", "terrain": {"#": "t_wall"}
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_wave(wave).unwrap();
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
        cast_at(w, Target::Player)
    }

    fn cast_at(w: &mut World<'_>, foe: Target) -> Option<Performed> {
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
            foe: Some(foe),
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
        w.enable_ranged().unwrap();
        w.enable_monster_tactics().unwrap();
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
        let told: Vec<_> = w.attack_notices().collect();
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].subject, "mon_leech_blossom");
        assert!(told[0].line.unwrap().ko.contains("봉합됩니다"));
        assert_eq!(hp[1..], [30, 30]);
        let lit = (4..24)
            .filter(|&x| w.field_at(Point { x, y: 24 }, FieldKind::Dazzling) == 1)
            .count();
        assert!((4..=16).contains(&lit), "{lit}");
        assert_eq!(w.field_at(Point { x: 24, y: 24 }, FieldKind::Dazzling), 0);
    }

    /// The street of a wave with a caster, a peaceful resident at `person`
    /// and a zombie at `beast`.
    fn crowd(wave: Wave, caster: &str, at: Point, person: Point, beast: Point) -> World<'static> {
        let mut w = field_of(wave, caster, at, &[]);
        let people = crate::community::CommunityCatalog::from_json(
            &json!([
                {"type":"faction","id":"camp","name":"camp","likes_u":1,"respects_u":1},
                {"type":"npc_class","id":"bystander","name":"bystander","job_description":"test"},
                {"type":"npc","id":"bystander","name_suffix":"bystander","class":"bystander",
                 "faction":"camp"},
            ])
            .to_string(),
        )
        .unwrap();
        w.enable_community(&people).unwrap();
        w.spawn_npc("bystander", person).unwrap();
        w.spawn_monster(beast, "mon_zombie").unwrap();
        w
    }

    /// What: the aimed spells strike the resident or the monster that the
    /// caster fights, and leave the survivor far from it alone. Why: BN casts
    /// at the target of the monster, whoever it is, and CRT knew the survivor
    /// alone. How: cast the beam, the darkness and both pushes at a resident
    /// and the darkness and a push at a zombie, look at them and open the
    /// save. A game of an older release does not cast at them at all.
    #[test]
    fn aimed_spells_strike_residents_and_monsters() {
        let (at, person) = (Point { x: 30, y: 10 }, Point { x: 25, y: 10 });
        let beast = Point { x: 35, y: 10 };
        let play = |caster: &str, resident: bool| {
            let start = || crowd(Wave::CURRENT, caster, at, person, beast);
            let mut w = start();
            let foe = if resident {
                Target::Resident(w.npcs().next().unwrap().id)
            } else {
                Target::Monster(w.zombies[1].slot())
            };
            let hp = w.hp;
            assert!(cast_at(&mut w, foe).is_some(), "{caster}");
            assert_eq!((w.player, w.hp), (HERE, hp), "{caster}");
            assert_eq!(w.native_modifiers().count(), 0, "{caster}");
            let save = saved(&w);
            let mut copy = start();
            load(&mut copy, save.clone()).unwrap_or_else(|err| panic!("{caster}: {err:#}"));
            assert_eq!(saved(&copy), save, "{caster}");
            w
        };
        let id = |w: &World<'_>| w.npcs().next().unwrap().id;
        let place = |w: &World<'_>| w.npcs().next().unwrap().position;

        let w = play("mon_mi_go_slaver", true);
        assert!(w.resident_ails(id(&w)).contains_key(&ResidentAil::Dazed));
        let w = play("mon_mutant_alpha", true);
        assert_eq!(place(&w), Point { x: 29, y: 10 });
        let w = play("mon_mutant_elfa_decoy", true);
        assert_eq!(place(&w), Point { x: 20, y: 10 });
        let w = play("mon_mutant_elfa_decoy", false);
        assert_eq!(w.zombies[1].position, Point { x: 40, y: 10 });
        let w = play("mon_triffid_radiant_boss", true);
        assert!(!w.resident_conditions(id(&w)).is_empty());
        assert_eq!(w.field_at(person, FieldKind::Shadow), 1);
        let w = play("mon_triffid_radiant_boss", false);
        assert!(w.zombies[1].has_state(MonsterCondition::Blind, w.elapsed_moves));
        assert_eq!(w.field_at(HERE, FieldKind::Shadow), 0);

        let old = Wave::of_release("0.211.0").unwrap();
        let mut w = crowd(old, "mon_mutant_alpha", at, person, beast);
        let foe = Target::Resident(id(&w));
        assert_eq!(cast_at(&mut w, foe), None);
    }

    /// What: a push into a wall hurts whoever it moves. Why: BN takes ten
    /// health of a monster and four of each part of a person for every square
    /// that is left. How: push a zombie and a resident with a wall two squares
    /// behind them.
    #[test]
    fn a_push_into_a_wall_hurts_others_too() {
        let (at, person) = (Point { x: 30, y: 10 }, Point { x: 27, y: 10 });
        let beast = Point { x: 33, y: 10 };
        let mut w = crowd(Wave::CURRENT, "mon_mutant_elfa_decoy", at, person, beast);
        for x in [25, 35] {
            w.lay_terrain(Point { x, y: 10 }, "t_wall").unwrap();
        }
        let id = w.npcs().next().unwrap().id;
        let (health, hp) = (w.npc(id).unwrap().hp, w.zombies[1].hp);
        let slot = w.zombies[1].slot();
        cast_at(&mut w, Target::Resident(id)).unwrap();
        cast_at(&mut w, Target::Monster(slot)).unwrap();
        assert_eq!(w.npc(id).unwrap().position, Point { x: 26, y: 10 });
        assert!(w.npc(id).unwrap().hp < health);
        assert_eq!(w.zombies[1].position, Point { x: 34, y: 10 });
        assert_eq!(w.zombies[1].hp, hp - 40);
    }

    /// What: each remaining spell does what its row in BN says. Why: two rules
    /// play them all, and a wrong square or sign is easy to miss. How: cast
    /// every spell once ten squares from the survivor and compare the world.
    #[test]
    fn the_other_spells_of_monsters_do_their_part() {
        let at = Point { x: 14, y: 24 };
        let play = |caster: &str, beside: &[(&str, Point)]| {
            let mut w = field(caster, at, &[]);
            for &(id, p) in beside {
                w.spawn_monster(p, id).unwrap();
            }
            for m in &mut w.zombies {
                m.hp = 1;
            }
            w.zombies[0].credit = 100;
            let done = cast(&mut w);
            let said = matches!(done, Some(Performed::Saying(_)));
            assert!(said, "{caster}: {done:?}");
            let save = saved(&w);
            let mut copy = field(caster, at, &[]);
            for &(id, p) in beside {
                copy.spawn_monster(p, id).unwrap();
            }
            load(&mut copy, save.clone()).unwrap_or_else(|err| panic!("{caster}: {err:#}"));
            assert_eq!(saved(&copy), save, "{caster}");
            w
        };
        let moved = |w: &World<'_>| distance(at, w.zombies[0].position);
        let called = |w: &World<'_>, kind: &str| {
            let new = w.zombies[1..].iter();
            new.filter(|m| m.kind.id() == kind).count()
        };
        let sick = |w: &World<'_>, id: &str| w.native_modifiers().any(|e| e.id == id);

        // Another zombie within four squares is healed, the caster is not.
        let near = [("mon_zombie", Point { x: 7, y: 24 })];
        let w = play("mon_zombie_conjoiner", &near);
        assert_eq!(w.zombies[0].hp, 1);
        assert!((11..=31).contains(&w.zombies[1].hp), "{}", w.zombies[1].hp);
        let w = play("mon_feral_pa_boss", &[]);
        assert_eq!(w.zombies[0].credit, 550);
        // Pulled beside the caster, and pushed five squares to the wall.
        let w = play("mon_mutant_alpha", &[]);
        assert_eq!(w.player, Point { x: 13, y: 24 });
        let w = play("mon_mutant_elfa_decoy", &[]);
        assert_eq!(w.player, Point { x: 0, y: 24 });
        let w = play("mon_mutant_elfa", &[]);
        assert!((4..=5).contains(&moved(&w)));
        assert_eq!(called(&w, "mon_mutant_elfa_protector"), 1);
        let w = play("mon_mutant_medical", &[]);
        assert!(called(&w, "mon_mutant_medical_summon") >= 2);
        assert!(called(&w, "mon_mutant_medical_summon_hostile") >= 2);
        let w = play("mon_mutant_medical_summon", &[]);
        assert!((1..=3).contains(&moved(&w)));
        let w = play("mon_shade_boss", &[]);
        assert!((4..=5).contains(&moved(&w)));
        assert_eq!(called(&w, "mon_shade_boss_clone"), 2);
        let w = play("mon_triffid_radiant_boss", &[]);
        assert!(w.dazzled() && (81..=101).contains(&w.zombies[0].hp));
        assert_eq!(w.field_at(HERE, FieldKind::Shadow), 1);
        let w = play("mon_anomaly_boss_clone", &[]);
        assert_eq!(called(&w, "mon_task_force_shade"), 1);
        assert!(friend(&w.zombies[1], &w));
        let w = play("mon_banshee", &[]);
        assert!(sick(&w, "deaf"));
    }

    fn friend(m: &crate::Monster<'_>, w: &World<'_>) -> bool {
        m.attitude(w.player) == crate::MonsterAttitude::Friend
    }

    /// What: the blast of a feral commander burns and stuns within seven
    /// squares and takes the caster away. Why: BN centres it on the caster,
    /// so distance decides. How: cast at six squares and at ten.
    #[test]
    fn a_shockwave_reaches_seven_squares() {
        for (x, hit) in [(10, true), (14, false)] {
            let at = Point { x, y: 24 };
            let mut w = field("mon_feral_fpf_boss", at, &[]);
            w.enable_ranged().unwrap();
            w.enable_monster_tactics().unwrap();
            w.enable_advanced_tactics().unwrap();
            w.enable_combat_effects().unwrap();
            assert!(matches!(cast(&mut w), Some(Performed::Saying(_))));
            assert_eq!(w.damage_taken > 0, hit);
            let dazed = w.combat_conditions();
            assert_eq!(dazed.contains_key(&CombatCondition::Dazed), hit);
            assert!(distance(at, w.zombies[0].position) >= 4);
        }
    }
}

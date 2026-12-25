//! BN `Creature`: what the survivor, a resident and a monster all have.
//! The last table holds the methods that only `Monster` declares.

use super::{read, write, Args, Cx, Method, Ret};
use crate::mods::{Handle, Id, MonsterType, Who};
use crate::world::{MonsterCondition, World};
use crate::{BodyPart, Dose, Point, MOVES_PER_TURN};
use mlua::{AnyUserData, Value};

const SCALE: u64 = MOVES_PER_TURN as u64;

pub(super) const METHODS: &[Method] = &[
    read("is_avatar", is_avatar),
    read("is_npc", is_npc),
    read("is_monster", is_monster),
    read("is_hallucination", is_hallucination),
    read("is_dead", is_dead),
    read("is_on_ground", is_on_ground),
    read("is_underwater", is_underwater),
    read("is_warm", is_warm),
    read("is_elec_immune", is_elec_immune),
    read("has_flag", has_flag),
    read("in_species", in_species),
    read("has_trait", has_trait),
    read("has_weapon", has_weapon),
    read("as_monster", as_monster),
    read("as_npc", as_npc),
    read("as_character", as_character),
    read("as_avatar", as_avatar),
    read("get_name", get_name),
    read("disp_name", disp_name),
    read("get_pos_ms", get_pos),
    read("bub_pos", get_pos),
    read("sees", sees),
    read("get_moves", get_moves),
    write("set_moves", set_moves),
    write("mod_moves", mod_moves),
    read("get_speed", get_speed),
    read("get_speed_base", get_speed_base),
    read("get_hp", get_hp),
    read("get_hp_max", get_hp_max),
    read("hp_percentage", hp_percentage),
    read("get_part_hp_cur", get_part_hp_cur),
    read("get_part_hp_max", get_part_hp_max),
    write("set_part_hp_cur", set_part_hp_cur),
    write("mod_part_hp_cur", mod_part_hp_cur),
    write("set_all_parts_hp_cur", set_all_parts_hp_cur),
    write("mod_all_parts_hp_cur", mod_all_parts_hp_cur),
    write("set_all_parts_hp_to_max", set_all_parts_hp_to_max),
    write("apply_damage", apply_damage),
    read("get_all_body_parts", get_all_body_parts),
    read("get_pain", get_pain),
    write("set_pain", set_pain),
    write("mod_pain", mod_pain),
    write("mod_pain_noresist", mod_pain_noresist),
    write("add_effect", add_effect),
    write("remove_effect", remove_effect),
    write("clear_effects", clear_effects),
    read("has_effect", has_effect),
    read("get_effect_int", get_effect_int),
    read("get_effect_dur", get_effect_dur),
    read("get_value", get_value),
    write("set_value", set_value),
    write("remove_value", remove_value),
    read("values_table", values_table),
];

pub(super) const MONSTER: &[Method] = &[read("get_type", get_type)];

fn bool_of<'lua>(c: &Cx<'_, '_, 'lua>, value: bool) -> Ret<'lua> {
    c.ret(value)
}

fn get_type<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let kind = match c.find_monster() {
        Some(i) => c.world.zombies[i].kind.id().to_owned(),
        None => c.handle.kind.clone(),
    };
    let difficulty = c.handle.difficulty.or_else(|| {
        let def = c.world.map.catalog().monster_definition(&kind)?;
        Some((def.difficulty, def.difficulty_base))
    });
    c.ret(c.lua.create_userdata(MonsterType(kind, difficulty))?)
}

fn is_avatar<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    bool_of(c, c.who == Who::Avatar)
}
fn is_npc<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    bool_of(c, matches!(c.who, Who::Npc(_)))
}
fn is_monster<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    bool_of(c, matches!(c.who, Who::Monster(_)))
}
fn is_hallucination<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let seen = match c.who {
        Who::Npc(_) => c.npc().ok().is_some_and(|id| c.world.is_hallu_npc_id(id)),
        _ => c
            .find_monster()
            .is_some_and(|i| c.world.zombies[i].hallucination.is_some()),
    };
    bool_of(c, seen)
}
fn is_dead<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let dead = match c.who {
        Who::Avatar => c.world.hp == 0,
        Who::Npc(_) => {
            let id = c.npc()?;
            c.world.npc(id).map_or(true, |n| !n.alive())
        }
        _ => c.find_monster().is_none(),
    };
    bool_of(c, dead)
}
fn is_on_ground<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let down = match c.who {
        Who::Avatar => c.world.knocked_down(),
        Who::Monster(_) => {
            let i = c.monster()?;
            c.world.zombies[i].timers.down_until > c.world.elapsed_moves
        }
        _ => return Err(c.unsupported()),
    };
    bool_of(c, down)
}
fn is_underwater<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    bool_of(c, c.world.underwater())
}

/// Whether the type of the monster has the flag. `None` for a character.
fn monster_flag(c: &Cx<'_, '_, '_>, flag: &str) -> Option<bool> {
    let Who::Monster(_) = c.who else { return None };
    let kind = c
        .find_monster()
        .map_or(c.handle.kind.as_str(), |i| c.world.zombies[i].kind.id());
    let def = c.world.map.catalog().monster_definition(kind);
    Some(def.is_some_and(|d| d.flags.contains(flag)))
}
fn is_warm<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    bool_of(c, monster_flag(c, "WARM").unwrap_or(true))
}
fn is_elec_immune<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    match monster_flag(c, "ELECTRIC") {
        Some(immune) => bool_of(c, immune),
        None => Err(c.unsupported()),
    }
}
fn has_flag<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let flag: String = c.args(a)?;
    bool_of(c, monster_flag(c, &flag).unwrap_or(false))
}

/// The string of an id argument.
pub(super) fn id_of(value: &Value<'_>) -> mlua::Result<String> {
    if let Value::UserData(u) = value {
        if let Ok(id) = u.borrow::<Id>() {
            return Ok(id.0.clone());
        }
    }
    Err(mlua::Error::runtime("expected an id made with its `new`"))
}

/// Look up the monster definition, falling back to the catalog when
/// `zombies[i].definition` is unset (e.g. valley monsters).
fn monster_def<'c>(c: &'c Cx<'_, '_, '_>, i: usize) -> Option<&'c crate::MonsterDefinition> {
    let m = &c.world.zombies[i];
    m.definition
        .or_else(|| c.world.map.catalog().monster_definition(m.kind.id()))
}

fn in_species<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let species = id_of(&c.args(a)?)?;
    let found = match c.who {
        Who::Monster(_) => {
            let i = c.monster()?;
            monster_def(c, i).is_some_and(|d| d.species.contains(&species))
        }
        _ => false,
    };
    bool_of(c, found)
}
fn has_trait<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let id = id_of(&c.args(a)?)?;
    let found = match c.who {
        Who::Avatar => c.world.has_mutation(&id),
        Who::Monster(_) => false,
        _ => return Err(c.unsupported()),
    };
    bool_of(c, found)
}
fn has_weapon<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let armed = match c.who {
        Who::Avatar => c.world.weapon().is_some(),
        Who::Npc(_) => {
            let id = c.npc()?;
            let gear = c.world.npc(id).and_then(|n| n.gear.as_ref());
            match gear {
                Some(gear) => gear.weapon.is_some(),
                None => return Err(c.unsupported()),
            }
        }
        _ => false,
    };
    bool_of(c, armed)
}

fn as_monster<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    match c.who {
        Who::Monster(_) => c.object(c.handle.clone()),
        _ => c.nil(),
    }
}
fn as_npc<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    match c.who {
        Who::Npc(_) => c.object(c.handle.clone()),
        _ => c.nil(),
    }
}
fn as_character<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    match c.who {
        Who::Monster(_) => c.nil(),
        _ => c.object(c.handle.clone()),
    }
}
fn as_avatar<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    match c.who {
        Who::Avatar => c.object(c.handle.clone()),
        _ => c.nil(),
    }
}

/// The name without an article: "you", a resident's name or the type's.
fn name_of(c: &Cx<'_, '_, '_>) -> mlua::Result<String> {
    Ok(match c.who {
        Who::Avatar => "you".into(),
        Who::Npc(_) => {
            let id = c.npc()?;
            c.world.npc(id).map_or_else(String::new, |n| n.name.clone())
        }
        _ => {
            let kind = c
                .find_monster()
                .map_or(c.handle.kind.as_str(), |i| c.world.zombies[i].kind.id());
            let def = c.world.map.catalog().monster_definition(kind);
            def.map_or_else(|| kind.to_owned(), |d| d.name.clone())
        }
    })
}
fn get_name<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.ret(name_of(c)?)
}
fn disp_name<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let (possessive, capital): (Option<bool>, Option<bool>) = c.args(a)?;
    let mut text = match (c.who, possessive == Some(true)) {
        (Who::Avatar, false) => "you".to_owned(),
        (Who::Avatar, true) => "your".to_owned(),
        (Who::Npc(_), false) => name_of(c)?,
        (Who::Npc(_), true) => format!("{}'s", name_of(c)?),
        (_, false) => format!("the {}", name_of(c)?),
        (_, true) => format!("the {}'s", name_of(c)?),
    };
    if capital == Some(true) {
        if let Some(first) = text.get_mut(..1) {
            first.make_ascii_uppercase();
        }
    }
    c.ret(text)
}

/// The square of the creature.
pub(super) fn position(c: &Cx<'_, '_, '_>) -> mlua::Result<Point> {
    Ok(match c.who {
        Who::Avatar => c.world.player,
        Who::Npc(_) => {
            let id = c.npc()?;
            c.world.npc(id).ok_or_else(|| c.error("gone"))?.position
        }
        _ => c.world.zombies[c.monster()?].position,
    })
}
/// A square as a BN `Tripoint`.
pub(super) fn tripoint<'lua>(c: &Cx<'_, '_, 'lua>, p: Point) -> Ret<'lua> {
    let z = i32::from(c.world.map.elevation());
    c.ret(crate::mods::Tripoint(i32::from(p.x), i32::from(p.y), z))
}
fn get_pos<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let p = position(c)?;
    tripoint(c, p)
}
/// The square that a BN `Tripoint` names on this floor.
pub(super) fn square(c: &Cx<'_, '_, '_>, value: &AnyUserData<'_>) -> mlua::Result<Option<Point>> {
    let t = *value.borrow::<crate::mods::Tripoint>()?;
    let here = t.2 == i32::from(c.world.map.elevation());
    Ok(match (u16::try_from(t.0), u16::try_from(t.1)) {
        (Ok(x), Ok(y)) if here => Some(Point { x, y }),
        _ => None,
    })
}
fn sees<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    let at: AnyUserData = c.args(a)?;
    let seen = square(c, &at)?.is_some_and(|p| c.world.can_see(p));
    bool_of(c, seen)
}

fn get_moves<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let Who::Monster(_) = c.who else {
        return Err(c.unsupported());
    };
    let m = &c.world.zombies[c.monster()?];
    let moves = (m.credit / SCALE) as i64 - (m.move_debt_hundredths() / SCALE) as i64;
    c.ret(moves)
}
/// BN `mod_moves`. The survivor has no pool of moves in CRT: a cost delays
/// their next action, as the costs of traits and implants do.
fn change_moves(c: &mut Cx<'_, '_, '_>, change: i64) -> mlua::Result<()> {
    let size = u32::try_from(
        change
            .unsigned_abs()
            .min(crate::world::tactics::MAX_SCRIPT_MOVE_CHARGE),
    )
    .expect("bounded");
    match c.who {
        Who::Avatar if change <= 0 => {
            c.world.suffer_delay = c.world.suffer_delay.saturating_add(size);
        }
        Who::Avatar if size <= c.world.suffer_delay => c.world.suffer_delay -= size,
        Who::Monster(_) => {
            let i = c.monster()?;
            let m = &mut c.world.zombies[i];
            if change < 0 {
                m.charge_moves(size);
                m.timers.move_debt = m
                    .timers
                    .move_debt
                    .min(crate::world::tactics::MAX_SCRIPT_MOVE_DEBT);
                m.timers.script_owes = m.move_debt_hundredths() > 0;
            } else {
                m.earn_moves(u64::from(size) * SCALE);
                m.timers.script_owes = m.move_debt_hundredths() > 0;
            }
        }
        _ => return Err(c.unsupported()),
    }
    Ok(())
}
fn mod_moves<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let change: i64 = c.args(a)?;
    change_moves(c, change)?;
    c.nil()
}
fn set_moves<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let moves: i64 = c.args(a)?;
    let Who::Monster(_) = c.who else {
        return Err(c.unsupported());
    };
    let m = &c.world.zombies[c.monster()?];
    let now = (m.credit / SCALE) as i64 - (m.move_debt_hundredths() / SCALE) as i64;
    change_moves(c, moves.saturating_sub(now))?;
    c.nil()
}
fn get_speed<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    match c.who {
        Who::Avatar => c.ret(c.world.speed()),
        Who::Monster(_) => {
            let i = c.monster()?;
            let speed = c
                .world
                .monster_speed(&c.world.zombies[i], c.world.elapsed_moves);
            c.ret(speed)
        }
        _ => Err(c.unsupported()),
    }
}
fn get_speed_base<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    match c.who {
        Who::Avatar => c.ret(c.world.base_speed.unwrap_or(100)),
        Who::Monster(_) => {
            let i = c.monster()?;
            let base = monster_def(c, i).map(|d| d.speed);
            base.map_or_else(|| Err(c.unsupported()), |speed| c.ret(speed))
        }
        _ => Err(c.unsupported()),
    }
}

/// The part that an id names, among those that have health in CRT.
pub(super) fn part_of(c: &Cx<'_, '_, '_>, value: &Value<'_>) -> mlua::Result<BodyPart> {
    let id = id_of(value)?;
    part_named(&id).ok_or_else(|| c.error(format!("no body part '{id}' in CRT")))
}
fn part_named(id: &str) -> Option<BodyPart> {
    Some(match id {
        "torso" => BodyPart::Torso,
        "head" => BodyPart::Head,
        "eyes" => BodyPart::Eyes,
        "arm_l" => BodyPart::ArmL,
        "arm_r" => BodyPart::ArmR,
        "leg_l" => BodyPart::LegL,
        "leg_r" => BodyPart::LegR,
        _ => return None,
    })
}
/// BN's id of a part.
pub(super) fn part_id(part: BodyPart) -> &'static str {
    match part {
        BodyPart::Torso => "torso",
        BodyPart::Head => "head",
        BodyPart::Eyes => "eyes",
        BodyPart::ArmL => "arm_l",
        BodyPart::ArmR => "arm_r",
        BodyPart::LegL => "leg_l",
        BodyPart::LegR => "leg_r",
    }
}

/// The health of the survivor's part, or of all of them.
fn survivor_hp(c: &Cx<'_, '_, '_>, part: Option<BodyPart>, max: bool) -> mlua::Result<u32> {
    let health = c.world.injuries().ok_or_else(|| c.unsupported())?;
    let value = |p: &crate::PartHealth| u32::from(if max { p.max_hp } else { p.hp });
    Ok(match part {
        Some(part) => value(health.part(part)),
        None => health.parts().map(|(_, p)| value(p)).sum(),
    })
}
/// Health of any creature. A resident and a monster have one pool.
fn health(c: &Cx<'_, '_, '_>, part: Option<BodyPart>, max: bool) -> mlua::Result<u32> {
    Ok(match c.who {
        Who::Avatar => survivor_hp(c, part, max)?,
        Who::Npc(_) if part.is_none() => {
            let id = c.npc()?;
            let n = c.world.npc(id).ok_or_else(|| c.error("gone"))?;
            u32::from(if max { n.max_hp() } else { n.hp })
        }
        Who::Monster(_) => {
            let m = &c.world.zombies[c.monster()?];
            u32::from(if max { m.stats.hp } else { m.hp })
        }
        _ => return Err(c.unsupported()),
    })
}
fn get_hp<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let part: Option<Value> = c.args(a)?;
    let part = part.map(|v| part_of(c, &v)).transpose()?;
    c.ret(health(c, part, false)?)
}
fn get_hp_max<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let part: Option<Value> = c.args(a)?;
    let part = part.map(|v| part_of(c, &v)).transpose()?;
    c.ret(health(c, part, true)?)
}
fn hp_percentage<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let (now, max) = (health(c, None, false)?, health(c, None, true)?);
    c.ret(now.saturating_mul(100) / max.max(1))
}
fn get_part_hp_cur<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    let part = part_of(c, &c.args(a)?)?;
    c.ret(survivor_hp(c, Some(part), false)?)
}
fn get_part_hp_max<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    let part = part_of(c, &c.args(a)?)?;
    c.ret(survivor_hp(c, Some(part), true)?)
}

/// Take health or give it back, by the rules of each kind.
pub(super) fn change_health(
    c: &mut Cx<'_, '_, '_>,
    part: Option<BodyPart>,
    change: i64,
) -> mlua::Result<()> {
    let size = u16::try_from(change.unsigned_abs().min(u64::from(u16::MAX))).expect("bounded");
    if change == 0 {
        return Ok(());
    }
    match c.who {
        Who::Avatar => {
            c.world.injuries().ok_or_else(|| c.unsupported())?;
            let amount = if change < 0 {
                i32::from(size)
            } else {
                -i32::from(size)
            };
            let parts = match part {
                Some(part) => vec![part.main()],
                None => BodyPart::MAIN.to_vec(),
            };
            for part in parts {
                c.world.effect_damage(part, amount, true);
            }
            c.world.lua_death();
        }
        Who::Npc(_) if change < 0 && part.is_none() => {
            let id = c.npc()?;
            c.world.hurt_npc(id, size);
        }
        Who::Monster(_) => {
            let i = c.monster()?;
            if change < 0 {
                c.world.hurt_monster(i, size);
            } else {
                let m = &mut c.world.zombies[i];
                m.hp = m.hp.saturating_add(size).min(m.stats.hp);
            }
        }
        _ => return Err(c.unsupported()),
    }
    Ok(())
}
/// Set the health of one part, or of the one pool of a monster.
fn set_health(c: &mut Cx<'_, '_, '_>, part: Option<BodyPart>, value: i64) -> mlua::Result<()> {
    let now = i64::from(health(c, part, false)?);
    change_health(c, part, value.max(0).saturating_sub(now))
}
fn set_part_hp_cur<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let (part, value): (Value, i64) = c.args(a)?;
    c.avatar()?;
    let part = part_of(c, &part)?;
    set_health(c, Some(part.main()), value)?;
    c.nil()
}
fn mod_part_hp_cur<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let (part, change): (Value, i64) = c.args(a)?;
    c.avatar()?;
    let part = part_of(c, &part)?;
    change_health(c, Some(part), change)?;
    c.nil()
}
fn set_all_parts_hp_cur<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let value: i64 = c.args(a)?;
    match c.who {
        Who::Avatar => {
            for part in BodyPart::MAIN {
                set_health(c, Some(part), value)?;
            }
        }
        _ => set_health(c, None, value)?,
    }
    c.nil()
}
fn mod_all_parts_hp_cur<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let change: i64 = c.args(a)?;
    change_health(c, None, change)?;
    c.nil()
}
fn set_all_parts_hp_to_max<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    change_health(c, None, i64::from(u16::MAX))?;
    c.nil()
}
/// BN `apply_damage(source, part, amount)`: health lost past all armor.
fn apply_damage<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let (_, part, amount): (Value, Value, i64) = c.args(a)?;
    let part = if c.who == Who::Avatar {
        Some(part_of(c, &part)?)
    } else {
        let _ = id_of(&part)?;
        None
    };
    change_health(c, part, -amount.max(0))?;
    c.nil()
}
fn get_all_body_parts<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    if matches!(c.who, Who::Monster(_)) {
        return Err(c.unsupported());
    }
    let parts = c.lua.create_table()?;
    for part in BodyPart::MAIN {
        parts.raw_push(c.lua.create_userdata(Id::new(part_id(part)))?)?;
    }
    c.ret(parts)
}

fn pain(c: &Cx<'_, '_, '_>) -> mlua::Result<i64> {
    Ok(match c.who {
        Who::Avatar => i64::from(c.world.injuries().ok_or_else(|| c.unsupported())?.pain()),
        Who::Monster(_) => 0,
        _ => return Err(c.unsupported()),
    })
}
fn get_pain<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.ret(pain(c)?)
}
fn change_pain(c: &mut Cx<'_, '_, '_>, change: i64) -> mlua::Result<()> {
    c.avatar()?;
    c.world.injuries().ok_or_else(|| c.unsupported())?;
    c.world
        .spell_pain(change.clamp(-65_535, 65_535).saturating_neg());
    Ok(())
}
fn set_pain<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let value: i64 = c.args(a)?;
    let change = value.max(0).saturating_sub(pain(c)?);
    change_pain(c, change)?;
    c.nil()
}
fn mod_pain<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let change: i64 = c.args(a)?;
    if change <= 0 || !c.world.has_mutation("NOPAIN") {
        change_pain(c, change)?;
    }
    c.nil()
}
fn mod_pain_noresist<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let change: i64 = c.args(a)?;
    change_pain(c, change)?;
    c.nil()
}

/// The state of a monster that an effect id stands for, if CRT has one.
fn condition(id: &str) -> Option<MonsterCondition> {
    MonsterCondition::ALL.into_iter().find(|c| c.effect() == id)
}

/// Seconds left and level of an effect, if the creature has it.
fn effect(c: &Cx<'_, '_, '_>, id: &str, part: Option<&str>) -> mlua::Result<Option<(i64, u16)>> {
    match c.who {
        Who::Avatar => Ok(c.world.lua_effect(id, part)),
        Who::Monster(_) => {
            let i = c.monster()?;
            let now = c.world.elapsed_moves;
            let m = &c.world.zombies[i];
            let left =
                |until: u64| (until > now).then(|| (((until - now) / SCALE).max(1) as i64, 1));
            Ok(match id {
                "stunned" => left(m.timers.stunned_until),
                "downed" => left(m.timers.down_until),
                "onfire" => left(m.timers.burning_until),
                "webbed" => (m.timers.webbed > 0).then(|| (1, u16::from(m.timers.webbed))),
                _ => condition(id).and_then(|kind| {
                    c.world
                        .monster_conditions(m)
                        .into_iter()
                        .find(|view| view.kind == kind)
                        .map(|view| ((view.remaining_moves / SCALE) as i64, view.level))
                }),
            })
        }
        _ => Err(c.unsupported()),
    }
}
/// The arguments `(effect, part?)`.
fn effect_query<'lua>(
    c: &Cx<'_, '_, 'lua>,
    a: Args<'lua>,
) -> mlua::Result<(String, Option<String>)> {
    let (id, part): (Value, Option<Value>) = c.args(a)?;
    let part = part.map(|p| part_of(c, &p)).transpose()?;
    Ok((id_of(&id)?, part.map(|p| part_id(p).to_owned())))
}
fn has_effect<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let (id, part) = effect_query(c, a)?;
    bool_of(c, effect(c, &id, part.as_deref())?.is_some())
}
fn get_effect_int<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let (id, part) = effect_query(c, a)?;
    c.ret(effect(c, &id, part.as_deref())?.map_or(0, |(_, level)| level))
}
fn get_effect_dur<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let (id, part) = effect_query(c, a)?;
    let seconds = effect(c, &id, part.as_deref())?.map_or(0, |(seconds, _)| seconds);
    c.ret(c.lua.create_userdata(crate::mods::Turns(seconds))?)
}
fn add_effect<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let (id, duration, part, level): (Value, AnyUserData, Option<Value>, Option<i64>) =
        c.args(a)?;
    let id = id_of(&id)?;
    let seconds = duration.borrow::<crate::mods::Turns>()?.0;
    let seconds = u32::try_from(seconds).map_err(|_| c.error("invalid duration"))?;
    let part = part.map(|p| part_of(c, &p)).transpose()?;
    let level = u16::try_from(level.unwrap_or(0).max(0)).unwrap_or(u16::MAX);
    match c.who {
        Who::Avatar => {
            let dose = Dose {
                id: &id,
                seconds,
                part: part.map(part_id),
                intensity: level,
            };
            c.world
                .take_dose(dose)
                .map_err(|e| c.error(format!("{e:#}")))?;
        }
        Who::Monster(_) => {
            let i = c.monster()?;
            match (id.as_str(), condition(&id)) {
                (_, Some(kind)) => {
                    let slot = c.world.zombies[i].spawn_index;
                    c.world
                        .afflict_monster(slot, kind, seconds, level.max(1))
                        .map_err(|e| c.error(format!("{e:#}")))?;
                }
                ("stunned", _) => {
                    if !c.world.advanced_tactics_enabled() {
                        return Err(c.unsupported());
                    }
                    if seconds > 0 {
                        let until = c
                            .world
                            .elapsed_moves
                            .saturating_add(u64::from(seconds.min(255)) * SCALE);
                        let t = &mut c.world.zombies[i].timers;
                        t.stunned_until = t.stunned_until.max(until);
                    }
                }
                ("downed", _) => {
                    if !c.world.advanced_tactics_enabled() {
                        return Err(c.unsupported());
                    }
                    if seconds > 0 {
                        let until = c
                            .world
                            .elapsed_moves
                            .saturating_add(u64::from(seconds.min(255)) * SCALE);
                        let t = &mut c.world.zombies[i].timers;
                        t.down_until = t.down_until.max(until);
                    }
                }
                _ => return Err(c.error(format!("CRT has no '{id}' on a monster"))),
            }
        }
        _ => return Err(c.unsupported()),
    }
    c.nil()
}
fn remove_effect<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let (id, part) = effect_query(c, a)?;
    c.avatar()?;
    let had = c.world.lua_effect(&id, part.as_deref()).is_some();
    if had {
        c.world
            .end_effect(&id, part.as_deref())
            .map_err(|e| c.error(format!("{e:#}")))?;
    }
    bool_of(c, had)
}
fn clear_effects<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    for id in c.world.lua_effect_ids() {
        c.world
            .end_effect(&id, None)
            .map_err(|e| c.error(format!("{e:#}")))?;
    }
    c.nil()
}

impl World<'_> {
    /// The seconds left and the level of an effect of the survivor.
    fn lua_effect(&self, id: &str, part: Option<&str>) -> Option<(i64, u16)> {
        let second = self.elapsed_moves / SCALE;
        let schedule = self.native_modifiers.as_deref()?;
        let level = schedule
            .active_rows(second)
            .filter(|&(i, p, _)| i == id && part.map_or(true, |part| p == part))
            .map(|(_, p, level)| (p, level))
            .max_by_key(|&(_, level)| level)?;
        let left = self.part_effect_remaining(id, level.0).unwrap_or(0);
        Some((i64::from(left), level.1))
    }
    fn lua_effect_ids(&self) -> std::collections::BTreeSet<String> {
        let second = self.elapsed_moves / SCALE;
        let schedule = self.native_modifiers.as_deref();
        schedule
            .into_iter()
            .flat_map(|s| s.active_rows(second))
            .map(|(id, _, _)| id.to_owned())
            .collect()
    }
}

/// The stored values of a resident or a monster.
fn stored<'c>(
    c: &'c mut Cx<'_, '_, '_>,
) -> mlua::Result<&'c mut std::collections::BTreeMap<String, String>> {
    match c.who {
        Who::Npc(_) => {
            let id = c.npc()?;
            if c.world.is_hallu_npc_id(id) {
                return Err(c.unsupported());
            }
            Ok(&mut c.world.npc_mut(id).script_values)
        }
        Who::Monster(_) => {
            let i = c.monster()?;
            Ok(&mut c.world.zombies[i].timers.script_values)
        }
        _ => Err(c.unsupported()),
    }
}
/// The survivor's values are those that all scripts of the campaign share.
fn shared<'lua>(c: &Cx<'_, '_, 'lua>) -> mlua::Result<mlua::Table<'lua>> {
    c.lua.named_registry_value("crt.values")
}
fn value_of(c: &mut Cx<'_, '_, '_>, key: &str) -> mlua::Result<Option<String>> {
    match c.who {
        Who::Avatar => shared(c)?.raw_get(key),
        _ => Ok(stored(c)?.get(key).cloned()),
    }
}
fn get_value<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let key: String = c.args(a)?;
    let value = value_of(c, &key)?.unwrap_or_default();
    c.ret(value)
}
fn set_value<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let (key, text): (String, String) = c.args(a)?;
    if key.is_empty()
        || key.len() > crate::world::tactics::MAX_SCRIPT_KEY_LEN
        || key.chars().any(char::is_control)
        || text.len() > crate::world::tactics::MAX_SCRIPT_VALUE_LEN
    {
        return Err(c.error("invalid value"));
    }
    match c.who {
        Who::Avatar => shared(c)?.raw_set(key, text)?,
        _ => {
            let values = stored(c)?;
            let full = values.len() >= crate::world::tactics::MAX_SCRIPT_VALUES
                && !values.contains_key(&key);
            if full {
                return Err(c.error("too many values"));
            }
            stored(c)?.insert(key, text);
        }
    }
    c.nil()
}
fn remove_value<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let key: String = c.args(a)?;
    match c.who {
        Who::Avatar => shared(c)?.raw_set(key, Value::Nil)?,
        _ => {
            stored(c)?.remove(&key);
        }
    }
    c.nil()
}
fn values_table<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let copy = c.lua.create_table()?;
    match c.who {
        Who::Avatar => {
            for pair in shared(c)?.pairs::<String, String>() {
                let (key, value) = pair?;
                copy.raw_set(key, value)?;
            }
        }
        _ => {
            for (key, value) in stored(c)?.iter() {
                copy.raw_set(key.as_str(), value.as_str())?;
            }
        }
    }
    c.ret(copy)
}

/// The handle of the item with this id.
pub(super) fn item_handle(world: &World<'_>, id: u64) -> Handle {
    let kind = world.instance(id).map(|i| i.kind);
    let kind_id = kind.map_or("null", |k| world.item_id(k));
    let definition = kind.and_then(|k| world.item_definition(k));
    let mut handle = Handle::item(kind_id, definition.map_or("?", |d| d.name.as_str()));
    handle.who = Who::Item(Some(id));
    handle
}

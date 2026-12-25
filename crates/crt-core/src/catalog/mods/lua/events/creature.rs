//! Creature, monster, NPC, ranged and spell lifecycle hooks (`lua-creature-hooks`).
use super::bindings::{Avatar, Monster};
use super::storage::Tripoint;
use mlua::{Lua, Result, Table};

/// `MonsterTypeId.new`, with which a BN hook names a form of its own. CRT
/// passes monster ids as plain text.
pub(in crate::catalog::mods::lua) fn monster_ids(lua: &mlua::Lua) -> mlua::Result<()> {
    let ty = lua.create_table()?;
    ty.raw_set("new", lua.create_function(|_, id: String| Ok(id))?)?;
    lua.globals().raw_set("MonsterTypeId", ty)
}

#[derive(Copy, Clone)]
pub(crate) enum CreatureEvent<'a> {
    MeleeAttacked {
        attacker: &'a str,
        target: &'a str,
        success: bool,
    },
    AttackedByCharacter {
        target: &'a str,
        success: bool,
    },
    Blocked {
        source: &'a str,
        bodypart: &'a str,
        damage_blocked: f64,
    },
    Dodged {
        source: &'a str,
        difficulty: i32,
    },
    PerformedTechnique {
        technique: &'a str,
        target: &'a str,
        move_cost: i32,
    },
    MonsterTurn {
        monster: &'a str,
    },
    NpcTurn {
        npc: &'a str,
    },
    MonsterTryMove {
        monster: &'a str,
        from: (i32, i32, i32),
        to: (i32, i32, i32),
        force: bool,
    },
    MonsterTryEvolve {
        monster: &'a str,
        from: &'a str,
        into: &'a str,
    },
    MonsterTame {
        monster: &'a str,
    },
    MonsterEffect {
        monster: &'a str,
        effect: &'a str,
    },
    MonsterEffectAdded {
        monster: &'a str,
        effect: &'a str,
    },
    MonsterEffectRemoved {
        monster: &'a str,
        effect: &'a str,
    },
    Shoot {
        target: (i32, i32, i32),
        shots: i32,
        gun: &'a str,
        ammo: Option<&'a str>,
    },
    Throw {
        target: (i32, i32, i32),
        from: (i32, i32, i32),
        thrown: &'a str,
    },
    SpellTryCast {
        spell: &'a str,
    },
    SpellCast {
        spell: &'a str,
        target: (i32, i32, i32),
    },
}

impl CreatureEvent<'_> {
    pub(super) fn names(self) -> &'static [&'static str] {
        match self {
            Self::MeleeAttacked { .. } => &["on_creature_melee_attacked"],
            Self::AttackedByCharacter { .. } => &["on_creature_attacked_by_character"],
            Self::Blocked { .. } => &["on_creature_blocked"],
            Self::Dodged { .. } => &["on_creature_dodged"],
            Self::PerformedTechnique { .. } => &["on_creature_performed_technique"],
            Self::MonsterTurn { .. } => &["on_creature_do_turn", "on_monster_do_turn"],
            Self::NpcTurn { .. } => &["on_creature_do_turn", "on_npc_do_turn"],
            Self::MonsterTryMove { .. } => &["on_monster_try_move"],
            Self::MonsterTryEvolve { .. } => &["on_monster_try_evolve"],
            Self::MonsterTame { .. } => &["on_monster_tame"],
            Self::MonsterEffect { .. } => &["on_mon_effect"],
            Self::MonsterEffectAdded { .. } => &["on_mon_effect_added"],
            Self::MonsterEffectRemoved { .. } => &["on_mon_effect_removed"],
            Self::Shoot { .. } => &["on_shoot"],
            Self::Throw { .. } => &["on_throw"],
            Self::SpellTryCast { .. } => &["on_spell_try_cast"],
            Self::SpellCast { .. } => &["on_spell_cast"],
        }
    }
}

pub(super) fn parameters<'a>(
    lua: &'a Lua,
    event: CreatureEvent<'_>,
    params: &Table<'a>,
) -> Result<()> {
    match event {
        CreatureEvent::MeleeAttacked {
            attacker,
            target,
            success,
        } => {
            if attacker == "avatar" {
                params.raw_set("char", Avatar(true))?;
                params.raw_set("target", Monster(target.to_owned(), None))?;
            } else {
                params.raw_set("char", Monster(attacker.to_owned(), None))?;
                params.raw_set("target", Avatar(true))?;
            }
            params.raw_set("success", success)?;
        }
        CreatureEvent::AttackedByCharacter { target, success } => {
            params.raw_set("char", Avatar(true))?;
            params.raw_set("target", Monster(target.to_owned(), None))?;
            params.raw_set("success", success)?;
        }
        CreatureEvent::Blocked {
            source,
            bodypart,
            damage_blocked,
        } => {
            params.raw_set("char", Avatar(true))?;
            params.raw_set("source", Monster(source.to_owned(), None))?;
            params.raw_set("bodypart_id", bodypart)?;
            params.raw_set("damage_blocked", damage_blocked)?;
        }
        CreatureEvent::Dodged { source, difficulty } => {
            params.raw_set("char", Avatar(true))?;
            params.raw_set("source", Monster(source.to_owned(), None))?;
            params.raw_set("difficulty", difficulty)?;
        }
        CreatureEvent::PerformedTechnique {
            technique,
            target,
            move_cost,
        } => {
            params.raw_set("char", Avatar(true))?;
            let tech = lua.create_table()?;
            tech.raw_set("id", technique)?;
            params.raw_set("technique", tech)?;
            params.raw_set("target", Monster(target.to_owned(), None))?;
            params.raw_set("move_cost", move_cost)?;
        }
        CreatureEvent::MonsterTurn { monster } => {
            let mon = lua.create_userdata(Monster(monster.to_owned(), None))?;
            params.raw_set("monster", mon.clone())?;
            params.raw_set("creature", mon)?;
        }
        CreatureEvent::NpcTurn { npc } => {
            let table = lua.create_table()?;
            table.raw_set("name", npc)?;
            params.raw_set("creature", table.clone())?;
            params.raw_set("npc", table)?;
        }
        CreatureEvent::MonsterTryMove {
            monster,
            from,
            to,
            force,
        } => {
            params.raw_set("monster", Monster(monster.to_owned(), None))?;
            params.raw_set("from", Tripoint(from.0, from.1, from.2))?;
            params.raw_set("to", Tripoint(to.0, to.1, to.2))?;
            params.raw_set("force", force)?;
        }
        CreatureEvent::MonsterTryEvolve {
            monster,
            from,
            into,
        } => {
            params.raw_set("monster", Monster(monster.to_owned(), None))?;
            params.raw_set("from", from)?;
            params.raw_set("into", into)?;
        }
        CreatureEvent::MonsterTame { monster } => {
            params.raw_set("avatar", Avatar(true))?;
            params.raw_set("monster", Monster(monster.to_owned(), None))?;
        }
        CreatureEvent::MonsterEffect { monster, effect }
        | CreatureEvent::MonsterEffectAdded { monster, effect }
        | CreatureEvent::MonsterEffectRemoved { monster, effect } => {
            params.raw_set("mon", Monster(monster.to_owned(), None))?;
            let eff = lua.create_table()?;
            eff.raw_set("id", effect)?;
            params.raw_set("effect", eff)?;
        }
        CreatureEvent::Shoot {
            target,
            shots,
            gun,
            ammo,
        } => {
            params.raw_set("shooter", Avatar(true))?;
            params.raw_set("target_pos", Tripoint(target.0, target.1, target.2))?;
            params.raw_set("shots", shots)?;
            let g = lua.create_table()?;
            g.raw_set("id", gun)?;
            params.raw_set("gun", g)?;
            if let Some(ammo) = ammo {
                let a = lua.create_table()?;
                a.raw_set("id", ammo)?;
                params.raw_set("ammo", a)?;
            }
        }
        CreatureEvent::Throw {
            target,
            from,
            thrown,
        } => {
            params.raw_set("thrower", Avatar(true))?;
            params.raw_set("target_pos", Tripoint(target.0, target.1, target.2))?;
            params.raw_set("throw_from_pos", Tripoint(from.0, from.1, from.2))?;
            let item = lua.create_table()?;
            item.raw_set("id", thrown)?;
            params.raw_set("thrown", item)?;
        }
        CreatureEvent::SpellTryCast { spell } => {
            params.raw_set("char", Avatar(true))?;
            let s = lua.create_table()?;
            s.raw_set("id", spell)?;
            params.raw_set("spell", s)?;
        }
        CreatureEvent::SpellCast { spell, target } => {
            params.raw_set("char", Avatar(true))?;
            let s = lua.create_table()?;
            s.raw_set("id", spell)?;
            params.raw_set("spell", s)?;
            params.raw_set("target_pos", Tripoint(target.0, target.1, target.2))?;
        }
    }
    Ok(())
}

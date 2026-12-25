//! World helpers that dispatch creature, monster, NPC, ranged and spell hooks.
#[cfg(feature = "lua")]
use crate::mods::{Answer, CreatureEvent, Event, Stop};
#[cfg(feature = "lua")]
use crate::world::gates;
#[cfg(feature = "lua")]
use crate::world::lua::Subject;
use crate::world::World;
use crate::Point;

impl World<'_> {
    #[cfg(feature = "lua")]
    pub(in crate::world) fn lua_notify_creature_for(
        &mut self,
        subject: Subject,
        event: CreatureEvent<'_>,
    ) {
        if self.in_wave(gates::LUA_CREATURE_HOOKS) {
            self.lua_notify_for(subject, Event::Creature(event));
        }
    }

    #[cfg(feature = "lua")]
    pub(in crate::world) fn lua_notify_creature(&mut self, event: CreatureEvent<'_>) {
        self.lua_notify_creature_for(Subject::default(), event);
    }

    #[cfg(feature = "lua")]
    pub(in crate::world) fn lua_ask_creature_for(
        &mut self,
        subject: Subject,
        event: CreatureEvent<'_>,
    ) -> bool {
        if !self.in_wave(gates::LUA_CREATURE_HOOKS) {
            return true;
        }
        match self.lua_ask_for(subject, Event::Creature(event), Stop::Early) {
            Ok(reply) => reply.allowed,
            Err(e) => {
                if let Some(session) = &mut self.lua_session {
                    session.report_error(e);
                }
                true
            }
        }
    }

    #[cfg(feature = "lua")]
    pub(in crate::world) fn lua_ask_creature(&mut self, event: CreatureEvent<'_>) -> bool {
        self.lua_ask_creature_for(Subject::default(), event)
    }

    pub(in crate::world) fn lua_monster_turn(&mut self, slot: usize, monster: &str) {
        #[cfg(feature = "lua")]
        self.lua_notify_creature_for(
            Subject::monster(slot),
            CreatureEvent::MonsterTurn { monster },
        );
        #[cfg(not(feature = "lua"))]
        let _ = (slot, monster);
    }

    pub(in crate::world) fn lua_npc_turn(&mut self, id: u32, npc: &str) {
        #[cfg(feature = "lua")]
        self.lua_notify_creature_for(Subject::npc(id), CreatureEvent::NpcTurn { npc });
        #[cfg(not(feature = "lua"))]
        let _ = (id, npc);
    }

    pub(in crate::world) fn lua_allow_monster_move(
        &mut self,
        slot: usize,
        monster: &str,
        from: Point,
        to: Point,
        force: bool,
    ) -> bool {
        #[cfg(feature = "lua")]
        {
            self.lua_ask_creature_for(
                Subject::monster(slot),
                CreatureEvent::MonsterTryMove {
                    monster,
                    from: (i32::from(from.x), i32::from(from.y), 0),
                    to: (i32::from(to.x), i32::from(to.y), 0),
                    force,
                },
            )
        }
        #[cfg(not(feature = "lua"))]
        {
            let _ = (slot, monster, from, to, force);
            true
        }
    }

    pub(in crate::world) fn lua_monster_tame(&mut self, slot: usize, monster: &str) {
        #[cfg(feature = "lua")]
        self.lua_notify_creature_for(
            Subject::monster(slot),
            CreatureEvent::MonsterTame { monster },
        );
        #[cfg(not(feature = "lua"))]
        let _ = (slot, monster);
    }

    pub(in crate::world) fn lua_mon_effect(
        &mut self,
        slot: usize,
        monster: &str,
        effect: &str,
        added: bool,
    ) {
        #[cfg(feature = "lua")]
        {
            let subject = Subject::monster(slot);
            if added {
                self.lua_notify_creature_for(
                    subject,
                    CreatureEvent::MonsterEffectAdded { monster, effect },
                );
            }
            self.lua_notify_creature_for(subject, CreatureEvent::MonsterEffect { monster, effect });
        }
        #[cfg(not(feature = "lua"))]
        let _ = (slot, monster, effect, added);
    }

    pub(in crate::world) fn lua_mon_effect_removed(
        &mut self,
        slot: usize,
        monster: &str,
        effect: &str,
    ) {
        #[cfg(feature = "lua")]
        self.lua_notify_creature_for(
            Subject::monster(slot),
            CreatureEvent::MonsterEffectRemoved { monster, effect },
        );
        #[cfg(not(feature = "lua"))]
        let _ = (slot, monster, effect);
    }

    pub(in crate::world) fn lua_melee_attacked(
        &mut self,
        slot: Option<usize>,
        attacker: &str,
        target: &str,
        success: bool,
    ) {
        #[cfg(feature = "lua")]
        {
            let subject = Subject::monster(slot);
            self.lua_notify_creature_for(
                subject,
                CreatureEvent::MeleeAttacked {
                    attacker,
                    target,
                    success,
                },
            );
            if attacker == "avatar" {
                self.lua_notify_creature_for(
                    subject,
                    CreatureEvent::AttackedByCharacter { target, success },
                );
            }
        }
        #[cfg(not(feature = "lua"))]
        let _ = (slot, attacker, target, success);
    }

    pub(in crate::world) fn lua_creature_dodged(
        &mut self,
        slot: Option<usize>,
        source: &str,
        difficulty: i32,
    ) {
        #[cfg(feature = "lua")]
        self.lua_notify_creature_for(
            Subject::monster(slot),
            CreatureEvent::Dodged { source, difficulty },
        );
        #[cfg(not(feature = "lua"))]
        let _ = (slot, source, difficulty);
    }

    pub(in crate::world) fn lua_creature_blocked(
        &mut self,
        slot: Option<usize>,
        source: &str,
        bodypart: &str,
        damage_blocked: f64,
    ) {
        #[cfg(feature = "lua")]
        self.lua_notify_creature_for(
            Subject::monster(slot),
            CreatureEvent::Blocked {
                source,
                bodypart,
                damage_blocked,
            },
        );
        #[cfg(not(feature = "lua"))]
        let _ = (slot, source, bodypart, damage_blocked);
    }

    pub(in crate::world) fn lua_performed_technique(
        &mut self,
        slot: Option<usize>,
        technique: &str,
        target: &str,
        move_cost: i32,
    ) {
        #[cfg(feature = "lua")]
        self.lua_notify_creature_for(
            Subject::monster(slot),
            CreatureEvent::PerformedTechnique {
                technique,
                target,
                move_cost,
            },
        );
        #[cfg(not(feature = "lua"))]
        let _ = (slot, technique, target, move_cost);
    }

    pub(in crate::world) fn lua_on_shoot(
        &mut self,
        target: Point,
        shots: i32,
        gun: &str,
        ammo: Option<&str>,
    ) {
        #[cfg(feature = "lua")]
        self.lua_notify_creature(CreatureEvent::Shoot {
            target: (i32::from(target.x), i32::from(target.y), 0),
            shots,
            gun,
            ammo,
        });
        #[cfg(not(feature = "lua"))]
        let _ = (target, shots, gun, ammo);
    }

    pub(in crate::world) fn lua_on_throw(&mut self, target: Point, from: Point, thrown: &str) {
        #[cfg(feature = "lua")]
        self.lua_notify_creature(CreatureEvent::Throw {
            target: (i32::from(target.x), i32::from(target.y), 0),
            from: (i32::from(from.x), i32::from(from.y), 0),
            thrown,
        });
        #[cfg(not(feature = "lua"))]
        let _ = (target, from, thrown);
    }

    pub(in crate::world) fn lua_allow_spell_cast(&mut self, spell: &str) -> bool {
        #[cfg(feature = "lua")]
        {
            self.lua_ask_creature(CreatureEvent::SpellTryCast { spell })
                && self.lua_spell_try(spell)
        }
        #[cfg(not(feature = "lua"))]
        {
            let _ = spell;
            true
        }
    }

    pub(in crate::world) fn lua_on_spell_cast(&mut self, spell: &str, target: Point) {
        #[cfg(feature = "lua")]
        {
            self.lua_notify_creature(CreatureEvent::SpellCast {
                spell,
                target: (i32::from(target.x), i32::from(target.y), 0),
            });
            self.lua_spell_cast(spell, target);
        }
        #[cfg(not(feature = "lua"))]
        let _ = (spell, target);
    }
}

/// Ask `on_monster_try_evolve`. The upgrade of a monster happens while the
/// world is lent out, so the caller takes the session and gives it back.
#[cfg(feature = "lua")]
pub(in crate::world) fn ask_evolve(
    session: Option<&mut crate::mods::Session>,
    monster: &str,
    from: &str,
    into: &str,
) -> Option<String> {
    let as_planned = Some(into.to_owned());
    let Some(session) = session else {
        return as_planned;
    };
    let event = Event::Creature(CreatureEvent::MonsterTryEvolve {
        monster,
        from,
        into,
    });
    match session.ask(event, Stop::Early) {
        Ok(reply) if !reply.allowed => None,
        // A hook may name another form. The caller checks that it exists.
        Ok(reply) => reply
            .values
            .into_iter()
            .find_map(|(key, value)| match value {
                Answer::Text(id) if key == "into" => Some(id),
                _ => None,
            })
            .or(as_planned),
        Err(e) => {
            session.report_error(e);
            as_planned
        }
    }
}

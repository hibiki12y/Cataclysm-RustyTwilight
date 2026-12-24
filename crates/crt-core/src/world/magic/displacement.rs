//! Displaced actors retain their current wounds and identities. Stop short
//! of an occupied tile and apply the unused impulse as impact damage at walls.
use super::{
    DamageReport, Outcome, Point, Spell, SpellEffect, SpellHit, SpellPreview, SpellReport, World,
};
use crate::{DamageType, MonsterAttitude};
use anyhow::{ensure, Context, Result};

impl World<'_> {
    fn move_target(&self, spell: &Spell, p: Point) -> Option<usize> {
        let rules = spell.rules.as_ref()?;
        self.zombies.iter().position(|m| {
            m.position == p
                && Some(m.spawn_index) != self.ridden_slot()
                && (rules.targets.is_empty() || rules.targets.iter().any(|id| id == m.kind.id()))
                && !m.definition.is_some_and(|d| d.flags.contains("IMMOBILE"))
                && match m.attitude(self.player) {
                    MonsterAttitude::Attack => spell.targets.contains("hostile"),
                    MonsterAttitude::Friend => spell.targets.contains("ally"),
                    _ => false,
                }
        })
    }
    pub(super) fn swap_target(&self, spell: &Spell, p: Point) -> bool {
        if self.boarded_vehicle().is_some()
            || self.is_riding()
            || p == self.player
            || self.map.standing_cost(p).is_none()
            || self.vehicle_at(p).is_some()
            || self.npc_at(p).is_some()
        {
            return false;
        }
        if let Some(i) = self.move_target(spell, p) {
            return self.map.at(self.player).is_some_and(|cell| {
                self.zombies[i]
                    .definition
                    .map_or(true, |d| d.allows_water_depth(cell))
            });
        }
        spell.targets.contains("ground") && self.free_square(p)
    }
    fn dash_end(&self, p: Point) -> Option<Point> {
        self.player
            .line_to(p)
            .take_while(|&q| self.free_square(q))
            .last()
    }
    pub(super) fn displacement_target(&self, spell: &Spell, p: Point) -> bool {
        match spell.effect {
            Some(SpellEffect::Dash) => {
                !self.is_riding() && self.boarded_vehicle().is_none() && self.dash_end(p).is_some()
            }
            Some(SpellEffect::Swap) => self.swap_target(spell, p),
            Some(SpellEffect::Push) => {
                self.move_target(spell, p).is_some()
                    && (spell.power(0).0 > 0 || self.distance_to(self.player, p) > 1)
            }
            _ => false,
        }
    }
    /// A strike can kill its target before the caster trades places with it.
    /// The death may break the floor or push somebody else onto the square,
    /// who then has to stand where the caster stood. It may also kill the
    /// caster, who then stays where they fell.
    pub(super) fn follow_strike(&mut self, p: Point) -> Result<()> {
        let here = self.map.at(self.player).context("caster off the map")?;
        let mut occupants = self.zombies.iter().filter(|m| m.position == p);
        let trades = self.hp > 0
            && self.map.standing_cost(p).is_some()
            && occupants.all(|m| m.definition.map_or(true, |d| d.allows_water_depth(here)));
        if self.in_wave(1) && !trades {
            return Ok(());
        }
        self.swap_spell_position(p)
    }
    pub(super) fn swap_spell_position(&mut self, p: Point) -> Result<()> {
        if let Some(i) = self.zombies.iter().position(|m| m.position == p) {
            self.zombies[i].position = self.player;
            self.zombies[i].timers.release_grip();
            self.enter_monster_web(i);
        }
        ensure!(self.free_square(p), "invalid spell landing");
        self.arrive(p);
        self.running = false;
        self.reset_aim();
        self.refresh_senses();
        Ok(())
    }
    pub(super) fn displace(
        &mut self,
        spell: &Spell,
        cast: SpellPreview,
        power: i32,
        result: &mut SpellReport,
    ) -> Result<()> {
        let p = cast.target;
        if spell.effect == Some(SpellEffect::Swap) {
            return self.swap_spell_position(p);
        }
        if spell.effect == Some(SpellEffect::Dash) {
            let end = self.dash_end(p).context("blocked dash")?;
            return self.swap_spell_position(end);
        }
        let i = self
            .move_target(spell, p)
            .context("missing displacement target")?;
        let dx = f64::from(p.x) - f64::from(self.player.x);
        let dy = f64::from(p.y) - f64::from(self.player.y);
        let length = dx.hypot(dy).max(1.);
        let distance = f64::from(power).clamp(-length, 65535.);
        let endpoint = |origin, component: f64| {
            (f64::from(origin) + component * distance / length)
                .round()
                .clamp(0., 65535.) as u16
        };
        let destination = Point {
            x: endpoint(p.x, dx),
            y: endpoint(p.y, dy),
        };
        let mut left = power.unsigned_abs().min(65535) as u16;
        for q in p.line_to(destination) {
            let Some(cell) = self.map.at(q) else { break };
            if cell.move_cost().is_none() || self.vehicle_at(q).is_some() {
                let raw = left.saturating_mul(10);
                let damage = DamageReport {
                    kind: DamageType::Bash,
                    raw,
                    blocked: 0,
                    dealt: raw.min(self.zombies[i].hp),
                    flared: crate::world::Flared::None,
                };
                let monster = self.zombies[i].kind.id().to_owned();
                let position = self.zombies[i].position;
                let by = crate::world::mood::Culprit::Character;
                let outcome = self.land_harm(i, by, |world| {
                    world.damage_monster_rows(i, u32::from(raw), &[damage])
                });
                ensure!(outcome != Outcome::Blocked, "cannot place collision loot");
                result.hits.push(SpellHit {
                    position,
                    monster,
                    damage,
                    additional_damage: vec![],
                    killed: outcome == Outcome::Killed,
                });
                break;
            }
            if !self.free_square(q)
                || self.zombies[i]
                    .definition
                    .is_some_and(|d| !d.allows_water_depth(cell))
            {
                break;
            }
            self.zombies[i].position = q;
            self.enter_monster_web(i);
            self.zombies[i].timers.release_grip();
            left = left.saturating_sub(1);
        }
        Ok(())
    }
}

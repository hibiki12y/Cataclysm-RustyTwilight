//! Fire that a blow or a round starts on a creature or on the ground it
//! meets: heat damage, volatile bodies, incendiary and igniting rounds, and
//! cover, webs and fuel that a burning shot touches.

use crate::{
    catalog::FlightTags,
    world::{gates, Flared},
    AttackReport, DamageType, FieldKind, Point, World, MOVES_PER_TURN,
};

const SECOND: u64 = MOVES_PER_TURN as u64;

/// BN `Creature::cmat_flammable`.
const KINDLING: [&str; 5] = ["veggy", "cotton", "wool", "paper", "wood"];

impl World<'_> {
    fn can_burn(&self, index: usize) -> bool {
        self.lifecycle.is_some()
            && self
                .monster_definition(self.zombies[index].kind)
                .is_some_and(crate::MonsterDefinition::flammable)
    }

    /// Set a creature alight for whole seconds, or feed the fire that it
    /// already carries. A creature that cannot burn is left alone.
    pub(in crate::world) fn light_monster(&mut self, index: usize, seconds: u16) -> bool {
        if !self.can_burn(index) {
            return false;
        }
        self.ignite_monster(index, seconds);
        let until = &mut self.zombies[index].timers.burning_until;
        *until = until.next_multiple_of(SECOND);
        true
    }

    /// BN `Creature::deal_damage_handle_type` for what stays of a blow after
    /// armor, and the volatile bodies of `monster::deal_damage`. Heat sets a
    /// creature alight with the chance `min(d, 101) / 101`. A volatile one
    /// always burns from heat, and a quarter of such blows do ten times the
    /// damage. A bullet does that to it one time in sixteen and a current one
    /// time in eight, and then it burns too. Returns whether anything
    /// changed, so that a refused blow can take it back.
    pub(in crate::world) fn flare_monster(
        &mut self,
        index: usize,
        report: &mut AttackReport,
    ) -> bool {
        if !self.in_wave(gates::COMBAT_BURNING_AMMO)
            || !self.combat_enabled()
            || report.damage.is_empty()
        {
            return false;
        }
        let volatile = self.zombies[index].has_monster_flag("VOLATILE");
        let mut rolls = self.combat_state().rolls;
        let mut seconds = None;
        let mut changed = false;
        for row in report.damage.iter_mut().filter(|row| row.dealt > 0) {
            let (lit, tenfold) = match (row.kind, volatile) {
                (DamageType::Heat, false) => {
                    (rolls.below(101) < u64::from(row.dealt.min(101)), false)
                }
                (DamageType::Heat, true) => (true, rolls.below(4) == 0),
                (DamageType::Bullet, true) => {
                    let hit = rolls.below(16) == 0;
                    (hit, hit)
                }
                (DamageType::Electric, true) => {
                    let hit = rolls.below(8) == 0;
                    (hit, hit)
                }
                _ => (false, false),
            };
            if tenfold {
                row.dealt = row.dealt.saturating_mul(10);
                row.flared = Flared::Tenfold;
                changed = true;
            } else if lit {
                row.flared = Flared::Lit;
                changed = true;
            }
            if lit {
                seconds = Some(1 + rolls.below(3) as u16);
            }
        }
        self.combat_state().rolls = rolls;
        if let Some(seconds) = seconds {
            if !self.light_monster(index, seconds) {
                for row in &mut report.damage {
                    if row.flared == Flared::Lit {
                        row.flared = Flared::None;
                    }
                }
            }
        }
        changed
    }

    /// BN `Creature::deal_projectile_attack`: an incendiary round sets
    /// kindling alight for a short time and flesh now and then. A round with
    /// IGNITE always does, for longer.
    pub(in crate::world) fn ignite_by_round(&mut self, index: usize, tags: FlightTags) {
        if !self.in_wave(gates::COMBAT_BURNING_AMMO)
            || !self.combat_enabled()
            || !(tags.incendiary || tags.ignite)
        {
            return;
        }
        let Some((kindling, flesh)) = self.monster_defenses(&self.zombies[index]).map(|profile| {
            let has = |id: &str| profile.materials.contains(id);
            (
                KINDLING.iter().any(|id| has(id)),
                has("flesh") || has("iflesh"),
            )
        }) else {
            return;
        };
        let mut rolls = self.combat_state().rolls;
        let seconds = match (tags.incendiary, kindling, flesh) {
            (true, true, _) => 2 + rolls.below(5) as u16,
            (true, false, true) if rolls.below(4) == 0 => 1 + rolls.below(4) as u16,
            (false, true, _) => 6,
            (false, false, true) => 10,
            _ => 0,
        };
        self.combat_state().rolls = rolls;
        if seconds > 0 {
            self.light_monster(index, seconds);
        }
    }

    /// A burning shot has met cover that burns.
    pub(in crate::world) fn light_cover(&mut self, p: Point) {
        if self.in_wave(gates::COMBAT_BURNING_AMMO) && self.environment.is_some() {
            self.place_field_area(FieldKind::Fire, vec![(p, 1)]);
        }
    }

    /// A burning shot passes a square: a web burns away and fuel catches.
    pub(in crate::world) fn scorch_square(&mut self, p: Point) {
        if !self.in_wave(gates::COMBAT_BURNING_AMMO) || self.environment.is_none() {
            return;
        }
        if self.field_at(p, FieldKind::Web) > 0 {
            self.remove_web(p);
            self.place_field_area(FieldKind::Fire, vec![(p, 1)]);
            return;
        }
        let catalog = self.map.catalog();
        let fuel = self
            .fields_at(p)
            .any(|(kind, _)| catalog.climate.fields[&kind].nature.flammable);
        if fuel {
            self.light_fire(p);
        }
    }
}

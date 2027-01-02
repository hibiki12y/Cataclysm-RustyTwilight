//! Monster movement trails (`ACIDTRAIL`, `SHORTACIDTRAIL`, `SLUDGETRAIL`,
//! `DRIPS_NAPALM`, `DRIPS_GASOLINE`) and periodic `emit_fields` emissions.
//!
//! Matches BN `monster::move_to` (`src/monmove.cpp:2668-2705`) and
//! `monster::process_turn` (`src/monster.cpp:3568-3584`), using `World::emit_field`
//! from `w-emit`. Gated strictly on `gates::COMBAT_MONSTER_TRAILS`.

use super::{Monster, World, SECOND};
use crate::{fingerprint::Fingerprint, random::Random, world::gates, FieldKind, Point};
use anyhow::{ensure, Context, Result};

fn trail_rolls(seed: u64, slot: usize, now: u64, pos: Point, tag: u8) -> Random {
    let mut hash = Fingerprint::new();
    let key = ("monster trail", seed, slot, now, pos.x, pos.y, tag);
    hash.record(&key).expect("plain values");
    Random(hash.finish())
}

impl World<'_> {
    /// Drop trail fields or leaking fuel items after a monster steps onto its
    /// current square. No-op before `gates::COMBAT_MONSTER_TRAILS` or without
    /// an environment.
    pub(in crate::world) fn drop_monster_trail(&mut self, index: usize, now: u64) {
        if !self.in_wave(gates::COMBAT_MONSTER_TRAILS)
            || self.environment.is_none()
            || index >= self.zombies.len()
            || self.zombies[index].hp == 0
        {
            return;
        }
        let pos = self.zombies[index].position;
        if self.map.at(pos).is_none() {
            return;
        }
        let slot = self.zombies[index].spawn_index;
        let kind_id = self.zombies[index].kind.id();
        let Some(def) = self.map.catalog().monster_definition(kind_id) else {
            return;
        };
        let acid = def.flags.contains("ACIDTRAIL");
        let short_acid = def.flags.contains("SHORTACIDTRAIL");
        let sludge = def.flags.contains("SLUDGETRAIL");
        let drips_napalm = def.flags.contains("DRIPS_NAPALM");
        let drips_gasoline = def.flags.contains("DRIPS_GASOLINE");
        if !(acid || short_acid || sludge || drips_napalm || drips_gasoline) {
            return;
        }
        let seed = self.environment.as_ref().map_or(0, |e| e.seed);
        if acid {
            self.place_field_area(FieldKind::Acid, vec![(pos, 3)]);
        }
        if short_acid && trail_rolls(seed, slot, now, pos, 1).below(5) == 0 {
            self.place_field_area(FieldKind::Acid, vec![(pos, 3)]);
        }
        if sludge {
            let mut cells = vec![(pos, 3)];
            for (dx, dy) in [(-1i32, 0), (1, 0), (0, -1), (0, 1)] {
                let x = i32::from(pos.x) + dx;
                let y = i32::from(pos.y) + dy;
                if x >= 0 && y >= 0 {
                    let p = Point {
                        x: x as u16,
                        y: y as u16,
                    };
                    if self.map.at(p).is_some() {
                        cells.push((p, 2));
                    }
                }
            }
            self.place_field_area(FieldKind::Sludge, cells);
        }
        if drips_napalm && trail_rolls(seed, slot, now, pos, 2).below(10) == 0 {
            let tank = self.zombies[index]
                .ammunition()
                .get("pressurized_tank")
                .copied()
                .unwrap_or(0);
            if tank >= 50 {
                let mut ammo = self.zombies[index].ammunition().into_owned();
                if tank == 50 {
                    ammo.remove("pressurized_tank");
                } else {
                    ammo.insert("pressurized_tank".to_owned(), tank - 50);
                }
                self.zombies[index].set_ammunition(ammo);
                if let Some(napalm) = self.map.catalog().item_kind("napalm") {
                    let _ = self.place_loose_liquid(pos, napalm, 50, None);
                }
            }
        }
        if drips_gasoline && trail_rolls(seed, slot, now, pos, 3).below(5) == 0 {
            if let Some(gasoline) = self.map.catalog().item_kind("gasoline") {
                let _ = self.place_loose_liquid(pos, gasoline, 1, None);
            }
        }
    }

    /// Run periodic `emit_fields` for living monsters on the active floor on
    /// each calendar second. Deterministic across split vs single waits.
    pub(in crate::world) fn advance_emissions(&mut self, now: u64) {
        if !self.in_wave(gates::COMBAT_MONSTER_TRAILS) || self.environment.is_none() {
            return;
        }
        let mut due: Vec<(Point, String)> = Vec::new();
        for index in 0..self.zombies.len() {
            if self.zombies[index].hp == 0 {
                continue;
            }
            let pos = self.zombies[index].position;
            let entries: Vec<(String, u32)> = {
                let Some(def) = self.monster_def(&self.zombies[index]) else {
                    continue;
                };
                if def.traits.emissions.is_empty() {
                    continue;
                }
                def.traits
                    .emissions
                    .iter()
                    .map(|(id, &secs)| (id.clone(), secs))
                    .collect()
            };
            for (emit_id, delay_secs) in entries {
                let period = u64::from(delay_secs.max(1)) * SECOND;
                let ready = self.zombies[index]
                    .timers
                    .emits
                    .get(&emit_id)
                    .map_or(true, |&next| next <= now);
                if ready {
                    self.zombies[index]
                        .timers
                        .emits
                        .insert(emit_id.clone(), now.saturating_add(period));
                    if emit_id == "emit_shock_cloud"
                        && self.in_wave(gates::COMBAT_EMP_ELECTRIC_FIELD)
                        && self.zombies[index].has_state(crate::MonsterCondition::Emp, now)
                    {
                        continue;
                    }
                    due.push((pos, emit_id));
                }
            }
        }
        for (pos, emit_id) in due {
            self.emit_field(pos, &emit_id, 1.0);
        }
    }

    /// Validate persisted `emit_fields` deadlines during snapshot restore.
    pub(in crate::world) fn validate_emits(&self, actor: &Monster<'_>, now: u64) -> Result<()> {
        if actor.timers.emits.is_empty() {
            return Ok(());
        }
        ensure!(
            self.in_wave(gates::COMBAT_MONSTER_TRAILS),
            "unexpected monster emission clock"
        );
        let def = self
            .monster_def(actor)
            .context("missing monster definition for emissions")?;
        for (id, &due) in &actor.timers.emits {
            let &delay = def
                .traits
                .emissions
                .get(id)
                .with_context(|| format!("unknown monster emission {id}"))?;
            let period = u64::from(delay.max(1)) * SECOND;
            ensure!(
                due <= now.saturating_add(period),
                "invalid monster emission deadline"
            );
        }
        Ok(())
    }
}

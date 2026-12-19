//! Resolve only mapgen-derived item modifiers. Profession equipment, imports,
//! crafting and abandoned gear must retain their original ammunition and dirt.
use super::{
    ammunition::{Ammunition, Load},
    Item, World,
};
use crate::{mapgen::GunModifier, random::Random, GunStats};
use anyhow::Result;

fn pick([a, b]: [i32; 2], rng: &mut Random) -> u16 {
    let range = a.abs_diff(b);
    let n = i64::from(a.min(b))
        + if range == 0 {
            0
        } else {
            rng.below(u64::from(range) + 1) as i64
        };
    n.clamp(0, i64::from(u16::MAX)) as u16
}

impl Ammunition {
    pub(super) fn import_ground(&mut self, incoming: Self, offset: u64) {
        for (id, mut parts) in incoming.mods {
            for p in &mut parts {
                p.id += offset;
            }
            self.mods.insert(id + offset, parts);
        }
        for (id, mut mag) in incoming.installed {
            mag.id += offset;
            self.installed.insert(id + offset, mag);
        }
        self.loads.extend(
            incoming
                .loads
                .into_iter()
                .map(|(id, val)| (id + offset, val)),
        );
        self.modes.extend(
            incoming
                .modes
                .into_iter()
                .map(|(id, mode)| (id + offset, mode)),
        );
        self.condition.extend(
            incoming
                .condition
                .into_iter()
                .map(|(id, val)| (id + offset, val)),
        );
    }
}

impl World<'_> {
    pub(in crate::world) fn prepare_found_guns(&mut self) -> Result<()> {
        for (first, count, found) in std::mem::take(&mut self.items.found) {
            let mut rng = Random(found.seed ^ 0x666f_756e_645f_676e);
            for n in 0..count {
                let id = first + u64::from(n);
                let Some((_, batch)) = self.items.batch(id) else {
                    continue;
                };
                for rule in &found.modifiers {
                    self.apply_gun_modifier(id, batch.kind, rule, &mut rng)?;
                }
            }
        }
        Ok(())
    }

    fn apply_gun_modifier(
        &mut self,
        id: u64,
        kind: Item,
        rule: &GunModifier,
        rng: &mut Random,
    ) -> Result<()> {
        let data = self.map.catalog();
        let Some(def) = data.definition_for_item(kind) else {
            return Ok(());
        };
        let gun = data.gun_stats(kind);
        let mag = data.magazine_stats(kind);
        if gun.is_none() && mag.is_none() {
            return Ok(());
        }
        self.items.isolate(id).damage = u32::from(pick(rule.damage, rng)).min(def.max_damage);
        if gun.is_some_and(|g| !g.reliability.primitive && !g.reliability.non_fouling) {
            let dirt = pick(rule.dirt, rng).min(10_000);
            let unlubricated =
                dirt == 0 && rng.below(10) == 0 && !def.flags.contains("NEEDS_NO_LUBE");
            let mut state = self
                .items
                .ammo
                .condition
                .get(&id)
                .copied()
                .unwrap_or_default();
            if dirt > 0 {
                state.dirt = dirt;
            }
            state.unlubricated |= unlubricated;
            self.set_gun_condition(id, state);
        }
        let existing = self.items.ammo.installed.get(&id).copied();
        let default_mag = gun.and_then(|g| {
            g.default_magazine
                .as_deref()
                .and_then(|name| data.item_kind(name))
                .filter(|&m| {
                    g.accepts_magazine(data.item_id(m))
                        && data.magazine_stats(m).is_some()
                        && !data
                            .definition_for_item(m)
                            .is_some_and(|d| d.flags.contains("SPEEDLOADER"))
                })
        });
        let existing_mag = existing.map(|m| m.batch.kind);
        let capacity = mag
            .map(|m| m.capacity)
            .or_else(|| {
                existing_mag
                    .or(default_mag)
                    .and_then(|m| data.magazine_stats(m).map(|s| s.capacity))
            })
            .or_else(|| gun.map(|g| g.clip_size))
            .unwrap_or(0);
        let charges = match rule.charges {
            [-1, -1] => None,
            [lo, -1] => Some(pick(
                [lo.min(i32::from(capacity)), i32::from(capacity)],
                rng,
            )),
            [lo, hi] => Some(pick([lo.max(0).min(hi), hi], rng)),
        };
        let auto_load = rng.below(100) < u64::from(rule.ammo)
            && charges.is_none()
            && !self
                .items
                .ammo
                .loads
                .contains_key(&existing.map_or(id, |m| m.id));
        let spawn_mag = rng.below(100) < u64::from(rule.magazine);
        let load = auto_load || charges.is_some_and(|n| n > 0);
        let ammo = if !load {
            None
        } else if let Some(name) = &rule.ammo_item {
            data.item_kind(name)
        } else if let Some(group) = &rule.ammo_group {
            data.item_groups
                .roll(group, rng, &mut usize::from(u16::MAX))?
                .first()
                .and_then(|(name, _)| data.item_kind(name))
        } else {
            gun.and_then(|g| g.default_ammo.as_deref())
                .or_else(|| mag.and_then(|m| m.default_ammo.as_deref()))
                .and_then(|name| data.item_kind(name))
        };
        let mut holder = existing.map_or(id, |m| m.id);
        let mut installed = existing_mag;
        if let (Some(gun), Some(default)) = (
            gun,
            default_mag.filter(|_| existing.is_none() && (spawn_mag || ammo.is_some())),
        ) {
            // A positive explicit count can require a larger compatible magazine.
            let selected = self.found_magazine(gun, default, ammo, charges.unwrap_or(0));
            if spawn_mag || ammo.is_some_and(|a| self.accepts_round(gun, Some(selected), a)) {
                holder = self.insert_items(selected, 1, None)?;
                self.install_magazine(id, holder);
                installed = Some(selected);
            }
        }
        let Some(ammo) = ammo else { return Ok(()) };
        let Some(round) = data.ammo_stats(ammo) else {
            return Ok(());
        };
        if !gun.is_some_and(|g| self.accepts_round(g, installed, ammo))
            && !mag.is_some_and(|m| m.accepts_ammo(round))
        {
            return Ok(());
        }
        let inserted = installed.and_then(|m| data.magazine_stats(m));
        let capacity = inserted.map_or(capacity, |m| m.capacity);
        let rounds = charges
            .or_else(|| {
                inserted
                    .filter(|m| m.count > 0 && !spawn_mag && existing.is_none())
                    .map(|m| m.count)
            })
            .unwrap_or(capacity)
            .min(capacity);
        if rounds > 0 {
            self.items.ammo.loads.insert(holder, Load { ammo, rounds });
        }
        Ok(())
    }

    fn found_magazine(
        &self,
        gun: &GunStats,
        default: Item,
        ammo: Option<Item>,
        charges: u16,
    ) -> Item {
        let data = self.map.catalog();
        let Some(ammo) = ammo else { return default };
        if data
            .magazine_stats(default)
            .is_some_and(|m| m.capacity >= charges)
        {
            return default;
        }
        gun.magazines
            .values()
            .flatten()
            .filter_map(|name| {
                let kind = data.item_kind(name)?;
                let capacity = data.magazine_stats(kind)?.capacity;
                self.accepts_round(gun, Some(kind), ammo).then_some((
                    capacity < charges,
                    capacity.abs_diff(charges),
                    name,
                    kind,
                ))
            })
            .min()
            .map_or(default, |(_, _, _, kind)| kind)
    }
}

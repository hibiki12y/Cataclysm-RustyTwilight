//! Trigger the wheel-specific branch of a trap without applying its foot
//! action. Save one contact for the HUD and keep the wheel dice independent.
use super::{index, Deserialize, Point, Random, Serialize, State, Trap, World};
use crate::{fingerprint::Fingerprint, TrapDrop};
use anyhow::{ensure, Context, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WheelState {
    rolls: Random,
    pub(super) last: Option<WheelHit>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WheelHit {
    pub vehicle: u32,
    pub zone: String,
    pub position: Point,
    pub part: usize,
    pub before: u16,
    pub after: u16,
    pub exploded: bool,
    /// A spent hidden trap cannot be identified just from a loud bang.
    pub identified: Option<String>,
}

impl<'a> World<'a> {
    pub fn enable_vehicle_hazards(&mut self, seed: u64) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.hp > 0
                && self.traps_enabled()
                && !self.vehicle_hazards_enabled(),
            "wheel traps require a fresh trap campaign"
        );
        let mut hash = Fingerprint::new();
        hash.record(&(
            self.trap_rules_hash(),
            seed,
            self.vehicle_protection_hash()?,
        ))?;
        let data = self.map.catalog();
        for trap in data.traps() {
            if let Some(action) = &trap.vehicle_data {
                hash.record(&(&trap.id, action))?;
                for entry in &action.spawn_items {
                    hash.record(&data.item_definition(entry.contents().0))?;
                }
            }
        }
        let state = self.traps.as_mut().expect("enabled");
        state.rules = hash.finish();
        state.wheels = Some(WheelState {
            rolls: Random(seed ^ 0x7768_6565_6c73_0001),
            last: None,
        });
        Ok(())
    }
    pub fn vehicle_hazards_enabled(&self) -> bool {
        self.traps
            .as_ref()
            .is_some_and(|state| state.wheels.is_some())
    }
    pub fn wheel_hit(&self) -> Option<&WheelHit> {
        self.traps.as_ref()?.wheels.as_ref()?.last.as_ref()
    }
    /// Forget the contact when its drive report is replaced by other news.
    pub fn clear_wheel_hit(&mut self) {
        if let Some(state) = self.traps.as_mut().and_then(|s| s.wheels.as_mut()) {
            state.last = None;
        }
    }
    pub(in crate::world) fn note_wheel_hit(&mut self, hit: WheelHit) {
        let state = self
            .traps
            .as_mut()
            .and_then(|s| s.wheels.as_mut())
            .expect("enabled");
        if state.last.as_ref().is_some_and(|old| {
            old.exploded && !hit.exploded || old.after == 0 && hit.after != 0 && !hit.exploded
        }) {
            return;
        }
        state.last = Some(hit);
    }

    pub(in crate::world) fn has_wheel_trap(&self, p: Point) -> bool {
        self.trap_area()
            .and_then(|a| a.active(&self.map, p))
            .and_then(|t| t.vehicle_data.as_ref())
            .is_some_and(|v| !v.is_falling)
    }
    pub(in crate::world) fn trip_wheel(&mut self, p: Point) -> Result<Option<(&'a Trap, bool)>> {
        let Some(state) = self
            .traps
            .as_ref()
            .filter(|s| !s.preview && s.wheels.is_some())
        else {
            return Ok(None);
        };
        let Some(trap) = state
            .areas
            .get(self.active_zone())
            .and_then(|area| area.active(&self.map, p))
        else {
            return Ok(None);
        };
        let Some(action) = trap.vehicle_data.as_ref().filter(|v| !v.is_falling) else {
            return Ok(None);
        };
        let rolls = &mut self.traps.as_mut().unwrap().wheels.as_mut().unwrap().rolls;
        if rolls.below(100) >= u64::from(action.chance) {
            return Ok(None);
        }
        let mut drops = vec![];
        for item in &action.spawn_items {
            let (name, n) = item.contents();
            let quantity = n as u16 + u16::from(n.fract() > 0.0 && rolls.uniform() < n.fract());
            if quantity > 0 {
                drops.push(TrapDrop {
                    item: name.into(),
                    quantity,
                    charges: 1,
                });
            }
        }
        let seen = self.can_see(p);
        let known = self.known_trap(p).is_some();
        let key = index(&self.map, p);
        let terrain = self.map.at(p).is_some_and(|c| c.terrain.trap.is_some());
        let successor = action
            .set_trap
            .as_deref()
            .and_then(|next| self.map.catalog().trap(next));
        let mut remains = true;
        let area = self.trap_area_mut();
        if !terrain {
            if let Some(next) = successor {
                ensure!(
                    next.vehicle_data
                        .as_ref()
                        .map_or(true, |v| v.set_trap.is_none()),
                    "cyclic wheel trap"
                );
                let i = area
                    .replaced
                    .binary_search_by_key(&key, |r| r.0)
                    .err()
                    .context("trap already replaced")?;
                area.replaced.insert(i, (key, next.id.clone()));
                area.placed.insert(key, next.id.clone());
                if let Ok(i) = area.known.binary_search_by_key(&key, |r| r.0) {
                    area.known.remove(i);
                }
            } else if action.do_explosion || action.remove_trap || action.set_trap.is_some() {
                area.remove(key);
                remains = false;
            }
        }
        if remains && (known || seen) {
            area.remember(
                key,
                if terrain {
                    trap
                } else {
                    successor.unwrap_or(trap)
                },
            );
        }
        self.trap_drops(p, &drops)?;
        if action.sound_volume > 0 {
            self.noise(p, action.sound_volume, self.elapsed_moves);
        }
        Ok(Some((
            trap,
            !trap.always_invisible && (known || remains && seen),
        )))
    }

    pub(super) fn check_wheel_state(&self, saved: &State) -> Result<()> {
        ensure!(
            saved.wheels.is_some() == self.vehicle_hazards_enabled(),
            "wheel rules changed"
        );
        let Some(hit) = saved.wheels.as_ref().and_then(|w| w.last.as_ref()) else {
            return Ok(());
        };
        let vehicle = self
            .boarded_vehicle()
            .filter(|v| v.id == hit.vehicle)
            .context("wheel hit without driver")?;
        let part = vehicle.parts.get(hit.part).context("missing wheel")?;
        let map = self
            .zone_map(&hit.zone)
            .context("missing wheel trap area")?;
        let cell = map.at(hit.position).context("wheel outside map")?;
        let area = &saved.areas[&hit.zone];
        let key = index(map, hit.position);
        let original = cell.terrain.trap.as_deref().or_else(|| {
            area.installed
                .iter()
                .find_map(|entry| entry.original(map, hit.position))
                .or_else(|| {
                    map.initial_traps()
                        .iter()
                        .find(|t| t.position == hit.position)
                        .map(|t| t.id)
                })
        });
        let matches = |id: &str| {
            let Some(trap) = map.catalog().trap(id) else {
                return false;
            };
            let Some(action) = &trap.vehicle_data else {
                return false;
            };
            !action.is_falling
                && action.chance != 0
                && action.do_explosion == hit.exploded
                && hit
                    .identified
                    .as_deref()
                    .map_or(true, |it| it == id && !trap.always_invisible)
                && (hit.exploded || hit.before.saturating_sub(action.damage) == hit.after)
                && (cell.terrain.trap.is_some()
                    || if let Some(next) = &action.set_trap {
                        area.placed.get(&key) == Some(next)
                            || map.catalog().trap(next).is_none()
                                && area.removed.binary_search(&key).is_ok()
                    } else {
                        (action.remove_trap || action.do_explosion)
                            == area.removed.binary_search(&key).is_ok()
                    })
        };
        ensure!(
            self.elapsed_moves > 0
                && hit.before > 0
                && hit.after <= hit.before
                && part.hp <= hit.after
                && self.valid_wheel_health(part, hit.before)
                && (original.is_some_and(matches)
                    || area.placed.get(&key).is_some_and(|id| matches(id))),
            "invalid vehicle trap contact"
        );
        Ok(())
    }
}

//! A local fluid network shares a single liquid family across the plumbed
//! tanks of one 24×24 overmap tile. Only real container charges enter it.

pub(in crate::world) mod dispense;
pub(in crate::world) mod fixtures;
mod network;
pub(in crate::world) mod plumbing;
pub(in crate::world) mod sources;
pub(super) use network::FluidNetworks;
pub(in crate::world) use network::NativeFluids;
pub use network::{FluidOmt, FluidStats};

use super::{ensure, index, point, Deserialize, Map, Point, Result, Serialize, Site, World};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Tank {
    id: String,
    amount: u16,
}

fn capacity(map: &Map<'_>, p: Point, id: &str) -> Option<u16> {
    let ml = map.at(p)?.furniture?.site.tank_ml?;
    let liquid = map.catalog().item_definition(id)?;
    if !matches!(id, "water" | "water_clean" | "acid")
        || !liquid.count_by_charges
        || !liquid.liquid
        || liquid.volume_ml <= 0
    {
        return None;
    }
    Some(
        u16::try_from(u128::from(ml) * u128::from(liquid.stack_size) / liquid.volume_ml as u128)
            .unwrap_or(u16::MAX),
    )
}
fn omt(map: &Map<'_>, p: Point) -> (i32, i32) {
    let [x, y, _] = map
        .absolute_position(p)
        .unwrap_or([i32::from(p.x), i32::from(p.y), 0]);
    (x.div_euclid(24), y.div_euclid(24))
}

impl Site {
    pub(super) fn check_tanks(&self, map: &Map<'_>, enabled: bool) -> Result<()> {
        let len = u32::from(map.width()) * u32::from(map.height());
        let mut networks = std::collections::BTreeMap::new();
        for (&key, tank) in &self.tanks {
            ensure!(
                enabled && key < len && tank.amount > 0,
                "invalid fluid tank"
            );
            let p = point(map, key);
            ensure!(
                capacity(map, p, &tank.id).is_some_and(|n| tank.amount <= n)
                    && *networks.entry(omt(map, p)).or_insert(&tank.id) == &tank.id,
                "invalid fluid supply"
            );
        }
        Ok(())
    }
}

impl World<'_> {
    /// Return the liquid and charge count in an adjacent plumbed tank.
    ///
    /// With the fluid network rules the tank is one window on the store of its
    /// network, and the answer is what that store holds of the tank's liquid.
    pub fn sprinkler_tank(&self, p: Point) -> Option<(&str, u16)> {
        if self.pooled_fluids() {
            return self.plumbed_tank(p);
        }
        if !self.trap_scripts_enabled() {
            return None;
        }
        self.work_square(p).ok()?.furniture?.site.tank_ml?;
        Some(
            self.site()?
                .tanks
                .get(&index(&self.map, p))
                .map_or(("", 0), |t| (&t.id, t.amount)),
        )
    }

    pub fn tank_transfer(&self, p: Point, id: u64) -> u16 {
        if self.pooled_fluids() {
            return self.plumbed_transfer(p, id);
        }
        let Some((_, stored)) = self.sprinkler_tank(p) else {
            return 0;
        };
        let Some(liquid) = self.contents(id) else {
            return 0;
        };
        let kind = self.item_id(liquid.kind);
        if !self
            .instance(id)
            .is_some_and(|it| it.position.is_none() && self.conjured_seconds(id).is_none())
            || self.fluid_at(p).is_some_and(|(name, _)| name != kind)
        {
            return 0;
        }
        capacity(&self.map, p, kind)
            .unwrap_or(0)
            .saturating_sub(stored)
            .min(liquid.charges)
    }

    pub fn supply_sprinkler(&mut self, p: Point, id: u64) -> Result<u16> {
        let n = self.tank_transfer(p, id);
        ensure!(n > 0, "no compatible liquid for this tank");
        if self.pooled_fluids() {
            self.pour_into_network(p, id, n)?;
            return Ok(n);
        }
        let kind = self
            .item_id(self.contents(id).expect("checked vessel").kind)
            .to_owned();
        let key = index(&self.map, p);
        let mut next = self.clone();
        next.remove_liquid_portions(id, n);
        next.site_mut()
            .tanks
            .entry(key)
            .or_insert(Tank {
                id: kind,
                amount: 0,
            })
            .amount += n;
        next.work(self.elapsed_cost(100 * u32::from(n)))?;
        *self = next;
        Ok(n)
    }

    pub(in crate::world) fn fluid_at(&self, p: Point) -> Option<(&str, u16)> {
        if self.pooled_fluids() {
            return self.network_spray(p);
        }
        let mut total = 0u16;
        let mut name = None;
        for (&key, tank) in &self.site()?.tanks {
            if omt(&self.map, point(&self.map, key)) == omt(&self.map, p) {
                name = Some(tank.id.as_str());
                total = total.saturating_add(tank.amount);
            }
        }
        Some((name?, total))
    }

    #[cfg(feature = "lua")]
    pub(in crate::world) fn drain_sprinkler(&mut self, p: Point, mut n: u16) {
        if self.pooled_fluids() {
            self.drain_network_spray(p, n);
            return;
        }
        let mut tanks = std::mem::take(&mut self.site_mut().tanks);
        tanks.retain(|&key, tank| {
            if omt(&self.map, p) == omt(&self.map, point(&self.map, key)) {
                let delta = n.min(tank.amount);
                tank.amount -= delta;
                n -= delta;
            }
            tank.amount > 0
        });
        self.site_mut().tanks = tanks;
        debug_assert_eq!(n, 0);
    }
}

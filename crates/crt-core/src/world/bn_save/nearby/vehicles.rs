//! Rebuild physical mounts, not a new roll of the named prototype. Restore
//! through the fleet validator so saved cargo and every footprint are checked.
mod cables;
mod contents;
mod decks;
pub(super) use decks::{sort_by_floor, Downstairs};
mod links;
pub(super) use links::bubble_corner;
mod parking;
pub(super) use parking::Parking;
mod parts;
mod tanks;
use super::super::{children, count};
use super::{offset, valid_id, Inventory, Point, StartingItem, World};
use crate::{
    vehicles::{Vehicle, VehicleGrab, VehicleIdentity, VehiclePart},
    world::vehicles::VehicleLinks,
    Direction,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The square of what the survivor at `here` holds, if it is of this
/// `object_type`. BN saves it relative to the survivor.
pub(super) fn held_square(here: Point, player: &Value, object: &str) -> Option<Point> {
    let [dx, dy, 0] = <[i16; 3]>::deserialize(&player["grab_point"]).ok()? else {
        return None;
    };
    let beside = player["grab_type"] == object && dx.unsigned_abs().max(dy.unsigned_abs()) == 1;
    beside.then_some(Point {
        x: here.x.checked_add_signed(dx)?,
        y: here.y.checked_add_signed(dy)?,
    })
}

/// The held part of a BN vehicle. Resolve it on the validated fleet with the
/// same choice of intact handles as a manual grab.
pub(super) fn saved_grab(world: &World<'_>, player: &Value) -> Option<VehicleGrab> {
    if player["in_vehicle"] == true || player.get("mounted_creature").is_some() {
        return None;
    }
    let at = held_square(world.player(), player, "OBJECT_VEHICLE")?;
    let car = world.vehicle_at(at)?;
    let part = world
        .grab_handles(car.id)
        .into_iter()
        .find(|&i| car.position(car.parts[i].offset) == Some(at))?;
    Some(VehicleGrab {
        vehicle: car.id,
        part,
    })
}

#[derive(Deserialize)]
pub(super) struct RawVehicle {
    #[serde(rename = "type")]
    prototype: String,
    posx: u16,
    posy: u16,
    #[serde(rename = "faceDir")]
    heading: i32,
    parts: Vec<Part>,
    name: Option<String>,
    owner: Option<String>,
    old_owner: Option<String>,
    theft_time: Option<i64>,
    #[serde(default)]
    labels: Vec<parts::Label>,
    #[serde(flatten)]
    motion: super::boarding::Motion,
    #[serde(flatten)]
    links: links::Raw,
}
#[derive(Deserialize)]
struct Part {
    id: String,
    mount_dx: i16,
    mount_dy: i16,
    /// The deck, since BN 10803.
    #[serde(default)]
    mount_dz: i16,
    base: Value,
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    open: bool,
    #[serde(default)]
    blood: i64,
    /// Where a lamp points against the vehicle, in degrees.
    #[serde(default)]
    direction: i64,
    #[serde(default)]
    items: Vec<Value>,
    #[serde(default)]
    flags: i32,
    passenger_id: Option<i32>,
    #[serde(default)]
    z_offset: i32,
    #[serde(flatten)]
    targets: cables::Targets,
    #[serde(flatten)]
    links: links::RawPart,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::bn_save) struct Parked {
    prototype: String,
    #[serde(skip)]
    pub(super) motion: super::boarding::Motion,
    origin: Point,
    facing: Direction,
    parts: Vec<VehiclePart>,
    battery_j: u64,
    #[serde(skip)]
    clips: Vec<cables::Clip>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cables: Vec<cables::Cable>,
    /// Cables to the stationary grid.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    grid_cables: Vec<cables::GridClip>,
    pub(in crate::world::bn_save) cargo: Vec<StartingItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cargo_parts: Vec<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cooling_parts: Vec<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tank_cooling: Vec<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) identity: Option<VehicleIdentity>,
    #[serde(default, skip_serializing_if = "VehicleLinks::is_empty")]
    pub(super) links: VehicleLinks,
    /// The decks above this one, from the lowest up.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    decks: Vec<Parked>,
    /// The floor of the lowest deck, counted from the floor of the pivot.
    #[serde(skip)]
    floor: i8,
    #[serde(skip)]
    tow_point: Option<super::Abs>,
    /// Raw links can disappear when two clips become a single cable.
    #[serde(skip)]
    anchored: bool,
}

impl RawVehicle {
    pub(super) fn part_count(&self) -> usize {
        self.parts.len()
    }

    pub(super) fn parse(self, at: Point, inventory: &mut Inventory<'_>) -> Result<Parked> {
        use Direction::*;
        const DIR: [Direction; 8] = [
            East, SouthEast, South, SouthWest, West, NorthWest, North, NorthEast,
        ];
        let data = inventory.data.vehicle_catalog()?;
        ensure!(
            data.prototypes().contains_key(&self.prototype)
                && (1..=4096).contains(&self.parts.len()),
            "unknown or empty BN vehicle {}",
            self.prototype
        );
        let owner = self.owner.filter(|v| v != "NULL");
        let old_owner = self.old_owner.filter(|v| v != "NULL");
        let identity = (self.name.is_some()
            || owner.is_some()
            || old_owner.is_some()
            || self.theft_time.is_some())
        .then_some(VehicleIdentity {
            name: self.name,
            owner,
            old_owner,
            theft_time: self.theft_time,
        });
        let shown_only = identity
            .as_ref()
            .is_some_and(|v| v.owner.is_some() || v.old_owner.is_some());
        if shown_only && !inventory.ownership {
            inventory.warnings.insert("Saved vehicle ownership is displayed. Theft and faction penalties are not simulated.".into());
        }
        // BN stores the submap position at pivot_anchor, not mount (0,0).
        let (px, py) = match self.motion.pivot.as_deref() {
            None => (0, 0),
            Some([x, y] | [x, y, _]) => (*x, *y),
            _ => anyhow::bail!("invalid BN vehicle pivot"),
        };
        let engine_on = self.motion.engine_on;
        let (lowest, mut levels) = decks::split(self.parts)?;
        let mut result = Parked {
            identity,
            motion: self.motion,
            prototype: self.prototype,
            origin: offset(at, self.posx, self.posy)?,
            facing: DIR[((self.heading.rem_euclid(360) + 22) / 45) as usize % 8],
            parts: vec![],
            battery_j: 0,
            clips: vec![],
            cables: vec![],
            grid_cables: vec![],
            cargo: vec![],
            cargo_parts: vec![],
            cooling_parts: vec![],
            tank_cooling: vec![],
            links: Default::default(),
            decks: vec![],
            floor: i8::try_from(lowest)?,
            tow_point: None,
            anchored: false,
        };
        let upper = levels.split_off(1);
        let mut labels = self.labels;
        for (level, parts) in (lowest + 1..).zip(upper) {
            let mut deck = result.deck_above();
            deck.read_parts(parts, [px, py], inventory)?;
            deck.label(&mut labels, level, [px, py], inventory)?;
            if !deck.clips.is_empty() {
                deck.clips.clear();
                inventory
                    .warnings
                    .insert("A power cable on an upper deck was left disconnected.".into());
            }
            result.anchored |= deck.anchored;
            // Racks and cables work only on the lowest deck. The people of
            // the others start below.
            deck.motion = Default::default();
            let crew = std::mem::take(&mut deck.links.crew);
            deck.links = VehicleLinks::default();
            deck.links.crew = crew;
            result.decks.push(deck);
        }
        for parts in levels {
            result.read_parts(parts, [px, py], inventory)?;
        }
        result.label(&mut labels, lowest, [px, py], inventory)?;
        let locked = result.motion.is_locked;
        links::read(
            self.links,
            [px, py, lowest],
            locked,
            engine_on,
            &mut result,
            inventory,
        )?;
        inventory.warnings.insert(
            "Vehicle headings use the nearest 45 degrees. Unattended vehicles are parked.".into(),
        );
        Ok(result)
    }
}

impl Parked {
    /// Put the labels of one deck on its parts.
    fn label(
        &mut self,
        labels: &mut Vec<parts::Label>,
        level: i16,
        pivot: [i16; 2],
        inventory: &mut Inventory<'_>,
    ) -> Result<()> {
        let data = inventory.data.vehicle_catalog()?;
        let (own, rest) = std::mem::take(labels)
            .into_iter()
            .partition(|label| label.z == i32::from(level));
        *labels = rest;
        if parts::attach(&mut self.parts, own, pivot, data) {
            inventory
                .warnings
                .insert("A vehicle label without a part was omitted.".into());
        }
        Ok(())
    }

    /// Read the parts of one deck.
    fn read_parts(
        &mut self,
        parts: Vec<Part>,
        [px, py]: [i16; 2],
        inventory: &mut Inventory<'_>,
    ) -> Result<()> {
        let data = inventory.data.vehicle_catalog()?;
        let result = self;
        for p in parts {
            let def = data
                .parts()
                .get(&p.id)
                .with_context(|| format!("unknown BN vehicle part {}", p.id))?;
            // Flags include passengers, animals, racks and grid clips. Keep
            // both ends fixed even when only one side owns the joined link.
            result.anchored |= p.flags != 0
                || p.z_offset != 0
                || def.flags.contains("POWER_TRANSFER")
                || def.flags.contains("TOW_CABLE")
                || def.flags.contains("UNMOUNT_ON_MOVE")
                || def.flags.contains("FLOATS")
                || def.flags.contains("RAIL")
                || def.flags.iter().any(|f| f.starts_with("HARNESS_"));
            ensure!(
                p.base["typeid"] == def.item,
                "BN vehicle part item mismatch"
            );
            let item = inventory
                .data
                .item_definition(&def.item)
                .context("unknown mounted item")?;
            let damage: i32 = p
                .base
                .get("damaged")
                .map(|d| serde_json::from_value(d.clone()))
                .transpose()?
                .unwrap_or(0);
            let max = item
                .durability
                .map_or(4, |d| d.max_damage)
                .max(1)
                .checked_mul(1000)
                .context("invalid BN part durability")?;
            ensure!(
                damage.unsigned_abs() <= max,
                "invalid BN vehicle part damage"
            );
            let hp = def.durability
                - (u64::from(def.durability) * u64::from(damage.max(0) as u32) / u64::from(max))
                    as u16;
            let offset = [
                p.mount_dx
                    .checked_sub(px)
                    .context("BN vehicle pivot outside chassis")?,
                p.mount_dy
                    .checked_sub(py)
                    .context("BN vehicle pivot outside chassis")?,
            ];
            let mut part = VehiclePart::new(p.id, offset, hp);
            let contents = children(&p.base)?;
            if def.flags.contains("POWER_TRANSFER") {
                // A broken or carried grid cable does not conduct.
                let grid = p.flags & 32 != 0;
                if grid && (hp == 0 || p.flags & 4 != 0) {
                    inventory
                        .warnings
                        .insert("Vehicle cables to the stationary grid are inactive.".into());
                } else if let Some((remote, pivot)) = p.targets.endpoints() {
                    ensure!(
                        p.flags & 1 == 0
                            && p.z_offset == 0
                            && p.items.is_empty()
                            && contents.is_empty()
                            && item.tool_capacity > 0
                            && def.item == part.part,
                        "invalid BN vehicle cable mount"
                    );
                    if hp > 0 {
                        // The two active base items are copies of one spool.
                        // A detached spool is inactive with its full length.
                        let mut base = p.base;
                        base["active"] = false.into();
                        base["charges"] = item.tool_capacity.into();
                        if let Some(spool) = inventory.lasting_item(&base, None)? {
                            result.clips.push(cables::Clip {
                                grid,
                                mount: part.offset,
                                remote,
                                pivot,
                                spool,
                            });
                        }
                    }
                    continue;
                } else {
                    inventory
                        .warnings
                        .insert("A BN cable without a saved connection is inactive.".into());
                }
            }
            if let Some(battery) = item.battery {
                let level = match contents {
                    [] => count(&p.base)?.unwrap_or(0),
                    [cell] if cell["typeid"] == "battery" => {
                        inventory.child_charges(cell, battery.capacity)?
                    }
                    _ => anyhow::bail!("invalid BN vehicle battery"),
                };
                ensure!(
                    level <= battery.capacity,
                    "BN vehicle battery over capacity"
                );
                if hp > 0 {
                    result.battery_j += u64::from(level) * 1000;
                    result
                        .links
                        .charged(result.parts.len(), u64::from(level) * 1000);
                }
            } else if def.flags.contains("FLUIDTANK") {
                if let [fuel] = contents {
                    part.fuel = Some(
                        fuel["typeid"]
                            .as_str()
                            .context("missing BN fuel id")?
                            .to_owned(),
                    );
                    // A tank is far wider than a portable vessel: keep
                    // every charge, also the default of a fuel without one.
                    part.charges = inventory.child_charges(fuel, u32::MAX)?;
                    part.liquid = tanks::read(fuel, inventory)?;
                } else {
                    ensure!(contents.is_empty(), "multiple BN vehicle fuels");
                }
            } else {
                contents::read(&mut part, def, &p.base, contents, inventory)?;
            }
            let on = p.enabled;
            if parts::read(&mut part, def, on, p.open, p.blood) {
                inventory.warnings.insert(format!(
                    "This vehicle device starts switched off: {}.",
                    part.part
                ));
            }
            if crate::world::vehicles::lamp_turns(def) {
                let aim = p.direction.rem_euclid(360) as u16;
                part.systems.aim = (aim > 0).then_some(aim);
            }
            let index = result.parts.len();
            p.links.read(p.flags, index, &mut result.links);
            if def.flags.contains("TOW_CABLE") && hp > 0 {
                result.links.cable = inventory.lasting_item(&p.base, None).ok().flatten();
            }
            // map::unboard_vehicle clears the flag but can leave passenger_id.
            if p.flags & 1 != 0 {
                result
                    .motion
                    .claims
                    .push((index, p.passenger_id, p.z_offset));
            }
            if p.enabled && hp > 0 && def.cooler().is_some() {
                if def.flags.contains("FLUIDTANK") {
                    result.tank_cooling.push(index);
                } else {
                    result.cooling_parts.push(index);
                }
            }
            for item in &p.items {
                if let Some(gear) = inventory.lasting_item(item, None)? {
                    result.cargo.push(gear);
                    result.cargo_parts.push(index);
                }
            }
            result.parts.push(part);
        }
        Ok(())
    }
}
impl Parked {
    /// Whether a square is within `reach` of the mount of this vehicle.
    pub(super) fn within(&self, p: Point, reach: u16) -> bool {
        p.x.abs_diff(self.origin.x).max(p.y.abs_diff(self.origin.y)) <= reach
    }

    /// BN saved it standing still with the engine off.
    pub(super) fn parked(&self) -> bool {
        !self.motion.engine_on && self.motion.velocity == 0
    }
    pub(super) fn custom_chassis(&self) -> bool {
        self.prototype == "none"
    }
    pub(super) fn validate(&self, saved: &dyn Fn(Point) -> bool) -> Result<()> {
        ensure!(
            valid_id(&self.prototype)
                && self.identity.as_ref().map_or(true, |v| v
                    .name
                    .iter()
                    .chain(v.owner.iter())
                    .chain(v.old_owner.iter())
                    .all(|s| valid_id(s)))
                && (self.cargo_parts.is_empty() || self.cargo_parts.len() == self.cargo.len())
                && self
                    .cargo_parts
                    .iter()
                    .chain(&self.cooling_parts)
                    .all(|&i| i < self.parts.len())
                && saved(self.origin)
                && (1..=4096).contains(&self.parts.len())
                && self.parts.iter().all(|p| {
                    valid_id(&p.part)
                        && p.fuel.as_deref().map_or(true, valid_id)
                        && p.contents.iter().all(|c| valid_id(&c.id) && c.charges > 0)
                }),
            "invalid BN vehicle"
        );
        for deck in &self.decks {
            ensure!(
                deck.decks.is_empty()
                    && deck.origin == self.origin
                    && deck.facing == self.facing
                    && deck.prototype == self.prototype,
                "invalid BN vehicle decks"
            );
            deck.validate(saved)?;
        }
        Ok(())
    }
    /// `powered` tells whether the batteries of all decks hold anything.
    pub(super) fn materialize(
        &self,
        world: &mut World<'_>,
        id: u32,
        powered: bool,
    ) -> Result<Vehicle> {
        self.validate_tank_switches(world)?;
        let mut cargo_parts = Vec::new();
        let mut cooling_parts = Default::default();
        // Racked parts take their cargo with them, so keep its mounts.
        let racks =
            !self.links.carried.is_empty() && world.in_wave(crate::world::gates::B_VEHICLE_LINKS);
        let cargo = if world.vehicle_refrigeration_enabled() || racks {
            ensure!(
                self.cargo_parts.len() == self.cargo.len(),
                "missing original cargo mounts"
            );
            if world.vehicle_refrigeration_enabled() && powered {
                cooling_parts = self.enabled_coolers().collect();
            }
            let mut cargo = Vec::new();
            for (gear, &index) in self.cargo.iter().zip(&self.cargo_parts) {
                cargo.extend(world.place_bn_stack(world.player(), std::slice::from_ref(gear))?);
                cargo_parts.resize(cargo.len(), index);
            }
            cargo
        } else {
            world.place_bn_stack(world.player(), &self.cargo)?
        };
        for &item in &cargo {
            world.store_cargo(item)?;
        }
        Ok(Vehicle {
            cargo,
            cargo_parts,
            cooling_parts,
            zone: world.active_zone().to_owned(),
            ..self.chassis_for(id, world.wave())
        })
    }
    /// A fresh import reads BN's original squares using the current wave.
    pub(super) fn chassis(&self, id: u32) -> Vehicle {
        self.chassis_for(id, Some(crate::Wave::CURRENT))
    }
    /// A checkpoint may contain an import made under earlier mount rules.
    pub(super) fn chassis_for(&self, id: u32, wave: Option<crate::Wave>) -> Vehicle {
        Vehicle {
            rotation: crate::vehicles::MountRotation::of(wave),
            identity: self.identity.clone(),
            parts: self.parts.clone(),
            battery_j: self.battery_j,
            ..Vehicle::new(id, &self.prototype, "", self.origin, self.facing)
        }
    }
}

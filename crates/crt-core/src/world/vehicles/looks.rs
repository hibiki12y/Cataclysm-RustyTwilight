//! What the map shows of a vehicle, after BN `cata_tiles::draw_vpart`.
use super::{
    data::PartDefinition,
    systems::{Case, System},
    Vehicle, VehicleCatalog,
};
use crate::{Direction, Point, World};
use anyhow::{ensure, Context, Result};

/// The first height that a passenger looks through, BN `ON_ROOF_Z`.
const ON_ROOF: i8 = 9;

/// The one part that BN draws on a square of a vehicle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayedPart<'w> {
    pub part: &'w str,
    /// The tiles for a tileset without `vp_<part>`, the best one first.
    pub looks: &'w [String],
    /// The letter for a tileset without any of these tiles, turned with the
    /// vehicle.
    pub glyph: char,
    /// A BN color name.
    pub color: &'w str,
    pub open: bool,
    pub broken: bool,
    /// An intact cargo part of this square holds something.
    pub laden: bool,
    /// The number from which BN picks one of several equal tiles. It belongs
    /// to the mount, so a tile does not change while the vehicle rolls.
    pub seed: u32,
}

impl PartDefinition {
    /// BN `vpart_info::z_order`.
    fn height(&self) -> i8 {
        match self.location.as_str() {
            "on_roof" => ON_ROOF,
            "on_cargo" => 8,
            "center" => 7,
            "under" => 6,
            "structure" => 5,
            "engine_block" => 4,
            "on_battery_mount" | "fuel_source" => 3,
            "roof" => -1,
            "armor" => -2,
            _ => 0,
        }
    }
}

/// BN stores a proxy part id separately from the physical part.
pub(super) const SHAPE: System = System {
    name: "shape",
    wave: crate::world::gates::B_VEHICLE_PARTS,
    check: Some(check_shapes),
    ..System::NONE
};

fn same_shape_group(a: &PartDefinition, b: &PartDefinition) -> bool {
    a.item == b.item && a.display_name() == b.display_name()
}

fn check_shapes(case: &Case<'_, '_>) -> Result<()> {
    for part in &case.vehicle.parts {
        if let Some(shape) = &part.systems.shape {
            let actual = case
                .data
                .parts()
                .get(&part.part)
                .context("missing vehicle part")?;
            ensure!(
                shape != &part.part
                    && case
                        .data
                        .parts()
                        .get(shape)
                        .is_some_and(|proxy| same_shape_group(actual, proxy)),
                "invalid vehicle part shape"
            );
        }
    }
    Ok(())
}

impl Vehicle {
    /// The part visible from the player's floor, at the physical mount.
    fn shown_index(&self, data: &VehicleCatalog, mount: [i16; 2], aboard: bool) -> Option<usize> {
        let mut here = self
            .parts
            .iter()
            .enumerate()
            .filter(|(_, p)| p.offset == mount);
        let (mut shown, part) = here.next()?;
        let mut height = data.part_def(part).height();
        for (i, p) in here {
            let next = data.part_def(p).height();
            if next > height && !(aboard && next >= ON_ROOF) {
                shown = i;
                height = next;
            }
        }
        Some(shown)
    }
}

impl World<'_> {
    fn shown_at(&self, v: &Vehicle, mount: [i16; 2]) -> Option<usize> {
        let aboard = self.boarded_vehicle().is_some_and(|b| b.id == v.id);
        v.shown_index(&self.fleet.as_ref()?.data, mount, aboard)
    }

    /// The plan always faces north, regardless of how the vehicle is parked.
    pub fn vehicle_plan_glyph(&self, v: &Vehicle, mount: [i16; 2]) -> Option<char> {
        let p = &v.parts[self.shown_at(v, mount)?];
        let id = p.systems.shape.as_ref().unwrap_or(&p.part);
        let def = self.fleet.as_ref()?.data.parts().get(id)?;
        Some(turned_symbol(def.symbol, Direction::North))
    }

    /// Alternate appearances of the visible part in stable catalog order.
    pub fn vehicle_shapes(&self, id: u32, mount: [i16; 2]) -> Vec<(&str, char, bool)> {
        let Some(v) = self.vehicle(id).filter(|_| self.can_service_vehicle(id)) else {
            return Vec::new();
        };
        let Some(i) = self.shown_at(v, mount) else {
            return Vec::new();
        };
        let part = &v.parts[i];
        let data = &self.fleet.as_ref().expect("vehicle catalog").data;
        let actual = data.part_def(part);
        let current = part.systems.shape.as_ref().unwrap_or(&part.part);
        data.parts()
            .iter()
            .filter(|(_, def)| same_shape_group(actual, def))
            .map(|(name, def)| {
                (
                    name.as_str(),
                    turned_symbol(def.symbol, Direction::North),
                    name == current,
                )
            })
            .collect()
    }

    /// Choose only a skin of the part still displayed at this mount, never
    /// a replacement for the part, its contents, health or other systems.
    pub fn change_vehicle_shape(&mut self, id: u32, mount: [i16; 2], shape: &str) -> Result<bool> {
        let choices = self.vehicle_shapes(id, mount);
        ensure!(
            choices.len() > 1 && choices.iter().any(|&(name, _, _)| name == shape),
            "no such shape for this vehicle part"
        );
        let v = self.vehicle(id).context("missing vehicle")?;
        let i = self.shown_at(v, mount).context("missing mount")?;
        let part = &mut self.vehicle_mut(id).parts[i];
        let new = (shape != part.part).then(|| shape.to_owned());
        if part.systems.shape == new {
            return Ok(false);
        }
        part.systems.shape = new;
        Ok(true)
    }

    /// The displayed part of `v` on the square `at`. `above` is for eyes that
    /// look down on it from a higher floor: a roof hides what lies below it.
    pub fn displayed_part<'w>(
        &'w self,
        v: &'w Vehicle,
        at: Point,
        above: bool,
    ) -> Option<DisplayedPart<'w>> {
        let data = &self.fleet.as_ref()?.data;
        let mount = v.mount_at(at)?;
        let here = || {
            v.parts
                .iter()
                .enumerate()
                .filter(|(_, part)| part.offset == mount)
                .map(|(i, part)| (i, part, data.part_def(part)))
        };
        let index = self.shown_at(v, mount)?;
        let part = &v.parts[index];
        let mut shown = (index, part, data.part_def(part));
        let roof = |def: &PartDefinition| def.location == "on_roof" || def.has_flag("ROOF");
        if above && !roof(shown.2) && !shown.2.has_flag("NO_ROOF_NEEDED") {
            shown = here().find(|(_, _, def)| roof(def)).unwrap_or(shown);
        }
        let (_, part, physical) = shown;
        let appearance = part.systems.shape.as_ref().unwrap_or(&part.part);
        let def = part
            .systems
            .shape
            .as_ref()
            .and_then(|id| data.parts().get(id))
            .unwrap_or(physical);
        let open = part.systems.is_open();
        let broken = !open && part.hp == 0;
        let glyph = match (open, broken) {
            (true, _) => '\'',
            (_, true) => def.broken_symbol,
            _ => def.symbol,
        };
        let hold = here().find(|(_, part, def)| part.hp > 0 && def.has_flag("CARGO"));
        // Vehicles of old saves keep one shared hold in their first cargo part.
        let shared = || {
            let mut parts = v.parts.iter();
            v.cargo_parts.is_empty()
                && !v.cargo.is_empty()
                && parts
                    .find(|p| data.part_def(p).has_flag("CARGO"))
                    .is_some_and(|p| p.offset == mount)
        };
        Some(DisplayedPart {
            part: appearance,
            looks: &def.looks,
            glyph: turned_symbol(glyph, v.facing),
            color: &def.color,
            open,
            broken,
            laden: hold.is_some_and(|(i, ..)| v.cargo_parts.contains(&i) || shared()),
            seed: mixed(mount),
        })
    }

    /// Reconstruct display metadata for a memorized vehicle part without
    /// inspecting the live vehicle list.
    pub fn remembered_vehicle_look<'w>(
        &'w self,
        mem: &crate::RememberedVehicle,
    ) -> Option<DisplayedPart<'w>> {
        let (part, def) = self.fleet.as_ref()?.data.parts().get_key_value(&mem.part)?;
        let glyph = match (mem.open, mem.broken) {
            (true, _) => '\'',
            (_, true) => def.broken_symbol,
            _ => def.symbol,
        };
        Some(DisplayedPart {
            part: part.as_str(),
            looks: &def.looks,
            glyph: turned_symbol(glyph, mem.facing),
            color: &def.color,
            open: mem.open,
            broken: mem.broken,
            laden: false,
            seed: mem.seed,
        })
    }
}

/// BN `tileray::dir_symbol`, then `special_symbol` for the lines.
fn turned_symbol(symbol: char, facing: Direction) -> char {
    use Direction::*;
    // Clockwise from the east, as BN counts angles.
    let eighth = match facing {
        East => 0,
        SouthEast => 1,
        South => 2,
        SouthWest => 3,
        West => 4,
        NorthWest => 5,
        North => 6,
        NorthEast => 7,
    };
    let quarter = quarter(facing);
    let of = |all: &str, i: usize| all.chars().nth(i).unwrap_or(symbol);
    let turned = match symbol {
        'j' => of("h\\j/h\\j/", eighth),
        'h' => of("jhjh", quarter),
        'y' => of("unby", quarter),
        'u' => of("nbyu", quarter),
        'n' => of("byun", quarter),
        'b' => of("yunb", quarter),
        '^' => of(">v<^", quarter),
        '>' => of("v<^>", quarter),
        'v' => of("<^>v", quarter),
        '<' => of("^>v<", quarter),
        'c' => of("cXcXcXcX", eighth),
        'X' => of("XcXcXcXc", eighth),
        'L' => of("TRBL", quarter),
        'R' => of("BLTR", quarter),
        'T' => of("RBLT", quarter),
        'B' => of("LTRB", quarter),
        '[' => of("-\\[/-\\[/", eighth),
        ']' => of("-\\]/-\\]/", eighth),
        other => other,
    };
    match turned {
        'j' => '│',
        'h' => '─',
        'c' => '┼',
        'y' => '┌',
        'u' => '┐',
        'n' => '┘',
        'b' => '└',
        'L' => '╞',
        'R' => '╡',
        'T' => '╥',
        'B' => '╨',
        other => other,
    }
}

/// BN `tileray::dir4`. A diagonal vehicle leans to the south or the north.
fn quarter(facing: Direction) -> usize {
    use Direction::*;
    match facing {
        East => 0,
        SouthEast | South | SouthWest => 1,
        West => 2,
        NorthWest | North | NorthEast => 3,
    }
}

/// The mixer of BN `cata_tiles`, from Bob Jenkins' lookup3.
fn mixed([x, y]: [i16; 2]) -> u32 {
    let seed = (i32::from(x)).wrapping_add(i32::from(y).wrapping_mul(65536)) as u32;
    let (mut a, mut b) = (seed, seed.wrapping_neg());
    let mut c = seed.wrapping_mul(seed);
    c ^= b;
    c = c.wrapping_sub(b.rotate_left(14));
    a ^= c;
    a = a.wrapping_sub(c.rotate_left(11));
    b ^= a;
    b = b.wrapping_sub(a.rotate_left(25));
    c ^= b;
    c = c.wrapping_sub(b.rotate_left(16));
    a ^= c;
    a = a.wrapping_sub(c.rotate_left(4));
    b ^= a;
    b = b.wrapping_sub(a.rotate_left(14));
    c ^= b;
    c.wrapping_sub(b.rotate_left(24))
}

#[cfg(test)]
mod tests;

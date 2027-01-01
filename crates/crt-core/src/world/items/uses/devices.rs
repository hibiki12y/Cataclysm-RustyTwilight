//! Devices that act at once and ask for no job: the radio and its antenna,
//! the noise emitter and the strange devices of the labs. The rules are those
//! of the functions of the same names in BN `src/iuse.cpp`.

use anyhow::{Context, Result};

use super::{UseReport, Used, World};
use crate::{
    gates,
    random::Random,
    world::lifecycle::{BirthCause, Newborn, Side},
    Direction, FieldKind, Point, Transform, MOVES_PER_TURN,
};

/// The salt for the dice of a device.
const DEVICE: u64 = 0x6465_7669_6365_5f75;
const SECOND: u32 = MOVES_PER_TURN;
/// How far the whistle reaches.
const HOWL_RADIUS: u16 = 12;

/// The tame creature of a device: the blob of a goo canister and the vortex
/// of a vortex stone.
pub(in crate::world) static DEVICE_PET: BirthCause = BirthCause {
    name: "device_pet",
    wave: gates::F_SITE_WORK,
    body_only: false,
    allows: |_, birth| {
        birth.maker.is_none()
            && birth.side == Side::Friendly
            && matches!(birth.kind.as_str(), "mon_blob" | "mon_vortex")
    },
    shape: |actor, _| {
        if let Some(origin) = &mut actor.offspring {
            origin.pet = true;
        }
    },
};

/// What the survivor reads after the use of a device.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DeviceLine {
    RadioOn,
    RadioOff,
    EmitterOn,
    EmitterOff,
    /// The direction of a radio station, or its own submap.
    Signal(Option<Direction>),
    /// An anchor kept the survivor in place.
    Anchored,
    Vortex,
    Whirl,
    Howl,
    NothingHappens,
    /// The goo took the monster of this type.
    GooTakes(String),
    GooLives,
    GooPit,
    /// The vehicle of a package.
    Unfolded(u32),
}

/// Why a device does nothing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceDenial {
    NeedsCharges(u32),
    Mounted,
    NoRadio,
    NotTuned,
    NoRoom,
}

impl<'a> World<'a> {
    /// Why this device cannot be used now, as far as the list can tell.
    pub fn device_denial(&self, item: u64, action: &str) -> Option<DeviceDenial> {
        let batch = self.items.batch(item)?.1;
        let def = self.item_definition(batch.kind)?;
        let needed = def.charges_per_use;
        let level = self.power(item).map_or(0, |(_, level)| level);
        if def.kind.starts_with("TOOL") && level < needed {
            return Some(DeviceDenial::NeedsCharges(needed));
        }
        if matches!(action, "TELEPORT" | "PORTAL") && self.is_riding() {
            return Some(DeviceDenial::Mounted);
        }
        self.pack_denial(item, action)
    }

    /// Use a device. `scan` looks for the next station instead of switching
    /// the radio off. A denial changes nothing.
    pub fn use_device(
        &mut self,
        item: u64,
        action: &str,
        scan: bool,
    ) -> Result<Result<Vec<DeviceLine>, DeviceDenial>> {
        let used = self.tool_use(item, action).context("no such device")?;
        if let Some(denial) = self.device_denial(item, action) {
            return Ok(Err(denial));
        }
        if action == "DIRECTIONAL_ANTENNA" {
            return Ok(self.signal_direction().map(|way| vec![way]));
        }
        if action == "UNFOLD_GENERIC" {
            return self.unfold_package(item).map(Ok);
        }
        let mut next = self.clone();
        next.dose_notes.clear();
        let charges = next.power(item).map_or(0, |(_, level)| level);
        let place = item.rotate_left(32) ^ u64::from(charges) << 16;
        let mut rolls = Random(self.elapsed_moves ^ place ^ DEVICE);
        let (mut moves, mut paid) = (0, false);
        let lines = match action {
            "RADIO_ON" if scan => {
                next.scan_radio(item);
                Vec::new()
            }
            "RADIO_OFF" | "RADIO_ON" | "NOISE_EMITTER_OFF" | "NOISE_EMITTER_ON" => {
                let (to, on, line) = match action {
                    "RADIO_OFF" => ("radio_on", true, DeviceLine::RadioOn),
                    "RADIO_ON" => ("radio", false, DeviceLine::RadioOff),
                    "NOISE_EMITTER_OFF" => ("noise_emitter_on", true, DeviceLine::EmitterOn),
                    _ => ("noise_emitter", false, DeviceLine::EmitterOff),
                };
                next = next.switched(item, to, on)?;
                paid = true;
                vec![line]
            }
            "TELEPORT" => {
                moves = SECOND;
                if next.dimensional_anchor() {
                    vec![DeviceLine::Anchored]
                } else {
                    let second = next.elapsed_moves / u64::from(SECOND);
                    next.field_teleport(&mut rolls, second);
                    Vec::new()
                }
            }
            "PORTAL" => {
                if let Some(at) = next.random_square_near(&mut rolls) {
                    next.lay_anomaly(at, "tr_portal");
                }
                Vec::new()
            }
            "VORTEX" => {
                let line = next.release_vortex(&mut rolls);
                if line == DeviceLine::Vortex {
                    moves = SECOND;
                }
                vec![line]
            }
            "CALL_OF_TINDALOS" => next.call_of_tindalos(),
            "CAN_GOO" => next.pour_goo(&mut rolls),
            _ => anyhow::bail!("{action} is no device"),
        };
        match action {
            _ if paid => {}
            "VORTEX" => next.become_item(item, "spiral_stone")?,
            "CAN_GOO" if lines == [DeviceLine::NothingHappens] => {}
            "CAN_GOO" if charges <= next.charges_of_use(item) => {
                next.become_item(item, "canister_empty")?;
            }
            _ => {
                let cost = next.charges_of_use(item);
                if let Some((holder, _)) = next.power(item).filter(|&(_, n)| n >= cost && cost > 0)
                {
                    next.drain(holder, cost);
                }
            }
        }
        let after = next.items.batch(item).map_or(used.kind, |(_, b)| b.kind);
        let report = UseReport {
            before: used.kind,
            after,
            moves,
            care: None,
        };
        self.commit_use(Used {
            world: next,
            report,
        })?;
        Ok(Ok(lines))
    }

    pub(super) fn charges_of_use(&self, item: u64) -> u32 {
        let kind = self.items.batch(item).map(|(_, batch)| batch.kind);
        let def = kind.and_then(|kind| self.item_definition(kind));
        def.map_or(0, |def| def.charges_per_use)
    }

    fn become_item(&mut self, item: u64, to: &str) -> Result<()> {
        let to = self.map.catalog().item_kind(to);
        self.retype(item, to.with_context(|| "unknown item type")?);
        Ok(())
    }

    /// Switch a device on or off as `iuse_transform` does, for the charge of
    /// one use. This takes no time.
    fn switched(&self, item: u64, to: &str, on: bool) -> Result<World<'a>> {
        let kind = self.map.catalog().item_kind(to).context("unknown item")?;
        let rule = Transform {
            target: to.to_owned(),
            container: None,
            target_ammo: None,
            target_charges: None,
            random_charges: Vec::new(),
            active: on,
            set_timer: false,
            countdown: 0,
            moves: 0,
            need_charges: 0,
            transform_charges: self.charges_of_use(item),
            need_fire: 0,
            need_worn: false,
            need_wielding: false,
            need_dry: false,
            qualities: Default::default(),
            message: None,
            message_context: None,
            need_charges_message: None,
            need_fire_message: None,
        };
        self.transformed(item, kind, &rule, false, None)
            .map_err(|denial| anyhow::anyhow!("the device cannot be switched: {denial:?}"))
    }

    /// The antenna listens to a radio that runs, carried or on this square.
    fn signal_direction(&self) -> Result<DeviceLine, DeviceDenial> {
        let on = self.map.catalog().item_kind("radio_on");
        let radio = |here: Option<Point>| {
            let mut all = self.items.batches();
            all.find(|(_, b)| Some(b.kind) == on && b.position == here)
        };
        let found = radio(None).or_else(|| radio(Some(self.player)));
        let (radio, _) = found.ok_or(DeviceDenial::NoRadio)?;
        let signal = self.radio_signal(radio).ok_or(DeviceDenial::NotTuned)?;
        Ok(DeviceLine::Signal(self.signal_bearing(&signal)))
    }

    /// A square at most two away, also the own one. None is off the map.
    fn random_square_near(&self, rolls: &mut Random) -> Option<Point> {
        let mut near = |n: u16| n.checked_add_signed(rolls.below(5) as i16 - 2);
        let (x, y) = (near(self.player.x), near(self.player.y));
        let at = Point { x: x?, y: y? };
        self.map.at(at).map(|_| at)
    }

    fn walkable(&self, p: Point) -> bool {
        self.map.standing_cost(p).is_some()
    }

    /// Put a tame creature on a free square. False when there is no room.
    fn release_pet(&mut self, kind: &str, at: Point) -> bool {
        let young = Newborn {
            kind,
            maker: None,
            side: Side::Friendly,
            position: at,
        };
        self.free_square(at) && self.give_birth(&DEVICE_PET, young).is_ok()
    }

    fn release_vortex(&mut self, rolls: &mut Random) -> DeviceLine {
        let sides = (-3_i16..=3).flat_map(|i| [(-3, i), (3, i), (i, -3), (i, 3)]);
        let mut ring: Vec<_> = sides.collect();
        while !ring.is_empty() {
            let (dx, dy) = ring.swap_remove(rolls.below(ring.len() as u64) as usize);
            let x = self.player.x.checked_add_signed(dx);
            let y = self.player.y.checked_add_signed(dy);
            if let (Some(x), Some(y)) = (x, y) {
                if self.release_pet("mon_vortex", Point { x, y }) {
                    return DeviceLine::Vortex;
                }
            }
        }
        DeviceLine::Whirl
    }

    /// BN `map::is_cornerfloor`: a floor square in the corner of a room.
    fn corner_floor(&self, p: Point) -> bool {
        if self.map.at(p).is_none() || !self.walkable(p) {
            return false;
        }
        let walls: Vec<_> = self
            .nearby_squares(p, 1)
            .filter(|&q| q != p && !self.walkable(q))
            .collect();
        let beside = |a: Point, b: Point| a.x.abs_diff(b.x) <= 1 && a.y.abs_diff(b.y) <= 1;
        walls
            .iter()
            .filter(|d| d.x != p.x && d.y != p.y)
            .any(|&d| walls.iter().filter(|&&q| beside(d, q)).count() > 2)
    }

    fn call_of_tindalos(&mut self) -> Vec<DeviceLine> {
        let reach = self.nearby_squares(self.player, HOWL_RADIUS);
        let corners: Vec<_> = reach.filter(|&p| self.corner_floor(p)).collect();
        let mut heard = false;
        for p in corners {
            heard |= self.lay_field(p, FieldKind::TindalosRift, 3).is_ok();
        }
        heard.then_some(DeviceLine::Howl).into_iter().collect()
    }

    fn pour_goo(&mut self, rolls: &mut Random) -> Vec<DeviceLine> {
        // BN gives up at the tenth try, whatever that one found.
        let found = (0..9).find_map(|_| {
            self.random_square_near(rolls)
                .filter(|&at| self.walkable(at))
        });
        let Some(at) = found else {
            return vec![DeviceLine::NothingHappens];
        };
        let mut lines = Vec::new();
        let seen = self.can_see(at);
        let blob = self.map.catalog().monster_definition("mon_blob");
        let taken = self
            .zombies
            .iter()
            .position(|m| m.hp > 0 && m.position == at);
        if let Some(i) = taken {
            let kind = self.zombies[i].kind.id().to_owned();
            lines.extend(seen.then_some(DeviceLine::GooTakes(kind)));
            if let Some(blob) = blob {
                self.zombies[i].engulf(blob, 5 + rolls.below(21) as u16);
            }
        } else {
            lines.extend(seen.then_some(DeviceLine::GooLives));
            self.release_pet("mon_blob", at);
        }
        if rolls.below(4) < 3 {
            let pit = (0..10).find_map(|_| {
                self.random_square_near(rolls)
                    .filter(|&at| self.walkable(at) && self.traps_on(at).next().is_none())
            });
            if let Some(at) = pit {
                lines.extend(self.can_see(at).then_some(DeviceLine::GooPit));
                self.lay_anomaly(at, "tr_goo");
            }
        }
        lines
    }
}

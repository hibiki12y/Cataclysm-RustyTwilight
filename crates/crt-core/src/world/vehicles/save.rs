//! Resolve mounts against the active data before trusting any saved
//! capacities. Cargo ids, driver coordinates and zone occupancy are global.
use super::{
    afloat, bunker_capacity, systems::Case, tank_capacity, State, World, AIR_SPEEDS, MAX_PARTS,
    MAX_VEHICLES, NO_PACKAGE,
};
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeMap, BTreeSet};

impl World<'_> {
    pub(in crate::world) fn import_bn_fleet(
        &mut self,
        vehicles: Vec<super::Vehicle>,
        boarding: Option<&super::super::bn_save::Boarding>,
    ) -> Result<()> {
        let mut state = self
            .fleet
            .as_ref()
            .context("vehicle rules disabled")?
            .state
            .clone();
        ensure!(state.vehicles.is_empty(), "BN fleet requires a new map");
        state.vehicles = vehicles;
        state.join_decks();
        // BN can save a switched-on lamp on an empty battery. It goes out at
        // once, as on the next turn of BN.
        let systems = self.systems();
        let supplied: Vec<bool> = state
            .vehicles
            .iter()
            .map(|v| self.vehicle_supplied(&state, v))
            .collect();
        for (v, supplied) in state.vehicles.iter_mut().zip(supplied) {
            if !supplied {
                systems.dark(v);
            }
        }
        if let Some(record) = boarding {
            self.seat_native_passengers(&mut state, record)?;
        }
        // A native name and faction belong to this immutable fleet id.
        self.fleet.as_mut().expect("enabled").state.vehicles = state.vehicles.clone();
        if self.map.native.is_some() {
            state
                .populated
                .extend(self.visited_zones().map(str::to_owned));
        }
        self.restore_vehicles(Some(&state))
    }

    /// True when `saved` contains a destroyed turret part (`hp == 0`) that
    /// still carries a `systems.turret` record from the `#484` `stock_turrets` bug.
    pub(in crate::world) fn has_broken_stocked_turret(&self, saved: &State) -> bool {
        let Some(fleet) = self.fleet.as_ref() else {
            return false;
        };
        saved.vehicles.iter().any(|v| {
            v.parts.iter().any(|p| {
                p.hp == 0
                    && p.systems.turret.is_some()
                    && fleet
                        .data
                        .parts()
                        .get(&p.part)
                        .is_some_and(|d| d.flags.contains("TURRET"))
            })
        })
    }

    pub(in crate::world) fn restore_vehicles(&mut self, saved: Option<&State>) -> Result<()> {
        ensure!(
            self.bionic_active("bio_remote")
                == saved.is_some_and(|s| s.vehicles.iter().any(|v| v.uses_implant_remote())),
            "remote control implant and vehicle link disagree"
        );
        let mut cargo = BTreeSet::new();
        self.validate_animal_care(&mut cargo)?;
        self.validate_pet_leashes(&mut cargo)?;
        self.validate_pet_bags(&mut cargo)?;
        self.validate_pet_armor(&mut cargo)?;
        // Resolve even the first saved grab against this campaign's footprint.
        // The wave belongs to the world and is not serialized per vehicle.
        let mut restored = saved.cloned();
        if let Some(state) = &mut restored {
            let rotation = super::MountRotation::of(self.wave());
            for v in &mut state.vehicles {
                v.rotation = rotation;
            }
            self.validate_vehicle_grab(state)?;
        }
        self.validate_mechs(&mut cargo)?;
        self.validate_stocked_items(&mut cargo)?;
        #[cfg(feature = "lua")]
        for id in self.npcs().filter_map(|n| n.rpg?.interface) {
            ensure!(
                cargo.insert(id)
                    && self
                        .cargo_item(id)
                        .is_some_and(
                            |item| self.item_id(item.kind) == "system_interface" && item.count == 1
                        ),
                "invalid NPC system interface"
            );
        }
        for id in self
            .npcs()
            .filter_map(|n| n.gear.as_ref())
            .flat_map(|g| g.ids())
        {
            ensure!(
                cargo.insert(id) && self.items.cargo.contains_key(&id),
                "invalid resident equipment"
            );
        }
        let (Some(mut restored), Some(fleet)) = (restored, self.fleet.as_ref()) else {
            ensure!(
                saved.is_none() && self.fleet.is_none() && self.items.cargo.len() == cargo.len(),
                "vehicle rule mismatch"
            );
            return Ok(());
        };
        if restored.vehicles.iter().any(super::Vehicle::has_decks) {
            restored.join_decks();
        }
        // Recover saves produced while `stock_turrets` attached guns to broken
        // turrets (`hp == 0`, #484), validating each gun before discarding it.
        let has_broken_turret = self.has_broken_stocked_turret(&restored);
        let data_clone = has_broken_turret.then(|| fleet.data.clone());
        if let Some(data) = data_clone {
            let mut to_discard = BTreeSet::new();
            let mut seen = BTreeSet::new();
            for v in &mut restored.vehicles {
                let manual_offsets: BTreeSet<[i16; 2]> = v
                    .parts
                    .iter()
                    .filter(|q| {
                        data.parts()
                            .get(&q.part)
                            .is_some_and(|d| d.flags.contains("MANUAL"))
                    })
                    .map(|q| q.offset)
                    .collect();
                for p in &mut v.parts {
                    if p.hp != 0 {
                        continue;
                    }
                    let Some(def) = data.parts().get(&p.part) else {
                        continue;
                    };
                    if !def.flags.contains("TURRET") {
                        continue;
                    }
                    let Some(t) = p.systems.turret.as_ref() else {
                        continue;
                    };
                    let catalog = self.map.catalog();
                    let valid_gun = self.cargo_item(t.gun).is_some_and(|item| {
                        item.count == 1 && catalog.item_kind(&def.item) == Some(item.kind)
                    });
                    let valid_liquid = match &t.liquid {
                        None => true,
                        Some(liquid) => {
                            let item = self.cargo_item(t.gun);
                            let round = catalog
                                .item_kind(liquid)
                                .and_then(|kind| catalog.loaded_ammo(kind));
                            def.flags.contains("USE_TANKS")
                                && item
                                    .and_then(|it| catalog.mounted_gun(it.kind))
                                    .zip(round)
                                    .is_some_and(|((_, gun), ammo)| gun.accepts_ammo(ammo))
                        }
                    };
                    let auto_ok = !t.auto_fire || !manual_offsets.contains(&p.offset);
                    if valid_gun && valid_liquid && auto_ok && seen.insert(t.gun) {
                        to_discard.insert(t.gun);
                        p.systems.turret = None;
                    }
                }
            }
            for gun in to_discard {
                self.discard_cargo_item(gun);
            }
        }
        let saved = &restored;
        let fleet = self.fleet.as_ref().expect("enabled");
        let rides = self.in_wave(crate::world::gates::VEH_ACCESS_SEATS);
        // Who came from BN on an upper deck went back up before time passed.
        let went_up = |lowest: u32| {
            saved.vehicles.iter().any(|v| {
                v.is_upper_deck()
                    && v.base() == lowest
                    && v.zone == self.active_zone()
                    && v.occupies(self.player)
            })
        };
        ensure!(
            (if saved.passenger_only {
                // With walking on board anybody can have let go of the wheel.
                // The imported passenger stays where BN had him until time
                // passes.
                saved.boarded.is_some()
                    && fleet.native_passenger.as_ref().map_or(rides, |p| {
                        saved.boarded == Some(p.vehicle)
                            && p.position == self.player
                            && self.active_zone() == self.initial_zone_id()
                            || rides && (self.elapsed_moves() > 0 || went_up(p.vehicle))
                    })
            } else {
                fleet.native_passenger.as_ref().map_or(true, |p| {
                    (self.elapsed_moves() > 0 || went_up(p.vehicle))
                        && (!p.locked || saved.boarded != Some(p.vehicle))
                })
            }) && saved.rules == fleet.state.rules
                && saved.assembly == fleet.state.assembly
                && saved.refrigeration == fleet.state.refrigeration
                && saved.compartment_cooling == fleet.state.compartment_cooling
                && saved.vehicles.len() <= MAX_VEHICLES
                && (self.map.native.is_none()
                    || fleet
                        .state
                        .vehicles
                        .iter()
                        .enumerate()
                        .all(|(i, original)| {
                            saved
                                .vehicles
                                .get(i)
                                .is_some_and(|v| v.prototype == original.prototype)
                        }))
                && saved.populated.iter().all(|s| self.zone_map(s).is_some())
                && saved.job.as_ref().map_or(true, |job| job.span().valid()),
            "invalid vehicle data or zones"
        );
        let data = &fleet.data;
        let mut occupied = BTreeMap::new();
        let mut boarded = None;
        let mut packages = if saved.assembly.is_some() {
            self.packed_item_ids()?
        } else {
            BTreeSet::new()
        };
        // The wreck of an aircraft can have lost what made it fast.
        let flight = self.in_wave(crate::world::gates::V_FLIGHT);
        let speeds = if flight { AIR_SPEEDS } else { -2..=4 };
        for (i, v) in saved.vehicles.iter().enumerate() {
            // Nobody may have been on the floor of an upper deck yet. The
            // squares of the lowest one are its bounds then.
            let aloft = v.is_upper_deck() && self.zone_map(&v.zone).is_none();
            let ground = saved
                .vehicles
                .get((v.base() as usize).wrapping_sub(1))
                .context("missing lowest deck")?;
            let map = self
                .zone_map(if aloft { &ground.zone } else { &v.zone })
                .context("unknown vehicle zone")?;
            let custom = v.prototype == "none" && saved.assembly.is_some();
            let template = data.prototypes().get(&v.prototype);
            let src_identity = fleet
                .state
                .vehicles
                .get(i)
                .and_then(|src| src.identity.as_ref());
            let now_turns = (self.elapsed_moves / u64::from(crate::MOVES_PER_TURN)) as i64;
            let valid_faction =
                |f: &str| !f.is_empty() && f.len() <= 128 && !f.chars().any(char::is_control);
            let identity_ok = v.identity.as_ref() == src_identity
                || (self.ownership_enabled()
                    && match (&v.identity, src_identity) {
                        (Some(id), orig) => {
                            id.name.as_ref() == orig.and_then(|o| o.name.as_ref())
                                && id.owner.as_deref().map_or(true, valid_faction)
                                && id.old_owner.as_deref().map_or(true, valid_faction)
                                && id.old_owner.is_some() == id.theft_time.is_some()
                                && id.theft_time.map_or(true, |t| (0..=now_turns).contains(&t))
                        }
                        (None, _) => false,
                    });
            ensure!(
                v.id as usize == i + 1
                    && identity_ok
                    && (custom || template.is_some_and(|model| !model.parts.is_empty()))
                    && (1..=MAX_PARTS).contains(&v.parts.len())
                    && map.at(v.origin).is_some()
                    && speeds.contains(&v.speed)
                    && (v.speed == 0 || ground.engine_on),
                "invalid vehicle identity or motion"
            );
            let contents_ok = self.in_wave(crate::world::gates::B_VEHICLE_CONTENTS);
            for p in &v.parts {
                if !p.contents.is_empty() {
                    ensure!(contents_ok, "non-fuel vehicle part contents require gate");
                    for c in &p.contents {
                        ensure!(
                            !c.id.is_empty()
                                && c.id.len() <= 128
                                && !c.id.chars().any(char::is_control)
                                && c.charges > 0
                                && self.map.catalog().item_definition(&c.id).is_some(),
                            "invalid vehicle part contents"
                        );
                    }
                }
            }
            if custom {
                let mut frames = BTreeSet::new();
                let mut slots = BTreeSet::new();
                for p in &v.parts {
                    let d = data.parts().get(&p.part).context("unknown vehicle part")?;
                    let key = if d.location.is_empty() {
                        &p.part
                    } else {
                        &d.location
                    };
                    ensure!(
                        slots.insert((p.offset, key)),
                        "duplicate custom vehicle mount"
                    );
                    if d.location == "structure" {
                        frames.insert(p.offset);
                    }
                }
                ensure!(
                    (v.is_upper_deck() || frames.contains(&[0, 0]))
                        && v.parts
                            .iter()
                            .all(|p| frames.contains(&p.offset) && v.supports(data, p, false))
                        && saved.frames_joined(v),
                    "invalid custom chassis"
                );
            }
            ensure!(self.converted_vehicle_ok(v), "invalid folding item");
            let gone = v.vanished();
            let packed = v.folded_item.is_some() && !gone;
            let racked = v.systems.racked.is_some() || gone;
            if let Some(item) = v.folded_item {
                // Fire leaves the record of a burnt package.
                let gone = gone || item == NO_PACKAGE && self.dismissed_vehicle(v.id);
                let burnt = item == NO_PACKAGE && (self.burns_fuel() || gone);
                ensure!(
                    (burnt || v.converts_to.is_some() || packages.remove(&item))
                        && saved.boarded != Some(v.id)
                        && v.cargo.is_empty()
                        && !v.lights_on
                        && !v.engine_on
                        && !v.has_decks()
                        && v.speed == 0,
                    "invalid folded vehicle"
                );
            }
            let active = v.zone == self.active_zone();
            let (actors, player) = if active {
                (self.monsters(), self.player)
            } else if aloft {
                (&[][..], self.player)
            } else {
                let zone = &self.zones.parked[&v.zone];
                (zone.monsters.as_slice(), zone.player)
            };
            let aboard = saved.boarded == Some(v.id);
            // On any deck of the vehicle.
            let held = aboard
                || saved
                    .boarded
                    .and_then(|id| saved.get(id))
                    .is_some_and(|own| own.base() == v.base());
            let unattended_ok = self.in_wave(crate::world::gates::VEH_CRUISE)
                && v.systems
                    .autopilot
                    .as_ref()
                    .is_some_and(|a| a.controls_unattended());
            let animal = self.in_wave(crate::world::gates::VEH_ANIMAL_ENGINE);
            let wheel = || {
                saved
                    .decks(v.id)
                    .any(|deck| deck.seat_with_animal(data, animal).is_some())
            };
            ensure!(
                aboard || !v.engine_on || unattended_ok || held && wheel(),
                "unattended engine"
            );
            let mut driver = false;
            // BN leaves boats on lakes and rivers, and zombies in the aisles
            // of parked trucks. Such a vehicle is valid only where BN saved it.
            let parked = map.native.is_some()
                && fleet.state.vehicles.get(i).is_some_and(|source| {
                    source.zone == v.zone && source.origin == v.origin && source.facing == v.facing
                });
            let moored = parked && !aboard && v.speed == 0;
            // With vehicle doors one walks into a parked vehicle.
            let doors = self.in_wave(crate::world::gates::VEH_ACCESS_DOORS);
            let still = v.speed == 0 && !ground.engine_on;
            // The checks below look at all parts of a mount at once.
            ensure!(
                v.parts.iter().all(|p| data.parts().contains_key(&p.part)),
                "unknown vehicle part"
            );
            let folds = |p: &super::VehiclePart| data.parts()[&p.part].flags.contains("FOLDABLE");
            let unfolds = self.in_wave(crate::world::gates::VEH_ACCESS_SEATS)
                && (v.converts_to.is_some() || v.parts.iter().all(folds));
            for p in &v.parts {
                let d = data.parts().get(&p.part).context("unknown vehicle part")?;
                let at = v.position(p.offset).context("mount outside map")?;
                ensure!(p.hp <= d.durability, "invalid vehicle part health");
                if packed {
                    ensure!(
                        (v.converts_to.is_some()
                            || d.flags.contains("FOLDABLE")
                            || self.dismissed_vehicle(v.id))
                            && map.at(at).is_some(),
                        "invalid packed part"
                    );
                } else if racked || aloft {
                    ensure!(map.at(at).is_some(), "invalid racked mount");
                } else {
                    // A free square, or one on which a broken door has
                    // left another part to block: nobody gets in, but whoever
                    // was there stays.
                    let stands = || {
                        doors
                            && (self.vehicle_foothold(map, v, at).is_some()
                                || v.left_behind_a_door(data, p.offset))
                    };
                    ensure!(
                        (self.can_lie(map, at)
                            || (moored || self.debug_spawned_vehicle(v.id)) && afloat(map, at)
                            || v.is_upper_deck() && map.at(at).is_some())
                            && self.npc_in_zone(&v.zone, at).map_or(true, |n| held
                                && saved.passengers.get(&n.id) == Some(&p.offset)
                                || (still || v.is_upper_deck()) && stands())
                            && *occupied.entry((&v.zone, at)).or_insert(v.id) == v.id,
                        "invalid or obstructed mount on vehicle {} at {at:?} in {}",
                        v.id,
                        v.zone
                    );
                    if let Some(actor) = actors.iter().find(|m| m.position == at) {
                        // Only the original actor on the same unobstructed aisle
                        // may remain there.
                        // One that still is where BN saved it needs the
                        // aisle of that save, in every wave.
                        let original = actor.native.as_ref().is_some_and(|m| m.started_at(at));
                        // In the newer rules a monster walks, rides and
                        // is imported on any mount.
                        ensure!(
                            self.monsters_meet_vehicles()
                                || !original && still && stands()
                                || parked
                                    && original
                                    && self.monster_origin_in(&v.zone, actor).0 == v.zone
                                    && self.vehicle_aisle(&fleet.state.vehicles[i], at)
                                    && self.vehicle_aisle(v, at),
                            "vehicle {} overlaps a monster at {at:?} in {}",
                            v.id,
                            v.zone
                        );
                    }
                    if at == player {
                        ensure!(
                            // Nobody rides into a vehicle, but one that
                            // folds can have unfolded under the survivor.
                            // On a parked floor it is the square to which one
                            // returns, and vehicle stairs leave it inside.
                            !active && (v.has_decks() || still && !self.is_riding() && stands())
                                || active
                                    && (aboard
                                        || still && !self.is_riding() && stands()
                                        || unfolds && !self.is_riding()),
                            "vehicle overlaps player"
                        );
                        // Only a seat or the controls make somebody aboard:
                        // a door alone does not.
                        let animal = self.in_wave(crate::world::gates::VEH_ANIMAL_ENGINE);
                        let hitched = animal && v.has_harnessed_animal(data);
                        driver |= aboard
                            && d.flags.contains("BOARDABLE")
                            && (!doors
                                || saved.passenger_only
                                || v.parts.iter().any(|q| {
                                    let qd = &data.parts()[&q.part];
                                    q.offset == p.offset
                                        && (qd.flags.contains("CONTROLS")
                                            || hitched && qd.flags.contains("CONTROL_ANIMAL"))
                                }));
                    }
                }
                if let Some(fuel) = &p.fuel {
                    let reactor = self.reactor_room(d, fuel);
                    let bunker = (flight && reactor.is_none())
                        .then(|| bunker_capacity(map.catalog(), data, d, fuel))
                        .filter(|&cap| cap > 0);
                    let cap = reactor
                        .or(bunker)
                        .unwrap_or_else(|| tank_capacity(map.catalog(), d, fuel));
                    ensure!(
                        cap > 0
                            && p.charges <= cap
                            && (p.hp > 0 || p.charges == 0)
                            && (reactor.is_some()
                                || bunker.is_some()
                                || !saved.tank_liquids
                                || p.charges == 0
                                || d.accepts_liquid(fuel)),
                        "invalid tank contents"
                    );
                } else {
                    ensure!(p.charges == 0, "fuel without tank");
                }
            }
            if self.vehicle_hazards_enabled() && v.speed != 0 && !v.is_upper_deck() {
                let mass_kg = self.saved_propulsion_mass_kg(saved, v, data);
                let watercraft = self.in_wave(crate::world::gates::VEH_WATERCRAFT)
                    && (v.is_in_deep_water(map) || v.is_in_water(map))
                    && v.can_float(data, mass_kg);
                let limit = if watercraft {
                    4
                } else {
                    v.rolling_limit(data, map.catalog())
                };
                ensure!(
                    (flight
                        && saved.decks(v.id).any(|d| {
                            d.parts
                                .iter()
                                .any(|p| super::flight::lifts(data.part_def(p)))
                        })
                        || v.speed.abs() <= limit)
                        && saved
                            .whole(v)
                            .source_with_load(
                                data,
                                2,
                                self.in_wave(crate::world::gates::VEH_WIND_ENGINE),
                                self.in_wave(crate::world::gates::VEH_ANIMAL_ENGINE),
                                self.drive_load(v, v.speed, v.speed),
                            )
                            .is_some(),
                    "invalid wheel support or drive power"
                );
            }
            if aboard {
                ensure!(
                    active
                        && driver
                        && (!v.is_upper_deck()
                            || v.mount_at(player).is_some_and(|m| {
                                if saved.passenger_only {
                                    v.carries(data, m)
                                } else {
                                    v.steers_with_animal(
                                        data,
                                        m,
                                        self.in_wave(crate::world::gates::VEH_ANIMAL_ENGINE),
                                    )
                                }
                            }))
                        && !self.running
                        && !self.grabbed()
                        && (!v.engine_on
                            || if rides {
                                v.holds_with_animal(
                                    data,
                                    player,
                                    saved.passenger_only.then(wheel),
                                    self.in_wave(crate::world::gates::VEH_ANIMAL_ENGINE),
                                )
                            } else {
                                !saved.passenger_only
                                    && v.seat_with_animal(
                                        data,
                                        self.in_wave(crate::world::gates::VEH_ANIMAL_ENGINE),
                                    ) == Some(player)
                            }),
                    "invalid vehicle driver"
                );
                boarded = Some(v.id);
            }
            ensure!(
                v.battery_j <= v.capacity(data, map.catalog())
                    && (!v.lights_on || v.lamp_watts(data) > 0),
                "invalid vehicle energy"
            );
            let case = Case {
                world: self,
                saved,
                vehicle: v,
                data,
            };
            case.check()?;
            ensure!(
                v.cargo
                    .iter()
                    .all(|id| cargo.insert(*id) && self.items.cargo.contains_key(id)),
                "invalid vehicle cargo"
            );
            ensure!(
                v.parts
                    .iter()
                    .filter_map(|p| p.systems.turret.as_ref())
                    .all(|t| cargo.insert(t.gun) && self.items.cargo.contains_key(&t.gun)),
                "invalid turret gun"
            );
            ensure!(
                v.parts
                    .iter()
                    .filter_map(|p| p.systems.animal)
                    .all(|id| cargo.insert(id) && self.items.cargo.contains_key(&id)),
                "invalid animal carrier"
            );
        }
        ensure!(
            saved.vehicles.iter().filter(|v| v.is_remote()).count() <= 1,
            "multiple remotely controlled vehicles"
        );
        self.validate_vehicle_cables(saved, &mut cargo)?;
        self.validate_tank_liquids(saved)?;
        ensure!(
            saved
                .vehicles
                .iter()
                .all(|v| !(v.lights_on || v.lamps_on_battery()) || self.vehicle_supplied(saved, v)),
            "unpowered vehicle lights"
        );
        ensure!(
            boarded == saved.boarded
                && cargo.len() == self.items.cargo.len()
                // The parts of an imported folded vehicle stay in its item.
                && (packages.is_empty() || self.items.native_inventory),
            "orphaned cargo or driver"
        );
        for (&id, &offset) in &saved.passengers {
            let n = self.npc(id).context("unknown passenger")?;
            let v = boarded
                .and_then(|driver| saved.get(saved.get(driver)?.base()))
                .context("passenger without driver")?;
            ensure!(
                n.alive()
                    && n.webbed == 0
                    && !n.hostile
                    && n.duty == crate::community::Duty::Follow
                    && n.zone == v.zone
                    && v.position(offset) == Some(n.position)
                    && v.parts.iter().any(|p| p.offset == offset
                        && data.parts()[&p.part].flags.contains("BOARDABLE")
                        && data.parts()[&p.part].flags.contains("SEAT")),
                "invalid passenger seat"
            );
        }
        // Cargo can include a folded vehicle, whose volume comes from its
        // own saved mounts. Check sizes after resolving all package links.
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        for v in &mut restored.vehicles {
            v.sync_part_ids(&data);
        }
        self.fleet.as_mut().expect("enabled").state = restored;
        let fleet = self.fleet.as_ref().expect("enabled");
        let data = &fleet.data;
        for v in &fleet.state.vehicles {
            if let Some(id) = v.folded_item {
                ensure!(
                    self.folded_dimensions(id).is_some() || v.converts_to.is_some(),
                    "invalid vehicle dimensions"
                );
            }
            self.validate_compartments(v, data)?;
            ensure!(
                self.cargo_volume(v).is_some_and(|n| n <= v.storage(data)),
                "invalid vehicle cargo volume"
            );
        }
        self.refresh_vehicle_sight();
        ensure!(
            self.npcs()
                .filter(|n| n.alive() && n.duty == crate::community::Duty::Follow)
                .all(|n| n.zone == self.active_zone() || self.follows_on_deck(n)),
            "stranded follower"
        );
        self.validate_deck_riders()?;
        Ok(())
    }
}

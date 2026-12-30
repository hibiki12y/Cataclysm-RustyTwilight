//! Which adjacent squares BN highlights and what examining their surface can do.
//! The general work list also contains tool actions such as digging and sawing.
//! Those do not belong to an object's examine menu.

use crate::{
    work::{Offer, Target, Worker},
    world::{items::has_flag, settlement, World},
    Definition, Point, Posture,
};

impl<'a> World<'a> {
    /// BN finalizes a workbench as ordinary furniture, unless it can be folded.
    fn furniture_action(&self, furniture: &'a Definition) -> Option<&'a str> {
        match furniture.site.examine.as_deref()? {
            "none" => None,
            "workbench" => self
                .map
                .catalog()
                .item_kind(furniture.site.deployed_item.as_deref()?)
                .map(|_| "deployed_furniture"),
            action => Some(action),
        }
    }

    /// The furniture takes precedence over the ground even if it has no action.
    pub fn examine_action(&self, at: Point) -> Option<&'a str> {
        self.surface_action(self.map.at(at)?)
    }

    /// Resolve a visible surface without treating a neighboring square as local.
    pub fn surface_action(&self, cell: crate::Cell<'a>) -> Option<&'a str> {
        match cell.furniture {
            Some(f) => self.furniture_action(f),
            None => cell
                .terrain
                .site
                .examine
                .as_deref()
                .filter(|&s| s != "none"),
        }
    }

    /// The same surface rules apply on both sides of an area boundary.
    pub fn can_examine_surface(&self, cell: crate::Cell<'a>) -> bool {
        has_flag(cell, "CONSOLE")
            || cell
                .furniture
                .and_then(|f| self.furniture_action(f))
                .is_some()
            || cell
                .terrain
                .site
                .examine
                .as_deref()
                .is_some_and(|s| s != "none")
    }

    /// BN's direction prompt highlights a square only once. Both surface
    /// layers count here, as do sealed contents, creatures and known traps.
    pub fn can_examine_at(&self, at: Point) -> bool {
        let Some(cell) = self.map.at(at) else {
            return false;
        };
        if self.player.x.abs_diff(at.x) > 1
            || self.player.y.abs_diff(at.y) > 1
            || self.vehicle_wall(self.player, at)
        {
            return false;
        }
        self.can_examine_surface(cell)
            || self.has_examine_contents(at)
            || self.known_trap(at).is_some()
    }

    fn has_examine_contents(&self, at: Point) -> bool {
        self.vehicle_at(at).is_some()
            || self.item_at(at).is_some()
            || self.corpses().any(|body| body.position == at)
            || if at == self.player {
                self.is_riding()
            } else {
                self.npc_at(at).is_some()
                    || self.monsters().iter().any(|m| m.hp > 0 && m.position == at)
            }
    }

    /// BN searches plain underbrush immediately. On a shared square it
    /// asks first, even for an undiscovered trap or the survivor's own tile.
    /// Check reach and the surface before consulting undiscovered traps.
    pub fn can_forage_immediately(&self, at: Point) -> bool {
        at != self.player
            && !self.is_riding()
            && self.examine_action(at) == Some("shrub_wildveggies")
            && self.can_examine_at(at)
            && !self.has_examine_contents(at)
            && self.active_trap(at).is_none()
    }

    /// BN uses the best carried tool, including worn tools. Nearby work also
    /// lists tools on the ground, which examining a lock must not borrow.
    fn best_lock_tool<'o>(
        &self,
        offers: &'o [Offer],
        job: &str,
        quality: &str,
    ) -> Option<&'o Offer> {
        let recipes = self.map.catalog().recipe_catalog().ok()?;
        offers
            .iter()
            .filter(|o| o.job.id == job && o.plan.is_ok())
            .filter_map(|offer| {
                let kind = match offer.order.tool {
                    Some(id) => {
                        self.item_id(self.instance(id).filter(|i| i.position.is_none())?.kind)
                    }
                    None if job == "pry" && self.bionic_active("bio_tools") => "toolset",
                    None => return None,
                };
                Some((recipes.quality(kind, quality)?, offer))
            })
            .min_by_key(|(level, _)| std::cmp::Reverse(*level))
            .map(|(_, offer)| offer)
    }

    /// Jobs offered by the examined object. Each job still checks its own
    /// reach, target, tools and costs. No job grants access through a wall.
    pub fn examine_offers(&self, at: Point) -> Vec<Offer> {
        let Some(action) = self.examine_action(at) else {
            return Vec::new();
        };
        if self.is_riding() || self.vehicle_wall(self.player, at) {
            return Vec::new();
        }
        let offers = self.work_offers(Worker::Survivor, &Target::Square(at));
        let inaccessible_curtains =
            action == "curtains" && !offers.iter().any(|o| o.job.id == "curtain_tear");
        let lock = action == "locked_object"
            || inaccessible_curtains
            || action == "door_peephole"
                && !self.map.inside(self.player)
                && self
                    .map
                    .at(at)
                    .is_some_and(|c| has_flag(c, "OPENCLOSE_INSIDE"));
        if lock || matches!(action, "safe" | "gunsafe_el") {
            let standing = self.posture() == Posture::Standing;
            let pry = self.best_lock_tool(&offers, "pry", "PRY");
            if lock {
                // An installed Fingerpick replaces hand picks even when flat.
                let pick = match offers.iter().find(|o| o.job.id == "pick_lock_bionic") {
                    Some(implant) => implant.plan.is_ok().then_some(implant),
                    None => self.best_lock_tool(&offers, "pick_lock", "LOCKPICK"),
                };
                let chosen = if standing { pry.or(pick) } else { pick.or(pry) };
                return chosen.into_iter().cloned().collect();
            }
            // Crouching or lying down bypasses prying for either kind of safe.
            if standing
                && self.map.at(at).is_some_and(|cell| {
                    cell.furniture
                        .unwrap_or(cell.terrain)
                        .site
                        .lock
                        .pry
                        .as_ref()
                        .is_some_and(|rule| rule.quality > 0)
                })
            {
                if let Some(offer) = pry {
                    return vec![offer.clone()];
                }
            }
        }
        offers
            .into_iter()
            .filter(|offer| {
                let id = offer.job.id;
                match action {
                    "curtains" => matches!(id, "curtain_peek" | "curtain_tear"),
                    "door_peephole" => id == "door_peephole",
                    "sign" => id == "write_sign",
                    "toggle_lights" => id == "light_switch",
                    "fireplace" => matches!(
                        id,
                        "start_fire" | "finger_fire" | "fold_furniture" | "extinguish_fireplace"
                    ),
                    "transform" => matches!(id, "transform_furniture" | "fold_furniture"),
                    "safe" => matches!(id, "crack_safe" | "try_dial"),
                    "gunsafe_el" => id == "hack_lock",
                    "open_safe" => id == "open_safe",
                    "bars" => id == "slip_bars",
                    "chainfence" => id == "leap",
                    "ledge" => {
                        matches!(id, "leap" | "climb_down" | "climb_up" | "pull_up_rope")
                    }
                    "rubble" => id == "clear_rubble",
                    "migo_nerve_cluster" => id == "nerve_cluster",
                    "fungus" => id == "fungal_flower",
                    "dimensional_portal" => id.starts_with("portal_"),
                    "pit" => id == "cover_pit",
                    "pit_covered" => id == "uncover_pit",
                    "aggie_plant" => id == "crop_fertilize",
                    "fswitch" | "pedestal_temple" | "pedestal_wyrm" => id.starts_with("temple_"),
                    "cardreader" | "cardreader_fp" | "cardreader_robofac"
                    | "cardreader_plutgen" => matches!(
                        id,
                        "hack_lock" | "swipe_id" | "press_mask" | "lock_reader_doors"
                    ),
                    "atm" | "slot_machine" | "vending" | "nanofab" | "nanoforge" => id == action,
                    "pay_gas" => matches!(id, "pay_gas" | "hack_lock"),
                    "gaspump" => id == "gas_pump",
                    "cloning_vat_examine" => id.starts_with("cloning_vat_"),
                    "egg_sackbw" | "egg_sackcs" | "egg_sackws" => id == "egg_sack",
                    "fluid_grid_fixture" => id.starts_with("fixture_") || id == "source_pour",
                    "toilet" | "water_source" | "clean_water_source" | "liquid_source" => {
                        matches!(id, "source_drink" | "source_fill" | "source_pour")
                    }
                    _ => {
                        settlement::examine::JOBS.iter().any(|job| job.id == id)
                            || id.starts_with("forage_")
                            || id.starts_with("maple_")
                            || id.starts_with("tank_")
                            || matches!(id, "marloss_harvest" | "dna_editor")
                    }
                }
            })
            .collect()
    }
}

/// A loose bar belongs on the work list but cannot hide an active toolset
/// when examining a lock. The selected row must replay and spend exactly 1 kJ.
#[cfg(test)]
#[test]
fn scenario_examine_pries_with_the_integrated_toolset_beside_a_loose_bar() -> anyhow::Result<()> {
    use crate::{
        catalog::checkout::data_root, overmap::ScenarioStart, Calendar, Catalog, Direction,
        Survivor, Wave,
    };
    let (mut data, maps) = Catalog::load_with_start_maps(&data_root().join("json"))?;
    data.enable_implant_rules();
    let (mut world, _) = World::new_scenario(
        &data,
        &maps,
        ScenarioStart {
            seed: 42,
            location: data
                .character_catalog()?
                .start_location("sloc_shelter")
                .unwrap(),
            bordered: false,
            map_extra: None,
            survivor: Survivor::new(&data),
            wave: Wave::CURRENT,
        },
    )?;
    world.clear_starting_monsters(world.player())?;
    world.enable_injuries()?;
    world.enable_settlement(Calendar::default())?;
    world.enable_surgery(&["bio_power_storage", "bio_tools"], 5000, 20)?;
    let at = world.player().neighbor(Direction::East).unwrap();
    world.reshape(at, true, "f_crate_c")?;
    let floor = world.player().neighbor(Direction::West).unwrap();
    world.edit_site(
        floor,
        crate::Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        },
    );
    let bar = world.place_single_by_id(floor, "halligan")?;
    assert!(world.examine_offers(at).is_empty());
    world.set_bionic("bio_tools", true)?;
    let offers = world.examine_offers(at);
    let [selected] = offers.as_slice() else {
        panic!("expected only the toolset")
    };
    assert_eq!(selected.job.id, "pry");
    assert_eq!(selected.order.tool, None);
    let work = world.nearby_offers();
    assert!(work
        .iter()
        .any(|o| o.job.id == "pry" && o.order.tool == Some(bar)));
    let replay = work.iter().find(|o| o.row() == selected.row()).unwrap();
    let before = world.bionic_power_j();
    world.start_work(replay.job.id, replay.order.clone(), u32::MAX)?;
    assert_eq!(before - world.bionic_power_j(), 1000);
    Ok(())
}

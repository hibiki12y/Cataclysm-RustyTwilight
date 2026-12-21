//! BN #9909 lets the survivor reload and unload a friendly robot through
//! monexamine. Old missions keep the v0.200.0 robot rules.
//!
//! The loaded ammo lives in the actor's timers only while it differs from
//! the native record, or from `starting_ammo` for a robot that never came
//! from a save. Every key is a BN item id with a positive count.
use crate::{
    character::StartingItem, fingerprint::Fingerprint, world::items::ItemDrop, world::Monster,
    world::World, Direction, MonsterDefinition, Outcome, MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use std::collections::BTreeMap;

/// The monster flags these rules read.
const AMMO_FLAGS: [&str; 2] = ["DROPS_AMMO", "INTERIOR_AMMO"];
/// Tile flags that add_item_or_charges and its overflow route read.
const DROP_FLAGS: [&str; 7] = [
    "NOITEM",
    "SEALED",
    "DESTROY_ITEM",
    "LIQUIDCONT",
    "SWIMMABLE",
    "NO_FLOOR",
    "SHARP",
];

/// One ammo id and an amount: rounds for count-by-charges ammo, otherwise
/// whole items, as BN counts them.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RobotAmmo {
    pub id: String,
    pub count: u32,
}

/// One `starting_ammo` entry of a robot, with the ids its `gun` attack
/// accepts beside it (monster::ammo_slot_items).
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RobotAmmoSlot {
    /// The `starting_ammo` id that names the slot.
    pub slot: String,
    /// monster::ammo_capacity_for_slot.
    pub capacity: u32,
    /// monster::ammo_count_for_slot, the total of every loaded variant.
    pub loaded: u32,
    /// monster::loaded_ammo_for_slot, or the slot id while it is empty.
    /// BN names the slot by this id in its menus.
    pub shown: String,
    /// The loaded variants in slot order, each above zero.
    pub ammo: Vec<RobotAmmo>,
    /// The compatible ammo the survivor carries, in slot order. Only loose
    /// rounds count for count-by-charges ammo, and whole items otherwise.
    pub carried: Vec<RobotAmmo>,
}

impl RobotAmmoSlot {
    /// The rounds missing from a full slot. An imported robot can hold more.
    pub fn missing(&self) -> u32 {
        self.capacity.saturating_sub(self.loaded)
    }
}

/// A preview of monexamine's reload and unload entries for one robot.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RobotReload {
    /// Every `starting_ammo` slot. BN orders them by interned id, which
    /// depends on the build, so CRT sorts them by id.
    pub slots: Vec<RobotAmmoSlot>,
    /// The survivor's moves for one reload or unload.
    pub moves: u32,
}

impl RobotReload {
    /// The (slot, carried variant) pairs that can be loaded now.
    pub fn reload_options(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.missing() > 0)
            .flat_map(|(i, s)| (0..s.carried.len()).map(move |j| (i, j)))
    }

    /// The (slot, loaded variant) pairs that can be unloaded.
    pub fn unload_options(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.slots
            .iter()
            .enumerate()
            .flat_map(|(i, s)| (0..s.ammo.len()).map(move |j| (i, j)))
    }

    /// BN's "already full" text, as opposed to "need compatible ammo".
    pub fn full(&self) -> bool {
        self.slots.iter().all(|s| s.missing() == 0)
    }
}

/// The result of one reload or unload.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RobotAmmoChange {
    pub slot: String,
    /// The ammo id that moved.
    pub id: String,
    /// The rounds or items that moved.
    pub count: u32,
    pub unloaded: bool,
    pub moves: u32,
}

impl MonsterDefinition {
    /// monexamine's has_reloadable_ammo: DROPS_AMMO with `starting_ammo`.
    pub fn reloadable_ammo(&self) -> bool {
        self.flags.contains("DROPS_AMMO") && !self.starting_ammo.is_empty()
    }
}

/// The positive `starting_ammo` counts of a robot type.
fn starting_ammo(def: &MonsterDefinition) -> BTreeMap<String, u32> {
    def.starting_ammo
        .iter()
        .filter(|(_, &n)| n > 0)
        .map(|(id, &n)| (id.clone(), n))
        .collect()
}

impl Monster<'_> {
    /// The ammo before any reload: the native record, or the full
    /// `starting_ammo` of a robot that never came from a save. monster::poly
    /// also sets `ammo = type->starting_ammo`, so a robot that changed its
    /// type since the save holds the new type's ammo.
    fn base_robot_ammo(&self) -> BTreeMap<String, u32> {
        match (&self.native, self.definition) {
            (Some(n), Some(def)) if n.kind() != def.id => starting_ammo(def),
            (Some(n), _) => n.robot_ammo.clone(),
            (None, Some(def)) if self.deployed_robot() && !def.flags.contains("INTERIOR_AMMO") => {
                BTreeMap::new()
            }
            (None, Some(def)) => starting_ammo(def),
            (None, None) => BTreeMap::new(),
        }
    }

    /// The ammo the robot holds now, including reloads and unloads.
    pub(in crate::world) fn live_robot_ammo(&self) -> BTreeMap<String, u32> {
        self.timers
            .robot_ammo
            .clone()
            .unwrap_or_else(|| self.base_robot_ammo())
    }

    /// Keep the timer empty while the base already agrees.
    pub(in crate::world) fn set_robot_ammo(&mut self, ammo: BTreeMap<String, u32>) {
        self.timers.robot_ammo = (ammo != self.base_robot_ammo()).then_some(ammo);
    }
}

impl World<'_> {
    /// Enable robot reloading and unloading for a new native campaign. The
    /// hash covers the monster and item data that the rules read.
    pub fn enable_native_robot_items(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.native_robot_controls_enabled()
                && !self.native_robot_items_enabled(),
            "robot items require a new native campaign with robot controls"
        );
        let mut hash = Fingerprint::new();
        let data = self.map.catalog();
        data.bind_robot_deployments(&mut hash)?;
        for d in data.monster_definitions() {
            let marked: Vec<_> = AMMO_FLAGS
                .into_iter()
                .filter(|f| d.flags.contains(*f))
                .collect();
            if marked.is_empty() && d.starting_ammo.is_empty() && d.revert_to_itype.is_none() {
                continue;
            }
            // Each slot with every id it accepts, and how each id counts.
            let slots: Vec<_> = d
                .starting_ammo
                .iter()
                .map(|(slot, n)| {
                    let items: Vec<_> = data
                        .ammo_slot_items(d, slot)
                        .into_iter()
                        .map(|id| {
                            let kind = data
                                .item_definition(&id)
                                .map(|it| (&it.kind, it.count_by_charges));
                            (id, kind)
                        })
                        .collect();
                    (slot, n, items)
                })
                .collect();
            hash.record(&(&d.id, marked, slots))?;
        }
        // The shutdown drop and the unload spill overflow by these tile
        // rules. The map checksum covers only tile ids, and max_volume is
        // outside the legacy definition checksum, so bind them here.
        let tiles = data
            .terrains()
            .map(|d| ("terrain", d))
            .chain(data.furnishings().map(|d| ("furniture", d)));
        for (layer, d) in tiles {
            let flags: Vec<_> = DROP_FLAGS
                .into_iter()
                .filter(|f| d.flags.contains(*f))
                .collect();
            let max_volume_ml = d
                .max_volume_ml
                .with_context(|| format!("{}: invalid max_volume", d.id))?;
            hash.record(&(layer, &d.id, d.cost, max_volume_ml, flags, &d.trap))?;
        }
        for t in data.traps() {
            hash.record(&("trap", &t.id, t.benign))?;
        }
        self.mounts.as_mut().expect("mount rules").robot_items = Some(hash.finish());
        Ok(())
    }

    pub fn native_robot_items_enabled(&self) -> bool {
        self.mounts.is_some_and(|s| s.robot_items.is_some())
    }

    /// game::examine opens pet_menu for a robot with the `pet` effect and
    /// mfriend_menu for another friendly robot that is not a mech, card
    /// robot or grocery bot. Both list reload for DROPS_AMMO with
    /// `starting_ammo`, whatever mission tracks the robot. CRT also needs
    /// the revert item, since only those robots import their ammo map, and
    /// leaves out INTERIOR_AMMO payloads and spell summons, which BN never
    /// saves with ammo.
    fn reload_target(&self, dir: Direction) -> Option<usize> {
        if !self.native_robot_items_enabled() || self.is_riding() {
            return None;
        }
        let index = self.examined_robot(dir)?;
        let m = &self.zombies[index];
        let def = m.definition?;
        let card = ["RIDEABLE_MECH", "CARD_OVERRIDE", "PAY_BOT"]
            .iter()
            .any(|f| def.flags.contains(*f));
        (m.summon.is_none()
            && def.reloadable_ammo()
            && !def.flags.contains("INTERIOR_AMMO")
            && def.revert_to_itype.is_some()
            && (m.bn_pet_effect() || m.bn_friendly() && !card))
            .then_some(index)
    }

    /// The carried copies of an ammo id in spending order: the wielded
    /// copy first, then the lowest physical id, as for cards and cash.
    fn carried_ammo(&self, id: &str) -> Vec<(u64, u32)> {
        let wielded = self.weapon_instance();
        let counted = self
            .map
            .catalog()
            .item_definition(id)
            .is_some_and(|d| d.count_by_charges);
        let mut copies: Vec<_> = self
            .instances()
            .filter(|it| {
                it.position.is_none()
                    && (!it.equipped || Some(it.id) == wielded)
                    && self.conjuration(it.id).is_none()
                    && self.item_id(it.kind) == id
            })
            .filter_map(|it| {
                // A whole item counts once, as BN's amount_of does.
                let n = if counted {
                    self.pack_charges(it.id)?
                } else {
                    1
                };
                (n > 0).then_some((it.id, u32::from(n)))
            })
            .collect();
        copies.sort_by_key(|&(copy, _)| (Some(copy) != wielded, copy));
        copies
    }

    /// Pick physical copies before spending any of them. A loose pack
    /// can supply part of the request, a whole tool always supplies one.
    fn robot_rounds(&self, id: &str, mut limit: u32) -> Result<Vec<(u64, u16)>> {
        let mut plan = Vec::new();
        for (copy, n) in self.carried_ammo(id) {
            if limit == 0 {
                break;
            }
            let spent = n.min(limit);
            plan.push((copy, u16::try_from(spent)?));
            limit -= spent;
        }
        Ok(plan)
    }

    /// An internal drone payload is part of its item. For an external
    /// slot BN starts empty and takes loose compatible rounds, even when
    /// programming will fail. Overlapping slots share their loaded rounds.
    pub(in crate::world) fn load_deployed_robot(
        &mut self,
        def: &MonsterDefinition,
    ) -> Result<BTreeMap<String, u32>> {
        if def.flags.contains("INTERIOR_AMMO") {
            return Ok(starting_ammo(def));
        }
        let mut loaded = BTreeMap::<String, u32>::new();
        for (slot, &capacity) in &def.starting_ammo {
            let variants = self.map.catalog().ammo_slot_items(def, slot);
            let mut room =
                capacity.saturating_sub(variants.iter().filter_map(|id| loaded.get(id)).sum());
            for id in variants {
                if room == 0 {
                    break;
                }
                for (copy, spent) in self.robot_rounds(&id, room)? {
                    self.spend_carried(copy, spent);
                    room -= u32::from(spent);
                    *loaded.entry(id.clone()).or_default() += u32::from(spent);
                }
            }
        }
        Ok(loaded)
    }

    fn reload_slots(&self, m: &Monster<'_>) -> Vec<RobotAmmoSlot> {
        let Some(def) = m.definition else {
            return Vec::new();
        };
        let data = self.map.catalog();
        let live = m.live_robot_ammo();
        def.starting_ammo
            .iter()
            .map(|(slot, &capacity)| {
                let items = data.ammo_slot_items(def, slot);
                let ammo: Vec<_> = items
                    .iter()
                    .filter_map(|id| {
                        let count = *live.get(id)?;
                        (count > 0).then(|| RobotAmmo {
                            id: id.clone(),
                            count,
                        })
                    })
                    .collect();
                let loaded = ammo.iter().map(|a| a.count).sum();
                // A tie keeps the slot id, otherwise the first highest count.
                let mut shown: Option<&RobotAmmo> = None;
                for a in &ammo {
                    if shown.map_or(true, |s| {
                        a.count > s.count || a.count == s.count && a.id == *slot
                    }) {
                        shown = Some(a);
                    }
                }
                let carried = items
                    .iter()
                    .filter(|id| data.item_definition(id).is_some())
                    .filter_map(|id| {
                        let count = self.carried_ammo(id).iter().map(|&(_, n)| n).sum::<u32>();
                        (count > 0).then(|| RobotAmmo {
                            id: id.clone(),
                            count,
                        })
                    })
                    .collect();
                RobotAmmoSlot {
                    slot: slot.clone(),
                    capacity,
                    loaded,
                    shown: shown.map_or_else(|| slot.clone(), |a| a.id.clone()),
                    ammo,
                    carried,
                }
            })
            .collect()
    }

    /// Preview monexamine's reload and unload entries for the robot in
    /// `dir`. None if BN would not offer them.
    pub fn robot_reload(&self, dir: Direction) -> Option<RobotReload> {
        let m = &self.zombies[self.reload_target(dir)?];
        Some(RobotReload {
            slots: self.reload_slots(m),
            moves: MOVES_PER_TURN,
        })
    }

    /// The sealed contents of a drone. An imported empty payload stays
    /// empty. Activating an inactive drone supplies its initial payload.
    pub fn robot_payload(&self, m: &Monster<'_>) -> Option<BTreeMap<String, u32>> {
        let def = m.definition?;
        if !self.native_robot_items_enabled()
            || !def.flags.contains("INTERIOR_AMMO")
            || def.revert_to_itype.is_none()
        {
            return None;
        }
        Some(match &m.native {
            Some(n) if n.kind() == def.id => n.robot_payload.clone(),
            _ => starting_ammo(def),
        })
    }

    /// The ammo a robot holds now. INTERIOR_AMMO payloads never drop and
    /// are left out, as are ids the catalog does not know. The v0.200.0
    /// rules keep the saved map even after the robot changed its type.
    pub fn robot_ammo(&self, m: &Monster<'_>) -> BTreeMap<String, u32> {
        let Some(def) = m.definition else {
            return BTreeMap::new();
        };
        if def.flags.contains("INTERIOR_AMMO") {
            return BTreeMap::new();
        }
        let ammo = match &m.native {
            Some(n) if !self.native_robot_items_enabled() => n.robot_ammo.clone(),
            _ => m.live_robot_ammo(),
        };
        let data = self.map.catalog();
        ammo.into_iter()
            .filter(|(id, n)| {
                *n > 0 && *n <= u32::from(u16::MAX) && data.item_definition(id).is_some()
            })
            .collect()
    }

    /// monexamine::reload_monster_weapons. Load as many carried rounds of
    /// `id` as the slot misses for 100 moves. A full slot or no carried
    /// ammo is refused without spending time.
    pub fn reload_robot(
        &mut self,
        dir: Direction,
        slot: &str,
        id: &str,
    ) -> Result<RobotAmmoChange> {
        let preview = self.robot_reload(dir).context("no robot to reload")?;
        let index = self.reload_target(dir).context("missing robot")?;
        let row = preview
            .slots
            .iter()
            .find(|s| s.slot == slot)
            .context("unknown ammo slot")?;
        ensure!(row.missing() > 0, "the robot's weapons are already full");
        let held = row
            .carried
            .iter()
            .find(|a| a.id == id)
            .context("no compatible ammo carried")?;
        let amount = row.missing().min(held.count);
        let load = self.load();
        let elapsed = self.elapsed_cost(preview.moves);
        let plan = self.robot_rounds(id, amount)?;
        ensure!(
            plan.iter().map(|&(_, n)| u32::from(n)).sum::<u32>() == amount,
            "the carried ammo does not cover the reload"
        );
        for (copy, spent) in plan {
            self.spend_carried(copy, spent);
        }
        let m = &mut self.zombies[index];
        let mut ammo = m.live_robot_ammo();
        *ammo.entry(id.to_owned()).or_default() += amount;
        m.set_robot_ammo(ammo);
        self.clear_action_feedback();
        self.reset_aim();
        self.advance_clock(Outcome::Waited, preview.moves, elapsed, load);
        Ok(RobotAmmoChange {
            slot: slot.to_owned(),
            id: id.to_owned(),
            count: amount,
            unloaded: false,
            moves: preview.moves,
        })
    }

    /// monexamine::unload_monster_weapons. Every loaded round of `id` goes
    /// into the inventory for 100 moves, count-by-charges ammo as one
    /// stack. BN's i_add_or_drop spills what cannot be carried from the
    /// survivor's square with add_item_or_charges. If no square takes a
    /// count-by-charges stack, nothing changes. Other ammo moves one item
    /// at a time and stops at the first that fits nowhere: the robot keeps
    /// the rest and, as in BN, a partial unload takes no time.
    pub fn unload_robot(
        &mut self,
        dir: Direction,
        slot: &str,
        id: &str,
    ) -> Result<RobotAmmoChange> {
        let preview = self.robot_reload(dir).context("no robot to unload")?;
        let index = self.reload_target(dir).context("missing robot")?;
        let count = preview
            .slots
            .iter()
            .find(|s| s.slot == slot)
            .context("unknown ammo slot")?
            .ammo
            .iter()
            .find(|a| a.id == id)
            .context("no such ammo loaded")?
            .count;
        let stack = self
            .map
            .catalog()
            .item_definition(id)
            .context("unknown robot ammo")?
            .count_by_charges;
        let load = self.load();
        let elapsed = self.elapsed_cost(preview.moves);
        let mut next = self.clone();
        let (copies, each) = if stack { (1, count) } else { (count, 1) };
        let mut moved = 0;
        for _ in 0..copies {
            let drop = StartingItem {
                id: id.to_owned(),
                count: 1,
                charges: stack.then_some(each),
                ..Default::default()
            };
            let spilled: Vec<_> = next
                .place_bn_stack(next.player, &[drop])?
                .into_iter()
                .filter(|&copy| !matches!(next.pickup(copy), Outcome::PickedUp(_)))
                .collect();
            if !spilled.is_empty()
                && next.settle_overflowing(next.player, &spilled, false) == ItemDrop::Refused
            {
                break;
            }
            moved += each;
        }
        ensure!(moved > 0, "you can't unload the robot right now");
        let m = &mut next.zombies[index];
        let mut ammo = m.live_robot_ammo();
        if moved == count {
            ammo.remove(id);
        } else {
            *ammo.get_mut(id).context("missing robot ammo")? -= moved;
        }
        m.set_robot_ammo(ammo);
        next.clear_action_feedback();
        next.reset_aim();
        let moves = if moved == count {
            next.advance_clock(Outcome::Waited, preview.moves, elapsed, load);
            preview.moves
        } else {
            0
        };
        *self = next;
        Ok(RobotAmmoChange {
            slot: slot.to_owned(),
            id: id.to_owned(),
            count: moved,
            unloaded: true,
            moves,
        })
    }

    /// A saved ammo map exists only under these rules, on a robot that the
    /// menu can reach. It must differ from the base, hold only positive
    /// counts of the robot's slot ids, and fit each slot. A slot that the
    /// import already filled past capacity may keep that much. Slots that
    /// share an id share their rounds, and BN fills each one up to its own
    /// capacity, so every slot may hold as much as the largest of them.
    pub(in crate::world) fn validate_robot_ammo(&self, m: &Monster<'_>) -> Result<()> {
        let Some(ammo) = &m.timers.robot_ammo else {
            return Ok(());
        };
        let def = m.definition.context("invalid robot ammo")?;
        ensure!(
            self.native_robot_items_enabled()
                && m.summon.is_none()
                && (def.flags.contains("DROPS_AMMO") || m.deployed_robot())
                && !def.flags.contains("INTERIOR_AMMO")
                && def.revert_to_itype.is_some()
                && *ammo != m.base_robot_ammo()
                && ammo.values().all(|&n| n > 0),
            "invalid robot ammo"
        );
        let data = self.map.catalog();
        let base = m.base_robot_ammo();
        let slots: Vec<_> = def
            .starting_ammo
            .iter()
            .map(|(slot, &capacity)| (data.ammo_slot_items(def, slot), capacity))
            .collect();
        let mut slotted = std::collections::BTreeSet::new();
        for (items, _) in &slots {
            let total = |map: &BTreeMap<String, u32>| -> u64 {
                items
                    .iter()
                    .filter_map(|id| map.get(id))
                    .map(|&n| u64::from(n))
                    .sum()
            };
            let room = slots
                .iter()
                .filter(|(other, _)| other.iter().any(|id| items.contains(id)))
                .map(|&(_, capacity)| u64::from(capacity))
                .max()
                .unwrap_or_default();
            ensure!(total(ammo) <= room.max(total(&base)), "invalid robot ammo");
            slotted.extend(items.iter().cloned());
        }
        // Ids outside every slot can only come from the import, and no
        // menu entry reaches them.
        for (id, n) in ammo {
            ensure!(
                data.item_definition(id).is_some()
                    && (slotted.contains(id) || base.get(id) == Some(n)),
                "invalid robot ammo"
            );
        }
        for (id, n) in &base {
            ensure!(
                slotted.contains(id) || ammo.get(id) == Some(n),
                "invalid robot ammo"
            );
        }
        Ok(())
    }
}

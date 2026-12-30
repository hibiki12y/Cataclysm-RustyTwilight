//! monexamine::deactivate_pet turns a friendly robot back into its item.
//! BN detaches the gear in a fixed order, each piece to its own square,
//! then removes the robot without a corpse, loot or kill credit.
use crate::{
    character::{RobotItemState, StartingItem},
    world::{Item, Monster, World},
    Direction, Outcome, MOVES_PER_TURN,
};
use anyhow::{Context, Result};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// BN deducts this from the survivor for each bag, bag dump and armor.
const HANDLING: u32 = 2 * MOVES_PER_TURN;
/// itype::max_damage when an item type does not set it.
const MAX_DAMAGE: u32 = RobotItemState::MAX_DAMAGE;

/// A preview of monexamine::deactivate_pet, or the result after it ran.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RobotShutdown {
    /// The `revert_to_itype` item that appears on the robot's square.
    pub item: String,
    /// BN labels the pet menu entry "Remove items and deactivate" when
    /// the robot has a bag, armor, a leash, tack or a battery.
    pub gear: bool,
    /// The bag contents drop on the survivor's square for 200 moves.
    /// Under the native robot item rules each piece of gear that drops
    /// overflows from its square as BN's add_item_or_charges does.
    pub bag_contents: bool,
    /// The bag drops on the survivor's square for 200 moves.
    pub bag: bool,
    /// The armor drops on the robot's square for 200 moves.
    pub armor: bool,
    /// The leash goes into the inventory, or at the survivor's feet.
    pub leash: bool,
    /// The tack goes into the inventory, or at the survivor's feet.
    pub tack: bool,
    /// The battery drops on the survivor's square with its charge.
    pub battery: bool,
    /// Rounds and tools that drop on the robot's square. Count-by-charges
    /// ammo is one stack, and anything else is that many items.
    pub ammo: BTreeMap<String, u32>,
    /// The survivor's moves: 100, plus 200 for each bag step and armor.
    pub moves: u32,
    /// BN's HP-derived item damage (0..=4000). The native robot item
    /// rules keep it on the dropped item; before them the item dropped
    /// undamaged.
    pub damage: u32,
    /// BN keeps the nickname as the item label. The native robot item
    /// rules keep it on the dropped item; before them it was lost.
    pub label: Option<String>,
    /// BN marks the item SPAWN_FRIENDLY for a robot with the `pet` effect.
    /// The native robot item rules keep the mark on the dropped item.
    pub friendly_spawn: bool,
}

/// Where each physical piece goes. Indices refer to the native record.
#[derive(Default)]
struct Plan {
    contents: Vec<usize>,
    stored: Vec<u64>,
    bag: Option<Detached>,
    armor: Option<Detached>,
    rope: Option<Detached>,
    tack: Option<Detached>,
    cell: Option<u64>,
}

#[derive(Clone, Copy)]
enum Detached {
    Native(usize),
    Cargo(u64),
}

impl Monster<'_> {
    fn native_slot(&self, index: Option<usize>) -> Option<Detached> {
        index
            .filter(|&i| self.owns_native_slot(i))
            .map(Detached::Native)
    }

    fn shutdown_plan(&self) -> Plan {
        let n = self.native.as_deref();
        let mut plan = Plan::default();
        // remove_bag_from dumps and detaches only an actual storage item.
        if self.bag_equipped() {
            plan.bag = self
                .timers
                .bag
                .as_ref()
                .and_then(|b| b.fitted)
                .map(Detached::Cargo)
                .or_else(|| self.native_slot(n.and_then(|n| n.storage_index)));
            if plan.bag.is_some() {
                plan.contents = n
                    .map_or(0..0, |n| 0..n.inventory_count)
                    .filter(|&i| self.owns_native_slot(i))
                    .collect();
                plan.stored = self.bag_item_ids().collect();
            }
        }
        if self.armored() {
            plan.armor = self
                .fitted_armor()
                .map(Detached::Cargo)
                .or_else(|| self.native_slot(n.and_then(|n| n.armor_index)));
        }
        let leash = self.leash_state();
        if leash.tied || leash.leashed {
            plan.rope = leash
                .rope
                .map(Detached::Cargo)
                .or_else(|| self.native_slot(n.and_then(|n| n.tied_index)));
        }
        plan.tack = self
            .timers
            .care
            .and_then(|c| c.tack)
            .map(Detached::Cargo)
            .or_else(|| self.native_slot(n.and_then(|n| n.tack_index)));
        plan.cell = self.mech_cell();
        plan
    }

    /// monster::to_item scales the damage from the remaining HP.
    fn revert_damage(&self) -> u32 {
        let max = u32::from(self.max_hp()).max(1);
        let factor = ((MAX_DAMAGE + 1) * u32::from(self.hp) / max).max(1);
        (MAX_DAMAGE + 1).saturating_sub(factor).min(MAX_DAMAGE)
    }
}

impl World<'_> {
    /// A summon, a hallucination, a mission reward, a Hub turret or a robot that a site or
    /// BN mission tracks must stay as it is.
    fn protected_robot(&self, m: &Monster<'_>) -> bool {
        let site = self
            .map
            .assignment
            .as_ref()
            .is_some_and(|s| s.targets.contains(&m.spawn_index));
        m.is_passing()
            || m.mission_pet.is_some()
            || m.hub_turret
            || site
            || m.native.as_ref().is_some_and(|n| n.mission.is_some())
    }

    /// game::examine sends a `pet` robot to pet_menu and any other friendly
    /// robot to mfriend_menu. Both offer deactivation, but never while
    /// riding, for a grocery bot, or before a mech or utility robot took
    /// its card.
    fn shutdown_target(&self, dir: Direction) -> Option<usize> {
        if self.is_riding() || self.lifecycle.is_none() {
            return None;
        }
        let index = self.examined_robot(dir)?;
        let m = &self.zombies[index];
        let def = m.definition?;
        let card = ["RIDEABLE_MECH", "CARD_OVERRIDE"]
            .iter()
            .any(|f| def.flags.contains(*f));
        (!self.protected_robot(m)
            && !def.flags.contains("PAY_BOT")
            && def
                .revert_to_itype
                .as_deref()
                .is_some_and(|id| self.map.catalog().item_definition(id).is_some())
            && (m.bn_pet_effect() || m.bn_friendly() && !card))
            .then_some(index)
    }

    /// Preview the deactivation of the robot in `dir`.
    pub fn robot_shutdown(&self, dir: Direction) -> Option<RobotShutdown> {
        self.shutdown_report(&self.zombies[self.shutdown_target(dir)?])
    }

    fn shutdown_report(&self, m: &Monster<'_>) -> Option<RobotShutdown> {
        let plan = m.shutdown_plan();
        let contents = !plan.contents.is_empty() || !plan.stored.is_empty();
        let pet = m.bn_pet_effect();
        let moves = MOVES_PER_TURN
            + HANDLING * (u32::from(contents) + u32::from(plan.bag.is_some()))
            + HANDLING * u32::from(plan.armor.is_some());
        let leash = m.leash_state();
        Some(RobotShutdown {
            item: m.definition?.revert_to_itype.clone()?,
            gear: pet
                && (m.bag_equipped()
                    || m.armored()
                    || leash.leashed
                    || plan.tack.is_some()
                    || plan.cell.is_some()),
            bag_contents: contents,
            bag: plan.bag.is_some(),
            armor: plan.armor.is_some(),
            leash: plan.rope.is_some(),
            tack: plan.tack.is_some(),
            battery: plan.cell.is_some(),
            ammo: self.robot_ammo(m),
            moves,
            damage: m.revert_damage(),
            label: m
                .pet_nickname()
                .map(str::to_owned)
                .or_else(|| m.original_name().map(str::to_owned)),
            friendly_spawn: pet,
        })
    }

    fn place_detached(
        &mut self,
        m: &Monster<'_>,
        piece: Detached,
        at: crate::Point,
    ) -> Result<Vec<u64>> {
        match piece {
            Detached::Cargo(id) => {
                let zone = self.active_zone().to_owned();
                self.drop_stored_items(&zone, at, std::iter::once(id));
                Ok(vec![id])
            }
            Detached::Native(i) => {
                let item = m
                    .native
                    .as_ref()
                    .and_then(|n| n.items.get(i))
                    .context("missing robot gear")?;
                self.place_bn_stack(at, std::slice::from_ref(item))
            }
        }
    }

    /// Drop `piece` on `at` with map::add_item_or_charges. With `overflow`
    /// it moves as BN's overflow moves it, or is lost where no square
    /// takes it; BN's callers ignore a refused item.
    fn drop_detached(
        &mut self,
        m: &Monster<'_>,
        piece: Detached,
        at: crate::Point,
        overflow: bool,
    ) -> Result<Vec<u64>> {
        if let Detached::Cargo(id) = piece {
            self.drop_cargo(at, &[id], overflow);
            return Ok(vec![id]);
        }
        let ids = self.place_detached(m, piece, at)?;
        if overflow {
            self.settle_overflowing(at, &ids, false);
        }
        Ok(ids)
    }

    /// Drop stored pieces on `at` one by one, so that each one that
    /// overflows sees the pieces placed before it.
    fn drop_cargo(&mut self, at: crate::Point, ids: &[u64], overflow: bool) {
        let zone = self.active_zone().to_owned();
        for &id in ids {
            self.drop_stored_items(&zone, at, std::iter::once(id));
            if overflow {
                self.settle_dropped(at, id);
            }
        }
    }

    /// BN's i_add never refuses. CRT leaves a piece it cannot carry at the
    /// survivor's feet.
    fn carry_detached(&mut self, m: &Monster<'_>, piece: Detached) -> Result<()> {
        for id in self.place_detached(m, piece, self.player)? {
            let _ = self.pickup(id);
        }
        Ok(())
    }

    /// Some monster's `revert_to_itype` names this item, so it can carry
    /// the state monster::to_item writes.
    pub(in crate::world) fn robot_item_kind(&self, kind: Item) -> bool {
        let id = self.item_id(kind);
        self.map
            .catalog()
            .monster_definitions()
            .any(|d| d.revert_to_itype.as_deref() == Some(id))
    }

    /// Generated worlds can also recover a damaged robot from an EMP.
    pub(in crate::world) fn robot_item_state_enabled(&self) -> bool {
        self.native_robot_items_enabled() || self.robot_pulses_enabled()
    }

    /// Only one robot item outside a container can carry its own state.
    pub(in crate::world) fn valid_robot_item(&self, kind: Item, state: &RobotItemState) -> bool {
        state.valid() && self.robot_item_kind(kind)
    }

    /// monexamine::deactivate_pet. Every piece starts where BN puts it, the
    /// revert item and the ammo on the robot's square, and the robot leaves
    /// the map as an item. Under the native robot item rules every piece
    /// that BN drops with add_item_or_charges overflows as it does, in
    /// BN's order: bag contents, bag, armor, battery, revert item, ammo.
    /// An item that no square takes is lost. Before those rules every
    /// piece stays on its square. Nothing changes if any placement fails.
    pub fn deactivate_robot(&mut self, dir: Direction) -> Result<RobotShutdown> {
        let report = self.robot_shutdown(dir).context("no robot to deactivate")?;
        let index = self.shutdown_target(dir).context("missing robot")?;
        let m = self.zombies[index].clone();
        let plan = m.shutdown_plan();
        let at = m.position;
        let load = self.load();
        let elapsed = self.elapsed_cost(report.moves);
        let mut next = self.clone();
        let overflow = next.native_robot_items_enabled();
        let mut handled = BTreeSet::new();
        if let Some(bag) = plan.bag {
            for &i in &plan.contents {
                let item = m
                    .native
                    .as_ref()
                    .map(|n| n.items[i].clone())
                    .context("missing bag item")?;
                if overflow {
                    // monster::drop_items adds each item with overflow.
                    next.place_overflowing(next.player, &[item], false)?;
                } else {
                    next.place_bn_stack(next.player, &[item])?;
                }
            }
            next.drop_cargo(next.player, &plan.stored, overflow);
            handled.extend(plan.stored.iter().copied());
            handled.extend(next.drop_detached(&m, bag, next.player, overflow)?);
        }
        if let Some(armor) = plan.armor {
            handled.extend(next.drop_detached(&m, armor, at, overflow)?);
        }
        for piece in [plan.rope, plan.tack].into_iter().flatten() {
            if let Detached::Cargo(id) = piece {
                handled.insert(id);
            }
            next.carry_detached(&m, piece)?;
        }
        if let Some(cell) = plan.cell {
            next.drop_cargo(next.player, &[cell], overflow);
            handled.insert(cell);
        }
        // Defensive: no robot that can be deactivated holds gear outside the
        // BN steps, since only a PAY_BOT lapse clears has_bag. Anything that
        // appears there later must still leave the creature's cargo.
        let rest: Vec<_> = m
            .stored_pet_items()
            .filter(|id| !handled.contains(id))
            .collect();
        next.drop_cargo(at, &rest, overflow);
        next.drop_robot_body(at, &report, overflow)?;
        next.record_deactivation(index);
        next.zombies.remove(index);
        next.clear_action_feedback();
        next.reset_aim();
        next.advance_clock(Outcome::Waited, report.moves, elapsed, load);
        *self = next;
        Ok(report)
    }

    /// A round stack and a set of physical payloads use different units.
    pub(in crate::world) fn loose_robot_ammo(&self, id: &str, n: u32) -> StartingItem {
        let stack = self
            .map
            .catalog()
            .item_definition(id)
            .is_some_and(|d| d.count_by_charges);
        StartingItem {
            id: id.to_owned(),
            count: if stack { 1 } else { n },
            charges: stack.then_some(n),
            ..Default::default()
        }
    }

    /// Return the same body and remaining rounds after a manual shutdown
    /// or an EMP. The caller decides where detachable possessions go.
    fn drop_robot_body(
        &mut self,
        at: crate::Point,
        report: &RobotShutdown,
        overflow: bool,
    ) -> Result<()> {
        let mut drops = vec![StartingItem {
            id: report.item.clone(),
            count: 1,
            ..Default::default()
        }];
        drops.extend(
            report
                .ammo
                .iter()
                .map(|(id, &n)| self.loose_robot_ammo(id, n)),
        );
        if overflow {
            // BN places the item with add_item_or_charges and ignores a
            // refusal, so an item that fits nowhere is lost. Each ammo
            // entry then goes through spawn_an_item.
            drops[0].robot = RobotItemState {
                damage: report.damage,
                label: report.label.clone(),
                friendly: report.friendly_spawn,
                ..Default::default()
            }
            .nonempty();
            let (item, ammo) = drops.split_at(1);
            self.place_overflowing(at, item, false)?;
            self.place_overflowing(at, ammo, true)?;
        } else {
            self.place_bn_stack(at, &drops)?;
        }
        Ok(())
    }

    /// EMP does not open the pet menu, spend player time or put equipment
    /// in the survivor's inventory. Stage the complete conversion so a
    /// placement error can fall back to damage without duplicating gear.
    pub(in crate::world) fn emp_shutdown(&mut self, index: usize) -> bool {
        let m = &self.zombies[index];
        if self.lifecycle.is_none()
            || self.protected_robot(m)
            || self.ridden_slot() == Some(m.spawn_index)
            || m.definition.is_some_and(|d| d.flags.contains("PAY_BOT"))
        {
            return false;
        }
        let Some(report) = self.shutdown_report(m) else {
            return false;
        };
        let at = m.position;
        let mut next = self.clone();
        if let Some(native) = &m.native {
            for (i, piece) in native.items.iter().enumerate() {
                if m.owns_native_slot(i)
                    && next
                        .place_overflowing(at, std::slice::from_ref(piece), false)
                        .is_err()
                {
                    return false;
                }
            }
        }
        next.drop_cargo(at, &m.stored_pet_items().collect::<Vec<_>>(), true);
        if next.drop_robot_body(at, &report, true).is_err() {
            return false;
        }
        next.record_deactivation(index);
        next.zombies.remove(index);
        *self = next;
        true
    }
}

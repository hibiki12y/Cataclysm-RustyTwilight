//! A robot released from an item is a permanent member of the population.
//! Only its origin survives deactivation. On restore, rebuild even absent
//! robots before tracking migrations, deaths and the survivor's kills.
use super::{Monster, Population, World};
use crate::{
    catalog::RobotUse,
    character::RobotItemState,
    fingerprint::Fingerprint,
    random::Random,
    world::{items::snapshot::Ids, mounts::Allegiance},
    Catalog, Direction, ItemDefinition, MonsterDefinition, Outcome, Point, SpawnKind,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

// An item can be deployed repeatedly, but each activation has a new slot.
const FIRST: usize = super::SlotRange::Robots.start();

/// What the survivor knows before activating an inactive robot. A random
/// placement needs no direction. A guaranteed result takes precedence
/// over the skill check and never consumes a preview roll.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct RobotDeployment<'a> {
    pub monster: &'a str,
    pub hp: u16,
    pub moves: u32,
    pub random: bool,
    pub is_pet: bool,
    pub loads_ammo: bool,
    pub intelligence: u8,
    pub skill: u32,
    pub difficulty: u16,
    pub guaranteed_friendly: Option<bool>,
}

/// The robot immediately after activation, before the world clock advances.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct DeployedRobot {
    pub position: Point,
    pub friendly: bool,
    pub pet: bool,
    pub hp: u16,
    pub moves: u32,
}

/// The original allegiance and label follow the robot even across floors.
/// The source fingerprint binds the actor to one consumed copy.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(in crate::world) struct RobotOrigin {
    pub(in crate::world) allegiance: Allegiance,
    label: Option<String>,
    source: u64,
}

/// How a robot deployment was triggered.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum DeployMode {
    #[default]
    Manual,
    Thrown,
    Radio,
}

impl DeployMode {
    fn is_manual(&self) -> bool {
        *self == Self::Manual
    }
}

/// Enough to replay the programming check independently of combat rolls,
/// later changes to the survivor's skills and the live actor's location.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Birth {
    pub(super) at: u64,
    item: u64,
    kind: String,
    center: Point,
    position: Point,
    intelligence: u8,
    skill: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    state: Option<RobotItemState>,
    #[serde(default, skip_serializing_if = "DeployMode::is_manual")]
    mode: DeployMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    override_monster: Option<String>,
}

impl Population {
    pub(super) fn robot_birth(&self, slot: usize) -> Option<u64> {
        self.deployments.get(slot.checked_sub(FIRST)?).map(|b| b.at)
    }
}

impl Monster<'_> {
    pub(in crate::world) fn original_name(&self) -> Option<&str> {
        self.deployed
            .as_ref()
            .and_then(|r| r.label.as_deref())
            .or_else(|| self.native.as_ref()?.name.as_deref())
    }

    /// This actor came from a physical robot item during the campaign.
    pub fn deployed_robot(&self) -> bool {
        self.deployed.is_some()
    }
}

/// Require both directions of the item/monster link. In particular the
/// artificial womb's placeholder is not a robot the survivor can deploy
/// without a `place_monster_override` var.
fn robot<'a>(
    data: &'a Catalog,
    item: &'a ItemDefinition,
) -> Option<(&'a RobotUse, &'a MonsterDefinition)> {
    robot_for(data, item, None, false)
}

fn robot_for<'a>(
    data: &'a Catalog,
    item: &'a ItemDefinition,
    override_monster: Option<&str>,
    allow_radio: bool,
) -> Option<(&'a RobotUse, &'a MonsterDefinition)> {
    let rule = item.robot_use.as_deref()?.as_ref().ok()?;
    if item.count_by_charges || (item.flags.contains("RADIO_MOD") && !allow_radio) {
        return None;
    }
    let monster_id = override_monster.unwrap_or(&rule.monster_id);
    let def = data.monster_definition(monster_id)?;
    let link_ok = override_monster.is_some() || def.revert_to_itype.as_deref() == Some(&item.id);
    (link_ok && data.spawn_enabled(SpawnKind::Monster, &def.id)).then_some((rule, def))
}

impl Catalog {
    /// Bind placement data separately from the item fields used by old saves.
    pub(in crate::world) fn bind_robot_deployments(&self, hash: &mut Fingerprint) -> Result<()> {
        for id in self.item_ids() {
            let Some(item) = self.item_definition(id) else {
                continue;
            };
            let Some(action) = item.robot_use.as_deref() else {
                continue;
            };
            if let Err(error) = action {
                anyhow::bail!("{id}: invalid place_monster action: {error}");
            }
            let Some((rule, def)) = robot(self, item) else {
                continue;
            };
            ensure!(
                rule.moves > 0
                    && def.hp > 0
                    && def.attack_cost > 0
                    && rule.skills.iter().all(|s| !s.is_empty())
                    && def
                        .starting_ammo
                        .values()
                        .all(|&n| n <= u32::from(u16::MAX)),
                "{id}: invalid robot deployment"
            );
            hash.record(&(
                id,
                rule,
                def.hp,
                item.flags.contains("SPAWN_HOSTILE"),
                item.flags.contains("SPAWN_FRIENDLY"),
            ))?;
        }
        Ok(())
    }
}

fn initial_hp(def: &MonsterDefinition, state: &RobotItemState) -> u16 {
    let scale = RobotItemState::MAX_DAMAGE + 1;
    (u32::from(def.hp) * (scale - state.damage) / scale).max(1) as u16
}

fn forced_friendship(item: &ItemDefinition, state: &RobotItemState) -> Option<bool> {
    if state.hostile || item.flags.contains("SPAWN_HOSTILE") {
        Some(false)
    } else if state.friendly || item.flags.contains("SPAWN_FRIENDLY") {
        Some(true)
    } else {
        None
    }
}

impl Birth {
    pub(super) fn is_non_manual(&self) -> bool {
        self.mode != DeployMode::Manual
    }

    fn template<'a>(
        &self,
        data: &'a Catalog,
        zone: &str,
        slot: usize,
        seed: u64,
    ) -> Result<Monster<'a>> {
        let item = data
            .item_definition(&self.kind)
            .context("missing robot item")?;
        let (rule, def) = robot_for(
            data,
            item,
            self.override_monster.as_deref(),
            self.mode == DeployMode::Radio,
        )
        .context("unknown robot deployment")?;
        let effective_diff: u32 = if self.override_monster.is_some() {
            u32::from(rule.difficulty) * 999
        } else {
            u32::from(rule.difficulty)
        };
        ensure!(
            u64::from(self.skill) <= 10 * rule.skills.len() as u64
                && self
                    .state
                    .as_ref()
                    .map_or(true, |s| s.valid() && !s.unavailable)
                && slot < super::offspring::FIRST,
            "invalid robot deployment"
        );
        let state = self.state.clone().unwrap_or_default();
        let mut hash = Fingerprint::new();
        hash.record(&(seed, zone, slot, self.at))?;
        let roll_seed = hash.finish();
        let mut hash = Fingerprint::new();
        hash.record(&(roll_seed, self))?;
        let source = hash.finish();
        let friendly = forced_friendship(item, &state).unwrap_or_else(|| {
            let mut rolls = Random(roll_seed);
            let programming = rolls.below(u64::from(self.intelligence) + 1) + u64::from(self.skill);
            programming >= rolls.below(2 * u64::from(effective_diff) + 1)
        });
        let mut actor = Monster::spawned(slot, self.position, def, data, roll_seed)?;
        actor.hp = initial_hp(def, &state);
        actor.deployed = Some(Box::new(RobotOrigin {
            allegiance: Allegiance {
                friendly,
                pet: (friendly && rule.is_pet).then_some(1),
                paid_until: None,
            },
            label: state.label,
            source,
        }));
        Ok(actor)
    }
}

impl<'a> World<'a> {
    /// BN retains the precise damage from deactivation. Subsequent melee
    /// wear in CRT adds whole damage levels to that same copy.
    fn deployment_state(&self, id: u64) -> RobotItemState {
        let mut state = self.robot_item(id).cloned().unwrap_or_default();
        if let Some(wear) = self.weapon_condition(id) {
            state.damage = state
                .damage
                .saturating_add(wear.damage.saturating_mul(1000))
                .min(RobotItemState::MAX_DAMAGE);
        }
        state
    }

    fn override_for(&self, id: u64) -> Option<String> {
        if !self.in_wave(crate::world::gates::ROBOT_DEPLOY) {
            return None;
        }
        self.item_state(id)?
            .vars
            .get("place_monster_override")
            .cloned()
    }

    /// True if a deployed robot's monster type has a `revert_to_itype` item.
    /// Artificial womb clones have none and cannot be turned back into items.
    pub fn can_revert_robot(&self, m: &Monster<'_>) -> bool {
        m.deployed.is_some()
            && m.definition
                .and_then(|d| d.revert_to_itype.as_deref())
                .is_some()
    }

    /// A loose item in the hand, pack or on an accessible adjacent square.
    /// Remote use is independent of the survivor's ability to lift the item.
    pub fn robot_deployment(&self, id: u64) -> Option<RobotDeployment<'a>> {
        if !self.native_robot_items_enabled()
            || self.hp == 0
            || self.lifecycle.is_none()
            || self.animal_work.is_some()
            || self.pet_stash_activity().is_some()
        {
            return None;
        }
        let it = self.instance(id)?;
        let data = self.map.catalog();
        let item = data.definition_for_item(it.kind)?;
        let override_monster = self.override_for(id);
        let (rule, def) = robot_for(data, item, override_monster.as_deref(), false)?;
        let difficulty = if override_monster.is_some() {
            rule.difficulty.saturating_mul(999)
        } else {
            rule.difficulty
        };
        if it.count != 1
            || self.conjured_seconds(id).is_some()
            || self.contents(id).is_some()
            || it.equipped && self.weapon_instance() != Some(id)
            || it
                .position
                .is_some_and(|p| !rule.remote || !self.can_access_items(p))
        {
            return None;
        }
        let state = self.deployment_state(id);
        if state.unavailable {
            return None;
        }
        let intelligence =
            self.effective_intelligence(self.training().map_or(8, |t| t.stats.intelligence));
        let skill = rule.skills.iter().map(|s| u32::from(self.skill(s))).sum();
        Some(RobotDeployment {
            monster: &def.id,
            hp: initial_hp(def, &state),
            moves: rule.moves,
            random: rule.place_randomly,
            is_pet: rule.is_pet,
            loads_ammo: !def.starting_ammo.is_empty() && !def.flags.contains("INTERIOR_AMMO"),
            intelligence,
            skill,
            difficulty,
            guaranteed_friendly: forced_friendship(item, &state)
                .or_else(|| (skill >= 2 * u32::from(difficulty)).then_some(true)),
        })
    }

    /// Deploy one physical robot. A blocked destination returns None without
    /// consuming the item, ammo, time or a roll. A failed programming check
    /// still spends the entire loadout. Lua hooks run once on the new actor.
    pub fn deploy_robot(
        &mut self,
        id: u64,
        direction: Option<Direction>,
    ) -> Result<Option<DeployedRobot>> {
        let plan = self.robot_deployment(id).context("no robot to deploy")?;
        ensure!(
            plan.random == direction.is_none(),
            "invalid robot direction"
        );
        let data = self.map.catalog();
        let def = data
            .monster_definition(plan.monster)
            .expect("robot definition");
        let open = |d| {
            self.player.neighbor(d).filter(|&p| {
                self.free_square(p) && self.map.at(p).is_some_and(|c| def.allows_water_depth(c))
            })
        };
        let zone = self.active_zone();
        let life = self.lifecycle.as_ref().expect("robot lifecycle");
        let index = life.zones[zone].deployments.len();
        let slot = FIRST + index;
        let position = if let Some(dir) = direction {
            open(dir)
        } else {
            let candidates: Vec<_> = Direction::ALL.into_iter().filter_map(open).collect();
            let mut hash = Fingerprint::new();
            hash.record(&(life.seed, zone, slot, id, self.elapsed_moves))?;
            (!candidates.is_empty())
                .then(|| candidates[Random(hash.finish()).below(candidates.len() as u64) as usize])
        };
        let Some(position) = position else {
            return Ok(None);
        };
        let override_monster = self.override_for(id);
        let birth = Birth {
            at: self.elapsed_moves,
            item: id,
            kind: self
                .item_id(self.instance(id).expect("checked copy").kind)
                .into(),
            center: self.player,
            position,
            intelligence: plan.intelligence,
            skill: plan.skill,
            state: self.deployment_state(id).nonempty(),
            mode: DeployMode::Manual,
            override_monster,
        };
        let load = self.load();
        let elapsed = self.elapsed_cost(plan.moves);
        let mut next = self.clone();
        next.dismiss_item(id);
        let ammo = next.load_deployed_robot(def)?;
        let mut actor = birth.template(data, zone, slot, life.seed)?;
        actor.set_ammunition(ammo);
        let result = DeployedRobot {
            position,
            friendly: actor.bn_friendly(),
            pet: actor.bn_pet_effect(),
            hp: actor.hp,
            moves: plan.moves,
        };
        #[cfg(feature = "lua")]
        next.lua_actor_event(crate::mods::Event::Monster(plan.monster, false))?;
        next.lifecycle
            .as_mut()
            .expect("lifecycle")
            .zones
            .get_mut(zone)
            .expect("source population")
            .deployments
            .push(birth);
        let row = next.zombies.partition_point(|m| m.spawn_index < slot);
        next.zombies.insert(row, actor);
        next.clear_action_feedback();
        next.reset_aim();
        next.advance_clock(Outcome::Waited, plan.moves, elapsed, load);
        *self = next;
        Ok(Some(result))
    }

    fn deploy_at_point(
        &mut self,
        id: u64,
        center: Point,
        mode: DeployMode,
    ) -> Result<Option<DeployedRobot>> {
        if !self.in_wave(crate::world::gates::ROBOT_DEPLOY)
            || !self.native_robot_items_enabled()
            || self.lifecycle.is_none()
        {
            return Ok(None);
        }
        let Some(it) = self.instance(id) else {
            return Ok(None);
        };
        if it.count != 1 || self.conjured_seconds(id).is_some() || self.contents(id).is_some() {
            return Ok(None);
        }
        let data = self.map.catalog();
        let Some(item) = data.definition_for_item(it.kind) else {
            return Ok(None);
        };
        let override_monster = self.override_for(id);
        let Some((rule, def)) = robot_for(
            data,
            item,
            override_monster.as_deref(),
            mode == DeployMode::Radio,
        ) else {
            return Ok(None);
        };
        let state = self.deployment_state(id);
        if state.unavailable {
            return Ok(None);
        }
        let position = std::iter::once(center)
            .chain(
                Direction::ALL
                    .into_iter()
                    .filter_map(|d| center.neighbor(d)),
            )
            .find(|&p| {
                self.free_square(p) && self.map.at(p).is_some_and(|c| def.allows_water_depth(c))
            });
        let Some(position) = position else {
            return Ok(None);
        };
        let zone = self.active_zone();
        let life = self.lifecycle.as_ref().expect("robot lifecycle");
        let slot = FIRST + life.zones[zone].deployments.len();
        let intelligence =
            self.effective_intelligence(self.training().map_or(8, |t| t.stats.intelligence));
        let skill = rule.skills.iter().map(|s| u32::from(self.skill(s))).sum();
        let birth = Birth {
            at: self.elapsed_moves,
            item: id,
            kind: self.item_id(it.kind).into(),
            center,
            position,
            intelligence,
            skill,
            state: state.nonempty(),
            mode,
            override_monster: override_monster.clone(),
        };
        let mut next = self.clone();
        next.dismiss_item(id);
        let ammo = next.load_deployed_robot(def)?;
        let mut actor = birth.template(data, zone, slot, life.seed)?;
        actor.set_ammunition(ammo);
        let result = DeployedRobot {
            position,
            friendly: actor.bn_friendly(),
            pet: actor.bn_pet_effect(),
            hp: actor.hp,
            moves: rule.moves,
        };
        #[cfg(feature = "lua")]
        next.lua_actor_event(crate::mods::Event::Monster(&def.id, false))?;
        next.lifecycle
            .as_mut()
            .expect("lifecycle")
            .zones
            .get_mut(zone)
            .expect("source population")
            .deployments
            .push(birth);
        let row = next.zombies.partition_point(|m| m.spawn_index < slot);
        next.zombies.insert(row, actor);
        next.clear_action_feedback();
        next.reset_aim();
        *self = next;
        Ok(Some(result))
    }

    /// Activate a thrown robot item where it landed. If no free tile exists at
    /// or adjacent to `landing`, returns `Ok(None)` leaving the item untouched.
    pub fn deploy_thrown_robot(
        &mut self,
        id: u64,
        landing: Point,
    ) -> Result<Option<DeployedRobot>> {
        self.deploy_at_point(id, landing, DeployMode::Thrown)
    }

    /// Activate a `RADIO_MOD` robot remotely only when `signal_channel` matches
    /// the item's `RADIO_CHANNEL` var.
    pub fn trigger_radio_robot(
        &mut self,
        id: u64,
        signal_channel: u32,
    ) -> Result<Option<DeployedRobot>> {
        if !self.in_wave(crate::world::gates::ROBOT_DEPLOY) {
            return Ok(None);
        }
        let Some(it) = self.instance(id) else {
            return Ok(None);
        };
        let Some(def) = self.item_definition(it.kind) else {
            return Ok(None);
        };
        if !def.flags.contains("RADIO_MOD") {
            return Ok(None);
        }
        let channel = self
            .item_state(id)
            .and_then(|s| s.vars.get("RADIO_CHANNEL"))
            .and_then(|v| v.parse::<u32>().ok());
        if channel != Some(signal_channel) {
            return Ok(None);
        }
        let center = it.position.unwrap_or(self.player);
        self.deploy_at_point(id, center, DeployMode::Radio)
    }

    /// A creature may have moved or died and the original tile may have
    /// changed. Only map bounds, the original adjacency and the consumed
    /// id must still hold. Rebuild loot without firing spawn hooks again.
    pub(in crate::world) fn restore_deployments(
        &self,
        maps: &mut BTreeMap<&str, Self>,
        ids: &mut Ids,
        last: u64,
    ) -> Result<usize> {
        let Some(life) = &self.lifecycle else {
            return Ok(0);
        };
        let mut times = BTreeSet::new();
        let mut count = 0usize;
        for (id, pop) in &life.zones {
            if pop.deployments.is_empty() {
                continue;
            }
            ensure!(
                self.native_robot_items_enabled(),
                "robot deployments disabled"
            );
            let zone = maps.get_mut(id.as_str()).context("unknown robot origin")?;
            let mut earliest = pop.arrived;
            for (i, birth) in pop.deployments.iter().enumerate() {
                let manual = birth.mode == DeployMode::Manual;
                let allow_same_tile = !manual && birth.center == birth.position;
                let dist_ok = super::distance(birth.center, birth.position) == 1 || allow_same_tile;
                let time_ok = if manual {
                    (earliest..self.elapsed_moves).contains(&birth.at) && times.insert(birth.at)
                } else {
                    (earliest..=self.elapsed_moves).contains(&birth.at)
                };
                ensure!(
                    (manual || self.in_wave(crate::world::gates::ROBOT_DEPLOY))
                        && (birth.override_monster.is_none()
                            || self.in_wave(crate::world::gates::ROBOT_DEPLOY))
                        && time_ok
                        && zone.map.at(birth.center).is_some()
                        && zone.map.at(birth.position).is_some()
                        && dist_ok
                        && self.stat_range().contains(&birth.intelligence),
                    "invalid robot origin"
                );
                earliest = if manual { birth.at + 1 } else { birth.at };
                count += 1;
                ids.spent(birth.item, last)?;
                let slot = FIRST + i;
                let actor = birth.template(zone.map.catalog(), id, slot, life.seed)?;
                let row = zone
                    .zombies
                    .binary_search_by_key(&slot, |m| m.spawn_index)
                    .err()
                    .context("duplicate robot source")?;
                zone.zombies.insert(row, actor);
            }
        }
        Ok(count)
    }
}

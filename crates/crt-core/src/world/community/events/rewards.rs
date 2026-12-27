//! Mission-only changes are reconstructed from the ordered BN events. Item
//! grants and hand-ins stay in the staged transaction and are never replayed.
use super::super::{data::effects, NpcGear, State};
use super::{Duty, Fingerprint, MissionDefinition, Npc, Pet, Phase, Step, World};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize)]
pub(in crate::world::community) struct Program {
    start: Vec<Action>,
    end: Vec<Action>,
    pub(in crate::world::community) opener: bool,
    pub(in crate::world::community) delivery: Option<Delivery>,
}

#[derive(Clone, Debug, Serialize)]
pub(in crate::world::community) struct Delivery {
    pub map: String,
    pub item: String,
    pub extras: Vec<String>,
    pub at: crate::Point,
}

impl Delivery {
    fn read(row: &Value) -> Option<Self> {
        let start = &row["start"];
        let map = start["assign_mission_target"]["om_terrain"].as_str()?;
        let update = &start["update_mapgen"];
        let (item, other) = update["place_item"].as_array()?.split_first()?;
        let extras = other
            .iter()
            .map(|v| {
                if v.as_object()?.len() != 3 || v["x"] != item["x"] || v["y"] != item["y"] {
                    return None;
                }
                Some(v["item"].as_str()?.to_owned())
            })
            .collect::<Option<Vec<_>>>()?;
        if row["goal"] != "MGOAL_FIND_ITEM"
            || update["om_terrain"] != map
            || item["item"] != row["item"]
            || item.as_object()?.len() != 3
            || update.as_object()?.len() != 2
            || row.get("count").is_some_and(|v| v != 1)
        {
            return None;
        }
        let at = crate::Point {
            x: u16::try_from(item["x"].as_u64()?).ok()?,
            y: u16::try_from(item["y"].as_u64()?).ok()?,
        };
        if at.x >= 24 || at.y >= 24 {
            return None;
        }
        Some(Self {
            map: map.into(),
            item: item["item"].as_str()?.into(),
            extras,
            at,
        })
    }
}

#[derive(Clone, Debug, Serialize)]
enum Action {
    Player(String, bool),
    Trait(String),
    Join,
    Leave,
    Thank,
    Investigate(bool),
    Remove(String),
    Infection(bool),
    Revival(u64),
    Pet { kind: String, name: String },
}

fn action(v: &Value) -> Option<Action> {
    if let Some(name) = v.as_str() {
        return match name {
            "follow" => Some(Action::Join),
            "leave" => Some(Action::Leave),
            "npc_thankful" => Some(Action::Thank),
            _ => None,
        };
    }
    if let Some(id @ ("PROF_FED" | "seer_mark")) = v["u_add_trait"].as_str() {
        return Some(Action::Player(id.into(), true));
    }
    if v["u_lose_trait"] == "HAS_NEMESIS" {
        return Some(Action::Player("HAS_NEMESIS".into(), false));
    }
    if let Some(id @ ("ASTHMA" | "NPC_BRANDY" | "NPC_RUM" | "NPC_WHISKEY")) =
        v["npc_add_trait"].as_str()
    {
        return Some(Action::Trait(id.into()));
    }
    if let Some(id @ ("inhaler" | "antibiotics")) = v["npc_remove_item_with"].as_str() {
        return Some(Action::Remove(id.into()));
    }
    if v["npc_add_effect"] == "infection" {
        return Some(Action::Infection(true));
    }
    if v["npc_lose_effect"] == "infection" {
        return Some(Action::Infection(false));
    }
    // npctalk.cpp::set_add_effect reads the leading number with stoi and
    // passes it to from_turns, even for the literal BN string "14 d".
    if v["npc_add_effect"] == "dana_sourdough_revival" && v["duration"] == "14 d" {
        return Some(Action::Revival(14));
    }
    if v["set_npc_rule"] == "investigate_noises" {
        return Some(Action::Investigate(true));
    }
    if v["clear_npc_rule"] == "investigate_noises" {
        return Some(Action::Investigate(false));
    }
    if let Some(kind @ ("mon_cow" | "mon_horse")) = v["u_buy_monster"].as_str() {
        let name = v["name"].as_str()?.trim();
        if v["count"] == 1
            && !name.is_empty()
            && name.len() <= 128
            && !name.chars().any(char::is_control)
        {
            return Some(Action::Pet {
                kind: kind.into(),
                name: name.into(),
            });
        }
    }
    None
}

impl Program {
    pub(super) fn read(row: &Value) -> Self {
        let read = |phase: &str| {
            effects(&row[phase]["effect"])
                .filter_map(action)
                .filter(|a| phase == "end" || !matches!(a, Action::Pet { .. }))
                .collect()
        };
        Self {
            start: read("start"),
            end: read("end"),
            opener: effects(&row["origins"]).any(|x| x == "ORIGIN_OPENER_NPC"),
            delivery: Delivery::read(row),
        }
    }
    fn actions(&self, phase: Phase) -> &[Action] {
        match phase {
            Phase::Accept => &self.start,
            Phase::Report => &self.end,
            _ => &[],
        }
    }
    pub(super) fn leaves(&self, phase: Phase) -> bool {
        self.actions(phase)
            .iter()
            .any(|a| matches!(a, Action::Leave))
    }
    pub(super) fn pet(&self, phase: Phase) -> Option<(&str, &str)> {
        self.actions(phase).iter().find_map(|a| match a {
            Action::Pet { kind, name } => Some((kind.as_str(), name.as_str())),
            _ => None,
        })
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ResidentRewards {
    pub traits: BTreeSet<String>,
    pub faction: Option<String>,
    pub investigate_noises: Option<bool>,
    pub infection: bool,
    pub revival_until: Option<u64>,
    pub thanked: bool,
    removed: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MissionRewards {
    pub(super) rules: u64,
    pub player_traits: BTreeMap<String, bool>,
    pub residents: BTreeMap<u32, ResidentRewards>,
    pub(super) pets: Vec<Pet>,
}

pub(super) struct Changes {
    pet: Option<(usize, Pet)>,
    faction: Option<String>,
    leaves: bool,
    removed: Vec<String>,
    traits: Vec<String>,
}

impl super::EventState {
    /// A starting hunt has no NPC report in the event log. Reapply the
    /// player's end effect from the validated kill when loading a save.
    pub(in crate::world::community) fn finish_scenario_hunt(&mut self, def: &MissionDefinition) {
        let Some(rewards) = &mut self.rewards else {
            return;
        };
        for action in &def.events.rewards.end {
            if let Action::Player(name, false) = action {
                rewards.player_traits.insert(name.clone(), false);
            }
        }
    }

    /// The trait belongs to the newly placed foreman, not to the merchant
    /// who issued the job. Derive the same grant when replaying a save.
    pub(in crate::world::community) fn place_foreman(
        &mut self,
        catalog: &super::CommunityCatalog,
        id: u32,
    ) -> Result<()> {
        use super::super::ranch::{FOREMAN_TRAIT, JOB};
        if catalog
            .missions()
            .get(JOB)
            .is_some_and(|job| job.mission_identities)
        {
            self.rewards
                .as_mut()
                .context("missing foreman rewards")?
                .residents
                .entry(id)
                .or_default()
                .traits
                .insert(FOREMAN_TRAIT.into());
        }
        Ok(())
    }
}

impl MissionRewards {
    pub(super) fn apply(
        &mut self,
        step: &Step,
        def: &MissionDefinition,
        allies: &mut BTreeSet<u32>,
        duty: &mut Option<Duty>,
        leave: Option<String>,
    ) -> Result<()> {
        let id = step.giver;
        let mut issued = false;
        for action in def.events.rewards.actions(step.phase) {
            match action {
                Action::Player(name, granted) => {
                    self.player_traits.insert(name.clone(), *granted);
                }
                Action::Pet { kind, name } => {
                    ensure!(!issued, "multiple animals in one mission phase");
                    issued = true;
                    let Some(zone) = step.pet_zone.clone() else {
                        continue;
                    };
                    self.pets.push(Pet {
                        zone,
                        at: step.at,
                        giver: id,
                        kind: kind.clone(),
                        name: name.clone(),
                        mission: def.id.clone(),
                    });
                }
                _ => {
                    let resident = self.residents.entry(id).or_default();
                    match action {
                        Action::Trait(name) => {
                            resident.traits.insert(name.clone());
                        }
                        Action::Join => resident.faction = Some("your_followers".into()),
                        Action::Leave => {
                            allies.remove(&id);
                            *duty = Some(Duty::Guard);
                            resident.faction.clone_from(&leave);
                        }
                        Action::Thank => resident.thanked = true,
                        Action::Investigate(allowed) => {
                            resident.investigate_noises = Some(*allowed)
                        }
                        Action::Remove(name) => {
                            resident.removed.insert(name.clone());
                        }
                        Action::Infection(active) => resident.infection = *active,
                        Action::Revival(turns) => {
                            resident.revival_until = Some(
                                step.at
                                    .checked_add(turns * u64::from(crate::MOVES_PER_TURN))
                                    .context("mission effect out of range")?,
                            )
                        }
                        _ => unreachable!(),
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn changes(&self, step: &Step, def: &MissionDefinition) -> Changes {
        let actions = def.events.rewards.actions(step.phase);
        let pet = step.pet_zone.as_ref().map(|_| {
            (
                self.pets.len() - 1,
                self.pets.last().expect("applied").clone(),
            )
        });
        let faction = self
            .residents
            .get(&step.giver)
            .and_then(|r| r.faction.clone());
        let removed = actions
            .iter()
            .filter_map(|a| {
                if let Action::Remove(name) = a {
                    Some(name.clone())
                } else {
                    None
                }
            })
            .collect();
        let traits = actions
            .iter()
            .filter_map(|a| {
                if let Action::Player(id, _) = a {
                    Some(id.clone())
                } else {
                    None
                }
            })
            .collect();
        Changes {
            pet,
            faction,
            leaves: def.events.rewards.leaves(step.phase),
            removed,
            traits,
        }
    }
}

impl State {
    fn reward(&self, id: u32) -> Option<&ResidentRewards> {
        self.events.as_ref()?.rewards.as_ref()?.residents.get(&id)
    }
    pub(in crate::world::community) fn expected_faction<'a>(
        &'a self,
        id: u32,
        initial: &'a str,
    ) -> &'a str {
        self.reward(id)
            .and_then(|r| r.faction.as_deref())
            .unwrap_or(initial)
    }
    pub(in crate::world::community) fn expected_gear(
        &self,
        n: &Npc,
        medicine: &BTreeMap<u64, String>,
    ) -> Option<NpcGear> {
        let mut gear = n.gear.clone()?;
        let removed = |id: &u64| {
            medicine
                .get(id)
                .is_some_and(|name| self.reward(n.id).is_some_and(|r| r.removed.contains(name)))
        };
        gear.weapon = gear.weapon.filter(|id| !removed(id));
        gear.worn.retain(|id| !removed(id));
        gear.carried.retain(|id| !removed(id));
        gear.ids().next()?;
        Some(gear)
    }
}

impl World<'_> {
    /// The resident inventory is captured before the first turn. A BN job
    /// already active at import has already removed its original medicine.
    pub fn enable_mission_rewards(&mut self) -> Result<()> {
        let mut medicine = BTreeMap::new();
        for id in self
            .npcs()
            .flat_map(|n| n.gear.iter().flat_map(NpcGear::ids))
        {
            let item = self.cargo_item(id).context("missing resident item")?;
            let name = self.item_id(item.kind);
            if matches!(name, "inhaler" | "antibiotics") {
                medicine.insert(id, name.to_owned());
            }
        }
        let c = self.community.as_mut().context("community disabled")?;
        let events = c.state.events.as_mut().context("mission events disabled")?;
        ensure!(
            self.elapsed_moves == 0 && events.history.is_empty() && events.rewards.is_none(),
            "mission rewards require a new campaign"
        );
        let mut hash = Fingerprint::new();
        hash.record(&medicine)?;
        for (id, def) in c.data.missions() {
            hash.record(&(id, &def.events.rewards))?;
        }
        c.medicine = medicine;
        events.rewards = Some(MissionRewards {
            rules: hash.finish(),
            ..Default::default()
        });
        Ok(())
    }

    pub fn mission_rewards(&self) -> Option<&MissionRewards> {
        self.community
            .as_ref()?
            .state
            .events
            .as_ref()?
            .rewards
            .as_ref()
    }

    /// Names of the traits that a resident got from missions. Traits that BN
    /// never displays only steer conversations and are left out.
    pub fn shown_resident_traits(&self, npc: u32) -> Vec<&str> {
        let resident = self.mission_rewards().and_then(|r| r.residents.get(&npc));
        resident
            .into_iter()
            .flat_map(|resident| &resident.traits)
            .filter_map(|id| self.map.catalog().mutation(id))
            .filter(|m| m.player_display)
            .map(|m| m.name.as_str())
            .collect()
    }

    pub(super) fn apply_mission_changes(&mut self, id: u32, changes: Changes) -> Result<()> {
        for name in &changes.traits {
            let m = self
                .map
                .catalog()
                .mutation(name)
                .context("unknown mission trait")?;
            ensure!(
                !m.purifiable && !m.valid && m.effects == Default::default() && m.power.is_none(),
                "unsupported mission trait {name}"
            );
        }
        if let Some(faction) = changes.faction {
            let c = self.community.as_mut().expect("community");
            let rule = c
                .state
                .faction_rule(&c.data, &faction)
                .filter(|f| !f.hostile)
                .context("invalid mission faction")?;
            if changes.leaves && c.state.independent(&faction) {
                c.state.solo_relations.remove(&faction);
                c.state.factions.insert(faction.clone(), rule.into());
            }
            self.npc_mut(id).faction = faction;
        }
        for name in changes.removed {
            let c = self.community.as_ref().expect("community");
            let n = self.npc(id).expect("resident");
            let removed: Vec<_> = n
                .gear
                .iter()
                .flat_map(NpcGear::ids)
                .filter(|i| c.medicine.get(i) == Some(&name))
                .collect();
            let gear = c.state.expected_gear(n, &c.medicine);
            let n = self.npc_mut(id);
            n.stock.remove(&name);
            n.gear = gear;
            for item in removed {
                self.discard_stored_medicine(item)?;
            }
        }
        if let Some((slot, pet)) = changes.pet {
            self.award_pet(slot, pet)?;
        }
        Ok(())
    }
}

impl MissionDefinition {
    pub fn mission_reward_effects(&self) -> impl Serialize + '_ {
        &self.events.rewards
    }
    pub fn mission_pet_name(&self) -> Option<&str> {
        self.events.rewards.pet(Phase::Report).map(|(_, name)| name)
    }
    pub(crate) fn mission_item_anchor(&self) -> Option<crate::Point> {
        self.events.rewards.delivery.as_ref().map(|s| s.at)
    }
    pub fn mission_item_site(&self) -> Option<&str> {
        self.events
            .rewards
            .delivery
            .as_ref()
            .map(|s| s.map.as_str())
    }
}

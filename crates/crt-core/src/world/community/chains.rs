//! Ordinary campaign follow-ups, including the refugee merchant's three
//! free writs and the family jobs that pay with factory-sealed drinks.
use super::{
    data::effects, objectives::reached, CommunityCatalog, Gift, Goal, MissionDefinition, Npc,
    NpcReport, QuestEvidence, QuestStatus, World,
};
use crate::{fingerprint::Fingerprint, Catalog, MapLibrary};
use anyhow::{ensure, Context, Result};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub(super) const MERCHANT: &str = "evac_merchant";
const TOPIC: &str = "TALK_EVAC_MERCHANT";
const CATS: &str = "MISSION_ISHERWOOD_CLAIRE_3";

#[derive(Debug, Default, Clone)]
pub(super) struct TradeTopics {
    offers: BTreeMap<String, String>,
    gifts: BTreeMap<String, String>,
}

impl TradeTopics {
    /// Only handle an unconditional free item behind a mission check.
    /// Other prices and response effects need their own dialogue handling.
    pub(super) fn read(&mut self, row: &Value) {
        for topic in effects(&row["id"]).filter_map(Value::as_str) {
            if topic == TOPIC {
                for response in effects(&row["responses"]) {
                    let Some(id) = response["condition"]["u_has_mission"].as_str() else {
                        continue;
                    };
                    let Some(jump) = response["topic"].as_str() else {
                        continue;
                    };
                    if jump.starts_with("TALK_EVAC_MERCHANT_DEAL_NEGOTIATE_")
                        && response["condition"]
                            .as_object()
                            .is_some_and(|o| o.len() == 1)
                        && response.get("effect").is_none()
                    {
                        self.offers.insert(id.into(), jump.into());
                    }
                }
            } else if topic.starts_with("TALK_EVAC_MERCHANT_DEAL_NEGOTIATE_") {
                self.gifts.remove(topic);
                let Some([response]) = row["responses"].as_array().map(Vec::as_slice) else {
                    continue;
                };
                let effect = &response["effect"];
                if let Some(item) = effect["u_buy_item"].as_str() {
                    if response.get("condition").is_none()
                        && response["topic"] == "TALK_DONE"
                        && effect.as_object().is_some_and(|o| o.len() == 1)
                    {
                        self.gifts.insert(topic.into(), item.into());
                    }
                }
            }
        }
    }
}

impl CommunityCatalog {
    fn chain_target<'a>(&'a self, id: &'a str) -> Option<&'a str> {
        let mut current = id;
        let mut seen = BTreeSet::new();
        while seen.insert(current) {
            if matches!(
                current,
                CATS | "MISSION_LUMBERMILL_SET_TRADE_ROUTE"
                    | "MISSION_SCRAPPER_SET_TRADE_ROUTE"
                    | "MISSION_CABIN_CHEMIST_SET_TRADE_ROUTE"
            ) {
                return Some(current);
            }
            current = self.missions().get(current)?.followup.as_deref()?;
        }
        None
    }

    /// Selecting a giver must prepare the same destination as selecting
    /// the first job directly, before any of its requirements are handed in.
    pub fn needs_chain_route(&self, id: &str) -> bool {
        self.chain_target(id).is_some()
    }

    fn enable_chains(&mut self) {
        let rules = Arc::make_mut(&mut self.0);
        rules.mission_chains = true;
        for task in rules.missions.values_mut() {
            if task.followup.as_deref() == Some("MISSION_NULL") {
                task.followup = None;
            }
        }
    }

    /// Apply the same end-of-chain marker to residents encountered later.
    pub fn standard_chains(&self) -> Result<Self> {
        let mut catalog = self.standard();
        catalog.enable_chains();
        let mut fp = Fingerprint::new();
        fp.record(catalog.0.as_ref())?;
        Arc::make_mut(&mut catalog.0).hash = fp.finish();
        Ok(catalog)
    }

    pub fn with_mission_chains(
        &self,
        id: &str,
        giver: Option<&str>,
        data: &Catalog,
        maps: &MapLibrary,
        seed: u64,
    ) -> Result<(Self, Option<String>)> {
        let mut source = self.clone();
        source.enable_chains();
        if let Some(target) = self.chain_target(id) {
            let rules = Arc::make_mut(&mut source.0);
            if target != CATS {
                let task = rules
                    .missions
                    .get_mut(target)
                    .context("missing trade mission")?;
                let topics = &rules.trade_topics;
                let gift = topics
                    .offers
                    .get(target)
                    .and_then(|topic| topics.gifts.get(topic));
                ensure!(
                    matches!(&task.goal, Goal::Item{item,count:1} if gift==Some(item) && data.item_kind(item).is_some())
                        && rules
                            .templates
                            .get(MERCHANT)
                            .is_some_and(|n| n.chat == TOPIC)
                        && task.route_maps() == ["evac_center_18"],
                    "missing free merchant trade agreement"
                );
                let at = rules
                    .placements
                    .get(&task.route_maps()[0])
                    .and_then(|rows| rows.iter().find(|(name, _)| name == MERCHANT))
                    .context("missing trade merchant placement")?
                    .1;
                task.site.writ = Some(at);
            }
            rules
                .missions
                .get_mut(id)
                .context("missing mission")?
                .enable_chain_route();
        }
        source.with_hub_elevator(id, giver, data, maps, seed)
    }
}

impl World<'_> {
    /// Trace the campaign's resolved definitions without accepting any jobs.
    /// Include an automatic return trip and list each repeated offer only once.
    /// Imports may have different follow-ups stored on a specific assignment.
    pub fn campaign_mission_chain(&self, id: &str) -> Result<Vec<&str>> {
        let catalog = &self.community.as_ref().context("missing community")?.data;
        let lookup = |key: &str| {
            catalog
                .missions()
                .get(key)
                .with_context(|| format!("unknown mission {key}"))
        };
        let mut step = lookup(id)?;
        let mut visited = BTreeSet::new();
        let mut chain = Vec::new();
        while visited.insert(step.id.as_str()) {
            ensure!(
                step.goal != Goal::Unsupported,
                "unsupported objective {}",
                step.id
            );
            chain.push(step.id.as_str());
            if let Some(visit) = step.assigned_visit(catalog) {
                step = visit;
            } else if let Some(key) = &step.followup {
                step = lookup(key)?;
            } else {
                break;
            }
        }
        Ok(chain)
    }

    pub(in crate::world) fn mission_chains_enabled(&self) -> bool {
        self.community
            .as_ref()
            .is_some_and(|c| c.data.0.mission_chains)
    }

    /// A sealed jar is created full by the giver. The player cannot fill an
    /// existing sealed jar or restore a seal by pouring the drink back.
    pub(super) fn give_sealed_drink(
        &mut self,
        gift: &Gift,
        report: &mut NpcReport,
    ) -> Result<bool> {
        let data = self.map.catalog();
        let Some(container) = gift.container.as_deref().filter(|name| {
            data.item_definition(name)
                .is_some_and(|d| d.unseals_into.is_some())
        }) else {
            return Ok(false);
        };
        let Some(kind) = data
            .item_kind(&gift.item)
            .filter(|&k| self.item_definition(k).is_some_and(|d| d.liquid))
        else {
            return Ok(false);
        };
        let vessel = data
            .item_kind(container)
            .context("missing gift container")?;
        let host = self.insert_items(vessel, 1, Some(self.player))?;
        self.place_factory_drink(host, kind, gift.count, false)?;
        report.received.push(host);
        Ok(true)
    }

    /// The active trade jobs of a campaign with the document each one needs.
    fn writ_jobs(&self) -> impl Iterator<Item = (&Npc, &MissionDefinition, &str)> {
        self.npcs().filter_map(|giver| {
            let q = giver.quest.as_ref()?;
            let def = self.npc_quest(giver.id)?;
            let Goal::Item { item, count: 1 } = &def.goal else {
                return None;
            };
            (q.status == QuestStatus::Active && q.native_uid.is_none() && def.site.writ.is_some())
                .then_some((giver, def, item.as_str()))
        })
    }

    /// Whether an active job keeps a record of who issued this document.
    pub(super) fn tracks_writ(&self, item: &str) -> bool {
        self.writ_jobs().any(|(_, _, wanted)| wanted == item)
    }

    /// What this merchant can sign now, or only the given document of it.
    fn writ_request(&self, merchant: u32, only: Option<&str>) -> Option<(u32, &str)> {
        let n = self.npc(merchant)?;
        if n.template != MERCHANT || self.can_talk(merchant).is_err() {
            return None;
        }
        let here = |def: &MissionDefinition| {
            let mut maps = def.route_maps().iter();
            maps.any(|map| reached(&self.map, n.position, map))
        };
        self.writ_jobs()
            .find(|(giver, def, item)| {
                giver.quest.as_ref().is_some_and(|q| q.evidence.is_none())
                    && only.map_or(true, |only| only == *item)
                    && here(def)
            })
            .map(|(giver, _, item)| (giver.id, item))
    }

    pub fn writ_contact(&self, merchant: u32) -> bool {
        self.writ_request(merchant, None).is_some()
    }

    pub(super) fn can_issue_writ(&self, merchant: u32, item: &str) -> bool {
        self.writ_request(merchant, Some(item)).is_some()
    }

    pub(super) fn issue_writ(
        &mut self,
        merchant: u32,
        only: Option<&str>,
        report: &mut NpcReport,
    ) -> Result<()> {
        let (giver, item) = self
            .writ_request(merchant, only)
            .context("no pending trade agreement")?;
        self.pay_gifts(
            &[Gift {
                item: item.into(),
                count: 1,
                container: None,
            }],
            report,
        )?;
        let instance = *report.received.first().context("missing agreement")?;
        let zone = self.active_zone().to_owned();
        let issued_at = self.elapsed_moves;
        self.npc_mut(giver)
            .quest
            .as_mut()
            .expect("active job")
            .evidence = Some(QuestEvidence::Writ {
            zone,
            issued_at,
            merchant,
            instance,
        });
        Ok(())
    }
}

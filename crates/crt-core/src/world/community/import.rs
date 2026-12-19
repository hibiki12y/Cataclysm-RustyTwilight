//! Give each saved BN resident a local template matching its real identity.
//! The normal snapshot checks then validate name, faction, strength, mission
//! chain, stock and credit without changing templates in other campaigns.
use super::{CommunityCatalog, Duty, Goal, NpcTemplate, QuestStatus, World};
use crate::{fingerprint::Fingerprint, Point, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Resident {
    pub id: i32,
    pub position: Point,
    pub name: String,
    pub class: String,
    pub faction: String,
    pub chat: String,
    pub strength: u16,
    pub health: [u16; 2],
    pub hostile: bool,
    pub follows: bool,
    pub stock: BTreeMap<String, u16>,
    pub job: Option<(String, Option<u32>)>,
}

impl World<'_> {
    pub(in crate::world) fn enable_bn_residents(&mut self, rows: &[Resident]) -> Result<()> {
        let catalog = self.map.catalog();
        let mut rules = (*catalog.community_catalog()?.standard().0).clone();
        for row in rows {
            let key = format!("bn_resident_{}", row.id);
            let mut class = rules
                .classes
                .get(&row.class)
                .context("unknown BN NPC class")?
                .clone();
            class.shop = None;
            class.strength = [i16::try_from(row.strength)? - 8; 2];
            ensure!(
                rules.classes.insert(key.clone(), class).is_none()
                    && rules.factions.contains_key(&row.faction),
                "invalid BN NPC class or faction"
            );
            if let Some((id, remaining)) = &row.job {
                let job = rules
                    .missions
                    .get_mut(id)
                    .context("unknown assigned BN mission")?;
                ensure!(
                    job.goal != Goal::Unsupported,
                    "unsupported BN mission goal {id}"
                );
                match (job.deadline_days, remaining) {
                    (Some([_, high]), Some(seconds)) => {
                        ensure!(
                            u64::from(*seconds) <= u64::from(high) * 86400,
                            "invalid BN mission duration"
                        );
                        // An accepted BN job may have less than its original
                        // minimum duration left at the start of the CRT clock.
                        job.deadline_days = Some([0, high]);
                    }
                    (None, None) => {}
                    _ => anyhow::bail!("inconsistent BN mission deadline"),
                }
            }
            let template = NpcTemplate {
                id: key.clone(),
                name: row.name.clone(),
                class: key.clone(),
                chat: row.chat.clone(),
                faction: row.faction.clone(),
                hostile: row.hostile,
                mission: row.job.as_ref().map(|(id, _)| id.clone()),
            };
            ensure!(
                rules.templates.insert(key, template).is_none(),
                "duplicate BN NPC template"
            );
        }
        let mut hash = Fingerprint::new();
        hash.record(&(&rules, rows))?;
        rules.hash = hash.finish();
        self.enable_community(&CommunityCatalog(Arc::new(rules)))
    }
    pub(in crate::world) fn place_bn_residents(&mut self, rows: &[Resident]) -> Result<()> {
        for row in rows {
            ensure!(
                row.stock.keys().all(|id| self.trade_base(id).is_some()),
                "invalid BN NPC stock"
            );
            let id = self.spawn_npc(&format!("bn_resident_{}", row.id), row.position)?;
            let npc = self.npc_mut(id);
            npc.stock = row.stock.clone();
            npc.hp = (u32::from(npc.max_hp()) * u32::from(row.health[0]))
                .div_ceil(u32::from(row.health[1])) as u16;
            if row.follows && !npc.hostile {
                npc.duty = Duty::Follow;
            }
            if let Some((_, remaining)) = row.job {
                let job = npc.quest.as_mut().context("missing BN assignment")?;
                job.status = QuestStatus::Active;
                job.accepted_at = Some(0);
                job.deadline = remaining.map(|t| u64::from(t) * u64::from(MOVES_PER_TURN));
            }
        }
        Ok(())
    }
}

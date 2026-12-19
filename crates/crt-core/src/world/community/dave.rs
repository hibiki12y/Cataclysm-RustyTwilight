//! The final box delivery has no follow-up. Only Dave's two explicit
//! promises in the conversation can assign the merchant visit.
use super::{roof_permission::JOB, CommunityCatalog, Goal, MissionDefinition};
use crate::{Catalog, MapLibrary};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::Arc};

pub(super) const DAVE: &str = "refugee_beggar2";
const FIRST: &str = "TALK_REFUGEE_BEGGAR_2";
const DONE: &str = "TALK_REFUGEE_BEGGAR_2_JOBSDONE";
const JOIN: &str = "TALK_REFUGEE_BEGGAR_2_JOIN";
pub(super) const TOPICS: [&str; 3] = [FIRST, DONE, JOIN];
pub(super) const LAST: &str = "MISSION_BEGGAR_2_BOX_LARGE";
const SHOPPING: [&str; 5] = [
    "MISSION_BEGGAR_2_BOX_SMALL",
    "MISSION_BEGGAR_2_DUCT_TAPE",
    "MISSION_BEGGAR_2_BOX_MEDIUM",
    "MISSION_BEGGAR_2_PLASTIC_SHEET",
    LAST,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DaveReply {
    Ask,
    Invite,
    Promise,
    Decline,
}

#[derive(Serialize)]
pub struct DaveDialogue<'a> {
    pub topic: &'static str,
    pub greeting: &'a str,
    pub replies: Vec<(DaveReply, &'a str)>,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct Offer {
    greeting: String,
    question: String,
    together: String,
    alone: String,
    invite: String,
    refusal: String,
    done_replies: [String; 2],
    join_replies: [String; 2],
}

fn text(value: &Value) -> Result<&str> {
    value
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .context("missing Dave dialogue")
}

fn answers(choices: &[Value]) -> Result<[String; 2]> {
    let [help, decline] = choices else {
        anyhow::bail!("missing Dave responses")
    };
    ensure!(
        help == &json!({"text":help["text"],"topic":"TALK_DONE","effect":{"assign_mission":JOB}})
            && decline == &json!({"text":decline["text"],"topic":"TALK_DONE"}),
        "invalid roof assignment"
    );
    Ok([text(&help["text"])?.into(), text(&decline["text"])?.into()])
}

impl Offer {
    fn read(topics: &BTreeMap<String, Value>) -> Result<Self> {
        let [first, done, join] = TOPICS.map(|id| topics.get(id));
        let first = first.context("missing Dave")?;
        let done = done.context("missing Dave's plans")?;
        let join = join.context("missing Dave's response")?;
        let ask = first["responses"]
            .as_array()
            .and_then(|a| a.iter().find(|v| v["topic"] == DONE))
            .context("missing question about cardboard")?;
        let present = json!({"u_has_var":"beggars_recruited","type":"general","context":"recruit","value":"yes"});
        let parts = &done["dynamic_line"]["and"];
        let middle = &parts[1];
        let [invite, rest @ ..] = done["responses"]
            .as_array()
            .context("missing choices")?
            .as_slice()
        else {
            anyhow::bail!("missing invitation")
        };
        ensure!(
            ask == &json!({"text":ask["text"],"topic":DONE,
                "condition":{"and":["has_no_available_mission","has_no_assigned_mission",{"not":{"u_has_mission":JOB}}]},
                "effect":{"u_add_var":"dave_happy","type":"general","context":"recruit","value":"yes"}})
                && invite
                    == &json!({"text":invite["text"],"topic":JOIN,"condition":{"not":present}})
                && parts.as_array().is_some_and(|a| a.len() == 3)
                && middle
                    == &json!({"u_has_var":"beggars_recruited","type":"general","context":"recruit","value":"yes","yes":middle["yes"],"no":middle["no"]})
                && [first, done, join]
                    .iter()
                    .all(|t| t.get("speaker_effect").is_none()),
            "invalid Dave conversation"
        );
        let line = |branch: &str| -> Result<String> {
            Ok([text(&parts[0])?, text(&middle[branch])?, text(&parts[2])?].concat())
        };
        Ok(Self {
            greeting: text(
                &first["dynamic_line"]["has_no_available_mission"]["has_no_assigned_mission"],
            )?
            .into(),
            question: text(&ask["text"])?.into(),
            together: line("no")?,
            alone: line("yes")?,
            invite: text(&invite["text"])?.into(),
            refusal: text(&join["dynamic_line"])?.into(),
            done_replies: answers(rest)?,
            join_replies: answers(
                join["responses"]
                    .as_array()
                    .context("missing JOIN responses")?,
            )?,
        })
    }

    pub(super) fn dialogue(
        &self,
        previous: Option<DaveReply>,
        recruited: bool,
    ) -> DaveDialogue<'_> {
        use DaveReply::*;
        let mut replies = Vec::new();
        let (topic, greeting, answers) = match previous {
            Some(Ask) => {
                if !recruited {
                    replies.push((Invite, self.invite.as_str()));
                }
                (
                    DONE,
                    if recruited {
                        &self.alone
                    } else {
                        &self.together
                    },
                    &self.done_replies,
                )
            }
            Some(Invite) => (JOIN, &self.refusal, &self.join_replies),
            _ => {
                return DaveDialogue {
                    topic: FIRST,
                    greeting: &self.greeting,
                    replies: vec![(Ask, &self.question)],
                }
            }
        };
        replies.extend([
            (Promise, answers[0].as_str()),
            (Decline, answers[1].as_str()),
        ]);
        DaveDialogue {
            topic,
            greeting,
            replies,
        }
    }
}

impl CommunityCatalog {
    pub fn with_dave_permission_offer(
        self,
        selected: Option<&str>,
        data: &Catalog,
        maps: &MapLibrary,
        seed: u64,
    ) -> Result<Self> {
        let Some(id) = selected.filter(|id| SHOPPING.contains(id)) else {
            return Ok(self);
        };
        let mut catalog = self.with_roof_permission(Some(JOB), data, maps, seed)?;
        let rules = Arc::make_mut(&mut catalog.0);
        ensure!(
            rules
                .templates
                .get(DAVE)
                .is_some_and(|n| n.mission.as_deref() == Some(SHOPPING[0]) && n.chat == FIRST),
            "invalid Dave shopping list"
        );
        for (i, key) in SHOPPING.iter().enumerate() {
            let def = rules.missions.get(*key).context("missing Dave delivery")?;
            ensure!(
                matches!(def.goal, Goal::Item { count: 1.., .. })
                    && def.followup.as_deref() == SHOPPING.get(i + 1).copied(),
                "invalid Dave delivery"
            );
        }
        rules.dave_offer = Some(Offer::read(&rules.dave_topics)?);
        rules
            .missions
            .get_mut(id)
            .expect("checked delivery")
            .enable_chain_route();
        Ok(catalog)
    }

    /// Reserve space for the optional conversation and validate the history
    /// after it happens. Ordinary hand-ins still follow only BN's followup.
    pub(crate) fn route_followup<'a>(&'a self, def: &'a MissionDefinition) -> Option<&'a String> {
        if def.id == LAST && self.0.dave_offer.is_some() {
            return Some(&self.missions().get(JOB)?.id);
        }
        def.followup.as_ref()
    }
}

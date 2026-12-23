//! The scavenger has a single instrument. Persuasion, intimidation and
//! a purchase all draw from that same stock and leave a persistent record.
use super::{Encounter, Gift, MissionVariables, NpcReport, QuestStatus, State, World};
use crate::{random::Random, Point};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

const JOB: &str = "MISSION_SCIENCE_REP_1";
const NPC: &str = "NPC_scavenger_docmission";
const TOOL: &str = "microcentrifuge";
const OBTAINED: &str = "npctalk_var_mission_docmission_1_micro_got";

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Approach {
    Persuade,
    Intimidate,
    Buy,
}

/// The two columns follow the BN persuasion and intimidation trials.
/// Only the revised supply job stores this data in its rule fingerprint.
#[derive(Clone, Debug, Serialize)]
pub(super) struct DialogueModifiers {
    mutations: BTreeMap<String, [i16; 2]>,
    implants: BTreeMap<String, [i16; 2]>,
}
impl DialogueModifiers {
    pub(super) fn read(data: &crate::Catalog) -> Self {
        Self {
            mutations: data
                .mutations()
                .filter(|m| m.social != [0, 0])
                .map(|m| (m.id.clone(), m.social))
                .collect(),
            implants: data
                .bionics()
                .filter(|b| b.passive_dialogue())
                .map(|b| (b.id.clone(), b.social))
                .collect(),
        }
    }
    fn bonus(&self, w: &World<'_>, choice: Approach) -> i32 {
        let i = usize::from(choice == Approach::Intimidate);
        let mutations = w.mutations().filter_map(|m| self.mutations.get(&m.id));
        let implants = w
            .installed_bionics()
            .filter_map(|(b, _)| self.implants.get(&b.id));
        mutations.chain(implants).map(|v| i32::from(v[i])).sum()
    }
    fn valid(&self, choice: Approach, score: i32, ability: i32) -> bool {
        let (i, mut lo, mut hi) = match choice {
            Approach::Persuade => (0, 2, 2 * ability + 30),
            // Two points for stimulants and four lost while drunk.
            Approach::Intimidate => (1, -2, 2 * ability + 17),
            Approach::Buy => return score == 0,
        };
        for a in self.mutations.values().chain(self.implants.values()) {
            let n = i32::from(a[i]);
            lo += n.min(0);
            hi += n.max(0);
        }
        (lo..=hi).contains(&score)
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
struct Opinion {
    trust: i32,
    anger: i32,
    fear: i32,
}

#[derive(Clone, Debug, Serialize)]
struct Trial {
    difficulty: u8,
    modifiers: [i16; 5],
    success: Opinion,
    failure: Opinion,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct Terms([Trial; 2]);
impl Terms {
    pub(super) fn read(topic: &Value) -> Result<Self> {
        let rows = topic["responses"]
            .as_array()
            .context("missing scavenger replies")?;
        let read = |key: &str| -> Result<Trial> {
            let row = rows
                .iter()
                .find(|r| r["trial"]["type"] == key)
                .context("missing scavenger trial")?;
            ensure!(
                row["success"]["effect"]["u_buy_item"] == TOOL,
                "unexpected scavenger payment"
            );
            let trial = &row["trial"];
            let entries = trial["mod"]
                .as_array()
                .context("missing dialogue modifiers")?;
            let mut modifiers = [0; 5];
            for pair in entries {
                let i = ["BRAVERY", "AGGRESSION", "ALTRUISM", "FEAR", "TRUST"]
                    .iter()
                    .position(|s| pair[0] == *s)
                    .context("unknown dialogue modifier")?;
                modifiers[i] = serde_json::from_value(pair[1].clone())?;
            }
            Ok(Trial {
                difficulty: serde_json::from_value(trial["difficulty"].clone())?,
                modifiers,
                success: serde_json::from_value(row["success"]["opinion"].clone())?,
                failure: serde_json::from_value(row["failure"]["opinion"].clone())?,
            })
        };
        ensure!(
            rows.iter().any(|r| r["effect"] == "start_trade"),
            "missing trade option"
        );
        Ok(Self([read("PERSUADE")?, read("INTIMIDATE")?]))
    }

    // BN uses the same personality throughout the conversation. Base
    // mental stats are neutral in CRT. NC_SCAVENGER_DOCMISSION rolls its
    // generic speech level as 3d2 minus 3.
    fn chance(&self, actor: Participant, choice: Approach, score: i32, opinion: Opinion) -> u8 {
        let mut rng = Random(actor.seed ^ 0x7363_6176_656e_6765);
        let aggression = rng.below(21) as i32 - 10;
        let bravery = rng.below(14) as i32 - 3;
        let altruism = rng.below(21) as i32 - 10;
        let speech = (0..3).map(|_| rng.below(2) as i32).sum::<i32>();
        let (trial, delta) = match choice {
            Approach::Persuade => (&self.0[0], 2 * opinion.trust - (16 + 3 * speech) / 2),
            Approach::Intimidate => (
                &self.0[1],
                2 * (opinion.fear - bravery - i32::from(actor.strength)),
            ),
            Approach::Buy => return 100,
        };
        let bonus = trial
            .modifiers
            .iter()
            .zip([bravery, aggression, altruism, opinion.fear, opinion.trust])
            .map(|(&a, b)| i64::from(a) * i64::from(b))
            .sum::<i64>();
        (i64::from(trial.difficulty) + i64::from(score) + i64::from(delta) + bonus).clamp(0, 100)
            as u8
    }
    fn resolve(
        &self,
        actor: Participant,
        i: usize,
        attempt: &Attempt,
        opinion: &mut Opinion,
    ) -> bool {
        let roll =
            Random(actor.seed ^ 0x6261_7267_6169_6e21 ^ (i as u64).rotate_left(24)).below(100);
        let success = roll < u64::from(self.chance(actor, attempt.choice, attempt.score, *opinion));
        if attempt.choice != Approach::Buy {
            let trial = &self.0[usize::from(attempt.choice == Approach::Intimidate)];
            let change = if success {
                trial.success
            } else {
                trial.failure
            };
            opinion.trust = opinion.trust.saturating_add(change.trust);
            opinion.anger = opinion.anger.saturating_add(change.anger);
            opinion.fear = opinion.fear.saturating_add(change.fear);
        }
        success
    }
}

#[derive(Clone, Copy)]
struct Participant {
    seed: u64,
    strength: u16,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Attempt {
    at: u64,
    choice: Approach,
    score: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SupplyDrop {
    pub zone: String,
    pub scavenger: u32,
    pub issued: Option<u64>,
    opinion: Opinion,
    attempts: Vec<Attempt>,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Negotiation {
    pub persuade: u8,
    pub intimidate: u8,
    pub price: u32,
}

impl SupplyDrop {
    pub fn last(&self) -> Option<(Approach, u64)> {
        self.attempts
            .last()
            .map(|attempt| (attempt.choice, attempt.at))
    }
    pub(in crate::world::community) fn write_variable(&self, variables: &mut MissionVariables) {
        if self.issued.is_some()
            && self
                .last()
                .is_some_and(|(choice, _)| choice != Approach::Buy)
        {
            variables
                .residents
                .entry(self.scavenger)
                .or_default()
                .insert(OBTAINED.into(), "yes".into());
        }
    }
}
impl World<'_> {
    pub fn supply_drop(&self) -> Option<&SupplyDrop> {
        self.community.as_ref()?.state.supply_drop.as_ref()
    }
    fn on_drop_job(&self) -> bool {
        self.npcs().any(|n| {
            n.quests()
                .any(|q| q.id == JOB && q.status == QuestStatus::Active)
        })
    }
    fn participant(&self, drop: &SupplyDrop) -> Option<Participant> {
        Some(Participant {
            seed: self.zone_map(&drop.zone)?.section_seed?,
            strength: self.npc(drop.scavenger)?.strength,
        })
    }
    pub(super) fn populate_drop(&mut self, spawned: &mut Vec<u32>) -> Result<()> {
        let Some(task) = self
            .mission_definition(JOB)
            .filter(|d| d.encounter() == Some(Encounter::SupplyDrop))
        else {
            return Ok(());
        };
        let Some(section) = self.map.section.as_ref().filter(|s| s.map == "field") else {
            return Ok(());
        };
        if !self.map.supply_drop || self.supply_drop().is_some() || !self.on_drop_job() {
            return Ok(());
        }
        let row = task
            .route_updates()
            .iter()
            .flat_map(|u| u["place_npcs"].as_array().into_iter().flatten())
            .find(|r| r["class"] == NPC)
            .context("missing scavenger placement")?;
        let at = section
            .translate(Point {
                x: serde_json::from_value(row["x"].clone())?,
                y: serde_json::from_value(row["y"].clone())?,
            })
            .context("invalid supply drop")?;
        ensure!(self.trade_base(TOOL).is_some(), "invalid scavenger stock");
        let at = self.near_free(at, 2).context("blocked supply drop")?;
        let scavenger = self.spawn_npc(NPC, at)?;
        self.npc_mut(scavenger).stock.insert(TOOL.into(), 1);
        spawned.push(scavenger);
        let zone = self.active_zone().to_owned();
        self.community.as_mut().expect("enabled").state.supply_drop = Some(SupplyDrop {
            zone,
            scavenger,
            issued: None,
            opinion: Opinion::default(),
            attempts: vec![],
        });
        Ok(())
    }
    fn social_score(&self, choice: Approach) -> i32 {
        let modifiers = self
            .mission_definition(JOB)
            .and_then(|q| q.site.dialogue.as_ref());
        let Some(modifiers) = modifiers else {
            return i32::from(self.legacy_social_score(choice));
        };
        let base = match choice {
            Approach::Persuade => i32::from(self.legacy_social_score(choice)),
            Approach::Intimidate => self.force(),
            Approach::Buy => return 0,
        };
        base + modifiers.bonus(self, choice)
    }

    /// How threatening the survivor looks, without mutations and implants.
    pub(super) fn force(&self) -> i32 {
        let force = 2 * i32::from(self.spell_survivor().map_or(8, |s| s.strength));
        let level = self
            .weapon_instance()
            .and_then(|id| self.weapon_condition(id))
            .map_or(0, |w| w.level);
        let armed = |item| self.menace(item, self.preview_weapon_attack(item), level);
        let stim = self.needs().is_some_and(|n| n.stimulant > 20);
        let drunk = self.native_modifier_active("drunk") || self.has_spell_effect("drunk");
        force + self.weapon().map_or(0, armed) + 2 * i32::from(stim) - 4 * i32::from(drunk)
    }

    /// What a resident holds. Their own things are stored apart from the items
    /// of the player.
    pub(super) fn resident_weapon(&self, npc: &super::Npc) -> Option<crate::world::ItemInstance> {
        self.cargo_item(npc.gear.as_ref()?.weapon?)
    }

    /// The same for a resident. Nobody but the player gets drunk in CRT.
    pub(super) fn resident_force(&self, npc: &super::Npc) -> i32 {
        let armed = self.resident_weapon(npc).map_or(0, |weapon| {
            let kind = weapon.kind;
            let damage = self.cargo_damage(weapon.id).unwrap_or(0);
            let durability = self.weapon_durability(kind);
            let level =
                durability.map_or(0, |d| crate::catalog::damage_level(damage, d.max_damage));
            let attack = self
                .item_definition(kind)
                .filter(|_| self.weapon_attacks_enabled())
                .and_then(crate::ItemDefinition::preview_melee_attack);
            self.menace(kind, attack, level)
        });
        let stim = npc.needs.stimulant > 20;
        2 * i32::from(npc.strength) + armed + 2 * i32::from(stim)
    }

    // BN awards a single five-point bonus for any qualifying damage type.
    // Use the equipped copy's wear and selected melee profile.
    fn menace(&self, item: crate::Item, attack: Option<&crate::MeleeAttack>, level: u8) -> i32 {
        use crate::DamageType;
        let Some(def) = self.item_definition(item) else {
            return 0;
        };
        let heavy = if let Some(a) = attack {
            a.bash(def, level) >= 12
                || a.amount(DamageType::Cut, level) >= 12
                || a.amount(DamageType::Stab, level) >= 12
        } else {
            def.bashing_at_level(level) >= 12 || def.cutting_at_level(level) >= 12
        };
        10 * i32::from(def.kind == "GUN") + 5 * i32::from(heavy)
    }

    fn legacy_social_score(&self, choice: Approach) -> u8 {
        match choice {
            Approach::Persuade => {
                self.effective_intelligence(self.training().map_or(8, |t| t.stats.intelligence))
                    + self.perception()
                    + 3 * self.skill("speech")
            }
            Approach::Intimidate => {
                2 * self.spell_survivor().map_or(8, |s| s.strength)
                    + 10 * u8::from(self.wielded_ranged().is_some())
                    + 5 * u8::from(
                        self.weapon()
                            .and_then(|w| self.weapon_stats(w))
                            .is_some_and(|w| w.bashing >= 12),
                    )
            }
            Approach::Buy => 0,
        }
    }
    pub fn negotiation(&self, id: u32) -> Option<Negotiation> {
        let drop = self.supply_drop()?;
        if id != drop.scavenger || drop.issued.is_some() || !self.on_drop_job() {
            return None;
        }
        self.can_talk(id).ok()?;
        let actor = self.participant(drop)?;
        let terms = self.mission_definition(JOB)?.site.negotiation.as_ref()?;
        let chance = |choice| terms.chance(actor, choice, self.social_score(choice), drop.opinion);
        Some(Negotiation {
            persuade: chance(Approach::Persuade),
            intimidate: chance(Approach::Intimidate),
            price: self.npc_buy_price(id, TOOL)?,
        })
    }
    pub(super) fn negotiate(
        &mut self,
        id: u32,
        choice: Approach,
        report: &mut NpcReport,
    ) -> Result<()> {
        self.negotiation(id)
            .context("no pending supply negotiation")?;
        let mut drop = self.supply_drop().expect("checked").clone();
        let actor = self.participant(&drop).context("missing scavenger")?;
        let terms = self
            .mission_definition(JOB)
            .and_then(|d| d.site.negotiation.as_ref())
            .context("missing supply dialogue")?;
        let score = self.social_score(choice);
        let chance = terms.chance(actor, choice, score, drop.opinion);
        let attempt = Attempt {
            at: self.elapsed_moves,
            choice,
            score,
        };
        let success = terms.resolve(actor, drop.attempts.len(), &attempt, &mut drop.opinion);
        drop.attempts.push(attempt);
        self.practice(
            "speech",
            u32::from(100 - chance) / if success { 10 } else { 7 },
            10,
        );
        if success {
            let n = self.npc_mut(id);
            let count = n.stock.get_mut(TOOL).context("missing instrument")?;
            *count -= 1;
            if *count == 0 {
                n.stock.remove(TOOL);
            }
            self.pay_gifts(
                &[Gift {
                    item: TOOL.into(),
                    count: 1,
                    container: None,
                }],
                report,
            )?;
            drop.issued = Some(
                *report
                    .received
                    .first()
                    .context("missing delivered instrument")?,
            );
        }
        let state = &mut self.community.as_mut().expect("enabled").state;
        if let Some(events) = &mut state.events {
            drop.write_variable(&mut events.variables)
        }
        state.supply_drop = Some(drop);
        Ok(())
    }
    pub(super) fn purchase_supply(&mut self, report: &NpcReport) -> Result<()> {
        let drop = self
            .community
            .as_mut()
            .and_then(|c| c.state.supply_drop.as_mut())
            .context("missing stock record")?;
        drop.attempts.push(Attempt {
            at: self.elapsed_moves,
            choice: Approach::Buy,
            score: 0,
        });
        drop.issued = Some(*report.received.first().context("missing purchase")?);
        Ok(())
    }
    pub(super) fn validate_drop(&self, state: &State) -> Result<()> {
        let terms = self
            .mission_definition(JOB)
            .and_then(|d| d.site.negotiation.as_ref());
        let Some(drop) = &state.supply_drop else {
            ensure!(
                terms.is_none()
                    || !state
                        .populated
                        .iter()
                        .any(|z| self.zone_map(z).is_some_and(|m| m.supply_drop)),
                "missing supply drop"
            );
            return Ok(());
        };
        let terms = terms.context("unexpected supply drop")?;
        let modifiers = self
            .mission_definition(JOB)
            .and_then(|q| q.site.dialogue.as_ref());
        let npc = state
            .npcs
            .iter()
            .find(|n| n.id == drop.scavenger && n.template == NPC)
            .context("unknown scavenger")?;
        let map = self.zone_map(&drop.zone).context("unknown supply zone")?;
        let actor = Participant {
            seed: map.section_seed.context("missing field seed")?,
            strength: npc.strength,
        };
        ensure!(
            map.supply_drop
                && map.section.as_ref().is_some_and(|s| s.map == "field")
                && state.populated.contains(&drop.zone)
                && state.npcs.iter().any(|n| n.completed.contains(JOB)
                    || n.quests().any(|q| q.id == JOB
                        && q.accepted_at
                            .is_some_and(|at| drop.attempts.first().map_or(true, |a| at <= a.at)))),
            "invalid supply encounter"
        );
        // Either score counts two abilities, or strength twice.
        let ability = i32::from(self.stat_limit(20));
        let mut opinion = Opinion::default();
        let mut earliest = self.civilian_arrival(&drop.zone);
        let mut acquired = false;
        for (i, a) in drop.attempts.iter().enumerate() {
            ensure!(
                !acquired
                    && a.at >= earliest
                    && a.at < self.elapsed_moves
                    && modifiers.map_or_else(
                        || match a.choice {
                            Approach::Buy => a.score == 0,
                            Approach::Persuade => (2..=2 * ability + 30).contains(&a.score),
                            Approach::Intimidate => (2..=2 * ability + 15).contains(&a.score),
                        },
                        |m| m.valid(a.choice, a.score, ability)
                    ),
                "invalid negotiation"
            );
            earliest = a.at + 1;
            acquired = terms.resolve(actor, i, a, &mut opinion);
        }
        ensure!(
            opinion == drop.opinion
                && acquired == drop.issued.is_some()
                && (acquired || npc.stock.contains_key(TOOL))
                && drop.issued.map_or(true, |id| id > 0
                    && id <= self.items.last_id
                    && self
                        .instance(id)
                        .map_or(true, |it| self.item_id(it.kind) == TOOL)),
            "invalid instrument handoff"
        );
        Ok(())
    }
}

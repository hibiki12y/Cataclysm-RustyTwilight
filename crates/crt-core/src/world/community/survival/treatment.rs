//! The survivor uses a carried heal actor on an adjacent resident. The item
//! menu, body window and confirmed action all resolve the same physical item.

use super::{gates, BodyPart, Heal, Item, Limb, Npc, UseRule, World, CARE_ORDER};
use crate::{
    world::injuries::remedies::{DressingNeed, LIQUID_SLOT},
    UseDenial, UseReport,
};
use anyhow::{ensure, Result};

/// game::npc_menu charges this only if Character::invoke_item returns true.
const INVOKE_MOVES: u32 = 300;

enum Spend {
    One,
    Liquid,
    Tool { holder: u64, charges: u32 },
    Destroy,
    None,
}

struct Treatment<'a> {
    kind: Item,
    heal: &'a Heal,
    level: u8,
    parts: Vec<Limb>,
    spend: Spend,
    moves: u32,
}

pub(super) fn power(heal: &Heal, part: BodyPart, level: u8) -> i32 {
    match part {
        BodyPart::Head => heal.head,
        BodyPart::Torso => heal.torso,
        _ => heal.limb,
    }
    .at(level)
}

impl<'a> World<'a> {
    /// Talking or obeying orders is not a prerequisite for medical care.
    fn treatment_patient(&self, id: u32) -> Option<&Npc> {
        let npc = self.npc(id)?;
        let at = npc.position;
        (self.in_wave(gates::NPC_SURVIVAL)
            && self.treats_wounds()
            && self.hp > 0
            && npc.alive()
            && !self.is_hallu_npc(id)
            && npc.zone == self.active_zone()
            && self.player != at
            && self.player.x.abs_diff(at.x) <= 1
            && self.player.y.abs_diff(at.y) <= 1
            && !self.boarded_vehicle().is_some_and(|v| v.speed != 0)
            && !self.mutation_powered("SHELL2")
            && !self.vehicle_wall(self.player, at)
            && self.can_see(at))
        .then_some(npc)
    }

    fn resident_heal_item(&self, item: u64) -> Option<(usize, Item, &'a Heal)> {
        let (slot, kind, action) = self.carried_heal_use(item)?;
        let UseRule::Heal(heal) = &action.rule else {
            return None;
        };
        (!heal.harmful).then_some((slot, kind, heal))
    }

    /// BN first filters by heal actor. The patient, supplies and particular
    /// wounds are checked after picking the item, not while listing it.
    pub fn resident_remedies(&self, id: u32) -> Vec<(u64, usize, Item)> {
        if self.treatment_patient(id).is_none() {
            return Vec::new();
        }
        self.items
            .carried_batch_entries()
            .flat_map(|(first, batch)| (0..batch.units()).map(move |n| first + u64::from(n)))
            .filter_map(|item| {
                let (slot, kind, _) = self.resident_heal_item(item)?;
                Some((item, slot, kind))
            })
            .collect()
    }

    /// Character::can_use_heal_item checks the patient's mutations. An
    /// explicit allowance overrides a restricted list or a special remedy.
    fn patient_accepts(&self, patient: &Npc, kind: Item, restricted: bool) -> bool {
        let mutations = self.resident_mutations(patient);
        let name = self.item_id(kind);
        if mutations
            .iter()
            .any(|m| m.traits.can_heal_with.contains(name))
        {
            return true;
        }
        if mutations
            .iter()
            .any(|m| !m.traits.can_only_heal_with.is_empty())
        {
            return mutations
                .iter()
                .any(|m| m.traits.can_only_heal_with.contains(name));
        }
        !restricted
    }

    fn plan_resident_remedy(
        &self,
        id: u32,
        item: u64,
        slot: usize,
    ) -> Result<Treatment<'a>, UseDenial> {
        let patient = self.treatment_patient(id).ok_or(UseDenial::NoPartHelped)?;
        let (_, kind, heal) = self
            .resident_heal_item(item)
            .filter(|(index, _, _)| *index == slot)
            .ok_or(UseDenial::NoPartHelped)?;
        let def = self.item_definition(kind).ok_or(UseDenial::NoPartHelped)?;
        if let Some(reason) = self.dressing_refusal() {
            return Err(reason);
        }
        if !self.patient_accepts(patient, kind, def.flags.contains("CANT_HEAL_EVERYONE")) {
            return Err(UseDenial::Incompatible);
        }

        // Tools consume battery power, medication consumes the last dose
        // before returning true, and stackable non-medical items always
        // return true after taking one charge (e.g. a rag).
        let liquid = slot >= LIQUID_SLOT;
        let tool = matches!(def.kind.as_str(), "TOOL" | "TOOL_ARMOR")
            || def.tool_capacity > 0
            || !def.tool_cells.is_empty();
        let destroy = def.flags.contains("DESTROY_ON_DECHARGE");
        let (spend, invoked) = if tool {
            let charges = def.charges_per_use;
            if charges == 0 {
                (Spend::None, false)
            } else {
                let (holder, _) = self
                    .power(item)
                    .filter(|(_, held)| *held >= charges)
                    .ok_or(UseDenial::NeedsCharges(charges))?;
                if destroy {
                    (Spend::Destroy, true)
                } else {
                    (Spend::Tool { holder, charges }, false)
                }
            }
        } else if def.count_by_charges {
            let held = if liquid {
                self.contents(item).map(|c| c.charges)
            } else {
                self.pack_charges(item)
            }
            .filter(|&n| n > 0)
            .ok_or(UseDenial::Empty)?;
            let medication = self.taken_by_mouth(kind);
            let spend = if liquid {
                Spend::Liquid
            } else if medication && destroy {
                Spend::Destroy
            } else {
                Spend::One
            };
            (spend, !medication || held == 1 || destroy)
        } else {
            (Spend::None, false)
        };
        let moves = heal
            .moves
            .saturating_add(if invoked { INVOKE_MOVES } else { 0 });
        let level = self.skill("firstaid");
        let dressing = heal.bandage.at(level) > 0 || heal.disinfect.at(level) > 0;
        let mut parts = self.limbs(patient);
        parts.retain(|limb| {
            limb.bleed > 0 && heal.bleed.ppm > 0
                || limb.bite > 0 && heal.bite.ppm > 0
                || limb.infected > 0 && heal.infect.ppm > 0
                || limb.hp < limb.max && (dressing || power(heal, limb.part, level) != 0)
        });
        if parts.is_empty() {
            return Err(UseDenial::NoPartHelped);
        }
        parts.sort_by_key(|limb| CARE_ORDER.iter().position(|p| *p == limb.part));
        Ok(Treatment {
            kind,
            heal,
            level,
            parts,
            spend,
            moves,
        })
    }

    /// The preferred wound first, then other enabled parts in BN body order.
    pub fn resident_remedy_parts(&self, id: u32, item: u64, slot: usize) -> Vec<BodyPart> {
        let Ok(mut plan) = self.plan_resident_remedy(id, item, slot) else {
            return Vec::new();
        };
        let state = self.npc(id).and_then(|n| n.features.survival.as_deref());
        let score = |limb: &Limb| {
            let row = state.and_then(|s| s.dressings.get(&(limb.part.main_index() as u8)));
            DressingNeed {
                missing: limb.max - limb.hp,
                bleeding: limb.bleed > 0,
                bitten: limb.bite > 0,
                bandage: row.and_then(|d| d.left(false, self.elapsed_moves)),
                disinfect: row.and_then(|d| d.left(true, self.elapsed_moves)),
            }
            .priority(plan.heal, plan.level, self.map.catalog().dressing_rules())
        };
        // Reversing the traversal makes the first equal score win.
        if let Some((best, _)) = plan
            .parts
            .iter()
            .enumerate()
            .rev()
            .max_by_key(|(_, p)| score(p))
        {
            plan.parts[..=best].rotate_right(1);
        }
        plan.parts.into_iter().map(|limb| limb.part).collect()
    }

    /// Elapsed cost at current speed, or the reason the item cannot be used.
    pub fn resident_remedy_cost(&self, id: u32, item: u64, slot: usize) -> Result<u32, UseDenial> {
        self.plan_resident_remedy(id, item, slot)
            .map(|plan| self.elapsed_cost(plan.moves))
    }

    /// Immediate HP only. A zero-HP limb can be dressed but not revived.
    pub fn resident_remedy_healing(&self, id: u32, item: u64, slot: usize, part: BodyPart) -> u16 {
        let Ok(plan) = self.plan_resident_remedy(id, item, slot) else {
            return 0;
        };
        let Some(limb) = plan.parts.iter().find(|l| l.part == part && l.hp > 0) else {
            return 0;
        };
        let gain = power(plan.heal, part, plan.level).clamp(0, i32::from(u16::MAX)) as u16;
        gain.min(limb.max.saturating_sub(limb.hp))
    }

    /// Resolve again at confirmation and during replay. A refusal, a missing
    /// charge or an error placing a byproduct must leave both people untouched.
    pub fn use_resident_remedy(
        &mut self,
        id: u32,
        item: u64,
        slot: usize,
        part: BodyPart,
    ) -> Result<UseReport> {
        let plan = self
            .plan_resident_remedy(id, item, slot)
            .map_err(|reason| anyhow::anyhow!("cannot treat resident: {reason:?}"))?;
        ensure!(
            plan.parts.iter().any(|limb| limb.part == part),
            "choose a wounded part"
        );
        let time = self.elapsed_cost(plan.moves);
        let mut next = self.clone();
        next.clear_action_feedback();
        if let Spend::Tool { holder, charges } = plan.spend {
            ensure!(next.drain(holder, charges), "no charges");
        }
        let care = next.dress_resident(None, id, plan.heal, part, plan.level);
        if let Some(leaves) = &plan.heal.leaves {
            next.leave_behind(leaves, item)?;
        }
        match plan.spend {
            Spend::One => next.spend_carried(item, 1),
            Spend::Liquid => next.remove_liquid_portions(item, 1),
            Spend::Destroy => next.dismiss_item(item),
            Spend::Tool { .. } | Spend::None => {}
        }
        next.practice("firstaid", care.practice(plan.heal, plan.level), 10);
        next.work_on(time)?;
        let after = next.instance(item).map_or(plan.kind, |it| it.kind);
        *self = next;
        Ok(UseReport {
            before: plan.kind,
            after,
            moves: plan.moves,
            care: Some(care),
        })
    }
}

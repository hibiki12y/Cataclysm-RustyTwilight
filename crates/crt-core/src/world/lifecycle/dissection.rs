//! Dissecting corpses to recover bionics (`ACT_DISSECT`), bleeding corpses
//! (`ACT_BLEED`, `BLED`), and resetting `fault_bionic_salvaged` using BN's
//! `mend_fault_bonic_salvaged_reset` requirements.

use super::{
    butchery::{gone, named, words},
    yields::{damage_level, Hands},
    World,
};
use crate::{
    gates,
    work::{Activity, Answer, Choice, Finish, Job, Order, Plan, Target, Words, Work, Worker},
    MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};

/// BN `fault_bionic_salvaged` reset duration: 45 minutes.
const RESET_MOVES: u32 = 45 * 60 * MOVES_PER_TURN;
/// BN `butcher_time_to_cut` base moves per size rank (tiny to huge).
const BASE_MOVES: [u32; 5] = [15_000, 30_000, 45_000, 60_000, 180_000];
const FAULT_NONSTERILE: &str = "fault_bionic_nonsterile";
const FAULT_SALVAGED: &str = "fault_bionic_salvaged";

const DISSECT_ACTIVITY: Activity = Activity {
    id: "ACT_DISSECT",
    read: |_, _, _| anyhow::bail!("the activity import reads the body"),
};

const BLEED_ACTIVITY: Activity = Activity {
    id: "ACT_BLEED",
    read: |_, _, _| anyhow::bail!("the activity import reads the body"),
};

pub(in crate::world) const DISSECT: Job = Job {
    id: "dissect",
    wave: gates::ITEMS_DISSECTION,
    name: ("해부", "Dissect"),
    activities: &[DISSECT_ACTIVITY],
    choices: |w, worker, target| {
        let (Worker::Survivor, &Target::Corpse(slot)) = (worker, target) else {
            return Vec::new();
        };
        if !w.in_wave(gates::ITEMS_DISSECTION) || !w.butchery_methods_enabled() {
            return Vec::new();
        }
        let Some(body) = w.corpses().find(|c| c.slot == slot) else {
            return Vec::new();
        };
        vec![Choice {
            pick: body.died_at.to_string(),
            ..Choice::default()
        }]
    },
    plan: |w, order| plan_dissect(w, order),
    start: |w, work| {
        let (slot, ..) = named(&work.order).context("no body")?;
        work.notes = w.butchery_notes(slot)?;
        Ok(())
    },
    ready: |w, work| {
        w.ordered_body(&work.order).ok_or_else(gone)?;
        if !w.has_cutting_tool() {
            return Err(words(
                "해부에 쓸 도구가 없습니다.",
                "None of your cutting tools are suitable for dissecting.",
            ));
        }
        Ok(())
    },
    pace: |w, work| w.activity_pace("ACT_DISSECT", work.order.worker),
    finish: |w, work| finish_dissect(w, work),
    check: |w, work| check_job(w, work),
    ..Job::PLAIN
};

pub(in crate::world) const BLEED: Job = Job {
    id: "bleed",
    wave: gates::ITEMS_DISSECTION,
    name: ("피 빼기", "Bleed"),
    activities: &[BLEED_ACTIVITY],
    choices: |w, worker, target| {
        let (Worker::Survivor, &Target::Corpse(slot)) = (worker, target) else {
            return Vec::new();
        };
        if !w.in_wave(gates::ITEMS_DISSECTION) || !w.butchery_methods_enabled() {
            return Vec::new();
        }
        let Some(body) = w.corpses().find(|c| c.slot == slot) else {
            return Vec::new();
        };
        if w.condition_of(body).bled {
            return Vec::new();
        }
        vec![Choice {
            pick: body.died_at.to_string(),
            ..Choice::default()
        }]
    },
    plan: |w, order| plan_bleed(w, order),
    start: |w, work| {
        let (slot, ..) = named(&work.order).context("no body")?;
        work.notes = w.butchery_notes(slot)?;
        Ok(())
    },
    ready: |w, work| {
        let body = w.ordered_body(&work.order).ok_or_else(gone)?;
        if w.condition_of(body).bled {
            return Err(words(
                "이미 피를 뺀 시체입니다.",
                "This corpse has already been bled.",
            ));
        }
        if !w.has_butcher_level() {
            return Err(words(
                "소지 중인 절단 도구 중 도축에 적절한 것이 없습니다.",
                "None of your cutting tools are suitable for butchering.",
            ));
        }
        Ok(())
    },
    pace: |w, work| w.activity_pace("ACT_BLEED", work.order.worker),
    finish: |w, work| finish_bleed(w, work),
    check: |w, work| check_job(w, work),
    ..Job::PLAIN
};

fn base_checks(w: &World<'_>, need_butcher: bool) -> Result<(), Words> {
    if w.mutation_powered("SHELL2") {
        return Err(words(
            "등껍질 안에서는 할 수 없습니다.",
            "You can't do that while you're in your shell.",
        ));
    }
    if w.is_riding() {
        return Err(words(
            "탄 채로는 할 수 없습니다.",
            "You can't do that while riding.",
        ));
    }
    if w.boarded_vehicle().is_some() && !w.passenger_only() {
        return Err(words(
            "운전 중에는 할 수 없습니다.",
            "You can't do that while driving!",
        ));
    }
    if !w.has_cutting_tool() {
        return Err(words(
            "절단 도구가 필요합니다.",
            "You don't have a cutting tool.",
        ));
    }
    if w.training().is_some_and(|t| t.effective_morale() < -50) {
        return Err(words(
            "이 일을 할 기분이 아닙니다.",
            "Your morale is too low for this.",
        ));
    }
    if w.fine_vision() > 4. {
        return Err(words(
            "너무 어두워 작업할 수 없습니다.",
            "It is too dark to do that.",
        ));
    }
    if need_butcher && !w.has_butcher_level() {
        return Err(words(
            "소지 중인 절단 도구 중 도축에 적절한 것이 없습니다.",
            "None of your cutting tools are suitable for butchering.",
        ));
    }
    Ok(())
}

fn plan_dissect(w: &World<'_>, order: &Order) -> Result<Plan, Words> {
    let body = w.ordered_body(order).ok_or_else(gone)?;
    base_checks(w, false)?;
    let def = w.species(body).ok_or_else(gone)?;
    if def.size_rank() >= 2 {
        w.can_hang_and_lay()?;
    }
    Ok(Plan {
        moves: BASE_MOVES[usize::from(def.size_rank().min(4))],
        note: None,
    })
}

fn plan_bleed(w: &World<'_>, order: &Order) -> Result<Plan, Words> {
    let body = w.ordered_body(order).ok_or_else(gone)?;
    base_checks(w, true)?;
    if w.condition_of(body).bled {
        return Err(words(
            "이미 피를 뺀 시체입니다.",
            "This corpse has already been bled.",
        ));
    }
    let def = w.species(body).ok_or_else(gone)?;
    let base = BASE_MOVES[usize::from(def.size_rank().min(4))];
    Ok(Plan {
        moves: (base / 6).max(1000),
        note: None,
    })
}

fn finish_dissect(w: &mut World<'_>, work: &mut Work) -> Result<Finish> {
    let (slot, ..) = named(&work.order).context("no body")?;
    let body = w.ordered_body(&work.order).context("no body")?.clone();
    let def = w.species(&body).context("unknown species")?;
    let size = def.size_rank();
    let recipes = w.map().catalog().recipe_catalog()?;
    let fine = w
        .instances()
        .filter(|it| it.position.is_none())
        .filter_map(|it| recipes.quality(w.item_id(it.kind), "CUT_FINE"))
        .max()
        .unwrap_or(0) as i32;
    let firstaid = i32::from(w.skill("firstaid"));
    let electronics = i32::from(w.skill("electronics"));
    let dex = i32::from(w.training().map_or(8, |t| t.stats.dexterity));
    let raw_roll = fine + (firstaid + electronics) / 2 + (dex - 8) / 2;
    let dmg = i32::from(damage_level(body.damage.into()));
    let roll = (raw_roll - dmg).max(1);
    let mut rolls = work.rolls;
    let (items, count) = w.take_bionics(&body, roll, &mut rolls)?;
    work.rolls = rolls;
    let time_to_cut = BASE_MOVES[usize::from(size.min(4))] / 100;
    let size_mult = if size > 2 {
        u32::from(size) * u32::from(size)
    } else {
        8
    };
    let practice_amt =
        (size_mult + 1) * (time_to_cut / 150 + 1) * (count as u32 * count as u32 / 2 + 1);
    let level_cap = (size + (count as u8).saturating_mul(2).saturating_add(1)).min(10);
    w.practice("firstaid", practice_amt, level_cap);
    *w.body_mut(slot)? = None;
    let said = if items.is_empty() {
        vec![words(
            "해부를 마쳤으나 쓸 만한 생체 부품이 없습니다.",
            "You finish dissecting the corpse, finding no usable bionics.",
        )]
    } else {
        vec![words(
            "해부를 마치고 생체 부품을 회수했습니다.",
            "You finish dissecting the corpse and recover bionic parts.",
        )]
    };
    Ok(Finish { said, next: None })
}

fn finish_bleed(w: &mut World<'_>, work: &mut Work) -> Result<Finish> {
    let (slot, ..) = named(&work.order).context("no body")?;
    let body = w.ordered_body(&work.order).context("no body")?.clone();
    let recipes = w.map().catalog().recipe_catalog()?;
    let mut hands = Hands {
        survival: w.skill("survival"),
        quality: w.butcher_level(recipes)?,
        dexterity: w.spell_survivor().map_or(8, |s| s.dexterity),
    };
    let mut rolls = work.rolls;
    let _ = w.take_blood(&body, &mut hands, &mut rolls)?;
    work.rolls = rolls;
    w.carve(slot, |c| c.carved.bleed())?;
    Ok(Finish {
        said: vec![words("시체에서 피를 뺐습니다.", "You bleed the corpse.")],
        next: None,
    })
}

fn check_job(w: &World<'_>, work: &Work) -> Result<()> {
    ensure!(
        w.in_wave(gates::ITEMS_DISSECTION)
            && w.butchery_methods_enabled()
            && work.order.worker == Worker::Survivor
            && work.order.answer == Answer::None,
        "unexpected dissection or bleed job"
    );
    let (slot, died, _) = named(&work.order).context("job without a body")?;
    ensure!(died <= work.started, "invalid body timestamp");
    let _ = slot;
    Ok(())
}

impl World<'_> {
    /// Reset `fault_bionic_salvaged` on a recovered CBM using BN's
    /// `mend_fault_bonic_salvaged_reset` requirements (`mechanics: 3`,
    /// `electronics: 2`, `firstaid: 4`, `WRENCH_FINE: 1`, `SCREW_FINE: 1`,
    /// 45 minutes). Keeps `fault_bionic_nonsterile` until sterilized.
    pub fn reset_salvaged_bionic(&mut self, id: u64) -> Result<()> {
        ensure!(
            self.in_wave(gates::ITEMS_DISSECTION),
            "bionic fault reset is not enabled"
        );
        ensure!(self.hp > 0, "only the living can reset a bionic");
        let it = self.instance(id).context("missing bionic item")?;
        ensure!(it.position.is_none(), "pick the bionic up first");
        ensure!(
            self.faults_of(id).contains(FAULT_SALVAGED),
            "bionic does not have fault_bionic_salvaged"
        );
        ensure!(
            self.skill("mechanics") >= 3
                && self.skill("electronics") >= 2
                && self.skill("firstaid") >= 4,
            "insufficient skills to reset bionic"
        );
        let recipes = self.map().catalog().recipe_catalog()?;
        ensure!(
            self.has_quality_in_reach(recipes, "WRENCH_FINE", 1)
                && self.has_quality_in_reach(recipes, "SCREW_FINE", 1),
            "missing WRENCH_FINE or SCREW_FINE tool"
        );
        let mut next = self.clone();
        let cost = next.elapsed_cost(RESET_MOVES);
        next.work(cost)?;
        if next.hp > 0 && next.instance(id).is_some() {
            next.update_item_state(id, |s| {
                s.faults.remove(FAULT_SALVAGED);
            })?;
        }
        *self = next;
        Ok(())
    }

    fn has_quality_in_reach(
        &self,
        recipes: &crate::crafting::RecipeCatalog,
        quality: &str,
        min_level: i16,
    ) -> bool {
        self.instances()
            .filter(|it| self.usable_here(it.id, it.position))
            .any(|it| {
                recipes
                    .quality(self.item_id(it.kind), quality)
                    .is_some_and(|level| level >= min_level)
            })
    }

    /// True if `id` carries `fault_bionic_salvaged` or `fault_bionic_nonsterile`.
    pub fn has_bionic_fault(&self, id: u64) -> bool {
        let faults = self.faults_of(id);
        faults.contains(FAULT_SALVAGED) || faults.contains(FAULT_NONSTERILE)
    }
}

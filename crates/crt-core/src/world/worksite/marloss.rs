//! Harvest of marloss flowers, shrubs and trees (BN `iexamine::flower_marloss`,
//! `shrub_marloss`, `tree_marloss`). What comes and what stays on the square
//! depends on `THRESH_MARLOSS` and `THRESH_MYCUS`.

use anyhow::Result;

use crate::{
    world::{
        ailments::Dose,
        gates,
        work::{Choice, Finish, Interruption, Job, Order, Plan, Target, Words, Work, Worker},
        World,
    },
    Cell, Point,
};

const DRINK: &str = "drink";
const TREE: &str = "tree_marloss";
const SHRUB: &str = "shrub_marloss";
const FLOWER: &str = "flower_marloss";
const SKILL: &str = "survival";

fn words(ko: &str, en: &str) -> Words {
    Words::new(ko, en)
}

/// The `examine_action`; furniture with one hides the terrain.
fn action(cell: Cell<'_>) -> &str {
    cell.furniture
        .and_then(|f| f.site.examine.as_deref())
        .or(cell.terrain.site.examine.as_deref())
        .unwrap_or("")
}

pub(in crate::world) const HARVEST: Job = Job {
    id: "marloss_harvest",
    wave: gates::SM_MARLOSS,
    name: ("마를로스 거두기", "Harvest the marloss"),
    interruption: Interruption::Ignore,
    choices: |world, worker, target| {
        let Some((_, plant)) = world.marloss_plant(worker, target) else {
            return Vec::new();
        };
        let mut choices = vec![Choice::default()];
        if plant == FLOWER && world.drinks_nectar() {
            choices.push(Choice {
                pick: DRINK.into(),
                label: Some(words("꿀 마시기", "drink")),
                ..Choice::default()
            });
        }
        choices
    },
    plan: |world, order| {
        world.marloss_order(order)?;
        Ok(Plan {
            // BN takes 30 seconds to drink and no time to pick.
            moves: if order.pick == DRINK { 3000 } else { 0 },
            note: (order.pick == DRINK)
                .then(|| words("맛이 아주 이상할 것 같습니다.", "It will taste very wrong.")),
        })
    },
    ready: |world, work| world.marloss_order(&work.order).map(drop),
    finish: |world, work| world.harvest_marloss(work),
    ..Job::PLAIN
};

impl World<'_> {
    fn marloss_plant(&self, worker: Worker, target: &Target) -> Option<(Point, &'static str)> {
        let (Worker::Survivor, &Target::Square(at)) = (worker, target) else {
            return None;
        };
        let near = self.player.x.abs_diff(at.x) <= 1 && self.player.y.abs_diff(at.y) <= 1;
        if !near || self.hp == 0 || !self.settlement_enabled() || self.npc_at(at).is_some() {
            return None;
        }
        let found = action(self.map.at(at)?);
        [FLOWER, SHRUB, TREE]
            .into_iter()
            .find(|plant| *plant == found)
            .map(|plant| (at, plant))
    }

    fn marloss_order(&self, order: &Order) -> Result<(Point, &'static str), Words> {
        if self.is_riding() {
            return Err(words(
                "탑승 중에는 할 수 없습니다.",
                "You cannot do that while mounted.",
            ));
        }
        self.marloss_plant(order.worker, &order.target)
            .filter(|&(_, plant)| order.pick != DRINK || plant == FLOWER && self.drinks_nectar())
            .ok_or_else(|| words("이제 할 수 없는 일입니다.", "This cannot be done now."))
    }

    /// BN `can_drink_nectar`.
    fn drinks_nectar(&self) -> bool {
        self.has_mutation("PROBOSCIS") || self.has_mutation("BEAK_HUM")
    }

    /// `count` units at the feet.
    fn marloss_yield(&mut self, id: &str, count: u32) -> Result<()> {
        let mut made = Vec::new();
        for _ in 0..count {
            self.make_product(id, 1, self.player, None, &mut made)?;
        }
        Ok(())
    }

    fn marloss_ground(&mut self, at: Point, terrain: &str) {
        let data = self.map.catalog();
        if let Some((mut cell, next)) = self.map.at(at).zip(data.terrain(terrain)) {
            cell.terrain = next;
            self.edit_site(at, cell);
        }
    }

    /// BN `pick_plant`.
    fn pick_marloss(&mut self, work: &mut Work, at: Point, item: &str, next: &str) -> Result<()> {
        let survival = u64::from(self.skill(SKILL));
        self.practice(SKILL, 6, 10);
        let base = 2 + work.rolls.below(4);
        let count = (base + work.rolls.below(survival / 2 + 1)).min(12);
        self.marloss_yield(item, count as u32)?;
        self.marloss_ground(at, next);
        Ok(())
    }

    fn harvest_marloss(&mut self, work: &mut Work) -> Result<Finish> {
        let Ok((at, plant)) = self.marloss_order(&work.order) else {
            return Ok(Finish::default());
        };
        let mycus = self.has_mutation("THRESH_MYCUS");
        let gateway = self.has_mutation("THRESH_MARLOSS");
        let mut said = Vec::new();
        match plant {
            FLOWER if work.order.pick == DRINK => {
                self.marloss_teleglow();
                said.push(words(
                    "이 꽃은 뭔가 잘못된 맛이 납니다...",
                    "This flower tastes very wrong…",
                ));
            }
            FLOWER => {
                if let Some(mut cell) = self.map.at(at) {
                    cell.furniture = None;
                    self.edit_site(at, cell);
                }
                // BN `spawn_item( pos, marloss_seed, 1, 3 )`: one stack of three.
                let mut made = Vec::new();
                self.make_product("marloss_seed", 3, self.player, None, &mut made)?;
                self.marloss_yield("withered", 1)?;
            }
            SHRUB if mycus => self.pick_marloss(work, at, "mycus_fruit", "t_shrub_fungal")?,
            SHRUB if gateway => {
                self.marloss_yield("mycus_fruit", 1)?;
                self.marloss_ground(at, "t_fungus");
                said.push(words(
                    "덤불이 과일을 내놓고는 이내 진균 더미로 무너져내립니다.",
                    "The shrub offers up a fruit, then crumbles into a fungal bed.",
                ));
            }
            SHRUB => self.pick_marloss(work, at, "marloss_berry", "t_shrub_fungal")?,
            _ if mycus => {
                self.pick_marloss(work, at, "mycus_fruit", "t_tree_fungal")?;
                if self.has_mutation("M_DEPENDENT") && work.rolls.below(3) == 0 {
                    self.marloss_ground(at, "t_marloss_tree");
                    said.push(words(
                        "추가 자양분을 확보할 수 있다.",
                        "Additional nourishment is available.",
                    ));
                }
            }
            _ if gateway => {
                self.marloss_yield("mycus_fruit", 1)?;
                self.marloss_ground(at, "t_tree_fungal");
                said.push(words(
                    "나무는 과실을 하나 맺었고, 진균에 덮여 쪼그라들었습니다.",
                    "The tree offers up a fruit, then shrivels into a fungal tree.",
                ));
            }
            _ => self.pick_marloss(work, at, "marloss_berry", "t_tree_fungal")?,
        }
        if said.is_empty() {
            said.push(words("발밑에 거두었습니다.", "Harvested at your feet."));
        }
        Ok(Finish { said, next: None })
    }

    fn marloss_teleglow(&mut self) {
        if self.ailments_enabled() {
            let _ = self.take_dose(Dose {
                id: "teleglow",
                part: None,
                seconds: 600,
                intensity: 0,
            });
        }
    }
}

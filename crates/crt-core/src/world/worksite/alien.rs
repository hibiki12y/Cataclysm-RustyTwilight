//! Living furniture: the nerve cluster of a Mi-Go building and the fungal
//! flower (BN `iexamine::migo_nerve_cluster`, `iexamine::fungus`).

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::world::{
    gates,
    lifecycle::{BirthCause, Newborn, Side},
    tactics::fungi::fungalize_spot,
    work::{Choice, Finish, Job, Plan, Target, Words, Work, Worker},
    Random, World,
};
use crate::{Cell, Point};

const MYRMIDON: &str = "mon_mi_go_myrmidon";
const CAGE: &str = "t_wall_resin_cage";
/// How far the nerves reach.
const REACH: u16 = 12;
/// BN gives the survivor three turns before the guard acts.
const DAZE: u32 = 300;
/// BN `FUNGUS_SPORE_CHANCE`.
const SPORE_CHANCE: u64 = 25;

/// The guard that a torn nerve cluster releases.
pub(in crate::world) static GUARD: BirthCause = BirthCause {
    name: "nerve_cluster",
    wave: gates::W_NERVE_CLUSTER,
    body_only: false,
    allows: |_, birth| birth.kind == MYRMIDON && birth.maker.is_none() && birth.side == Side::Wild,
    shape: |_, _| {},
};

fn only(world: &World<'_>, worker: Worker, target: &Target, action: &str) -> Vec<Choice> {
    site(world, worker, target, action)
        .map(|_| Choice::default())
        .into_iter()
        .collect()
}

fn site(world: &World<'_>, worker: Worker, target: &Target, action: &str) -> Option<Point> {
    let (Worker::Survivor, &Target::Square(at)) = (worker, target) else {
        return None;
    };
    let here = world.player;
    let near = here.x.abs_diff(at.x) <= 1 && here.y.abs_diff(at.y) <= 1;
    (near && world.examine_action(at) == Some(action)).then_some(at)
}

fn gone() -> Words {
    Words::new("이제 할 수 없는 일입니다.", "This cannot be done now.")
}

pub(super) const NERVES: Job = Job {
    id: "nerve_cluster",
    wave: gates::W_NERVE_CLUSTER,
    name: ("신경 다발 찢기", "Tear open the nerve cluster"),
    choices: |world, worker, target| only(world, worker, target, "migo_nerve_cluster"),
    plan: |world, order| match site(world, order.worker, &order.target, "migo_nerve_cluster") {
        Some(_) => Ok(Plan {
            moves: 200,
            ..Plan::default()
        }),
        None => Err(gone()),
    },
    finish: |world, work| world.tear_nerves(work),
    ..Job::PLAIN
};

pub(super) const SPORES: Job = Job {
    id: "fungal_flower",
    wave: gates::W_NERVE_CLUSTER,
    name: ("진균체 꽃 만지기", "Touch the fungal flower"),
    choices: |world, worker, target| only(world, worker, target, "fungus"),
    plan: |world, order| match site(world, order.worker, &order.target, "fungus") {
        Some(_) => Ok(Plan {
            moves: 50,
            ..Plan::default()
        }),
        None => Err(gone()),
    },
    finish: |world, work| world.crumble_flower(work),
    ..Job::PLAIN
};

/// What a torn or smashed nerve cluster set off.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Nerves {
    pub cages_open: bool,
    pub guard: bool,
}

impl Nerves {
    /// The sentences of BN `finish_migo_nerve_cage_removal`.
    pub fn words(self) -> Vec<Words> {
        let mut said = vec![
            if self.cages_open {
                Words::new(
                    "신경 다발이 저절로 무너지고, 근처의 우리가 열립니다!",
                    "The nerve cluster collapses in on itself, and the nearby cages open!",
                )
            } else {
                Words::new(
                    "신경 다발이 저절로 무너지지만, 눈에 띄는 변화는 없습니다.",
                    "The nerve cluster collapses in on itself, to no discernible effect.",
                )
            },
            Words::new(
                "이 세상의 것이 아닌 커다란 비명이 구조물을 타고 울려퍼집니다!",
                "You hear a loud alien shriek reverberating through the structure!",
            ),
        ];
        if self.guard {
            said.push(Words::new(
                "무언가가 으깨진 살점과 신경 더미를 헤치고 기어나옵니다!",
                "Something stirs and clambers out of the ruined mass of flesh and nerves!",
            ));
        }
        said
    }
}

impl World<'_> {
    fn squares_around(&self, at: Point, reach: u16) -> Vec<Point> {
        let span = |n: u16| n.saturating_sub(reach)..=n.saturating_add(reach);
        span(at.y)
            .flat_map(|y| span(at.x).map(move |x| Point { x, y }))
            .filter(|&p| self.map.at(p).is_some())
            .collect()
    }

    /// BN `migo_nerve_cage_removal`.
    /// Open the cages in reach, shriek and release the guard. A smashed
    /// cluster releases it hurt. The furniture itself is left to the caller.
    pub(in crate::world) fn wake_nerves(
        &mut self,
        at: Point,
        hurt: bool,
        rolls: &mut Random,
    ) -> Nerves {
        let data = self.map.catalog();
        let floor = data.terrain("t_floor_resin");
        let cages: Vec<(Point, Cell<'_>)> = self
            .squares_around(at, REACH)
            .into_iter()
            .filter_map(|p| {
                let cell = self.map.at(p).filter(|c| c.terrain.id == CAGE)?;
                Some((
                    p,
                    Cell {
                        terrain: floor?,
                        ..cell
                    },
                ))
            })
            .collect();
        let cages_open = !cages.is_empty();
        self.edit_sites(cages);
        self.noise(at, 120, self.elapsed_moves);
        let guard = self.release_guard(at, hurt, rolls);
        Nerves { cages_open, guard }
    }

    fn tear_nerves(&mut self, work: &mut Work) -> Result<Finish> {
        let order = &work.order;
        let Some(at) = site(self, order.worker, &order.target, "migo_nerve_cluster") else {
            return Ok(Finish::default());
        };
        let nerves = self.wake_nerves(at, false, &mut work.rolls);
        let mut said = vec![Words::new(
            "근육질 덩굴을 붙잡고 빠질 때까지 확 비틉니다!",
            "You grab hold of a sinewy tendril and wrench it loose!",
        )];
        said.extend(nerves.words());
        let data = self.map.catalog();
        if let Some((cell, scar)) = self.map.at(at).zip(data.furniture("f_alien_scar")) {
            self.edit_site(
                at,
                Cell {
                    furniture: Some(scar),
                    ..cell
                },
            );
        }
        Ok(Finish {
            said,
            ..Finish::default()
        })
    }

    /// BN `place_critter_around`: on the cluster if it can, else beside it.
    fn release_guard(&mut self, at: Point, hurt: bool, rolls: &mut Random) -> bool {
        let guard = self.map.catalog().monster_definition(MYRMIDON);
        if guard.is_none() || !self.lifecycle_enabled() {
            return false;
        }
        let mut free: Vec<Point> = self
            .squares_around(at, 1)
            .into_iter()
            .filter(|&p| self.free_square(p) && self.can_monster_stand(guard, p))
            .collect();
        if free.contains(&at) {
            free = vec![at];
        }
        if free.is_empty() {
            return false;
        }
        let position = free[rolls.below(free.len() as u64) as usize];
        let young = Newborn {
            kind: MYRMIDON,
            maker: None,
            side: Side::Wild,
            position,
        };
        let Ok(slot) = self.give_birth(&GUARD, young) else {
            return false;
        };
        if let Some(i) = self.monster_index(slot) {
            let actor = &mut self.zombies[i];
            actor.charge_moves(DAZE);
            if hurt {
                actor.hp = actor.max_hp() / 2;
            }
            actor.timers.script_owes = true;
        }
        true
    }

    /// BN `fungal_effects::create_spores`, and the flower is gone.
    fn crumble_flower(&mut self, work: &mut Work) -> Result<Finish> {
        let order = &work.order;
        let Some(at) = site(self, order.worker, &order.target, "fungus") else {
            return Ok(Finish::default());
        };
        for p in self.squares_around(at, 1) {
            fungalize_spot(self, p, SPORE_CHANCE, &mut work.rolls);
        }
        if let Some(cell) = self.map.at(at) {
            self.edit_site(
                at,
                Cell {
                    furniture: None,
                    ..cell
                },
            );
        }
        Ok(Finish {
            said: vec![Words::new(
                "진균체 꽃이 산산조각나 포자가 되어 흩날립니다!",
                "The fungal flower crumbles into spores!",
            )],
            ..Finish::default()
        })
    }
}

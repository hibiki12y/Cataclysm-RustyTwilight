//! The treatments of BN `iexamine::autodoc`: splints, wounds, radiation and
//! the blood test. The implants have their own window, see
//! [`crate::world::bionics`]. The patient has to lie on a connected couch.

use anyhow::{ensure, Result};

use super::{remedies::part_words, HOUR};
use crate::work::{Answer, Choice, Finish, Interruption, Job, Order, Plan, Target, Words, Worker};
use crate::world::{gates, World};
use crate::{BodyPart, Medicine, Point};

/// BN takes these from the patient for each treatment.
const MOVES: u32 = 500;
/// BN `disinfectant_intensity` times the `int_dur_factor` of the effect.
const DISINFECTED: u32 = 14 * 6 * HOUR;
/// BN heals and reports in the order of `get_all_body_parts`.
const LIMBS: [BodyPart; 4] = [
    BodyPart::ArmL,
    BodyPart::ArmR,
    BodyPart::LegL,
    BodyPart::LegR,
];

/// What the machine finds before it shows its menu.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AutodocStation {
    /// A couch stands beside it.
    pub couch: bool,
    /// The survivor lies on that couch.
    pub patient: bool,
    pub arm_splints: usize,
    pub leg_splints: usize,
}

fn beside(a: Point, b: Point) -> bool {
    a.x.abs_diff(b.x) <= 1 && a.y.abs_diff(b.y) <= 1
}

impl World<'_> {
    /// The operating station on this square.
    pub fn autodoc(&self, at: Point) -> Option<AutodocStation> {
        if self.examine_action(at) != Some("autodoc") {
            return None;
        }
        let couch = |p: Point| {
            self.map
                .at(p)
                .and_then(|cell| cell.furniture)
                .is_some_and(|f| f.flags.contains("AUTODOC_COUCH"))
        };
        let splints = |id: &str| {
            self.instances()
                .filter(|it| it.position == Some(at) && self.item_id(it.kind) == id)
                .count()
        };
        Some(AutodocStation {
            couch: crate::Direction::ALL
                .into_iter()
                .filter_map(|d| at.neighbor(d))
                .any(couch),
            patient: beside(at, self.player) && couch(self.player),
            arm_splints: splints("arm_splint"),
            leg_splints: splints("leg_splint"),
        })
    }

    /// The survivor lies on the couch of a working machine.
    pub fn autodoc_patient(&self) -> bool {
        crate::Direction::ALL
            .into_iter()
            .filter_map(|d| self.player.neighbor(d))
            .any(|p| self.autodoc(p).is_some_and(|s| s.patient))
    }

    fn broken_limbs(&self) -> Vec<BodyPart> {
        let health = self.injuries.as_ref();
        LIMBS
            .into_iter()
            .filter(|&limb| health.is_some_and(|h| h.part(limb).fractured))
            .collect()
    }

    /// Wear a splint from the square of the machine and mend the limb to half
    /// of its health. It stays broken until it has healed completely.
    fn set_limb(&mut self, at: Point, limb: BodyPart) -> Words {
        let arm = matches!(limb, BodyPart::ArmL | BodyPart::ArmR);
        let id = if arm { "arm_splint" } else { "leg_splint" };
        if !self.splinted(limb) {
            let splint = self
                .instances()
                .find(|it| it.position == Some(at) && self.item_id(it.kind) == id);
            let Some(splint) = splint else {
                return if arm {
                    Words::new(
                        "잔여 팔 부목 보유량 없음. 팔 골절 치료 불가. 종료 중.",
                        "Internal supply of arm splints exhausted.  Splinting broken arms impossible.  Exiting.",
                    )
                } else {
                    Words::new(
                        "잔여 다리 부목 보유량 없음. 다리 골절 치료 불가. 종료 중.",
                        "Internal supply of leg splints exhausted.  Splinting broken legs impossible.  Exiting.",
                    )
                };
            };
            self.collect(splint);
            self.items.worn = self.items.worn.splinted_with(splint.id, limb);
        }
        let health = self.injuries.as_mut().expect("a broken limb");
        let part = &mut health.parts[limb.main_index()];
        part.hp = part.hp.max(part.max_hp / 2);
        self.sync_injuries();
        let (ko, en) = part_words(limb);
        Words::new(
            format!("기계가 재빠르게 당신의 부러진 {ko}에 부목을 댑니다."),
            format!("The machine rapidly sets and splints your broken {en}."),
        )
    }

    fn treat_wounds(&mut self) -> Vec<Words> {
        let mut said = Vec::new();
        let infected = self
            .injuries
            .as_ref()
            .is_some_and(|h| h.parts.iter().any(|p| p.infected));
        let disease = self.needs.as_mut().filter(|n| n.disease.is_some());
        if let Some(needs) = disease.filter(|_| infected) {
            let d = needs.disease.unwrap_or_default();
            if d.weak_antibiotic_seconds + d.antibiotic_seconds + d.strong_antibiotic_seconds > 0 {
                said.push(Words::new(
                    "오토닥이 당신의 박테리아 감염을 감지했지만, 항생제가 이미 투여된 것을 확인하여 추가 투여를 중단합니다.",
                    "The autodoc detected a bacterial infection in your body, but as it also detected you've already taken antibiotics, it decided not to apply another dose right now.",
                ));
            } else {
                needs.take_medicine(Medicine::StrongAntibiotic);
                self.feel_pain(3);
                said.push(Words::new(
                    "오토닥이 당신의 박테리아 감염을 감지하여 항생제를 투여했습니다.",
                    "The autodoc detected a bacterial infection in your body and injected antibiotics to treat it.",
                ));
            }
        }
        let health = self.injuries.as_mut().expect("a wounded patient");
        for part in BodyPart::MAIN {
            let state = &mut health.parts[part.main_index()];
            let (ko, en) = part_words(part);
            if state.bleeding > 0 {
                state.bleeding = 0;
                state.bleed_seconds = 0;
                said.push(Words::new(
                    format!("오토닥이 당신의 {ko}의 출혈을 감지하여 지혈제를 사용했습니다."),
                    format!("The autodoc detected a bleeding on your {en} and applied a hemostatic drug to stop it."),
                ));
            }
            if state.bitten {
                state.clear_wound();
                state.disinfected_seconds = DISINFECTED;
                state.damage_disinfected = state.max_hp - state.hp;
                said.push(Words::new(
                    format!("오토닥이 당신의 {ko}의 상처를 감지하여 소독약을 사용했습니다."),
                    format!("The autodoc detected an open wound on your {en} and applied a disinfectant to clean it."),
                ));
            }
        }
        self.sync_injuries();
        said
    }

    fn treat_radiation(&mut self) -> Vec<Words> {
        let dose = self.current_radiation();
        let mut said = vec![Words::new(
            format!("오토닥이 당신에게 누적된 방사능은 {dose}mSv라고 알립니다."),
            format!("The autodoc scanned you and detected a radiation level of {dose} mSv."),
        )];
        if dose > 0 {
            if self.native_modifier_active("pblue") {
                said.push(Words::new(
                    "오토닥이 당신의 혈류에서 항방사선제를 감지하여, 추가 투여를 중단합니다.",
                    "The autodoc detected an anti-radiation drug in your bloodstream, so it decided not to administer another dose right now.",
                ));
            } else {
                self.feel_pain(3);
                self.dose_effect("pblue", HOUR, None);
                said.push(Words::new(
                    "오토닥이 방사능 중독을 치료하기 위해 항방사선제를 투여했습니다.",
                    "The autodoc administered an anti-radiation drug to treat radiation poisoning.",
                ));
            }
        }
        let leak = self.item_radiation();
        if leak > 0 {
            said.push(Words::new(
                format!("경고! 오토닥이 환자의 소지품에서 {leak}mSv의 방사선 누출을 감지했습니다. 긴급 오염 제거 절차를 강력히 권장합니다."),
                format!("Warning!  Autodoc detected a radiation leak of {leak} mSv from items in patient's possession.  Urgent decontamination procedures highly recommended."),
            ));
        }
        said
    }
}

fn station(world: &World<'_>, worker: Worker, target: &Target) -> Option<(Point, AutodocStation)> {
    match *target {
        Target::Square(at) if worker == Worker::Survivor && world.injuries.is_some() => {
            let station = world.autodoc(at).filter(|s| s.patient)?;
            Some((at, station))
        }
        _ => None,
    }
}

fn lying(world: &World<'_>, order: &Order) -> Result<(Point, AutodocStation), Words> {
    station(world, order.worker, &order.target).ok_or_else(|| {
        Words::new(
            "연결된 쇼파에 환자 찾을 수 없음. 수술 불가. 종료 중.",
            "No patient found located on the connected couches.  Operation impossible.  Exiting.",
        )
    })
}

fn done(said: Vec<Words>) -> Result<Finish> {
    Ok(Finish { said, next: None })
}

fn moves(moves: u32) -> Result<Plan, Words> {
    Ok(Plan { moves, note: None })
}

/// What the four jobs share.
const TREATMENT: Job = Job {
    wave: gates::SM_TREATMENT,
    interruption: Interruption::Ignore,
    choices: |world, worker, target| match station(world, worker, target) {
        Some(_) => vec![Choice::default()],
        None => Vec::new(),
    },
    plan: |world, order| {
        lying(world, order)?;
        moves(MOVES)
    },
    check: |_, work| {
        ensure!(
            work.notes.is_null()
                && work.order.pick.is_empty()
                && work.order.answer == Answer::None
                && matches!(work.order.target, Target::Square(_)),
            "impossible record of {}",
            work.job
        );
        Ok(())
    },
    ..Job::PLAIN
};

pub(in crate::world) const SPLINT: Job = Job {
    id: "autodoc_splint",
    name: ("골절된 부위에 부목 대기", "Splint broken limbs"),
    plan: |world, order| {
        let (_, station) = lying(world, order)?;
        if station.arm_splints + station.leg_splints == 0 {
            return Err(Words::new(
                "잔여 부목 보유량 없음. 수술 불가. 종료 중.",
                "Internal supply of splints exhausted.  Operation impossible.  Exiting.",
            ));
        }
        match world.broken_limbs().len() as u32 {
            0 => Err(Words::new(
                "부목이 필요한 사지가 없습니다.",
                "You have no limbs that require splinting.",
            )),
            n => moves(MOVES * n),
        }
    },
    finish: |world, work| {
        let (at, _) = lying(world, &work.order)?;
        let limbs = world.broken_limbs();
        done(limbs.into_iter().map(|l| world.set_limb(at, l)).collect())
    },
    ..TREATMENT
};

pub(in crate::world) const WOUNDS: Job = Job {
    id: "autodoc_wounds",
    name: ("상처 치료", "Treat wounds"),
    plan: |world, order| {
        lying(world, order)?;
        let health = world.injuries.as_ref();
        let wounded = |h: &super::Injuries| {
            h.parts
                .iter()
                .any(|p| p.bleeding > 0 || p.bitten || p.infected)
        };
        if !health.is_some_and(wounded) {
            return Err(Words::new(
                "치료가 필요한 부상이 없습니다.",
                "You don't have any wounds that need treatment.",
            ));
        }
        moves(MOVES)
    },
    finish: |world, work| {
        lying(world, &work.order)?;
        done(world.treat_wounds())
    },
    ..TREATMENT
};

pub(in crate::world) const RADIATION: Job = Job {
    id: "autodoc_radiation",
    name: ("방사능 피폭량 측정", "Check radiation level"),
    finish: |world, work| {
        lying(world, &work.order)?;
        done(world.treat_radiation())
    },
    ..TREATMENT
};

/// The client shows the result, as for the implant that tests blood.
pub(in crate::world) const BLOOD: Job = Job {
    id: "autodoc_blood",
    name: ("혈액 분석 수행", "Conduct blood analysis"),
    finish: |world, work| {
        lying(world, &work.order)?;
        done(vec![Words::new(
            "오토닥이 당신의 혈액을 검사합니다.",
            "The autodoc analyzed your blood.",
        )])
    },
    ..TREATMENT
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout, Calendar, MapSpec, Survivor, Wave};
    use serde_json::json;

    const HERE: Point = Point { x: 0, y: 0 };
    const MACHINE: Point = Point { x: 1, y: 0 };

    fn clinic() -> World<'static> {
        let data = checkout::data();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": ["CA"], "fill_ter": "t_floor",
            "furniture": {"C": "f_autodoc_couch", "A": "f_autodoc"},
        }))
        .unwrap();
        let mut world = World::new(spec.build(data).unwrap(), HERE).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.set_survivor(Survivor::new(data)).unwrap();
        world.enable_injuries().unwrap();
        let calendar = Calendar::new(0, 12, 14).unwrap();
        world.enable_senses(calendar).unwrap();
        world.enable_settlement(calendar).unwrap();
        world
    }

    fn treat(world: &mut World<'_>, job: &str) -> Result<(Vec<String>, u64), String> {
        let offer = world
            .examine_offers(MACHINE)
            .into_iter()
            .find(|o| o.job.id == job)
            .expect("an offer");
        if let Err(reason) = offer.plan {
            return Err(reason.en.to_string());
        }
        let before = world.elapsed_moves;
        let report = world.start_work(job, offer.order, u32::MAX).unwrap();
        let said = report.said.iter().map(|w| w.en.to_string()).collect();
        Ok((said, world.elapsed_moves - before))
    }

    /// What: the machine splints each broken limb from its own supply and
    /// closes wounds. Why: BN `iexamine::autodoc`; CRT had no such work. How:
    /// break an arm and a leg, let the patient bleed, and leave one arm splint
    /// in the machine.
    #[test]
    fn the_machine_splints_from_its_supply_and_treats_wounds() {
        let mut world = clinic();
        assert!(world.autodoc_patient());
        let refused = treat(&mut world, "autodoc_splint").unwrap_err();
        assert!(refused.starts_with("Internal supply of splints exhausted."));
        let splint = world.map.catalog().item_kind("arm_splint").unwrap();
        world.place_item(MACHINE, splint, 1).unwrap();
        let refused = treat(&mut world, "autodoc_splint").unwrap_err();
        assert_eq!(refused, "You have no limbs that require splinting.");

        for limb in [BodyPart::ArmL, BodyPart::LegR] {
            let part = &mut world.injuries.as_mut().unwrap().parts[limb.main_index()];
            part.hp = 0;
            part.fractured = true;
        }
        world.sync_injuries();
        let (said, spent) = treat(&mut world, "autodoc_splint").unwrap();
        assert_eq!(said.len(), 2);
        assert!(said[0].starts_with("The machine rapidly sets and splints your broken"));
        assert!(said[1].starts_with("Internal supply of leg splints exhausted."));
        assert!(spent >= u64::from(world.elapsed_cost(1000)));
        assert!(world.splinted(BodyPart::ArmL) && !world.splinted(BodyPart::LegR));
        assert_eq!(world.autodoc(MACHINE).unwrap().arm_splints, 0);
        let health = world.injuries.as_ref().unwrap();
        let arm = health.part(BodyPart::ArmL);
        assert!(arm.hp >= arm.max_hp / 2);
        assert_eq!(health.part(BodyPart::LegR).hp, 0);

        let leg = &mut world.injuries.as_mut().unwrap().parts[BodyPart::LegL.main_index()];
        leg.bleeding = 3;
        leg.bleed_seconds = 100;
        let (said, _) = treat(&mut world, "autodoc_wounds").unwrap();
        assert!(said[0].starts_with("The autodoc detected a bleeding on your"));
        assert_eq!(
            world
                .injuries
                .as_ref()
                .unwrap()
                .part(BodyPart::LegL)
                .bleeding,
            0
        );
        assert!(treat(&mut world, "autodoc_wounds").is_err());
    }

    /// What: the radiation scan names the dose and gives one shot. Why: BN
    /// adds `pblue` once and refuses a second dose. How: scan twice.
    #[test]
    fn the_scan_gives_one_dose_against_radiation() {
        let mut world = clinic();
        let calendar = Calendar::new(0, 12, 14).unwrap();
        world.enable_environment(calendar, 1).unwrap();
        world.enable_radiation(0).unwrap();
        world.enable_needs().unwrap();
        world.enable_disease_progression().unwrap();
        world.enable_parasites().unwrap();
        assert!(world.ailments_enabled());
        let (said, _) = treat(&mut world, "autodoc_radiation").unwrap();
        assert_eq!(
            said,
            ["The autodoc scanned you and detected a radiation level of 0 mSv."]
        );
        world.expose_to_radiation(50);
        let (said, _) = treat(&mut world, "autodoc_radiation").unwrap();
        assert!(said[1].starts_with("The autodoc administered an anti-radiation drug"));
        assert!(world.native_modifier_active("pblue"));
        let (said, _) = treat(&mut world, "autodoc_radiation").unwrap();
        assert!(said[1].starts_with("The autodoc detected an anti-radiation drug"));
    }
}

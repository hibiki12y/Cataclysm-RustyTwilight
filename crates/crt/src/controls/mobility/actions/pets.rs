//! Care, gear, work and orders of animals. The movement menu has the same
//! actions behind its keys, and both ask the same functions of `World`.
use anyhow::{ensure, Context, Result};
use crt_core::{
    AnimalProduct, AnimalWorkReport, Direction, LeashAction, MilkUse, PetArmorAction, PetBagAction,
    World,
};

use super::{done, AnimalAction, Entry, Site, Step, Target};
use crate::{
    controls::{panels::Deed, Session},
    view::marks::Tone,
};

/// Bytes of 20 columns, in the widest letters of a name.
const NAME_LIMIT: usize = 80;

pub(crate) const PUSH: AnimalAction = AnimalAction {
    id: 1,
    entries: |site| {
        if !site.world().can_push_pet(site.dir) {
            return vec![];
        }
        let detail = site.tr(
            "뒤의 칸이 막혀 있으면 움직이지 않습니다. 30 행동력.",
            "It stays if the square behind it is blocked. 30 moves.",
        );
        vec![Entry::new(0, site.tr("밀어내기", "Push away"), detail)]
    },
    run: |game, target| {
        let moved = game.mission.world.push_pet(target.dir)?;
        let tone = if moved { Tone::Good } else { Tone::Warn };
        Ok(done(game, tone, |_, lang| {
            if moved {
                lang.text("한 칸 밀어냈습니다.", "Pushed one tile away.")
            } else {
                lang.text(
                    "밀었지만 움직이지 않았습니다.",
                    "Pushed, but it stayed in place.",
                )
            }
            .into()
        }))
    },
    answer: None,
};

/// Which of the three leash actions a command belongs to, and its row there.
/// A command and its opposite are different rows: a double click must not
/// undo what it has just done.
fn leash_row(action: LeashAction) -> (u8, u64) {
    match action {
        LeashAction::Lead => (LEAD.id, 1),
        LeashAction::StopLeading => (LEAD.id, 2),
        LeashAction::Attach(id) => (LEASH.id, id),
        LeashAction::Remove => (LEASH.id, 0),
        LeashAction::Tie => (TIE.id, 1),
        LeashAction::Untie => (TIE.id, 2),
    }
}

fn leash_entries(site: &Site, id: u8) -> Vec<Entry> {
    let actions = site.world().leash_actions(site.dir).into_iter();
    actions
        .filter(|&action| leash_row(action).0 == id)
        .map(|action| {
            let mut label = site.language.leash_words(action).0.to_owned();
            if let LeashAction::Attach(rope) = action {
                label = format!("{label}: {}", site.item(rope));
            }
            Entry::new(leash_row(action).1, label, site.moves(0))
        })
        .collect()
}

fn leash(game: &mut Session, target: Target, id: u8) -> Result<Step> {
    let world = &mut game.mission.world;
    let action = world
        .leash_actions(target.dir)
        .into_iter()
        .find(|&action| leash_row(action) == (id, target.arg))
        .context("this leash command is not possible now")?;
    world.interact_pet_leash(target.dir, action)?;
    Ok(done(game, Tone::Good, |_, lang| {
        lang.leash_words(action).1.into()
    }))
}

pub(crate) const LEAD: AnimalAction = AnimalAction {
    id: 2,
    entries: |site| leash_entries(site, LEAD.id),
    run: |game, target| leash(game, target, LEAD.id),
    answer: None,
};

pub(crate) const RENAME: AnimalAction = AnimalAction {
    id: 3,
    entries: |site| {
        if !site.world().can_rename_pet(site.dir) {
            return vec![];
        }
        let detail = site.tr("최대 20칸. ", "At most 20 columns. ");
        let detail = format!("{detail}{}", site.moves(0));
        vec![Entry::new(0, site.tr("이름 바꾸기", "Rename"), detail)]
    },
    run: |game, target| {
        let world = &game.mission.world;
        let at = world.player().neighbor(target.dir);
        let pet = world.monsters().iter().find(|m| Some(m.position) == at);
        let name = pet.and_then(|pet| world.pet_display_name(pet));
        Ok(Step::Text {
            field: "name",
            label: ("새 이름", "New name"),
            text: name
                .filter(|name| name.len() <= NAME_LIMIT)
                .unwrap_or_default()
                .into(),
            limit: NAME_LIMIT,
        })
    },
    answer: Some(|game, target, deed| {
        let name = text_of(deed, "name")?;
        // As in BN, an empty name keeps the old one.
        if name.trim().is_empty() {
            return Ok(Step::Free);
        }
        ensure!(
            World::valid_pet_name_input(name),
            "the name is wider than 20 columns"
        );
        game.mission.world.rename_pet(target.dir, name)?;
        Ok(done(game, Tone::Good, |_, lang| {
            format!("{}{name}", lang.text("새 이름: ", "New name: "))
        }))
    }),
};

/// The text for one field. A record in a replay can name any other.
pub(super) fn text_of<'d>(deed: &'d Deed, wanted: &str) -> Result<&'d str> {
    match deed {
        Deed::Text { field, text } if field == wanted => Ok(text),
        _ => anyhow::bail!("this action asks for a text"),
    }
}

/// BN lists some actions without the needed item. They need the full menu of
/// a friendly animal, and a mech has no place for its gear.
fn lacks_gear(site: &Site) -> bool {
    site.world().can_rename_pet(site.dir) && !site.creature.has_monster_flag("RIDEABLE_MECH")
}

fn bag_row(action: PetBagAction) -> Option<u64> {
    match action {
        PetBagAction::Attach(id) => Some(id),
        PetBagAction::Remove => Some(0),
        PetBagAction::Dump => Some(u64::MAX),
        // The A key of the movement menu shows the contents beside them.
        PetBagAction::Store(_) | PetBagAction::Take(_) => None,
    }
}

pub(crate) const BAG: AnimalAction = AnimalAction {
    id: 4,
    entries: |site| {
        let world = site.world();
        let Some(bag) = world.pet_bag(site.creature) else {
            return vec![];
        };
        let actions = world.pet_bag_actions(site.dir);
        let mut rows: Vec<_> = actions
            .into_iter()
            .filter_map(|action| {
                let label = match action {
                    PetBagAction::Attach(id) => {
                        format!("{}: {}", site.tr("가방 달기", "Attach bag"), site.item(id))
                    }
                    PetBagAction::Remove => site.tr("가방 벗기기", "Remove bag").into(),
                    _ => site.tr("가방 비우기", "Empty the bag").into(),
                };
                let place = match action {
                    PetBagAction::Attach(_) => "",
                    _ => site.tr("발밑에 놓습니다. ", "To your feet. "),
                };
                let cost = world.pet_bag_cost(site.dir, action)?;
                let detail = format!("{place}{}", site.moves(cost));
                Some(Entry::new(bag_row(action)?, label, detail))
            })
            .collect();
        if rows.is_empty() && !bag.equipped && lacks_gear(site) {
            rows.push(Entry::blocked(
                site.tr("가방 달기", "Attach bag"),
                site.tr("맞는 가방이 없습니다.", "You have no suitable bag."),
            ));
        }
        rows
    },
    run: |game, Target { dir, arg }| {
        let world = &mut game.mission.world;
        let action = world
            .pet_bag_actions(dir)
            .into_iter()
            .find(|&action| bag_row(action) == Some(arg))
            .context("this bag command is not possible now")?;
        world.interact_pet_bag(dir, action)?;
        Ok(done(game, Tone::Good, |_, lang| {
            lang.bag_report(action).into()
        }))
    },
    answer: None,
};

fn armor_row(action: PetArmorAction) -> u64 {
    match action {
        PetArmorAction::Equip(id) => id,
        PetArmorAction::Remove => 0,
    }
}

pub(crate) const ARMOR: AnimalAction = AnimalAction {
    id: 5,
    entries: |site| {
        let world = site.world();
        let Some(armor) = world.pet_armor(site.creature) else {
            return vec![];
        };
        let actions = world.pet_armor_actions(site.dir);
        let mut rows: Vec<_> = actions
            .into_iter()
            .map(|action| {
                let (label, place) = match action {
                    PetArmorAction::Equip(id) => (
                        format!(
                            "{}: {}",
                            site.tr("방어구 입히기", "Equip armor"),
                            site.item(id)
                        ),
                        "",
                    ),
                    PetArmorAction::Remove => (
                        site.tr("방어구 벗기기", "Remove armor").into(),
                        site.tr("동물 발밑에 놓습니다. ", "To the pet's feet. "),
                    ),
                };
                let detail = format!("{place}{}", site.moves(200));
                Entry::new(armor_row(action), label, detail)
            })
            .collect();
        if rows.is_empty() && !armor.equipped && lacks_gear(site) {
            rows.push(Entry::blocked(
                site.tr("방어구 입히기", "Equip armor"),
                site.tr("맞는 방어구가 없습니다.", "You have no suitable armor."),
            ));
        }
        rows
    },
    run: |game, Target { dir, arg }| {
        let world = &mut game.mission.world;
        let action = world
            .pet_armor_actions(dir)
            .into_iter()
            .find(|&action| armor_row(action) == arg)
            .context("this armor command is not possible now")?;
        world.interact_pet_armor(dir, action)?;
        Ok(done(game, Tone::Good, |_, lang| {
            lang.armor_report(action).into()
        }))
    },
    answer: None,
};

pub(crate) const PLAY: AnimalAction = AnimalAction {
    id: 6,
    entries: |site| {
        let Some(play) = site.world().pet_play_preview(site.dir) else {
            return vec![];
        };
        let detail = format!(
            "{} {}–{} s. {} +{}.",
            site.tr("예상 시간", "Estimated time"),
            play.min_elapsed_moves.div_ceil(100),
            play.max_elapsed_moves.div_ceil(100),
            site.tr("현재 놀이 사기", "Current play morale"),
            play.morale_bonus
        );
        let label = site.language.play_words(play.remaining_moves.is_some());
        vec![Entry::new(0, label, detail)]
    },
    run: |game, target| {
        let report = game.mission.world.play_with_pet(target.dir)?;
        let tone = if report.finished {
            Tone::Good
        } else {
            Tone::Warn
        };
        Ok(done(game, tone, |_, lang| lang.play_report(report)))
    },
    answer: None,
};

pub(crate) const TRAIN: AnimalAction = AnimalAction {
    id: 7,
    entries: |site| {
        let Some(info) = site.world().pet_training_preview(site.dir) else {
            return vec![];
        };
        let label = format!(
            "{} {}/{}",
            site.language.training_words(info.remaining_moves.is_some()),
            info.level,
            info.max_level
        );
        if info.can_train {
            let detail = format!(
                "{} {} s. {}",
                site.tr("예상 시간", "Estimated time"),
                info.elapsed_moves.div_ceil(100),
                site.tr(
                    "실패해도 포만이 사라집니다.",
                    "It uses the meal even on failure."
                )
            );
            return vec![Entry::new(0, label, detail)];
        }
        let reason = if info.level >= info.max_level {
            site.tr("최고 단계에 도달했습니다.", "Maximum level reached.")
                .to_owned()
        } else if info.skill_level < info.min_skill {
            format!(
                "{} {}/{}",
                site.language.skill(&info.skill),
                info.skill_level,
                info.min_skill
            )
        } else if !info.well_fed {
            site.tr("먼저 먹이를 주세요.", "Feed your pet first.")
                .into()
        } else {
            site.tr(
                "이 동물은 훈련할 수 없습니다.",
                "This pet cannot be trained.",
            )
            .into()
        };
        vec![Entry::blocked(label, reason)]
    },
    run: |game, target| {
        let report = game.mission.world.train_pet(target.dir)?;
        let tone = match (report.finished, report.success) {
            (false, _) => Tone::Warn,
            (true, true) => Tone::Good,
            (true, false) => Tone::Danger,
        };
        Ok(done(game, tone, |_, lang| lang.training_report(report)))
    },
    answer: None,
};

pub(crate) const LEASH: AnimalAction = AnimalAction {
    id: 8,
    entries: |site| {
        let mut rows = leash_entries(site, LEASH.id);
        let state = site.world().pet_leash(site.creature);
        let bare = state.is_some_and(|state| !state.leashed && !state.tied);
        if rows.is_empty() && bare && lacks_gear(site) {
            rows.push(Entry::blocked(
                site.tr("목줄 달기", "Attach leash"),
                site.tr("목줄로 쓸 줄이 없습니다.", "No suitable rope."),
            ));
        }
        rows
    },
    run: |game, target| leash(game, target, LEASH.id),
    answer: None,
};

pub(crate) const TIE: AnimalAction = AnimalAction {
    id: 9,
    entries: |site| leash_entries(site, TIE.id),
    run: |game, target| leash(game, target, TIE.id),
    answer: None,
};

/// Item ids start at one.
const DRINK: u64 = 0;

pub(crate) const MILK: AnimalAction = AnimalAction {
    id: 10,
    entries: |site| {
        let Some(stock) = site.world().livestock(site.dir) else {
            return vec![];
        };
        let Some(milk) = &stock.milk else {
            return vec![];
        };
        let label = site.tr("착유", "Milk");
        if stock.charges == 0 {
            let reason = site.tr("젖이 없습니다.", "The udder is empty.");
            return vec![Entry::blocked(label, reason)];
        }
        let milk = site.kind(milk);
        let mut rows: Vec<_> = stock
            .vessels
            .iter()
            .map(|vessel| {
                let detail = format!(
                    "{milk} {}/{}. {}",
                    vessel.room.min(stock.charges),
                    stock.charges,
                    site.moves(stock.milk_moves)
                );
                Entry::new(
                    vessel.id,
                    format!("{label} → {}", site.item(vessel.id)),
                    detail,
                )
            })
            .collect();
        if stock.can_drink {
            let detail = format!(
                "{milk} 1/{}. {}",
                stock.charges,
                site.moves(stock.milk_moves)
            );
            let label = site.tr("짜서 바로 마시기", "Milk and drink now");
            rows.push(Entry::new(DRINK, label, detail));
        }
        if rows.is_empty() {
            let reason = site.tr("사용 가능한 용기가 없습니다.", "No suitable container.");
            rows.push(Entry::blocked(label, reason));
        }
        rows
    },
    run: |game, Target { dir, arg }| {
        let world = &mut game.mission.world;
        let report = if arg == DRINK {
            world.start_animal_work(dir, AnimalProduct::Milk, None)?;
            world.finish_milking(MilkUse::Drink)?
        } else {
            world.start_animal_work(dir, AnimalProduct::Milk, Some(arg))?;
            world.continue_animal_work(u32::MAX)?
        };
        Ok(worked(game, report))
    },
    answer: None,
};

/// An interruption ends the work without a payout, as in BN.
fn worked(game: &mut Session, report: AnimalWorkReport) -> Step {
    let tone = if report.interrupted {
        Tone::Danger
    } else {
        Tone::Good
    };
    done(game, tone, |_, lang| lang.animal_work_report(report))
}

pub(crate) const SHEAR: AnimalAction = AnimalAction {
    id: 11,
    entries: |site| {
        let stock = site.world().livestock(site.dir);
        let Some(stock) = stock.filter(|stock| stock.shearable) else {
            return vec![];
        };
        let label = site.tr("털 깎기", "Shear");
        match (stock.shear_moves, stock.shears) {
            (Some(moves), Some(tool)) => {
                let detail = format!("{}. {}", site.item(tool), site.moves(moves));
                vec![Entry::new(0, label, detail)]
            }
            (_, tool) => {
                let reason = site.language.shear_refusal(&stock, tool.is_some());
                vec![Entry::blocked(label, reason)]
            }
        }
    },
    run: |game, target| {
        let world = &mut game.mission.world;
        world.start_animal_work(target.dir, AnimalProduct::Wool, None)?;
        let report = world.continue_animal_work(u32::MAX)?;
        Ok(worked(game, report))
    },
    answer: None,
};

pub(crate) const SADDLE: AnimalAction = AnimalAction {
    id: 12,
    entries: |site| {
        let world = site.world();
        let care = world.animal_care(site.creature).filter(|care| care.tame);
        // BN's menu is for the ground. A rider has only the way down.
        let Some(care) = care.filter(|_| !world.is_riding()) else {
            return vec![];
        };
        if site.creature.saddled() {
            let label = site.tr("안장 벗기기", "Remove tack");
            return vec![if care.removable {
                Entry::new(0, label, site.moves(0))
            } else {
                let reason = site.tr("안장 실물이 없습니다.", "There is no physical tack.");
                Entry::blocked(label, reason)
            }];
        }
        let Some(tack) = care.tack_id else {
            return vec![];
        };
        let label = format!(
            "{}: {}",
            site.tr("안장 얹기", "Put on tack"),
            site.item(tack)
        );
        vec![if world.skill("survival") >= 1 {
            Entry::new(tack, label, site.moves(0))
        } else {
            Entry::blocked(label, site.tr("생존 1 필요", "Survival 1 needed"))
        }]
    },
    run: |game, target| {
        let on = target.arg != 0;
        game.mission.world.toggle_animal_tack(target.dir)?;
        Ok(done(game, Tone::Good, |_, lang| {
            if on {
                lang.text("안장을 얹었습니다.", "Tack put on.")
            } else {
                lang.text("안장을 벗겼습니다.", "Tack removed.")
            }
            .into()
        }))
    },
    answer: None,
};

/// BN's reasons, in its order. The last one covers a stunned animal, a
/// survivor in water and the like.
fn no_ride(site: &Site) -> String {
    let world = site.world();
    let survival = world.skill("survival");
    if let Some(mech) = world.mech_status(site.creature) {
        return if mech.weapon.is_some() && world.weapon_instance().is_some() {
            site.tr("손에 든 무기를 먼저 치우세요.", "Stow your weapon first.")
        } else if mech.charges.unwrap_or(0) == 0 {
            site.tr("충전된 배터리가 없습니다.", "It has no charged battery.")
        } else {
            site.tr("지금은 탈 수 없습니다.", "You cannot board it now.")
        }
        .into();
    }
    match world.animal_care(site.creature) {
        Some(care) if care.too_small => {
            site.tr("너무 작아 탈 수 없습니다.", "It is too small to carry you.")
        }
        Some(care) if care.weight_mg > care.capacity_mg.saturating_mul(4) => site.tr(
            "짐과 몸이 너무 무겁습니다.",
            "You and your load are too heavy.",
        ),
        _ if survival < 1 => site.tr("생존 1 필요", "Survival 1 needed"),
        _ if survival < 4 && !site.creature.saddled() => site.tr(
            "안장이 없으면 생존 4 필요",
            "Survival 4 needed without a saddle",
        ),
        _ => site.tr("지금은 탈 수 없습니다.", "You cannot mount it now."),
    }
    .into()
}

pub(crate) const MOUNT: AnimalAction = AnimalAction {
    id: 13,
    entries: |site| {
        let world = site.world();
        let mech = world.mech_status(site.creature).is_some();
        if world.is_riding() || !(mech || site.creature.is_animal_mount()) {
            return vec![];
        }
        let tied = world
            .pet_leash(site.creature)
            .is_some_and(|leash| leash.tied);
        let label = match (mech, tied) {
            (true, _) => site.tr("조종석에 타기", "Climb in and take control"),
            (false, true) => site.tr("풀고 타기", "Untie and mount"),
            (false, false) => site.tr("타기", "Mount"),
        };
        vec![if world.can_mount(site.dir) {
            Entry::new(0, label, site.moves(100))
        } else {
            Entry::blocked(label, no_ride(site))
        }]
    },
    run: |game, target| {
        game.mission.world.mount_animal(target.dir)?;
        let mech = game.mission.world.piloting_mech();
        Ok(done(game, Tone::Good, |_, lang| {
            if mech {
                lang.text("기체를 조종합니다.", "You take control of the mech.")
            } else {
                lang.text("동물에 올라탔습니다.", "You mount the animal.")
            }
            .into()
        }))
    },
    answer: None,
};

/// The order that the animal would get, which is also the row.
fn next_order(world: &World, dir: Direction) -> Option<u64> {
    let at = world.player().neighbor(dir)?;
    let pet = world.monsters().iter().find(|m| m.position == at)?;
    world
        .can_order_pet(dir)
        .then(|| if pet.is_docile() { 2 } else { 1 })
}

pub(crate) const ORDERS: AnimalAction = AnimalAction {
    id: 14,
    entries: |site| {
        let Some(order) = next_order(site.world(), site.dir) else {
            return vec![];
        };
        let label = if order == 1 {
            site.tr("전투 중단하고 따라오기", "Ignore enemies and follow")
        } else {
            site.tr("전투 재개", "Engage enemies")
        };
        vec![Entry::new(order, label, site.moves(0))]
    },
    run: |game, target| {
        let docile = game.mission.world.toggle_pet_orders(target.dir)?;
        Ok(done(game, Tone::Good, |_, lang| {
            if docile {
                lang.text("전투 중단을 명령했습니다.", "Ordered to ignore enemies.")
            } else {
                lang.text("전투 재개를 명령했습니다.", "Ordered to engage enemies.")
            }
            .into()
        }))
    },
    answer: None,
};

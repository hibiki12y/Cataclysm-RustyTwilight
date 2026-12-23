//! Cards, friendship, batteries and ammunition of robots, and turning one
//! off. The `-` key of the movement menu has the same actions.
use anyhow::{ensure, Context, Result};
use crt_core::{MechAction, RobotReload};

use super::{done, name_arg, pets::text_of, AnimalAction, Entry, Site, Step, Target};
use crate::{controls::Session, view::marks::Tone};

pub(crate) const CARD: AnimalAction = AnimalAction {
    id: 15,
    entries: |site| {
        let Some(card) = site.world().robot_card(site.dir) else {
            return vec![];
        };
        let name = site.language.security_card(card.card);
        let label = format!("{}: {name}", site.tr("카드 긁기", "Swipe card"));
        vec![match card.item {
            Some(id) => {
                let detail = site.tr("카드 한 장을 소모합니다. ", "The card is used up. ");
                Entry::new(id, label, format!("{detail}{}", site.moves(100)))
            }
            None => Entry::blocked(
                label,
                site.tr(
                    "이 카드를 갖고 있지 않습니다.",
                    "You do not carry this card.",
                ),
            ),
        }]
    },
    run: |game, target| {
        let card = game.mission.world.swipe_robot_card(target.dir)?;
        Ok(done(game, Tone::Good, |_, lang| {
            if card.mech {
                lang.text(
                    "기체가 깨어나 조종석을 열었습니다.",
                    "The mech whirs to life for a pilot.",
                )
            } else {
                lang.text(
                    "로봇이 당신을 따라오기 시작합니다.",
                    "The robot begins to follow you.",
                )
            }
            .into()
        }))
    },
    answer: None,
};

pub(crate) const PAY: AnimalAction = AnimalAction {
    id: 16,
    entries: |site| {
        let Some(offer) = site.world().bot_payment(site.dir) else {
            return vec![];
        };
        let label = site.tr("친선 관계 연장", "Extend friendship");
        if offer.max_minutes == 0 {
            let reason = site.tr(
                "지금은 친선 관계를 연장할 수 없습니다.",
                "You cannot extend the friendship now.",
            );
            return vec![Entry::blocked(label, reason)];
        }
        let now = offer.pet_seconds.map_or_else(
            || site.tr("현재 친선 없음", "No friendship now").to_owned(),
            |seconds| {
                let time = site.language.friendship_time(seconds);
                format!("{} {time}", site.tr("현재 친선", "Friendship lasts"))
            },
        );
        let detail = format!(
            "{now}. {} {}{}. {}",
            site.tr("분당 10센트 · 최대", "10 cents/min · max"),
            offer.max_minutes,
            site.tr("분", " min"),
            site.moves(0)
        );
        vec![Entry::new(0, label, detail)]
    },
    run: |game, target| {
        let offer = game.mission.world.bot_payment(target.dir);
        let offer = offer.context("no robot to pay")?;
        Ok(Step::Text {
            field: "minutes",
            label: ("친선 시간(분)", "Minutes of friendship"),
            text: offer.max_minutes.to_string(),
            limit: 20,
        })
    },
    answer: Some(|game, target, deed| {
        let text = text_of(deed, "minutes")?.trim();
        ensure!(
            !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()),
            "write a number of minutes"
        );
        let world = &mut game.mission.world;
        let most = world.bot_payment(target.dir).context("no robot to pay")?;
        // BN lowers a larger amount to what the cards hold. Zero cancels.
        let minutes = text.parse().unwrap_or(u64::MAX).min(most.max_minutes);
        if minutes == 0 {
            return Ok(Step::Free);
        }
        let paid = world.pay_robot(target.dir, minutes)?;
        Ok(done(game, Tone::Good, |_, lang| {
            lang.friendship_report(paid.pet_seconds.unwrap_or(0))
        }))
    }),
};

fn battery_row(action: MechAction) -> u64 {
    match action {
        MechAction::Insert(id) => id,
        MechAction::Remove => 0,
    }
}

pub(crate) const BATTERY: AnimalAction = AnimalAction {
    id: 17,
    entries: |site| {
        let world = site.world();
        // The pilot cannot reach the battery.
        let mech = world.mech_status(site.creature);
        let Some(mech) = mech.filter(|_| !world.is_riding()) else {
            return vec![];
        };
        let mut rows: Vec<_> = world
            .mech_actions(site.dir)
            .into_iter()
            .map(|action| {
                let (label, charge) = match action {
                    MechAction::Insert(id) => (
                        format!(
                            "{}: {}",
                            site.tr("배터리 장착", "Insert battery"),
                            site.item(id)
                        ),
                        world.battery(id).map(|cell| cell.charges),
                    ),
                    MechAction::Remove => (
                        site.tr("배터리 분리", "Remove battery").into(),
                        mech.charges,
                    ),
                };
                let place = match action {
                    MechAction::Insert(_) => "",
                    MechAction::Remove => site.tr("발밑에 놓습니다. ", "To your feet. "),
                };
                let detail = format!(
                    "{} {}/{}. {place}{}",
                    site.tr("전력", "Power"),
                    charge.unwrap_or(0),
                    mech.capacity,
                    site.moves(0)
                );
                Entry::new(battery_row(action), label, detail)
            })
            .collect();
        if rows.is_empty() {
            rows.push(if mech.cell.is_some() {
                Entry::blocked(
                    site.tr("배터리 분리", "Remove battery"),
                    site.tr("발밑에 자리가 없습니다.", "No room at your feet."),
                )
            } else {
                let needed = site.kind(&mech.battery);
                let reason = format!("{needed} {}", site.tr("필요", "needed"));
                Entry::blocked(site.tr("배터리 장착", "Insert battery"), reason)
            });
        }
        rows
    },
    run: |game, Target { dir, arg }| {
        let world = &mut game.mission.world;
        let action = world
            .mech_actions(dir)
            .into_iter()
            .find(|&action| battery_row(action) == arg)
            .context("this battery is gone")?;
        world.change_mech_battery(dir, action)?;
        Ok(done(game, Tone::Good, |_, lang| {
            match action {
                MechAction::Insert(_) => {
                    lang.text("로봇에 배터리를 장착했습니다.", "Mech battery installed.")
                }
                MechAction::Remove => lang.text(
                    "배터리를 발밑에 놓았습니다.",
                    "Battery placed at your feet.",
                ),
            }
            .into()
        }))
    },
    answer: None,
};

/// The ids of a slot and of an ammunition in it, with the row for them.
/// Their positions change as soon as one of them is used up.
struct Rounds<'r> {
    slot: &'r str,
    ammo: &'r str,
    count: u32,
    limit: u32,
}

impl Rounds<'_> {
    fn row(&self) -> u64 {
        name_arg(&[self.slot, self.ammo])
    }
}

fn loads(reload: &RobotReload) -> impl Iterator<Item = Rounds<'_>> {
    reload.reload_options().map(|(slot, ammo)| {
        let slot = &reload.slots[slot];
        Rounds {
            slot: &slot.slot,
            ammo: &slot.carried[ammo].id,
            count: slot.carried[ammo].count,
            limit: slot.missing(),
        }
    })
}

fn unloads(reload: &RobotReload) -> impl Iterator<Item = Rounds<'_>> {
    reload.unload_options().map(|(slot, ammo)| {
        let slot = &reload.slots[slot];
        Rounds {
            slot: &slot.slot,
            ammo: &slot.ammo[ammo].id,
            count: slot.ammo[ammo].count,
            limit: slot.capacity,
        }
    })
}

fn moved(game: &mut Session, id: &str, count: u32, unloaded: bool) -> Step {
    done(game, Tone::Good, |mission, lang| {
        let what = if unloaded {
            lang.text("탄약 회수: ", "Unloaded: ")
        } else {
            lang.text("장전: ", "Reloaded: ")
        };
        format!("{what}{} ×{count}", lang.kind_label(mission, id))
    })
}

fn preview(game: &Session, target: Target) -> Result<RobotReload> {
    let reload = game.mission.world.robot_reload(target.dir);
    reload.context("no robot to reload")
}

pub(crate) const RELOAD: AnimalAction = AnimalAction {
    id: 18,
    entries: |site| {
        let Some(reload) = site.world().robot_reload(site.dir) else {
            return vec![];
        };
        let label = site.tr("재장전", "Reload");
        let mut rows: Vec<_> = loads(&reload)
            .map(|rounds| {
                let detail = format!(
                    "{} {}, {} {}. {}",
                    site.tr("휴대", "Carried"),
                    rounds.count,
                    site.tr("장전량", "loads"),
                    rounds.count.min(rounds.limit),
                    site.moves(reload.moves)
                );
                let label = format!("{label}: {}", site.kind(rounds.ammo));
                Entry::new(rounds.row(), label, detail)
            })
            .collect();
        if rows.is_empty() {
            let reason = if reload.full() {
                site.tr(
                    "무기가 이미 가득 찼습니다.",
                    "The weapons are already fully loaded.",
                )
            } else {
                site.tr("호환 탄약이 없습니다.", "You need compatible ammo.")
            };
            rows.push(Entry::blocked(label, reason));
        }
        rows
    },
    run: |game, target| {
        let reload = preview(game, target)?;
        let rounds = loads(&reload).find(|rounds| rounds.row() == target.arg);
        let rounds = rounds.context("this ammunition is gone")?;
        let world = &mut game.mission.world;
        let change = world.reload_robot(target.dir, rounds.slot, rounds.ammo)?;
        Ok(moved(game, &change.id, change.count, false))
    },
    answer: None,
};

pub(crate) const UNLOAD: AnimalAction = AnimalAction {
    id: 19,
    entries: |site| {
        let Some(reload) = site.world().robot_reload(site.dir) else {
            return vec![];
        };
        unloads(&reload)
            .map(|rounds| {
                let detail = format!(
                    "{}/{} {}. {}",
                    rounds.count,
                    rounds.limit,
                    site.tr("→ 소지품", "→ inventory"),
                    site.moves(reload.moves)
                );
                let label = format!(
                    "{}: {}",
                    site.tr("탄약 빼기", "Unload"),
                    site.kind(rounds.ammo)
                );
                Entry::new(rounds.row(), label, detail)
            })
            .collect()
    },
    run: |game, target| {
        let reload = preview(game, target)?;
        let rounds = unloads(&reload).find(|rounds| rounds.row() == target.arg);
        let rounds = rounds.context("this ammunition is gone")?;
        let world = &mut game.mission.world;
        let change = world.unload_robot(target.dir, rounds.slot, rounds.ammo)?;
        Ok(moved(game, &change.id, change.count, true))
    },
    answer: None,
};

fn shutdown_detail(site: &Site) -> Option<String> {
    let off = site.world().robot_shutdown(site.dir)?;
    // The separator follows, so the sentence gets no full stop here.
    let mut parts = vec![site.moves(off.moves).trim_end_matches('.').to_owned()];
    parts.push(format!(
        "{} {}",
        site.tr("로봇 자리에", "On its square:"),
        site.kind(&off.item)
    ));
    parts.extend(site.language.shutdown_drops(&off).map(Into::into));
    let ammo = off.ammo.iter();
    parts.extend(ammo.map(|(id, count)| format!("{} ×{count}", site.kind(id))));
    Some(parts.join(" · "))
}

pub(crate) const DEACTIVATE: AnimalAction = AnimalAction {
    id: 20,
    entries: |site| {
        let label = site.tr("로봇 끄기", "Deactivate");
        let detail = shutdown_detail(site);
        detail
            .map(|detail| Entry::new(0, label, detail))
            .into_iter()
            .collect()
    },
    run: |game, target| {
        let off = game.mission.world.deactivate_robot(target.dir)?;
        Ok(done(game, Tone::Good, |mission, lang| {
            format!(
                "{}{}",
                lang.text("로봇을 껐습니다: ", "Robot deactivated: "),
                lang.kind_label(mission, &off.item)
            )
        }))
    },
    answer: None,
};

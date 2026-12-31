//! The list of vehicle turrets: aim and fire one or all of them, load and
//! unload the gun, and set its firing mode or liquid.

use anyhow::{anyhow, bail, Context, Result};
use crt_core::{
    vehicles::{TurretFault, TurretRef},
    Point, TurretReport,
};

use super::{
    panels::{Deed, Step},
    vehicles::VehicleMenu,
    PanelDef, PanelMenu, Session,
};
use crate::{
    messages::Message,
    translate::Tongue,
    view::{
        marks::Tone,
        panels::{ListPanel, PanelRow},
        turret_fault, turret_name, Language, TurretAim,
    },
};

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "vehicle-turrets",
    key: None,
    label: ("터렛", "Turrets"),
    available: |session| {
        let game = &session.mission;
        !game.phase.finished()
            && game.world.turrets_enabled()
            && VehicleMenu::nearby(&game.world)
                .into_iter()
                .any(|v| !game.world.vehicle_turrets(v.id).is_empty())
    },
    open: |_| Step::Free,
    content: list,
    choose,
};

/// A row is one turret part, or with part 0 all turrets of a vehicle.
fn row_id(vehicle: u32, part: usize) -> u64 {
    u64::from(vehicle) << 32 | part as u64
}

fn turret_row(at: TurretRef) -> u64 {
    row_id(at.vehicle, at.part + 1)
}

/// What a row stands for.
#[derive(Clone, Copy)]
enum Pick {
    All(u32),
    One(TurretRef),
}

/// Only the turrets of a vehicle within reach can be picked.
fn picked(session: &Session, row: u64) -> Option<Pick> {
    let world = &session.mission.world;
    VehicleMenu::nearby(world).into_iter().find_map(|v| {
        let turrets = world.vehicle_turrets(v.id);
        if row == row_id(v.id, 0) && !turrets.is_empty() {
            return Some(Pick::All(v.id));
        }
        turrets
            .into_iter()
            .find(|&at| turret_row(at) == row)
            .map(Pick::One)
    })
}

fn list(session: &Session, menu: &PanelMenu, lang: Language) -> ListPanel {
    let game = &session.mission;
    let world = &game.world;
    let mut list = ListPanel::new(PANEL.id, lang.text("차량 포탑", "Vehicle turrets"));
    let mut chosen = None;
    for v in VehicleMenu::nearby(world) {
        let views: Vec<_> = world
            .vehicle_turrets(v.id)
            .into_iter()
            .filter_map(|at| world.turret(at))
            .collect();
        if views.iter().filter(|view| !view.hand_only).count() > 1 {
            let detail = match world.group_turrets(v.id) {
                Ok(ready) => format!("{} {}", lang.text("준비", "ready"), ready.len()),
                Err(fault) => turret_fault(lang, fault, false),
            };
            list.rows.push(PanelRow {
                detail,
                ..PanelRow::new(
                    row_id(v.id, 0),
                    [
                        format!("#{}", v.id),
                        lang.text("모든 포탑", "All turrets").to_owned(),
                        String::new(),
                    ],
                )
            });
        }
        for view in views {
            let fault = view.post.err().or(view.ready);
            let ammo = view.ammo.map(|kind| turret_name(lang, game, kind));
            let state = if view.tanks {
                format!("{} {}", ammo.as_deref().unwrap_or("-"), view.rounds)
            } else if view.capacity > 0 {
                format!("{}/{}", view.rounds, view.capacity)
            } else {
                format!("{} kJ", view.power_kj)
            };
            // The reason comes first, so a narrow screen never cuts it.
            let mut detail = vec![fault.map_or_else(
                || lang.text("준비", "ready").to_owned(),
                |fault| turret_fault(lang, fault, view.tanks),
            )];
            let beside = world.player().x.abs_diff(view.square.x) <= 1
                && world.player().y.abs_diff(view.square.y) <= 1;
            if !view.tanks && view.capacity > 0 && !beside {
                detail.push(lang.text("장전은 옆에서", "load beside it").into());
            }
            detail.extend(ammo);
            detail.push(format!("{} {}", lang.text("사거리", "range"), view.range));
            if view.modes > 1 || view.shots > 1 {
                detail.push(format!(
                    "{} ×{}",
                    mode_label(lang, &view.mode, view.shots),
                    view.shots
                ));
            }
            if view.hand_only {
                detail.push(lang.text("수동", "manual").into());
            }
            if world.turret_auto_fire(view.at) {
                // Early, so that a narrow screen keeps it.
                detail.insert(1, lang.text("자동 사격", "auto").into());
            }
            let id = turret_row(view.at);
            if menu.row == Some(id) || menu.row.is_none() && list.rows.is_empty() {
                chosen = Some(view.clone());
            }
            list.rows.push(PanelRow {
                detail: detail.join(" · "),
                ..PanelRow::new(
                    id,
                    [
                        format!("#{}-{}", v.id, view.at.part + 1),
                        turret_name(lang, game, view.gun),
                        state,
                    ],
                )
            });
        }
    }
    list.action('.', lang.text("조준", "Aim"));
    if let Some(view) = chosen {
        if !view.tanks && view.capacity > 0 {
            if view.rounds < u64::from(view.capacity) {
                list.action('l', lang.text("장전", "Load"));
            }
            if view.rounds > 0 {
                list.action('u', lang.text("비우기", "Unload"));
            }
        }
        if view.modes > 1 {
            list.action('m', lang.text("사격 모드", "Fire mode"));
        }
        if view.liquids.len() > 1 {
            list.action('f', lang.text("액체", "Liquid"));
        }
        if world.auto_turrets_enabled() && !view.hand_only {
            list.action('t', lang.text("자동 사격", "Auto fire"));
        }
    }
    list
}

/// Refuse in the words of the player. Nothing has changed.
fn refused(fault: TurretFault) -> anyhow::Error {
    anyhow!(turret_fault(Language::En, fault, false))
}

fn choose(session: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let pick = picked(session, row).context("no such turret in reach")?;
    let world = &session.mission.world;
    match deed {
        Deed::Act('.') => {
            // Say at once why nothing can be aimed, then take a square.
            let turrets = match pick {
                Pick::All(vehicle) => world.group_turrets(vehicle).map_err(refused)?,
                Pick::One(at) => {
                    let view = world.turret(at).context("no such turret")?;
                    if let Some(fault) = view.post.err().or(view.ready) {
                        return Err(refused(fault));
                    }
                    vec![at]
                }
            };
            let from = world
                .turret(*turrets.first().context("no turret is ready")?)
                .context("no such turret")?
                .square;
            // Start on the nearest foe in sight that a turret reaches.
            let foe = world
                .monsters()
                .iter()
                .filter(|monster| world.can_see_monster(monster))
                .map(|monster| monster.position)
                .filter(|&at| {
                    turrets
                        .iter()
                        .any(|&turret| world.turret_preview(turret, at).is_ok())
                })
                .min_by_key(|at| (at.x.abs_diff(from.x).max(at.y.abs_diff(from.y)), at.y, at.x));
            Ok(Step::Square {
                from: foe.unwrap_or(from),
            })
        }
        &Deed::Square(target) => fire(session, pick, target),
        &Deed::Act(key) => {
            let Pick::One(at) = pick else {
                bail!("choose one turret");
            };
            let world = &mut session.mission.world;
            match key {
                'l' => world.reload_turret(at),
                'u' => world.unload_turret(at),
                'm' => world.cycle_turret_mode(at),
                'f' => world.cycle_turret_liquid(at),
                't' => world.set_turret_auto_fire(at, !world.turret_auto_fire(at)),
                _ => bail!("no such action"),
            }
            .map_err(refused)?;
            tell_setting(session, at, key);
            Ok(Step::Changed)
        }
        _ => bail!("no such action"),
    }
}

fn tell_setting(session: &mut Session, at: TurretRef, key: char) {
    let game = &session.mission;
    let Some(view) = game.world.turret(at) else {
        return;
    };
    let [ko, en] = [Tongue::bundled_korean(), Language::En].map(|lang| {
        let ammo = view
            .ammo
            .map_or_else(String::new, |kind| turret_name(lang, game, kind));
        match key {
            'l' => format!(
                "{}: {ammo} ×{}",
                lang.text("포탑 장전", "Turret loaded"),
                view.rounds
            ),
            'u' => lang
                .text("포탑의 탄약을 뺐습니다.", "Turret unloaded.")
                .to_owned(),
            'm' => format!(
                "{}: {} ×{}",
                lang.text("사격 모드", "Fire mode"),
                mode_label(lang, &view.mode, view.shots),
                view.shots
            ),
            't' if game.world.turret_auto_fire(at) => lang
                .text("포탑이 스스로 사격합니다.", "The turret fires on its own.")
                .to_owned(),
            't' => lang
                .text("포탑의 자동 사격을 껐습니다.", "Auto fire is off.")
                .to_owned(),
            _ => format!("{}: {ammo}", lang.text("액체", "Liquid")),
        }
    });
    session.tell(Message::new(Tone::Good, &ko, &en));
}

/// Localized display name for a vehicle turret fire mode (`#409`).
fn mode_label(lang: Language, mode: &str, shots: u16) -> &str {
    match mode {
        "DEFAULT" if shots > 1 => lang.text("점사", "Burst"),
        "DEFAULT" | "SINGLE" | "semi" => lang.text("단발", "Single"),
        "BURST" => lang.text("점사", "Burst"),
        "AUTO" => lang.text("연사", "Auto"),
        other => other,
    }
}

fn fire(session: &mut Session, pick: Pick, target: Point) -> Result<Step> {
    let world = &mut session.mission.world;
    let report = match pick {
        Pick::All(vehicle) => world.fire_all_turrets(vehicle, target),
        Pick::One(at) => world.fire_turret(at, target),
    }
    .map_err(refused)?;
    tell_shots(session, &report);
    Ok(Step::Changed)
}

fn tell_shots(session: &mut Session, report: &TurretReport) {
    let fired: u32 = report.shots.iter().map(|s| u32::from(s.fired)).sum();
    let hits: u32 = report.shots.iter().map(|s| u32::from(s.hits)).sum();
    let dark = report.shots.iter().any(|s| s.designator == Some(false));
    let jammed = report.shots.iter().any(|s| s.failure.is_some());
    let guns = report.shots.len();
    let [ko, en] = [Language::Ko, Language::En].map(|lang| {
        let mut text = match guns {
            0 => lang
                .text(
                    "어느 포탑도 닿지 않아 조준만 했습니다.",
                    "No turret reaches there. You only took aim.",
                )
                .to_owned(),
            1 => lang
                .text(
                    "포탑 발사: {f}발 중 {h}발 명중",
                    "Turret fired: {h} of {f} hit",
                )
                .to_owned(),
            _ => lang
                .text(
                    "포탑 {g}문 발사: {f}발 중 {h}발 명중",
                    "{g} turrets fired: {h} of {f} hit",
                )
                .to_owned(),
        };
        text = text
            .replace("{g}", &guns.to_string())
            .replace("{f}", &fired.to_string())
            .replace("{h}", &hits.to_string());
        if jammed {
            text.push_str(lang.text(" · 포탑 걸림", " · a turret jammed"));
        }
        if dark {
            text.push_str(lang.text(" · 레이저 전력 없음", " · no power for the laser"));
        }
        text
    });
    let tone = if guns == 0 || dark || jammed {
        Tone::Warn
    } else {
        Tone::Good
    };
    session.tell(Message::new(tone, &ko, &en));
}

impl Session<'_> {
    /// Set while the player chooses the square for a turret.
    pub(crate) fn turret_aim(&self) -> Option<TurretAim> {
        let menu = self.panel().filter(|menu| menu.id == PANEL.id)?;
        let cursor = menu.cursor?;
        let (turrets, group) = match picked(self, menu.row?)? {
            Pick::One(at) => (vec![at], false),
            Pick::All(vehicle) => (self.mission.world.group_turrets(vehicle).ok()?, true),
        };
        Some(TurretAim {
            target: cursor.at,
            // BN shows the line of a single turret at first.
            lines: (turrets.len() == 1) != cursor.other_lines,
            turrets,
            group,
        })
    }
}

#[cfg(test)]
mod tests;

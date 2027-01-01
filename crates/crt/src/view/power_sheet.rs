//! BN's bionics window (`src/bionics_ui.cpp`) and mutations window
//! (`src/mutation_ui.cpp`) as data. The terminal keeps its own text pages.

use crt_core::Bionic;
use serde::Serialize;

use super::{effects::part, powers::blocked_text, Language};
use crate::controls::{Mode, PowersPage, Session};

/// BN's `get_all_body_parts` order.
const PARTS: [&str; 12] = [
    "head", "eyes", "mouth", "torso", "arm_l", "hand_l", "arm_r", "hand_r", "leg_l", "foot_l",
    "leg_r", "foot_r",
];

const RED: u8 = 1;
const LIGHT_RED: u8 = 9;
const LIGHT_GREEN: u8 = 10;
const CYAN: u8 = 6;
const LIGHT_CYAN: u8 = 14;
const GREEN: u8 = 2;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct PowerRow {
    /// The page of the menu and the place on it.
    pub page: char,
    pub at: usize,
    /// The bionic or trait. The browser keeps the letter of each by it.
    pub id: String,
    pub name: String,
    pub notes: Vec<String>,
    /// In the list of things that can be switched or used.
    pub active: bool,
    /// Generator efficiency (negative), otherwise activation plus upkeep in J.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort_power: Option<i64>,
    pub fg: u8,
    /// Body parts by their place in `parts`, and the room taken there.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<(usize, u16)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct PowerSheet {
    pub kind: &'static str,
    /// The stored and the largest charge.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power: Option<[String; 2]>,
    pub rows: Vec<PowerRow>,
    pub page: char,
    pub at: usize,
    pub detail: String,
    /// Name, room taken and room in all.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<(String, u16, u16)>,
    /// The choice wants a target, so the letters keep their plain meaning.
    pub aiming: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub choosing_start: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<&'static str>,
}

/// BN `units::display`: whole kilojoules, or joules.
fn energy(joules: u64) -> String {
    if joules >= 1000 && joules % 1000 == 0 {
        format!("{} kJ", joules / 1000)
    } else {
        format!("{joules} J")
    }
}

/// BN writes the store without a space, and joules after the point.
fn store(joules: u64) -> String {
    match (joules / 1000, joules % 1000) {
        (0, j) => format!("{j}J"),
        (k, 0) => format!("{k}kJ"),
        (k, j) => format!("{k}.{j}kJ"),
    }
}

/// `build_bionic_poweronly_string`.
fn usage(b: &Bionic, toggled: Option<bool>, language: Language) -> Vec<String> {
    let tr = |ko, en| language.text(ko, en);
    let mut out = Vec::new();
    if b.activation_j > 0 {
        let n = energy(b.activation_j.into());
        out.push(format!("{n} {}", tr("발동", "act")));
    }
    if b.trigger_j > 0 {
        let n = energy(b.trigger_j.into());
        out.push(format!("{n} {}", tr("작동", "trigger")));
    }
    if b.upkeep_j > 0 {
        let n = energy(b.upkeep_j.into());
        out.push(if b.time > 1 {
            format!("{n}/{}{}", b.time, tr("턴", " turns"))
        } else {
            format!("{n}/{}", tr("턴", "turn"))
        });
    }
    if let Some(on) = toggled {
        out.push(
            if on {
                tr("켜짐", "ON")
            } else {
                tr("꺼짐", "OFF")
            }
            .to_owned(),
        );
    }
    out
}

fn bionics(game: &Session, language: Language) -> (Vec<PowerRow>, String) {
    let w = &game.mission.world;
    let data = w.map().catalog();
    let mut detail = String::new();
    let rows = w
        .installed_bionics()
        .enumerate()
        .map(|(at, (b, n))| {
            let uses = w.bionic_use(&b.id).is_some() || w.bionic_runs(b);
            let switch = !uses && w.bionic_switchable(b);
            let on = w.bionic_active(&b.id);
            let active = uses || switch;
            let source = b.flags.contains("BIONIC_POWER_SOURCE");
            let name = language.bionic_name(data, &b.id);
            let mut notes = usage(b, switch.then_some(on), language);
            if !w.bionic_sprite_visible(&b.id) {
                notes.push(language.text("(숨김)", "(hidden)").to_owned());
            }
            if w.bionic_fuel_saving(&b.id) == Some(true) {
                notes.push(
                    language
                        .text("(연료 절약 켜짐)", "(fuel saving ON)")
                        .to_owned(),
                );
            }
            if let Some(n) = w.bionic_auto_start(&b.id) {
                let label = language.text("자동 시동", "auto start");
                notes.push(format!("({label} < {n} %)"));
            }
            if at == game.powers.index {
                let mut lines = vec![name.to_owned()];
                if !notes.is_empty() {
                    let label = language.text("전력 사용:", "Power usage:");
                    lines.push(format!("{label} {}", notes.join(", ")));
                }
                lines.push(String::new());
                lines.extend(language.bionic_desc(data, &b.id));
                if n > 1 {
                    lines.push(if language.korean() {
                        format!("이 모듈을 {n}개 설치했습니다.")
                    } else {
                        format!("You have {n} instances of this bionic installed.")
                    });
                }
                detail = lines.join("\n");
            }
            let fg = match (active, on, source) {
                (true, true, false) => RED,
                (true, true, true) => LIGHT_GREEN,
                (_, _, true) => LIGHT_CYAN,
                (true, _, _) => LIGHT_RED,
                _ => CYAN,
            };
            let slots = b
                .occupied_bodyparts
                .iter()
                .filter_map(|(id, n)| Some((PARTS.iter().position(|part| part == id)?, *n)))
                .collect();
            PowerRow {
                page: PowersPage::Implants.key(),
                at,
                id: b.id.clone(),
                name: if n > 1 {
                    format!("{name} ({n})")
                } else {
                    name.to_owned()
                },
                notes,
                active,
                sort_power: Some(if !b.fuel_options.is_empty() || b.remote_j > 0 {
                    (-1000. * b.fuel_efficiency).round() as i64
                } else {
                    i64::from(b.activation_j) + i64::from(b.upkeep_j)
                }),
                fg,
                slots,
            }
        })
        .collect();
    (rows, detail)
}

fn mutations(game: &Session, language: Language) -> (Vec<PowerRow>, String) {
    let w = &game.mission.world;
    let data = w.map().catalog();
    let usable: Vec<_> = w
        .mutation_powers()
        .map(|(id, power)| (id, Some(power)))
        .chain(w.split_powers().map(|id| (id, None)))
        .collect();
    let menu = game.powers;
    let mut chosen = None;
    let mut rows = Vec::new();
    for (at, m) in w.mutations().enumerate() {
        // BN lists a trait once: with its switch or among the passive ones.
        if usable.iter().any(|(id, _)| *id == m.id) {
            continue;
        }
        if menu.page == PowersPage::Mutations && at == menu.index {
            chosen = Some(m.id.as_str());
        }
        rows.push(PowerRow {
            page: PowersPage::Mutations.key(),
            at,
            id: m.id.clone(),
            name: language.mutation_name(data, &m.id).to_owned(),
            notes: Vec::new(),
            active: false,
            sort_power: None,
            fg: CYAN,
            slots: Vec::new(),
        });
    }
    for (at, (id, power)) in usable.into_iter().enumerate() {
        if menu.page == PowersPage::Abilities && at == menu.index {
            chosen = Some(id);
        }
        let on = power.is_some() && w.mutation_powered(id);
        let mut notes = Vec::new();
        if let Some(cost) = power.map(|p| p.cost.cost).filter(|&n| n > 0) {
            notes.push(format!("{cost} RU"));
        }
        if on {
            notes.push(language.text("활성", "Active").to_owned());
        }
        rows.push(PowerRow {
            page: PowersPage::Abilities.key(),
            at,
            id: id.to_owned(),
            name: language.mutation_name(data, id).to_owned(),
            notes,
            active: true,
            sort_power: None,
            fg: if on { GREEN } else { RED },
            slots: Vec::new(),
        });
    }
    let detail = chosen
        .and_then(|id| language.mutation_desc(data, id))
        .unwrap_or_default();
    (rows, detail)
}

fn capacity(joules: u64) -> String {
    format!("{}kJ", joules / 1000)
}

pub(crate) fn sheet(game: &Session, language: Language) -> Option<PowerSheet> {
    let menu = game.powers;
    #[cfg(feature = "lua")]
    if menu.device.is_some() || menu.hair.is_some() {
        return None;
    }
    if game.mode != Mode::Powers || !game.mission.scenario_world() {
        return None;
    }
    let w = &game.mission.world;
    let implants = menu.page == PowersPage::Implants;
    let (rows, detail) = match menu.page {
        PowersPage::Implants => bionics(game, language),
        PowersPage::Mutations | PowersPage::Abilities => mutations(game, language),
        _ => return None,
    };
    let slots = |id: &&str| {
        let most = w.map().catalog().bionic_slots(id);
        (part(language, id).to_owned(), w.bionic_slots_used(id), most)
    };
    let aiming = implants && (menu.bionic_aim(w).is_some() || menu.gun_aims(w))
        || menu.barb_targets(w).is_some();
    Some(PowerSheet {
        kind: if implants { "bionics" } else { "mutations" },
        power: implants.then(|| [store(w.bionic_power_j()), capacity(w.bionic_capacity_j())]),
        rows,
        page: menu.page.key(),
        at: menu.index,
        detail,
        parts: if implants && w.bionic_slots_limited() {
            PARTS.iter().map(slots).collect()
        } else {
            Vec::new()
        },
        aiming,
        choosing_start: menu.choosing_start,
        warning: menu
            .blocked
            .then(|| blocked_text(menu.blocked_reason, language)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: the two ways to write a charge. Why: BN keeps joules that do not
    /// fill a kilojoule. How: the values on both sides of the limit.
    #[test]
    fn a_charge_reads_as_in_bn() {
        assert_eq!(
            [energy(5), energy(2_000), energy(1_500)],
            ["5 J", "2 kJ", "1500 J"]
        );
        assert_eq!(
            [store(5), store(250_000), store(1_500)],
            ["5J", "250kJ", "1.500kJ"]
        );
    }

    /// What: the Bionics sheet always shows `Bionic Power` (`0J/0kJ` when max
    /// capacity is zero). Why: BN `bionics_ui.cpp:269-271` displays the readout
    /// even with no power storage installed (#238). How: open the Bionics tab
    /// on a scenario session without bionics and inspect `sheet.power`.
    #[test]
    fn bionics_sheet_shows_zero_power_readout() {
        let mut game = crate::client::tests::shelter();
        game.mode = Mode::Powers;
        game.powers.page = PowersPage::Implants;
        let w = &game.mission.world;
        let expected = [store(w.bionic_power_j()), capacity(w.bionic_capacity_j())];
        let shown = sheet(&game, Language::En).expect("bionics sheet");
        assert_eq!(shown.power, Some(expected));
        // Also assert the zero-capacity formatting matches BN `0J/0kJ`.
        assert_eq!([store(0), capacity(0)], ["0J", "0kJ"]);
    }
}

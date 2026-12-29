//! The connections of the electric and the fluid grid: BN `voltmeter.lua`,
//! `iuse::report_fluid_grid_connections` and
//! `iuse::modify_fluid_grid_connections`.

use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use crt_core::{Direction, GridJoin, GridKind, World, GRID_WAYS};

use super::screens::{Page, Pick, Screen};
use crate::{
    controls::{
        panels::{After, Step},
        Session,
    },
    messages::Message,
    translate::Tongue,
    view::{marks::Tone, Language},
};

const MODIFY: u64 = 1;
/// Pages and rows of one direction, which is added to the number.
const WAY: u64 = 10;
const LACKS: u64 = 20;
const SURE: u64 = 30;
const JOIN: u64 = 40;

pub(super) const VOLTMETER: Screen = Screen {
    refused: |world, _| {
        let grid = (0..GRID_WAYS).any(|way| world.grid_join(GridKind::Power, way).is_some());
        (!grid).then(|| {
            let (ko, en) = (
                "여기에는 전력망이 없습니다.",
                "There is no electric grid here.",
            );
            (ko.to_owned(), en.to_owned())
        })
    },
    page: |page| {
        if page.target != 0 {
            return choices(page, GridKind::Power, page.target);
        }
        let paragraphs = electric(page.world, page.language)?;
        page.title(
            "전력망 연결을 변경합니까?",
            "Do you want to modify grid connections?",
        );
        page.text(paragraphs);
        page.yes_no(MODIFY);
        Some(())
    },
    choose: |game, pick| match pick.target {
        MODIFY => pick.open(MODIFY),
        _ => choose(game, pick, GridKind::Power),
    },
};

/// The report has no menu: BN writes it into the message log.
pub(super) fn report(game: &mut Session) -> Step {
    let world = &game.mission.world;
    let [ko, en] =
        [Tongue::bundled_korean(), Language::En].map(|language| fluid(world, language).join(" "));
    game.tell(Message::new(Tone::Plain, &ko, &en));
    Step::Then(After::Map)
}

pub(super) const PLUMBING: Screen = Screen {
    refused: |world, _| {
        (!world.pooled_fluids()).then(|| {
            let (ko, en) = (
                "여기에는 수도망이 없습니다.",
                "There is no fluid grid here.",
            );
            (ko.to_owned(), en.to_owned())
        })
    },
    page: |page| choices(page, GridKind::Fluid, page.target.max(MODIFY)),
    choose: |game, pick| choose(game, pick, GridKind::Fluid),
};

fn way_name(language: Language, way: usize) -> &'static str {
    use Direction::*;
    match way {
        4 => language.text("위", "above"),
        5 => language.text("아래", "below"),
        _ => crate::view::devices::way(language, [North, East, South, West].get(way).copied()),
    }
}

fn connections(world: &World, language: Language, kind: GridKind) -> String {
    let connected = |&way: &usize| {
        let join = world.grid_join(kind, way);
        join.is_some_and(|join| join.connected)
    };
    let names: Vec<_> = (0..GRID_WAYS)
        .filter(connected)
        .map(|way| way_name(language, way))
        .collect();
    let (none, some) = match kind {
        GridKind::Power => (
            language.text(
                "이 전력망에 연결이 존재하지 않습니다.",
                "This electric grid has no connections.",
            ),
            language.text(
                "이 전력망에 다음의 연결이 존재합니다",
                "This electric grid has connections",
            ),
        ),
        GridKind::Fluid => (
            language.text(
                "이 수도망에 연결이 존재하지 않습니다.",
                "This fluid grid has no connections.",
            ),
            language.text(
                "이 수도망에 다음의 연결이 존재합니다",
                "This fluid grid has connections",
            ),
        ),
    };
    if names.is_empty() {
        return none.to_owned();
    }
    format!("{some}: {}.", names.join(", "))
}

fn watts(amount: i64) -> String {
    match amount.unsigned_abs() {
        1_000_000.. => format!("{:.3} MW", amount as f64 / 1e6),
        1_000.. => format!("{:.3} kW", amount as f64 / 1e3),
        _ => format!("{amount} W"),
    }
}

fn electric(world: &World, language: Language) -> Option<Vec<String>> {
    let grid = world.grid()?;
    let stored = grid.available_kj();
    let mut lines = vec![language
        .text(
            &format!("이 전력망은 {stored} kJ의 전력을 저장 중입니다."),
            &format!("This electric grid stores {stored} kJ of electric power."),
        )
        .to_owned()];
    let [used, given] = grid.steady_watts;
    let made = grid.solar_watts + grid.wind_watts + given;
    if made > 0 || used > 0 {
        let (made, used) = (made as i64, used as i64);
        for (ko, en, amount) in [
            ("생산", "Generation", made),
            ("소비", "Consumption", used),
            ("합계", "Net", made - used),
        ] {
            lines.push(format!("{}: {}", language.text(ko, en), watts(amount)));
        }
    }
    lines.push(connections(world, language, GridKind::Power));
    Some(lines)
}

fn fluid(world: &World, language: Language) -> Vec<String> {
    let stats = world.fluid_storage_stats_at(world.fluid_omt_of(world.player()));
    let litres = |ml: u64| format!("{:.2}", ml as f64 / 1000.0);
    let (stored, room) = (litres(stats.stored_ml), litres(stats.capacity_ml));
    let kinds: Vec<_> = stats
        .stored_by_type
        .iter()
        .filter(|(_, &ml)| ml > 0)
        .map(|(id, &ml)| {
            let name = language.item_name_by_id(world.map().catalog(), id);
            format!("{name}: {}", litres(ml))
        })
        .collect();
    let kinds = if kinds.is_empty() {
        language
            .text("액체: 비어있음.", "Fluids: empty.")
            .to_owned()
    } else {
        format!("{}: {}.", language.text("액체", "Fluids"), kinds.join(", "))
    };
    vec![
        connections(world, language, GridKind::Fluid),
        format!(
            "{}: {stored}/{room} L.",
            language.text("저장된 액체", "Fluid stored")
        ),
        kinds,
    ]
}

/// The number of a page or row as its group and its direction.
fn split(target: u64) -> Option<(u64, usize)> {
    let way = (target % WAY) as usize;
    (target >= WAY && way < GRID_WAYS).then_some((target - way as u64, way))
}

/// What BN says about the two grids before it asks.
fn joining(language: Language, join: GridJoin) -> String {
    let [here, there] = join.sizes;
    let most = here.max(there);
    let (ko, en) = if join.units == 0 {
        (
            format!("동일한 전력망 ({most}) 내의 두 지점을 연결하려 하고 있습니다."),
            format!("You are connecting two locations in the same grid, with {most} elements."),
        )
    } else if here == 1 || there == 1 {
        (
            format!("전력망 ({most})을 확장하려 하고 있습니다."),
            format!("You are extending a grid with {most} elements."),
        )
    } else {
        (
            format!("전력망 ({here})과 전력망 ({there})을 연결하려 하고 있습니다."),
            format!(
                "You are connecting a grid with {here} elements to a grid with {there} elements."
            ),
        )
    };
    language.text(&ko, &en).to_owned()
}

fn choices(page: &mut Page, kind: GridKind, target: u64) -> Option<()> {
    let (world, language) = (page.world, page.language);
    if target == MODIFY {
        match kind {
            GridKind::Power => page.title("전력망 연결 변경", "Modify Grid Connections"),
            GridKind::Fluid => page.title("수도망 연결 변경", "Modify fluid grid connections"),
        }
        for way in 0..GRID_WAYS {
            let join = world.grid_join(kind, way);
            let name = way_name(language, way);
            let connected = join.is_some_and(|join| join.connected);
            let (net, fluid) = match kind {
                GridKind::Power => ("전력망", ""),
                GridKind::Fluid => ("수도망", "fluid grid "),
            };
            let (ko, en) = if connected {
                ("제거", "Remove")
            } else {
                ("추가", "Add")
            };
            page.row(
                WAY + way as u64,
                &format!("{name} 방향의 {net} 연결 {ko}"),
                &format!("{en} {fluid}connection in direction: {name}"),
            );
            let row = page.list.rows.last_mut()?;
            row.enabled = join.is_some();
        }
        return Some(());
    }
    let (group, way) = split(target)?;
    let join = world.grid_join(kind, way)?;
    let mut lines = vec![joining(language, join)];
    if join.units == 0 {
        let (ko, en) = (
            "이 행동은 아무 자원도 소모하지 않을 것입니다.",
            "This action will not consume any resources.",
        );
        lines.push(language.text(ko, en).to_owned());
    } else {
        if group == LACKS {
            lines.push(
                language
                    .text("재료나 도구가 부족합니다.", "You lack materials or tools.")
                    .to_owned(),
            );
        }
        let needs = world.grid_join_needs(kind).ok()?;
        let data = world.map().catalog();
        lines.extend(language.requirement_rows(data, needs, &BTreeMap::new(), join.units));
    }
    page.text(lines);
    if group == LACKS {
        page.title("연결할 수 없습니다.", "You can't connect the grids.");
        page.row(super::NO, "닫기", "Close");
    } else {
        page.title("이대로 진행할까요?", "Are you sure?");
        let yes = JOIN + way as u64;
        // The voltmeter is a Lua script in BN, the fluid grid tool is not.
        match kind {
            GridKind::Power => page.yes_no(yes),
            GridKind::Fluid => page.query_yn(yes),
        }
    }
    Some(())
}

fn choose(game: &mut Session, pick: &Pick, kind: GridKind) -> Result<Step> {
    let world = &mut game.mission.world;
    let (group, way) = split(pick.target).context("no such row")?;
    let join = world.grid_join(kind, way).context("no tile that way")?;
    if group == WAY && !join.connected {
        let page = if world.can_pay_join(kind, join) {
            SURE
        } else {
            LACKS
        };
        return pick.open(page + way as u64);
    }
    ensure!(group == WAY || group == JOIN, "no such row");
    world.change_join(kind, way)?;
    // BN says nothing about a change of the fluid grid.
    if kind == GridKind::Power {
        let (ko, en) = if join.connected {
            ("전력망 연결이 제거되었습니다.", "Grid connection removed.")
        } else {
            (
                "전력망 연결이 생성되었습니다.",
                "Grid connection established.",
            )
        };
        game.tell(Message::new(Tone::Good, ko, en));
    }
    Ok(Step::Then(After::Map))
}

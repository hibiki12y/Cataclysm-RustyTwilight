//! The manual-combat prompt selects a technique for one strike. A row
//! identifies both the adjacent target and the move, so replay never has to
//! repeat a search or a second attack to restore the survivor's preferences.
use anyhow::{ensure, Context, Result};
use crt_core::{Direction, MonsterAttitude, Technique, World};

use super::{step_key, After, Deed, ListPanel, PanelDef, PanelRow, Session, Step};
use crate::controls::direction_for_key;

pub(super) fn target(world: &World, dir: Direction) -> bool {
    let Some(at) = world.player().neighbor(dir) else {
        return false;
    };
    world.monsters().iter().any(|m| {
        m.position == at
            && m.hp > 0
            && world.can_see_monster(m)
            && m.attitude(world.player()) == MonsterAttitude::Attack
    }) || world
        .npc_at(at)
        .is_some_and(|n| n.hostile && world.can_see(at))
}

fn attacks<'a>(world: &'a World<'_>) -> impl Iterator<Item = &'a Technique> + 'a {
    world
        .available_techniques()
        .filter(|t| world.technique_is_attack(t))
}

/// The units digit is the keypad direction. Row zero remains reserved.
fn row(dir: Direction, index: usize) -> u64 {
    index as u64 * 10 + u64::from(step_key(dir).to_digit(10).expect("keypad direction"))
}

impl Session<'_> {
    pub(super) fn prompt_attack(&mut self, dir: Direction) -> Result<bool> {
        if attacks(&self.mission.world).next().is_none() {
            return Ok(false);
        }
        self.open_panel(ATTACK.id)?;
        self.panel.row = Some(row(dir, 0));
        Ok(true)
    }
}

pub(in crate::controls) const ATTACK: PanelDef = PanelDef {
    id: "manual-attack",
    key: None,
    label: ("공격 기술", "Attack technique"),
    available: |game| {
        let world = &game.mission.world;
        game.mission.scenario_world()
            && !game.mission.phase.finished()
            && world.martial_selection_enabled()
            && world.boarded_vehicle().is_none()
            && game.safe_mode.threat(&game.mission).is_none()
            && Direction::ALL.into_iter().any(|dir| target(world, dir))
            && attacks(world).next().is_some()
    },
    open: |_| Step::Free,
    content: |game, _, lang| {
        let world = &game.mission.world;
        let mut list = ListPanel::new(ATTACK.id, lang.text("공격 기술 선택", "Choose a technique"));
        for (dir, bearing) in lang.direction_commands() {
            if !target(world, dir) {
                continue;
            }
            list.rows.push(PanelRow::new(
                row(dir, 0),
                [bearing, lang.text("일반 공격", "Regular attack")],
            ));
            for (index, technique) in attacks(world).enumerate() {
                let name = lang.technique_name(world.map().catalog(), &technique.id);
                list.rows
                    .push(PanelRow::new(row(dir, index + 1), [bearing, name]));
            }
        }
        list.action('.', lang.text("공격", "Attack"));
        list
    },
    choose: |game, row, deed| {
        ensure!(*deed == Deed::Act('.'), "choose an attack");
        let dir =
            direction_for_key(char::from(b'0' + (row % 10) as u8)).context("invalid direction")?;
        let world = &mut game.mission.world;
        ensure!(target(world, dir), "target moved");
        let index = usize::try_from(row / 10)?;
        let id = index
            .checked_sub(1)
            .map(|n| {
                attacks(world)
                    .nth(n)
                    .map(|t| t.id.clone())
                    .context("technique unavailable")
            })
            .transpose()?;
        let before = world.elapsed_moves();
        let outcome = world.strike_once(dir, id.as_deref())?;
        let cost = world.elapsed_moves() - before;
        ensure!(cost > 0, "attack blocked");
        game.mission.clear_work_reports();
        game.mission.last = Some((outcome, cost));
        Ok(Step::Then(After::Map))
    },
};

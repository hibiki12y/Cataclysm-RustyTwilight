//! Installed devices and known spells are distinct from physical CBMs,
//! batteries, drink containers and books. Selection never advances the clock.

use super::{Mode, Session, TacticsMenu};
use crate::mission::{Mission, Phase};
use anyhow::{ensure, Context, Result};
use crt_core::{Action, Direction, ItemInstance, Outcome, Point, World};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowersPage {
    #[default]
    Mutations,
    Doses,
    Implants,
    Install,
    Fuel,
    Remove,
    Grid,
    Spells,
    Books,
}
impl PowersPage {
    const ALL: [Self; 7] = [
        Self::Mutations,
        Self::Doses,
        Self::Implants,
        Self::Install,
        Self::Fuel,
        Self::Spells,
        Self::Books,
    ];
    fn available(world: &World) -> &'static [Self] {
        use PowersPage::*;
        const SURGERY: [PowersPage; 9] = [
            Mutations, Doses, Implants, Install, Fuel, Remove, Grid, Spells, Books,
        ];
        match (world.surgery_enabled(), world.magic_enabled()) {
            (true, true) => &SURGERY,
            (true, false) => &SURGERY[..7],
            (false, true) => &Self::ALL,
            (false, false) => &Self::ALL[..5],
        }
    }
    fn key(self) -> char {
        match self {
            Self::Mutations => 'v',
            Self::Doses => 'd',
            Self::Implants => 'b',
            Self::Install => 'i',
            Self::Fuel => 'f',
            Self::Remove => 'x',
            Self::Grid => 'g',
            Self::Spells => 's',
            Self::Books => 'm',
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PowersReport {
    pub action: PowersPage,
    pub moves: u64,
    pub complete: bool,
    pub units: u32,
    pub hits: usize,
    pub healed: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub experience: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_damage: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fuel_j: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PowersMenu {
    pub page: PowersPage,
    pub index: usize,
    pub target: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aim: Option<Point>,
    pub amount: Option<u32>,
    typing: bool,
    #[serde(skip)]
    pub blocked: bool,
}

impl PowersReport {
    pub(crate) fn valid(self, world: &World) -> bool {
        use PowersPage::*;
        let plain = self.hits == 0 && self.healed == 0;
        world.mutations_enabled()
            && world.bionics_enabled()
            && self.moves <= world.elapsed_moves()
            && PowersPage::available(world).contains(&self.action)
            && (self.experience.is_none()
                || (world.spell_progression() && matches!(self.action, Books | Spells)))
            && (self.self_damage.is_none()
                || (world.spell_progression()
                    && self.action == Spells
                    && self.complete
                    && self.self_damage != Some(0)))
            && match self.fuel_j {
                Some(n) => self.action == Fuel && world.surgery_enabled() && n > 0,
                None => self.action != Fuel || !world.surgery_enabled(),
            }
            && match self.action {
                Mutations => false,
                Implants => plain && self.complete && self.moves == 0 && self.units <= 1,
                Install | Remove if world.surgery_enabled() => {
                    plain
                        && self.units == 0
                        && self.moves > 0
                        && (!self.complete
                            || world.last_surgery().is_some_and(|last| {
                                last.removal == (self.action == Remove)
                                    && u64::from(last.moves) == self.moves
                            }))
                }
                Install | Books => plain && self.units == 0 && self.moves > 0,
                Remove => false,
                Doses => {
                    plain
                        && self.complete
                        && self.moves > 0
                        && self.units as usize == world.mutations().count()
                }
                Fuel | Grid => plain && self.complete && self.moves > 0 && self.units > 0,
                Spells => {
                    (self.complete || world.spell_progression() && plain && self.units == 0)
                        && self.experience.is_some() == world.spell_progression()
                        && world.known_spells().next().is_some()
                        && (self.healed == 0 || self.units == 0 && self.hits == 0)
                }
            }
    }
}

impl PowersMenu {
    pub fn targets(world: &World) -> Vec<Point> {
        std::iter::once(world.player())
            .chain(TacticsMenu::visible(world).into_iter().map(|m| m.position))
            .collect()
    }

    fn ground_target(self, w: &World, p: Point) -> bool {
        let origin = w.player();
        self.page == PowersPage::Spells
            && w.spell_progression()
            && !self.typing
            && self.target == 0
            && w.map().at(p).is_some()
            && w.known_spells().nth(self.index).is_some_and(|(s, lv)| {
                s.targets.contains("ground")
                    && s.range(lv) > 0
                    && p.x.abs_diff(origin.x).max(p.y.abs_diff(origin.y)) <= s.range(lv)
            })
    }

    /// Known spells below their cap remain available for practice in new campaigns.
    /// Older sessions retain the original order and hide known spells.
    pub fn lessons<'a>(world: &'a World) -> Vec<(u64, &'a str)> {
        let mut entries = Vec::new();
        for item in world.instances().filter(|it| it.position.is_none()) {
            let Some(def) = world.item_definition(item.kind) else {
                continue;
            };
            for id in &def.teaches_spells {
                if world
                    .map()
                    .catalog()
                    .spell(id)
                    .is_some_and(|s| s.supported())
                    && !world.known_spells().any(|(spell, lv)| {
                        &spell.id == id && (!world.spell_progression() || lv == spell.level_cap)
                    })
                {
                    entries.push((item.id, id.as_str()));
                }
            }
        }
        entries
    }

    pub fn items(self, world: &World) -> Vec<ItemInstance> {
        world
            .instances()
            .filter(|it| {
                it.position.is_none()
                    && match self.page {
                        PowersPage::Doses => world
                            .food(it.id)
                            .and_then(|food| world.item_definition(food.kind))
                            .is_some_and(|def| def.mutagen.is_some()),
                        PowersPage::Install => world.implant_item(it.id).is_some(),
                        PowersPage::Fuel => {
                            world.battery(it.id).is_some_and(|cell| cell.charges > 0)
                                || world.liquid_fuel_j(it.id).is_some()
                        }
                        _ => false,
                    }
            })
            .collect()
    }

    pub fn len(self, world: &World) -> usize {
        use PowersPage::*;
        match self.page {
            Mutations => world.mutations().count(),
            Implants | Remove => world.installed_bionics().count(),
            Grid => usize::from(world.implant_grid_limit() > 0),
            Spells => world.known_spells().count(),
            Books => Self::lessons(world).len(),
            Doses | Install | Fuel => self.items(world).len(),
        }
    }

    pub fn valid(&self, game: &Mission, mode: Mode) -> bool {
        if mode != Mode::Powers {
            return *self == Self::default();
        }
        let w = &game.world;
        let count = self.len(w);
        game.campaign.is_some()
            && !game.phase.finished()
            && w.mutations_enabled()
            && w.bionics_enabled()
            && PowersPage::available(w).contains(&self.page)
            && self.index < count.max(1)
            && self.aim.map_or(true, |p| self.ground_target(w, p))
            && (!self.typing || (count > 0 && self.amount.is_none() && self.target == 0))
            && (self.amount.is_none() || (self.page == PowersPage::Fuel && count > 0))
            && (self.target == 0
                || (self.page == PowersPage::Spells
                    && count > 0
                    && self.target < Self::targets(w).len()))
    }

    fn apply(self, game: &mut Mission) -> Result<String> {
        use PowersPage::*;
        let mut next = game.world.clone();
        next.clear_action_feedback();
        let start = next.elapsed_moves();
        let mut command = format!("0{}{}", self.page.key(), self.index + 1);
        let mut report = PowersReport {
            action: self.page,
            moves: 0,
            complete: true,
            units: 0,
            hits: 0,
            healed: 0,
            experience: None,
            self_damage: None,
            fuel_j: None,
        };
        match self.page {
            Mutations => anyhow::bail!("traits are automatic"),
            Doses | Install | Fuel => {
                let item = self
                    .items(&next)
                    .get(self.index)
                    .copied()
                    .context("no eligible item")?;
                match self.page {
                    Doses => {
                        ensure!(
                            matches!(next.apply(Action::Consume(item.id)), Outcome::Consumed(_)),
                            "cannot consume this dose"
                        );
                        report.units = next.mutations().count() as u32;
                    }
                    Install => report.complete = next.install_bionic(item.id)?,
                    Fuel => {
                        if let Some(amount) = self.amount {
                            ensure!(amount > 0, "enter positive charges");
                            command.push_str(&format!("*{amount}"));
                        }
                        let unit = next.liquid_fuel_j(item.id).unwrap_or(1000);
                        report.units =
                            next.fuel_bionics(item.id, self.amount.unwrap_or(u32::MAX))?;
                        report.fuel_j = next
                            .surgery_enabled()
                            .then_some(u64::from(unit) * u64::from(report.units));
                    }
                    _ => unreachable!(),
                }
            }
            Grid => report.units = next.charge_implant_grid(u32::MAX)?,
            Remove => {
                let (implant, _) = next
                    .installed_bionics()
                    .nth(self.index)
                    .context("no implant")?;
                report.complete = next.uninstall_bionic(&implant.id)?.is_some();
            }
            Implants => {
                let (implant, _) = next
                    .installed_bionics()
                    .nth(self.index)
                    .context("no implant")?;
                ensure!(next.bionic_switchable(implant), "passive implant");
                let on = !next.bionic_active(&implant.id);
                next.set_bionic(&implant.id, on)?;
                report.units = u32::from(on);
            }
            Books => {
                let (id, spell) = Self::lessons(&next)
                    .get(self.index)
                    .copied()
                    .context("no lesson")?;
                let name = spell.to_owned();
                let before = next.spell_progress(&name);
                report.complete = next.study_spell(id, &name)?;
                report.experience =
                    before.and_then(|old| next.spell_progress(&name).map(|p| p.xp - old.xp));
            }
            Spells => {
                let (spell, _) = next
                    .known_spells()
                    .nth(self.index)
                    .context("no known spell")?;
                let target = if let Some(p) = self.aim {
                    let origin = next.player();
                    command.push_str(
                        &(if p.x < origin.x { "h" } else { "l" })
                            .repeat(usize::from(p.x.abs_diff(origin.x))),
                    );
                    command.push_str(
                        &(if p.y < origin.y { "u" } else { "n" })
                            .repeat(usize::from(p.y.abs_diff(origin.y))),
                    );
                    p
                } else {
                    command.push_str(&";".repeat(self.target));
                    *Self::targets(&next)
                        .get(self.target)
                        .context("invalid target")?
                };
                let result = next.cast_spell(&spell.id, target)?;
                report.complete = result.success;
                report.experience = next.spell_progression().then_some(result.experience);
                report.self_damage = (result.self_damage > 0).then_some(result.self_damage);
                report.units = result
                    .hits
                    .iter()
                    .map(|hit| u32::from(hit.damage.dealt))
                    .sum();
                report.hits = result.hits.len();
                report.healed = result.healed;
            }
        }
        command.push('.');
        report.moves = next.elapsed_moves() - start;
        game.world = next;
        game.last = None;
        if game.world.hp() == 0 {
            game.phase = Phase::Dead;
        }
        game.clear_work_reports();
        let campaign = game.campaign.as_mut().expect("campaign");
        campaign.powers_report = Some(report);
        Ok(command)
    }
}

impl Session<'_> {
    pub(super) fn begin_powers(&mut self) -> Result<()> {
        ensure!(
            self.mission.campaign.is_some()
                && self.mission.world.mutations_enabled()
                && self.mission.world.bionics_enabled()
                && !self.mission.phase.finished(),
            "powers unavailable"
        );
        self.cancel();
        self.mode = Mode::Powers;
        Ok(())
    }
    pub(super) fn powers_key(&mut self, key: char) -> Result<()> {
        let menu = &mut self.powers;
        menu.blocked = false;
        let tabs = PowersPage::available(&self.mission.world);
        if let Some(&page) = tabs.iter().find(|p| p.key() == key) {
            *menu = PowersMenu {
                page,
                ..Default::default()
            };
            return Ok(());
        }
        let world = &self.mission.world;
        let count = menu.len(world);
        match key {
            '0' if !menu.typing && menu.amount.is_none() => self.cancel(),
            '[' | ']' => {
                let pos = tabs.iter().position(|&p| p == menu.page).expect("page");
                let next = (pos + if key == '[' { tabs.len() - 1 } else { 1 }) % tabs.len();
                *menu = PowersMenu {
                    page: tabs[next],
                    ..Default::default()
                };
            }
            'j' | 'k' if count > 0 => {
                let index = (menu.index + if key == 'k' { count - 1 } else { 1 }) % count;
                *menu = PowersMenu {
                    page: menu.page,
                    index,
                    ..Default::default()
                };
            }
            'h' | 'l' | 'u' | 'n' if menu.page == PowersPage::Spells && count > 0 => {
                let direction = match key {
                    'h' => Direction::West,
                    'l' => Direction::East,
                    'u' => Direction::North,
                    _ => Direction::South,
                };
                let aim = menu
                    .aim
                    .unwrap_or(world.player())
                    .neighbor(direction)
                    .context("outside map")?;
                let next = PowersMenu {
                    aim: Some(aim),
                    typing: false,
                    target: 0,
                    ..*menu
                };
                ensure!(next.ground_target(world, aim), "spell cannot aim there");
                *menu = next;
            }
            ',' | ';' if menu.page == PowersPage::Spells && count > 0 => {
                menu.aim = None;
                let n = PowersMenu::targets(world).len();
                menu.target = (menu.target + if key == ',' { n - 1 } else { 1 }) % n;
                menu.typing = false;
            }
            '*' if menu.page == PowersPage::Fuel && count > 0 => {
                menu.amount = Some(0);
                menu.typing = false;
            }
            '\u{8}' if menu.amount.is_some() => {
                menu.amount = menu.amount.map(|n| n / 10).filter(|&n| n > 0)
            }
            '0'..='9' => {
                let digit = key as u32 - '0' as u32;
                if let Some(amount) = menu.amount {
                    menu.amount = Some(
                        amount
                            .checked_mul(10)
                            .and_then(|v| v.checked_add(digit))
                            .context("too many charges")?,
                    );
                } else {
                    let row = if menu.typing {
                        (menu.index + 1) * 10
                    } else {
                        0
                    } + digit as usize;
                    ensure!((1..=count).contains(&row), "invalid powers row");
                    menu.index = row - 1;
                    menu.aim = None;
                    menu.target = 0;
                    menu.typing = true;
                }
            }
            '.' => {
                let result = menu.apply(&mut self.mission);
                menu.blocked = result.is_err();
                let command = result?;
                self.cancel();
                self.legacy_pickup = None;
                self.commands.truncate(self.committed);
                self.commands.push_str(&command);
                self.commit_commands();
            }
            _ => anyhow::bail!("choose an ability or device"),
        }
        Ok(())
    }
}

impl PowersMenu {
    /// Report only what the visible menu can select. In particular, do not
    /// reveal a hidden creature by including it in the target list.
    pub(crate) fn info(self, world: &World) -> serde_json::Value {
        use serde_json::json;
        use PowersPage::*;
        let mut menu = json!(self);
        menu["matches"] = json!(self.len(world));
        match self.page {
            Mutations => menu["id"] = json!(world.mutations().nth(self.index).map(|m| &m.id)),
            Grid => menu["limit_kj"] = json!(world.implant_grid_limit()),
            Implants | Remove => {
                menu["id"] = json!(world
                    .installed_bionics()
                    .nth(self.index)
                    .map(|(b, _)| &b.id));
                if self.page == Remove {
                    menu["operation"] = json!(menu["id"]
                        .as_str()
                        .and_then(|id| world.surgery_preview(id, true).ok()));
                }
            }
            Books => {
                if let Some((book, spell)) = Self::lessons(world).get(self.index) {
                    menu["book"] = json!(book);
                    menu["spell"] = json!(spell);
                    if world.spell_progression() {
                        menu["progress"] = json!(world.spell_progress(spell));
                        menu["moves"] = json!(world.spell_study_time(spell));
                        menu["can_read"] = json!(world.can_read_spellbook());
                    }
                }
            }
            Spells => {
                if let Some((spell, level)) = world.known_spells().nth(self.index) {
                    let targets = Self::targets(world);
                    let p = self.aim.unwrap_or(targets[self.target]);
                    menu["spell"] = json!(spell.id);
                    menu["level"] = json!(level);
                    menu["position"] = json!(p);
                    menu["targets"] = json!(targets.len());
                    menu["preview"] = json!(world.preview_spell(&spell.id, p).ok());
                    if let Some(rules) = &spell.rules {
                        menu["progress"] = json!(world.spell_progress(&spell.id));
                        menu["shape"] = json!(rules.shape);
                        menu["duration_seconds"] = json!(rules.duration(level));
                        menu["status"] = json!(rules.status);
                        menu["components"] = json!(rules.components);
                        menu["affected"] = json!(world.spell_targets(&spell.id, p).ok());
                    }
                }
            }
            Doses | Install | Fuel => {
                if let Some(item) = self.items(world).get(self.index) {
                    menu["instance"] = json!(item.id);
                    menu["id"] = json!(world.item_id(item.kind));
                    if world.surgery_enabled() && self.page == Install {
                        menu["operation"] =
                            json!(world.surgery_preview(world.item_id(item.kind), false).ok());
                    }
                    if world.surgery_enabled() && self.page == Fuel {
                        menu["unit_j"] = json!(world.liquid_fuel_j(item.id).unwrap_or(1000));
                    }
                }
            }
        }
        menu
    }
}

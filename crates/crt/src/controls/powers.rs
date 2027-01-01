//! Installed devices and known spells are distinct from physical CBMs,
//! batteries, drink containers and books. Selection never advances the clock.

use super::{Mode, Session, TacticsMenu};
use crate::mission::{Mission, Phase};
use anyhow::{ensure, Context, Result};
use crt_core::{Action, Direction, ItemInstance, Outcome, Point, SpellPracticeDuration, World};
use serde::{Deserialize, Serialize};

pub(super) mod blood;
mod body;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowersPage {
    #[default]
    Mutations,
    Abilities,
    Purify,
    Doses,
    Implants,
    Install,
    Fuel,
    Remove,
    Sterilize,
    Grid,
    Spells,
    Books,
}

/// BN records the active learning task by spell, without an item ID.
/// Append it after carried books so every physical book keeps its number.
pub(crate) enum BookLesson<'a> {
    Manual { book: u64, spell: &'a str },
    Resume(crt_core::PendingSpellStudy<'a>),
}

impl PowersPage {
    fn available(world: &World) -> Vec<Self> {
        use PowersPage::*;
        let mut tabs = vec![Mutations];
        if world.mutation_powers_enabled() || world.split_powers().next().is_some() {
            tabs.push(Abilities)
        }
        if world.smart_purification_enabled() {
            tabs.push(Purify)
        }
        tabs.extend([Doses, Implants, Install, Fuel]);
        if world.surgery_enabled() {
            tabs.extend([Remove, Grid]);
        }
        if world.implant_fuel().is_some() {
            tabs.push(Sterilize);
        }
        if world.magic_enabled() {
            tabs.extend([Spells, Books]);
        }
        tabs
    }
    pub(crate) fn key(self) -> char {
        match self {
            Self::Mutations => 'v',
            Self::Abilities => 'a',
            Self::Purify => 'p',
            Self::Doses => 'd',
            Self::Implants => 'b',
            Self::Install => 'i',
            Self::Fuel => 'f',
            Self::Remove => 'x',
            Self::Sterilize => 'z',
            Self::Grid => 'g',
            Self::Spells => 's',
            Self::Books => 'm',
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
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
    /// The spells that a random list cast.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drawn: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PowersMenu {
    pub page: PowersPage,
    #[cfg(feature = "lua")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hair: Option<HairMenu>,
    #[cfg(feature = "lua")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<DeviceMenu>,
    pub index: usize,
    pub target: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aim: Option<Point>,
    pub amount: Option<u32>,
    /// Omit the default so other pages and older campaigns keep their shape.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) duration: Option<SpellPracticeDuration>,
    pub(super) typing: bool,
    /// The highlighted generator is waiting for its start threshold.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) choosing_start: bool,
    #[serde(skip)]
    pub blocked: bool,
    #[serde(skip)]
    pub blocked_reason: Option<&'static str>,
}

#[cfg(feature = "lua")]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HairMenu {
    tool: Option<u64>,
    pub kind: Option<i32>,
}
#[cfg(feature = "lua")]
impl HairMenu {
    pub fn rows(self, w: &World) -> Result<(String, Vec<String>)> {
        ensure!(w.has_lua_haircut(), "Lua haircut unavailable");
        if let Some(id) = self.tool {
            let menu = w.lua_hair_menu(id, self.kind)?;
            return Ok((
                menu.title,
                menu.options.into_values().map(|(s, _)| s).collect(),
            ));
        }
        ensure!(self.kind.is_none(), "invalid saved haircut menu");
        let rows = w
            .lua_hair_tools()
            .iter()
            .map(|it| {
                let mut label = format!("#{}  {}", it.id, w.item_id(it.kind));
                if let Some(n) = w
                    .item_definition(it.kind)
                    .map(|d| d.charges_per_use)
                    .filter(|n| *n > 0)
                {
                    label.push_str(&format!("  -{n} kJ"));
                }
                label
            })
            .collect();
        Ok(("Haircut tool".into(), rows))
    }
}
#[cfg(feature = "lua")]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceMenu {
    tool: Option<u64>,
    choices: [i32; 2],
}
#[cfg(feature = "lua")]
impl DeviceMenu {
    fn answers(&self) -> Result<&[i32]> {
        let n = self.choices.iter().take_while(|&&n| n > 0).count();
        ensure!(
            self.choices[n..].iter().all(|&n| n == 0),
            "invalid device choices"
        );
        Ok(&self.choices[..n])
    }
    pub fn rows(self, w: &World) -> Result<(String, Vec<String>)> {
        let (title, options, _) = self.preview(w, 0)?;
        Ok((title, options))
    }

    pub(crate) fn preview(self, w: &World, index: usize) -> Result<(String, Vec<String>, String)> {
        ensure!(w.has_lua_devices(), "Lua devices unavailable");
        let choices = self.answers()?;
        if let Some(id) = self.tool {
            let menu = w
                .clone()
                .lua_use_device(id, choices)?
                .context("invalid saved Lua submenu")?;
            let description = menu
                .options
                .values()
                .nth(index)
                .map(|(_, d)| d.clone())
                .unwrap_or_default();
            return Ok((
                menu.title,
                menu.options.into_values().map(|(s, _)| s).collect(),
                description,
            ));
        }
        ensure!(choices.is_empty(), "missing Lua device");
        Ok((
            "Lua devices".into(),
            w.lua_devices()
                .iter()
                .map(|it| {
                    let mut label = format!("#{}  {}", it.id, w.item_id(it.kind));
                    if let Some(p) = it.position {
                        label.push_str(&format!("  ({}, {})", p.x, p.y));
                    }
                    label
                })
                .collect(),
            String::new(),
        ))
    }
}
impl PowersReport {
    /// A finished action of this page that has done nothing yet.
    pub(super) fn of(action: PowersPage) -> Self {
        Self {
            action,
            moves: 0,
            complete: true,
            units: 0,
            hits: 0,
            healed: 0,
            experience: None,
            self_damage: None,
            fuel_j: None,
            drawn: Vec::new(),
        }
    }

    pub(crate) fn blood_analysis(&self) -> bool {
        self.action == PowersPage::Implants && self.units == blood::RESULT
    }

    fn drawn_from(&self, list: &crt_core::Spell) -> bool {
        list.effect == Some(crt_core::SpellEffect::Wonder)
            && list.rules.as_ref().is_some_and(|rules| {
                self.drawn
                    .iter()
                    .all(|id| rules.followups().any(|(entry, _)| entry == id))
            })
    }

    pub(crate) fn valid(&self, world: &World) -> bool {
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
            && (self.drawn.is_empty()
                || (self.action == Spells
                    && self.complete
                    && world.known_spells().any(|(s, _)| self.drawn_from(s))))
            && match self.fuel_j {
                Some(n) => self.action == Fuel && world.surgery_enabled() && n > 0,
                None => self.action != Fuel || !world.surgery_enabled(),
            }
            && match self.action {
                #[cfg(feature = "lua")]
                Mutations if world.has_lua_haircut() => plain && self.units == 1 && self.moves > 0,
                Mutations => false,
                Abilities => {
                    plain
                        && self.complete
                        && self.units <= 2
                        && (self.moves == 0 || self.units == 2)
                        && (world.mutation_powers().next().is_some()
                            || world.split_powers().next().is_some())
                }
                // Unit 3 is a draw of water, which counts its charges as hits.
                Implants => {
                    self.healed == 0
                        && (self.hits > 0) == (self.units == 3)
                        && self.complete
                        && (self.units <= 4
                            || self.blood_analysis()
                                && self.moves == 0
                                && world.has_blood_analyzer())
                        && (self.moves == 0 || self.units >= 2)
                }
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
                Sterilize => {
                    plain && self.units == 0 && self.moves > 0 && world.implant_fuel().is_some()
                }
                Install | Books => plain && self.units == 0 && self.moves > 0,
                Remove => false,
                Purify => {
                    plain
                        && self.complete
                        && self.moves > 0
                        && self.units == 1
                        && world.last_purified().is_some()
                }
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
                        && (self.healed == 0
                            || self.units == 0 && self.hits == 0
                            || world.map().catalog().extended_spells())
                }
            }
    }
}

impl PowersMenu {
    /// A single-digit Lua list has no row 10, so zero can still cancel
    /// after a numbered selection. Longer lists need zero for row input.
    #[cfg(feature = "lua")]
    pub(crate) fn short_lua_list(self, count: usize) -> bool {
        count < 10 && (self.device.is_some() || self.hair.is_some())
    }

    pub fn targets(world: &World) -> Vec<Point> {
        std::iter::once(world.player())
            .chain(TacticsMenu::visible(world).into_iter().map(|m| m.position))
            .chain(
                world
                    .npcs()
                    .filter(|n| {
                        world.arcana_enabled()
                            && n.alive()
                            && !n.hostile
                            && n.zone == world.active_zone()
                            && world.can_see(n.position)
                    })
                    .map(|n| n.position),
            )
            .collect()
    }

    /// Keep direct spells at their old number when a class supplies bonus
    /// spells. The catalog order within each group is stable across reloads.
    pub(crate) fn spells<'w, 'a: 'w>(
        world: &'w World<'a>,
    ) -> impl Iterator<Item = (&'a crt_core::Spell, u8)> + 'w {
        [false, true].into_iter().flat_map(move |bonus| {
            world
                .known_spells()
                .filter(move |(spell, _)| world.is_class_bonus_spell(&spell.id) == bonus)
        })
    }

    fn ground_target(self, w: &World, p: Point) -> bool {
        if self.page == PowersPage::Implants {
            return self.bionic_square(w, p);
        }
        if self.page == PowersPage::Abilities {
            return self.barbs_ground(w, p);
        }
        let origin = w.player();
        self.page == PowersPage::Spells
            && w.spell_progression()
            && !self.typing
            && self.target == 0
            && w.map().at(p).is_some()
            && Self::spells(w).nth(self.index).is_some_and(|(s, lv)| {
                s.targets.contains("ground")
                    && s.range(lv) > 0
                    && p.x.abs_diff(origin.x).max(p.y.abs_diff(origin.y)) <= s.range(lv)
            })
    }

    /// Known spells below their cap remain available for practice in new campaigns.
    /// Older sessions retain the original order and hide known spells.
    pub(crate) fn lessons<'a>(world: &'a World) -> Vec<BookLesson<'a>> {
        let mut entries = Vec::new();
        for item in world.instances().filter(|it| it.position.is_none()) {
            let Some(def) = world.item_definition(item.kind) else {
                continue;
            };
            for id in &def.teaches_spells {
                if world.can_study_spell(id) {
                    entries.push(BookLesson::Manual {
                        book: item.id,
                        spell: id,
                    });
                }
            }
        }
        if let Some(study) = world.pending_spell_study() {
            entries.push(BookLesson::Resume(study));
        }
        entries
    }

    /// Only a carried manual teaching a known spell offers a new session.
    /// A native reading already has a goal, even when its spell is known.
    pub(crate) fn practice_duration(self, world: &World) -> Option<SpellPracticeDuration> {
        if self.page != PowersPage::Books || !world.book_practice_enabled() {
            return None;
        }
        match Self::lessons(world).get(self.index)? {
            BookLesson::Manual { spell, .. } if world.spell_progress(spell).is_some() => {
                Some(self.duration.unwrap_or_default())
            }
            _ => None,
        }
    }

    fn duration_index(duration: SpellPracticeDuration) -> usize {
        SpellPracticeDuration::ALL
            .iter()
            .position(|&d| d == duration)
            .expect("every practice duration has a menu entry")
    }

    pub fn items(self, world: &World) -> Vec<ItemInstance> {
        world
            .instances()
            .filter(|it| {
                it.position.is_none()
                    && match self.page {
                        PowersPage::Doses => {
                            world.injection(it.id).is_some()
                                || world
                                    .food(it.id)
                                    .and_then(|food| world.item_definition(food.kind))
                                    .is_some_and(|def| def.mutagen.is_some())
                        }
                        PowersPage::Install => world.implant_item(it.id).is_some(),
                        PowersPage::Sterilize => world.nonsterile_cbm(it.id),
                        PowersPage::Fuel => {
                            world.battery(it.id).is_some_and(|cell| cell.charges > 0)
                                || world.liquid_fuel_j(it.id).is_some()
                                || world.reactor_fuel(it.id).is_some()
                        }
                        _ => false,
                    }
            })
            .collect()
    }

    pub fn len(self, world: &World) -> usize {
        #[cfg(feature = "lua")]
        if let Some(d) = self.device {
            return d.rows(world).map_or(0, |(_, rows)| rows.len());
        }
        #[cfg(feature = "lua")]
        if let Some(h) = self.hair {
            return h.rows(world).map_or(0, |(_, rows)| rows.len());
        }
        use PowersPage::*;
        match self.page {
            Mutations => world.mutations().count(),
            Abilities => world.mutation_powers().count() + world.split_powers().count(),
            Purify => world.purification_targets().len(),
            Implants | Remove => world.installed_bionics().count(),
            Grid => usize::from(world.implant_grid_limit() > 0),
            Spells => world.known_spells().count(),
            Books => Self::lessons(world).len(),
            Doses | Install | Sterilize | Fuel => self.items(world).len(),
        }
    }

    pub fn valid(&self, game: &Mission, mode: Mode) -> bool {
        if mode != Mode::Powers {
            return *self == Self::default();
        }
        let w = &game.world;
        #[cfg(feature = "lua")]
        if let Some(h) = self.hair {
            if self.page != PowersPage::Mutations || h.rows(w).is_err() {
                return false;
            }
        }
        #[cfg(feature = "lua")]
        if let Some(d) = self.device {
            if self.hair.is_some() || self.page != PowersPage::Mutations || d.rows(w).is_err() {
                return false;
            }
        }
        let count = self.len(w);
        game.campaign.is_some()
            && !game.phase.finished()
            && w.mutations_enabled()
            && w.bionics_enabled()
            && PowersPage::available(w).contains(&self.page)
            && self.index < count.max(1)
            && (!self.choosing_start
                || (self.page == PowersPage::Implants
                    && !self.typing
                    && w.installed_bionics().nth(self.index).is_some_and(|(b, _)| {
                        w.bionic_fuel_saving(&b.id).is_some()
                            && w.bionic_auto_start(&b.id).is_none()
                    })))
            && self.aim.map_or(true, |p| self.ground_target(w, p))
            && self.duration.map_or(true, |duration| {
                !self.typing
                    && duration != SpellPracticeDuration::default()
                    && self.practice_duration(w).is_some()
            })
            && (!self.typing || (count > 0 && self.amount.is_none() && self.target == 0))
            && (self.amount.is_none() || (self.page == PowersPage::Fuel && count > 0))
            && (self.target == 0
                || self.barb_targets(w).is_some_and(|t| self.target < t.len())
                || ((self.page == PowersPage::Spells
                    || self.bionic_aim(w) == Some(crt_core::BionicAim::Square))
                    && count > 0
                    && self.target < Self::targets(w).len()))
    }

    fn apply(self, game: &mut Mission) -> Result<String> {
        use PowersPage::*;
        let mut next = game.world.clone();
        next.clear_action_feedback();
        let start = next.elapsed_moves();
        let mut command = format!("0{}{}", self.page.key(), self.index + 1);
        let mut report = PowersReport::of(self.page);
        match self.page {
            Mutations => anyhow::bail!("traits are automatic"),
            Purify => {
                let target = *next
                    .purification_targets()
                    .get(self.index)
                    .context("no eligible mutation")?;
                let shot = next.smart_purifier().context("no smart shot")?;
                next.purify_mutation(shot, target)?;
                report.units = 1;
            }
            Abilities if self.body_row(&next).is_some() => {
                let id = self.body_row(&next).expect("checked");
                self.use_body(&mut next, id, &mut command)?;
                report.units = 2;
            }
            Abilities => {
                let (id, power) = next
                    .mutation_powers()
                    .nth(self.index)
                    .context("no active mutation")?;
                next.use_mutation(id)?;
                report.units = if power.toggle() {
                    u32::from(next.mutation_powered(id))
                } else {
                    2
                };
            }
            Doses | Install | Sterilize | Fuel => {
                let item = self
                    .items(&next)
                    .get(self.index)
                    .copied()
                    .context("no eligible item")?;
                match self.page {
                    Doses => {
                        if next.injection(item.id).is_some() {
                            next.inject_mutagen(item.id)?;
                        } else {
                            ensure!(
                                matches!(
                                    next.apply(Action::ConsumeAnyway(item.id)),
                                    Outcome::Consumed(_)
                                ),
                                "cannot consume this dose"
                            );
                        }
                        report.units = next.mutations().count() as u32;
                    }
                    Install => report.complete = next.install_bionic(item.id)?,
                    Sterilize => report.complete = next.sterilize_cbm(item.id)?,
                    Fuel => {
                        if let Some(amount) = self.amount {
                            ensure!(amount > 0, "enter positive charges");
                            command.push_str(&format!("*{amount}"));
                        }
                        let unit = next
                            .liquid_fuel_j(item.id)
                            .or_else(|| {
                                next.reactor_fuel(item.id).map(|(n, j)| n.saturating_mul(j))
                            })
                            .unwrap_or(1000);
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
            Implants
                if next
                    .installed_bionics()
                    .nth(self.index)
                    .is_some_and(|(b, _)| next.bionic_use(&b.id).is_some()) =>
            {
                let (implant, _) = next
                    .installed_bionics()
                    .nth(self.index)
                    .context("no implant")?;
                self.run_bionic(&mut next, &implant.id, &mut command)?;
                report.units = 4;
            }
            Implants => {
                let (implant, _) = next
                    .installed_bionics()
                    .nth(self.index)
                    .context("no implant")?;
                if !next.bionic_runs(implant) {
                    ensure!(next.bionic_switchable(implant), "passive implant");
                    let on = !next.bionic_active(&implant.id);
                    next.set_bionic(&implant.id, on)?;
                    report.units = u32::from(on);
                } else if implant.id == "bio_blood_anal" {
                    next.analyze_blood_implant()?;
                    report.units = blood::RESULT;
                } else if implant.id == "bio_water_extractor" {
                    // The first body; the list of its own chooses among more.
                    let player = next.player();
                    let slot = next
                        .corpses()
                        .find(|c| c.position == player && next.water_in(c) > 0)
                        .context("no body on this square")?
                        .slot;
                    report.hits = next.extract_water(slot)?.into();
                    report.units = 3;
                } else {
                    next.filter_blood()?;
                    report.units = 2;
                }
            }
            Books => {
                let (book, name) = match Self::lessons(&next)
                    .into_iter()
                    .nth(self.index)
                    .context("no lesson")?
                {
                    BookLesson::Manual { book, spell } => (Some(book), spell.to_owned()),
                    BookLesson::Resume(study) => (None, study.spell.to_owned()),
                };
                // BN already included XP from earlier turns in the saved spell.
                let before = next.spell_progress(&name);
                report.complete = if let Some(book) = book {
                    if let Some(duration) = self.practice_duration(&next) {
                        // Record the shortest path from the default menu choice.
                        let steps = Self::duration_index(duration);
                        let back = SpellPracticeDuration::ALL.len() - steps;
                        if steps <= back {
                            command.push_str(&";".repeat(steps));
                        } else {
                            command.push_str(&",".repeat(back));
                        }
                        next.practice_from_book(book, &name, duration)?
                    } else {
                        next.study_spell(book, &name)?
                    }
                } else {
                    command = "0me".into();
                    next.resume_spell_study()?
                };
                report.experience =
                    before.and_then(|old| next.spell_progress(&name).map(|p| p.xp - old.xp));
            }
            Spells => {
                let (spell, _) = Self::spells(&next)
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
                    .flat_map(|hit| std::iter::once(&hit.damage).chain(&hit.additional_damage))
                    .map(|row| u32::from(row.dealt))
                    .sum();
                report.hits = result.hits.len();
                report.healed = result.healed;
                report.drawn = result.drawn;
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
    /// The operation page with this CBM selected. It shows the chance and asks.
    pub(super) fn open_implant(&mut self, item: u64) {
        if self.begin_powers().is_err() {
            return;
        }
        let mut menu = PowersMenu {
            page: PowersPage::Install,
            ..Default::default()
        };
        let rows = menu.items(&self.mission.world);
        menu.index = rows.iter().position(|it| it.id == item).unwrap_or(0);
        self.powers = menu;
    }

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
    #[cfg(feature = "lua")]
    fn haircut_key(&mut self, mut h: HairMenu) -> Result<()> {
        let w = &self.mission.world;
        let tools = w.lua_hair_tools();
        let row = self.powers.index + 1;
        if let (Some(tool), Some(kind)) = (h.tool, h.kind) {
            let which = tools
                .iter()
                .position(|it| it.id == tool)
                .context("missing haircut tool")?
                + 1;
            let start = w.elapsed_moves();
            if let Some(complete) =
                self.mission
                    .world
                    .lua_haircut(tool, kind, i32::try_from(row)?)?
            {
                let game = &mut self.mission;
                game.last = None;
                game.clear_work_reports();
                if game.world.hp() == 0 {
                    game.phase = Phase::Dead;
                }
                game.campaign.as_mut().expect("powers").powers_report = Some(PowersReport {
                    action: PowersPage::Mutations,
                    complete,
                    moves: game.world.elapsed_moves() - start,
                    units: 1,
                    hits: 0,
                    experience: None,
                    self_damage: None,
                    fuel_j: None,
                    drawn: Vec::new(),
                    healed: 0,
                });
                self.legacy_pickup = None;
                self.commands.truncate(self.committed);
                self.commands.push_str(&format!("0h{which}.{kind}.{row}."));
                self.commit_commands();
            }
            self.cancel();
            return Ok(());
        }
        if h.tool.is_none() {
            h.tool = Some(tools.get(row - 1).context("no haircut tool")?.id);
        } else {
            h.kind = Some(i32::try_from(row)?);
        }
        h.rows(w)?;
        self.powers = PowersMenu {
            hair: Some(h),
            ..Default::default()
        };
        Ok(())
    }
    #[cfg(feature = "lua")]
    fn device_key(&mut self, mut d: DeviceMenu) -> Result<()> {
        let w = &mut self.mission.world;
        let devices = w.lua_devices();
        let row = self.powers.index;
        let mut choices = d.answers()?.to_vec();
        let id = if let Some(id) = d.tool {
            choices.push(i32::try_from(row + 1)?);
            id
        } else {
            devices.get(row).context("no available device")?.id
        };
        let number = devices
            .iter()
            .position(|it| it.id == id)
            .context("missing Lua device")?
            + 1;
        let (menu, committed) = w.lua_device_command(id, &choices)?;
        if menu.is_some() {
            ensure!(choices.len() <= d.choices.len(), "too many device choices");
            d.tool = Some(id);
            d.choices[..choices.len()].copy_from_slice(&choices);
            self.powers = PowersMenu {
                device: Some(d),
                ..Default::default()
            };
            return Ok(());
        }
        if committed {
            if w.hp() == 0 {
                self.mission.phase = Phase::Dead;
            }
            self.mission.last = None;
            self.mission.clear_work_reports();
            self.legacy_pickup = None;
            self.commands.truncate(self.committed);
            self.commands.push_str(&format!("0u{number}."));
            for n in choices {
                self.commands.push_str(&format!("{n}."));
            }
            self.commit_commands();
        }
        self.cancel();
        Ok(())
    }
    pub(super) fn powers_key(&mut self, key: char) -> Result<()> {
        #[cfg(feature = "lua")]
        if key == 'c'
            && self.powers.page == PowersPage::Mutations
            && self.powers.device.is_none()
            && self.powers.hair.is_none()
        {
            if let Some(enabled) = self.mission.world.lua_civilian_pulping() {
                self.mission.world.set_lua_civilian_pulping(!enabled)?;
                self.commands.truncate(self.committed);
                self.commands.push_str("0c");
                self.commit_setting();
                self.cancel();
                return Ok(());
            }
        }
        #[cfg(feature = "lua")]
        if key == 'u'
            && self.powers.page == PowersPage::Mutations
            && self.mission.world.has_lua_devices()
        {
            self.powers = PowersMenu {
                device: Some(DeviceMenu::default()),
                ..Default::default()
            };
            return Ok(());
        }
        #[cfg(feature = "lua")]
        if let ('.', Some(d)) = (key, self.powers.device) {
            let result = self.device_key(d);
            self.powers.blocked = result.is_err();
            return result;
        }
        #[cfg(feature = "lua")]
        if key == 'h'
            && self.powers.page == PowersPage::Mutations
            && self.mission.world.has_lua_haircut()
        {
            self.powers = PowersMenu {
                hair: Some(HairMenu::default()),
                ..Default::default()
            };
            return Ok(());
        }
        #[cfg(feature = "lua")]
        if let ('.', Some(h)) = (key, self.powers.hair) {
            let result = self.haircut_key(h);
            self.powers.blocked = result.is_err();
            return result;
        }
        let menu = &mut self.powers;
        menu.blocked = false;
        menu.blocked_reason = None;
        if menu.page == PowersPage::Implants
            && (menu.choosing_start || matches!(key, 'S' | 'H' | 'A'))
        {
            return self.bionic_setting(key);
        }
        // P is reserved for saving in both live clients. Preserve the old
        // selection key and canonical command spelling in replay files.
        let key = if key == 'y' {
            PowersPage::Purify.key()
        } else {
            key
        };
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
            #[cfg(feature = "lua")]
            '0' if menu.short_lua_list(count) => self.cancel(),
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
                    #[cfg(feature = "lua")]
                    hair: menu.hair,
                    #[cfg(feature = "lua")]
                    device: menu.device,
                    index,
                    ..Default::default()
                };
            }
            'e' if menu.page == PowersPage::Books && world.pending_spell_study().is_some() => {
                *menu = PowersMenu {
                    page: PowersPage::Books,
                    index: count - 1,
                    ..Default::default()
                };
            }
            'h' | 'l' | 'u' | 'n'
                if count > 0
                    && (menu.page == PowersPage::Spells
                        || menu.bionic_aim(world).is_some()
                        || menu.barb_targets(world).is_some()) =>
            {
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
                ensure!(next.ground_target(world, aim), "cannot aim there");
                *menu = next;
            }
            ',' | ';' if menu.page == PowersPage::Books => {
                let current = menu
                    .practice_duration(world)
                    .context("no practice duration")?;
                let choices = SpellPracticeDuration::ALL;
                let offset = if key == ',' { choices.len() - 1 } else { 1 };
                let next = (PowersMenu::duration_index(current) + offset) % choices.len();
                menu.duration = (next != 0).then_some(choices[next]);
                menu.typing = false;
            }
            ',' | ';'
                if count > 0
                    && (menu.page == PowersPage::Spells
                        || menu.bionic_aim(world) == Some(crt_core::BionicAim::Square)
                        || menu.barb_targets(world).is_some()) =>
            {
                menu.aim = None;
                let n = menu
                    .barb_targets(world)
                    .map_or_else(|| PowersMenu::targets(world).len(), |t| t.len());
                ensure!(n > 0, "no target in range");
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
                    let typed = if menu.typing {
                        (menu.index + 1) * 10 + digit as usize
                    } else {
                        digit as usize
                    };
                    let row = if (1..=count).contains(&typed) {
                        typed
                    } else if (1..=count).contains(&(digit as usize)) {
                        digit as usize
                    } else {
                        typed
                    };
                    ensure!((1..=count).contains(&row), "invalid powers row");
                    menu.index = row - 1;
                    menu.duration = None;
                    menu.aim = None;
                    menu.target = 0;
                    menu.typing = true;
                }
            }
            '.' if menu.page == PowersPage::Implants
                && world
                    .installed_bionics()
                    .nth(menu.index)
                    .is_some_and(|(b, _)| b.id == "bio_minirose")
                && world.minirose_asks() =>
            {
                self.open_panel(super::minirose::ID)?;
            }
            // A translocation spell asks for its gate first.
            '.' if menu.travels(world) => self.open_panel(super::translocator::ID)?,
            '.' | '+' if key == '.' || menu.gun_aims(world) => {
                let look = super::rest::Look::new(world);
                let result = if key == '+' {
                    menu.aim_implant(&mut self.mission)
                } else {
                    menu.apply(&mut self.mission)
                };
                menu.blocked = result.is_err();
                menu.blocked_reason = if count > 0 && menu.page == PowersPage::Implants {
                    result.as_ref().err().and_then(|err| {
                        let msg = err.to_string().to_ascii_lowercase();
                        if msg.contains("passive") {
                            Some("passive")
                        } else if msg.contains("power")
                            || msg.contains("energy")
                            || msg.contains("mana")
                        {
                            Some("power")
                        } else if msg.contains("no body")
                            || msg.contains("no target")
                            || msg.contains("invalid target")
                        {
                            Some("target")
                        } else {
                            None
                        }
                    })
                } else {
                    None
                };
                let command = result?;
                self.cancel();
                self.legacy_pickup = None;
                self.commands.truncate(self.committed);
                self.commands.push_str(&command);
                self.commit_commands();
                self.follow_work(look, Default::default());
                if (blood::PANEL.available)(self) {
                    self.open_panel(blood::PANEL.id)?;
                }
            }
            _ => anyhow::bail!("choose an ability or device"),
        }
        Ok(())
    }
}

impl PowersMenu {
    fn travels(self, world: &World) -> bool {
        self.page == PowersPage::Spells
            && world.in_wave(crt_core::gates::SM_TRANSLOCATOR)
            && Self::spells(world)
                .nth(self.index)
                .is_some_and(|(spell, _)| world.translocation_spells().any(|it| it.id == spell.id))
    }

    /// Report only what the visible menu can select. In particular, do not
    /// reveal a hidden creature by including it in the target list.
    pub(crate) fn info(self, world: &World) -> serde_json::Value {
        use serde_json::json;
        use PowersPage::*;
        let mut menu = json!(self);
        menu["matches"] = json!(self.len(world));
        #[cfg(feature = "lua")]
        if self.page == Mutations {
            if let Some(enabled) = world.lua_civilian_pulping() {
                menu["civilian_pulping"] = json!(enabled);
            }
        }
        #[cfg(feature = "lua")]
        if let Some(d) = self.device {
            if let Ok((title, rows)) = d.rows(world) {
                menu["title"] = json!(title);
                menu["options"] = json!(rows);
            }
            return menu;
        }
        #[cfg(feature = "lua")]
        if let Some(h) = self.hair {
            if let Ok((title, rows)) = h.rows(world) {
                menu["title"] = json!(title);
                menu["options"] = json!(rows);
            }
            return menu;
        }
        match self.page {
            Mutations => menu["id"] = json!(world.mutations().nth(self.index).map(|m| &m.id)),
            Purify => {
                let targets = world.purification_targets();
                let target = targets.get(self.index);
                let shot = world.smart_purifier();
                let cost = shot
                    .zip(target)
                    .and_then(|(id, name)| world.purification_preview(id, name));
                menu["id"] = json!(target);
                menu["instance"] = json!(shot);
                menu["moves"] = json!(cost.map(|c| c.moves));
                menu["preview"] = json!(cost);
                menu["accepts_mutagen"] = json!(world.accepts_mutagen());
            }
            Abilities => {
                if let Some((id, power)) = world.mutation_powers().nth(self.index) {
                    menu["id"] = json!(id);
                    menu["power"] = json!(power);
                    menu["powered"] = json!(world.mutation_powered(id));
                    menu["moves"] = json!(world.mutation_use_cost(id));
                    menu["upkeep_in"] = json!(world.mutation_upkeep_in(id));
                }
            }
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
                let lessons = Self::lessons(world);
                if matches!(lessons.last(), Some(BookLesson::Resume(_))) {
                    menu["resume_row"] = json!(lessons.len());
                }
                match lessons.get(self.index) {
                    Some(BookLesson::Manual { book, spell }) => {
                        menu["book"] = json!(book);
                        menu["spell"] = json!(spell);
                        if world.spell_progression() {
                            menu["progress"] = json!(world.spell_progress(spell));
                            if let Some(duration) = self.practice_duration(world) {
                                menu["duration"] = json!(duration);
                                if let Some(moves) = world.book_practice_moves(duration) {
                                    menu["moves"] = json!(moves);
                                }
                            } else {
                                menu["moves"] = json!(world.spell_study_time(spell));
                            }
                            menu["can_read"] = json!(world.can_read_spellbook());
                        }
                    }
                    Some(BookLesson::Resume(study)) => {
                        menu["resume"] = json!(true);
                        menu["spell"] = json!(study.spell);
                        if let Some(practice) = study.practice {
                            menu["practice"] = json!(practice);
                            menu["progress"] = json!(world.spell_progress(study.spell));
                            menu["skill"] = json!(world
                                .map()
                                .catalog()
                                .spell(study.spell)
                                .and_then(|s| s.rules.as_ref())
                                .map(|r| &r.skill));
                        }
                        // BN keeps resetting the work counter in this mode.
                        if !study.practice.is_some_and(|p| p.until_level) {
                            menu["required"] = json!(study.required);
                            menu["remaining_work"] = json!(study.remaining);
                            menu["moves"] = json!(study.moves);
                        }
                        menu["can_read"] = json!(world.can_read_spellbook());
                    }
                    None => {}
                }
            }
            Spells => {
                if let Some((spell, level)) = Self::spells(world).nth(self.index) {
                    let targets = Self::targets(world);
                    let p = self.aim.unwrap_or(targets[self.target]);
                    menu["spell"] = json!(spell.id);
                    if world.is_class_bonus_spell(&spell.id) {
                        menu["class_bonus"] = json!(true);
                    }
                    if world.arcana_enabled() {
                        menu["companion"] =
                            json!(world.npc_at(p).filter(|n| !n.hostile).map(|n| n.id));
                        menu["product"] =
                            json!(spell.rules.as_ref().and_then(|r| r.product.as_deref()));
                        menu["field"] = json!(spell.rules.as_ref().and_then(|r| r.field_kind()));
                    }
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
                        if world.map().catalog().extended_spells() {
                            menu["followups"] = json!(rules
                                .followups()
                                .map(|(id, hit_self)| json!({"id":id,"hit_self":hit_self}))
                                .collect::<Vec<_>>());
                            menu["random_target"] = json!(spell.flags.contains("RANDOM_TARGET"));
                            menu["effect"] = json!(spell.effect);
                        }
                    }
                }
            }
            Doses | Install | Sterilize | Fuel => {
                if let Some(item) = self.items(world).get(self.index) {
                    menu["instance"] = json!(item.id);
                    menu["id"] = json!(world.item_id(item.kind));
                    if self.page == Doses {
                        if let Some(stack) = world.injection(item.id) {
                            menu["serum"] = json!(world.item_id(stack.kind));
                            menu["charges"] = json!(stack.charges);
                            menu["syringe"] = json!(world.has_syringe());
                        }
                    }
                    if self.page == Sterilize {
                        menu["method"] = json!(world.sterilization_preview(item.id));
                    }
                    if world.surgery_enabled() && self.page == Install {
                        menu["operation"] =
                            json!(world.surgery_preview(world.item_id(item.kind), false).ok());
                    }
                    if world.surgery_enabled() && self.page == Fuel {
                        menu["unit_j"] = json!(world
                            .liquid_fuel_j(item.id)
                            .or_else(|| world
                                .reactor_fuel(item.id)
                                .map(|(n, j)| n.saturating_mul(j)))
                            .unwrap_or(1000));
                    }
                }
            }
        }
        menu
    }
}

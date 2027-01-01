//! Free inspection and selection are separate from actions. A completed
//! command records the final tab and row without the user's scrolling.

use super::{panels::SELECT, Mode, Session};
use crate::mission::{Mission, Phase};
use crate::view::butchery;
use anyhow::{ensure, Context, Result};
use crt_core::{Corpse, ItemInstance, Monster, World};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TacticsPage {
    #[default]
    Threats,
    Corpses,
    Styles,
    Techniques,
    Manuals,
    Weapons,
    Effects,
}

impl TacticsPage {
    const ALL: [Self; 7] = [
        Self::Threats,
        Self::Corpses,
        Self::Styles,
        Self::Techniques,
        Self::Manuals,
        Self::Weapons,
        Self::Effects,
    ];
    fn key(self) -> char {
        match self {
            Self::Threats => 'v',
            Self::Corpses => 'c',
            Self::Styles => 's',
            Self::Techniques => 't',
            Self::Manuals => 'm',
            Self::Weapons => 'w',
            Self::Effects => 'e',
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TacticsAction {
    Escape,
    Pulp,
    Butcher,
    Style,
    Technique,
    Study,
    WeaponAttack,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TacticsReport {
    pub action: TacticsAction,
    pub moves: u64,
    pub complete: bool,
    pub products: usize,
    /// An unskilled cut left nothing of the body.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ruined: bool,
    /// Harvest entries that came to nothing.
    #[serde(default, skip_serializing_if = "no_failures")]
    pub failed: u16,
    /// The work weighs on the survivor's mind.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mourned: bool,
}

fn no_failures(n: &u16) -> bool {
    *n == 0
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TacticsMenu {
    pub page: TacticsPage,
    pub index: usize,
    typing: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub style_info: bool,
    #[serde(skip)]
    pub blocked: bool,
}

impl TacticsReport {
    pub(crate) fn valid(self, world: &World) -> bool {
        use TacticsAction::*;
        let yields = world.yields_enabled();
        let plain = !self.ruined && self.failed == 0 && !self.mourned;
        world.monster_tactics_enabled()
            && self.moves <= world.elapsed_moves()
            && (plain || yields && self.action == Butcher)
            && match self.action {
                WeaponAttack => {
                    world.weapon_attacks_enabled()
                        && self.moves == 0
                        && self.complete
                        && self.products == 0
                }
                Style | Technique => self.moves == 0 && self.complete && self.products == 0,
                Escape | Study => self.moves > 0 && self.products == 0,
                Pulp => self.moves > 0 && self.complete && self.products == 0,
                // A list makes the work of a new game and writes no report.
                Butcher if world.butchery_methods_enabled() => false,
                Butcher if yields => {
                    self.moves > 0
                        && (self.products == 0 || self.complete && !self.ruined)
                        && (!self.ruined || self.complete && self.failed == 0)
                        && (self.complete || self.failed == 0)
                }
                Butcher => self.moves > 0 && self.complete == (self.products > 0),
            }
    }
}

impl TacticsMenu {
    /// Open the picker on the active stance. Keep the original numbered
    /// order for saved menus and replay commands such as @s2.
    fn open(page: TacticsPage, world: &World) -> Self {
        let mut menu = Self {
            page,
            ..Self::default()
        };
        if page == TacticsPage::Styles {
            if let Some(active) = world.martial_style() {
                if let Some(index) = world.known_styles().position(|s| s.id == active.id) {
                    menu.index = index + 1;
                }
            }
        }
        menu
    }

    pub fn visible<'w, 'a>(w: &'w World<'a>) -> Vec<&'w Monster<'a>> {
        let here = w.player();
        let mut visible: Vec<_> = w
            .monsters()
            .iter()
            .filter(|m| w.can_see_monster(m))
            .collect();
        visible.sort_by_key(|m| {
            let p = m.position;
            (p.x.abs_diff(here.x).max(p.y.abs_diff(here.y)), p.y, p.x)
        });
        visible
    }

    pub fn bodies<'w>(w: &'w World<'_>) -> Vec<&'w Corpse> {
        let here = w.player();
        w.corpses()
            .filter(|c| {
                here.x.abs_diff(c.position.x) <= 1
                    && here.y.abs_diff(c.position.y) <= 1
                    && w.can_see(c.position)
                    && w.can_access_items(c.position)
            })
            .collect()
    }

    pub fn manuals(w: &World) -> Vec<ItemInstance> {
        w.instances()
            .filter(|it| {
                it.position.is_none()
                    && w.item_definition(it.kind)
                        .and_then(|def| def.martial_art.as_deref())
                        .is_some_and(|style| w.map().catalog().martial_style(style).is_some())
            })
            .collect()
    }

    pub fn len(&self, w: &World) -> usize {
        match self.page {
            TacticsPage::Threats => Self::visible(w).len(),
            TacticsPage::Corpses => Self::bodies(w).len(),
            TacticsPage::Styles => 1 + w.known_styles().count(),
            TacticsPage::Techniques => {
                1 + w.technique_choices().count() + usize::from(w.martial_selection_enabled())
            }
            TacticsPage::Manuals => Self::manuals(w).len(),
            TacticsPage::Weapons => 1 + w.weapon_attacks().count(),
            TacticsPage::Effects => {
                w.native_modifiers()
                    .filter(|e| !crate::view::effects::is_hidden(e.id))
                    .count()
                    + crate::view::effects::extra_relic_effects(w).len()
                    + crate::view::effects::extra_spell_effects(w, w.map().catalog()).len()
            }
        }
    }

    pub fn valid(&self, game: &Mission, mode: Mode) -> bool {
        if mode != Mode::Tactics {
            return *self == Self::default();
        }
        let len = self.len(&game.world);
        game.campaign.is_some()
            && !game.phase.finished()
            && game.world.monster_tactics_enabled()
            && game.world.boarded_vehicle().is_none()
            && (self.page != TacticsPage::Weapons || game.world.weapon_attacks_enabled())
            && (self.page != TacticsPage::Effects || len > 0)
            && (!self.style_info || self.page == TacticsPage::Styles && !self.typing)
            && self.index < len.max(1)
            && (!self.typing || len > 0)
    }

    fn apply(self, game: &mut Mission, key: char) -> Result<String> {
        use TacticsAction::*;
        let mut next = game.world.clone();
        let before = next.elapsed_moves();
        let mut products = 0;
        let mut complete = true;
        let (mut ruined, mut failed, mut mourned) = (false, 0, false);
        let mut command = format!("@{}{}{key}", self.page.key(), self.index + 1);
        let action = match (self.page, key) {
            (_, 'g') => {
                complete = next.break_grab()?;
                command = "@g".into();
                Escape
            }
            (TacticsPage::Corpses, 'b' | 'x' | 'y') => {
                let slot = Self::bodies(&next)
                    .get(self.index)
                    .context("no reachable corpse")?
                    .slot;
                if key == 'x' {
                    next.pulp_corpse(slot)?;
                    Pulp
                } else {
                    let recipes = game.recipes().context("recipes disabled")?;
                    // 'y' answers the question that 'b' asks about a person.
                    let asks = next.dreads_butchering(slot);
                    ensure!(key == 'b' || asks, "nothing to confirm");
                    ensure!(
                        key == 'y' || !asks || next.butcher_level(recipes).is_err(),
                        "confirm the desecration with Y"
                    );
                    let report = next.butcher(slot, next.skill("survival"), recipes)?;
                    ruined = report.ruined;
                    failed = u16::try_from(report.failed.len()).unwrap_or(u16::MAX);
                    mourned = report.mourned;
                    products = report.produced.len();
                    complete = report.completed;
                    Butcher
                }
            }
            (TacticsPage::Styles, '.') => {
                let style = self
                    .index
                    .checked_sub(1)
                    .map(|i| next.known_styles().nth(i).context("invalid style"))
                    .transpose()?;
                next.set_martial_style(style.map(|s| s.id.as_str()))?;
                Style
            }
            (TacticsPage::Techniques, '.')
                if next.martial_selection_enabled() && self.index + 1 == self.len(&next) =>
            {
                next.select_automatic_techniques()?;
                Technique
            }
            (TacticsPage::Techniques, '.') => {
                let technique = self
                    .index
                    .checked_sub(1)
                    .map(|i| next.technique_choices().nth(i).context("invalid technique"))
                    .transpose()?;
                next.set_technique(technique.map(|t| t.id.as_str()))?;
                Technique
            }
            (TacticsPage::Weapons, '.') => {
                let attack = self
                    .index
                    .checked_sub(1)
                    .map(|i| {
                        next.weapon_attacks()
                            .nth(i)
                            .context("invalid weapon attack")
                    })
                    .transpose()?;
                next.set_weapon_attack(attack.map(|a| a.id.as_str()))?;
                WeaponAttack
            }
            (TacticsPage::Manuals, '.') => {
                let id = Self::manuals(&next)
                    .get(self.index)
                    .context("no carried manual")?
                    .id;
                super::uses::ensure_reading_light(&next)?;
                complete = next.study_martial_manual(id)?;
                Study
            }
            _ => anyhow::bail!("select a tactics action"),
        };
        let moves = next.elapsed_moves() - before;
        game.clear_work_reports();
        game.world = next;
        game.last = None;
        if game.world.hp() == 0 {
            game.phase = Phase::Dead;
        }
        game.campaign.as_mut().expect("campaign").powers_report = None;
        game.campaign.as_mut().expect("campaign").tactics_report = Some(TacticsReport {
            action,
            moves,
            complete,
            products,
            ruined,
            failed,
            mourned,
        });
        Ok(command)
    }
}

impl Session<'_> {
    /// Whether the chosen body is that of a person and can be cut up now.
    pub(crate) fn asks_about_remains(&self) -> bool {
        let w = &self.mission.world;
        self.tactics.page == TacticsPage::Corpses
            && !w.butchery_methods_enabled()
            && TacticsMenu::bodies(w)
                .get(self.tactics.index)
                .is_some_and(|c| w.dreads_butchering(c.slot))
            && self
                .mission
                .recipes()
                .is_some_and(|r| w.butcher_level(r).is_ok())
    }

    pub(super) fn begin_tactics(&mut self) -> Result<()> {
        ensure!(
            self.mission.campaign.is_some()
                && self.mission.world.monster_tactics_enabled()
                && self.mission.world.boarded_vehicle().is_none()
                && !self.mission.phase.finished(),
            "tactics unavailable"
        );
        self.cancel();
        self.mode = Mode::Tactics;
        Ok(())
    }
    pub(super) fn begin_tactics_page(&mut self, page: TacticsPage) -> Result<()> {
        self.begin_tactics()?;
        self.tactics = TacticsMenu::open(page, &self.mission.world);
        Ok(())
    }
    pub(super) fn tactics_key(&mut self, key: char) -> Result<()> {
        let menu = &mut self.tactics;
        menu.blocked = false;
        let world = &self.mission.world;
        let tabs: Vec<_> = TacticsPage::ALL
            .into_iter()
            .filter(|page| match page {
                TacticsPage::Weapons => world.weapon_attacks_enabled(),
                TacticsPage::Effects => {
                    world
                        .native_modifiers()
                        .any(|e| !crate::view::effects::is_hidden(e.id))
                        || !crate::view::effects::extra_relic_effects(world).is_empty()
                        || !crate::view::effects::extra_spell_effects(world, world.map().catalog())
                            .is_empty()
                        || world.grabbed()
                        || world.injuries().is_some_and(|inj| {
                            inj.parts()
                                .any(|(_, s)| s.bitten || s.infected || s.bleeding > 0)
                        })
                }
                _ => true,
            })
            .collect();
        let count = menu.len(&self.mission.world);
        if let Some(page) = tabs.iter().copied().find(|p| p.key() == key) {
            *menu = TacticsMenu::open(page, world);
            return Ok(());
        }
        match key {
            'i' if menu.page == TacticsPage::Styles => {
                menu.style_info = !menu.style_info;
                menu.typing = false;
            }
            '.' | '\u{1b}' if menu.style_info => menu.style_info = false,
            'h' if menu.page == TacticsPage::Styles => {
                let enabled = !world.keep_hands_free();
                self.mission.world.set_keep_hands_free(enabled)?;
                self.cancel();
                self.commands.truncate(self.committed);
                self.commands.push_str("@sh");
                self.commit_setting();
            }
            '@' => self.cancel(),
            '[' | ']' => {
                let pos = tabs.iter().position(|&p| p == menu.page).expect("page");
                let next = (pos + if key == '[' { tabs.len() - 1 } else { 1 }) % tabs.len();
                *menu = TacticsMenu::open(tabs[next], world);
            }
            'j' | 'k' if count > 0 => {
                menu.index = (menu.index + if key == 'k' { count - 1 } else { 1 }) % count;
                menu.typing = false;
            }
            '0'..='9' => {
                let row = if menu.typing {
                    (menu.index + 1) * 10
                } else {
                    0
                } + key as usize
                    - '0' as usize;
                ensure!((1..=count).contains(&row), "invalid tactics row");
                menu.index = row - 1;
                menu.typing = true;
                menu.style_info = false;
            }
            // Allow direct butcher/pulp shortcut from the default Threats tab.
            'b' | 'x'
                if menu.page == TacticsPage::Threats && !TacticsMenu::bodies(world).is_empty() =>
            {
                menu.page = TacticsPage::Corpses;
                menu.index = 0;
                menu.typing = false;
                return self.tactics_key(key);
            }
            // The list of methods opens free and records nothing.
            'b' if menu.page == TacticsPage::Corpses
                && self.mission.world.butchery_methods_enabled() =>
            {
                let index = menu.index;
                let slot = TacticsMenu::bodies(&self.mission.world)
                    .get(index)
                    .context("no reachable corpse")?
                    .slot;
                self.open_panel(butchery::PANEL.id)?;
                if let Some(row) = butchery::first_row(self, slot) {
                    self.pick(butchery::PANEL.id, row, SELECT)?;
                }
            }
            _ => {
                let look = super::rest::Look::new(&self.mission.world);
                let result = menu.apply(&mut self.mission, key);
                menu.blocked = result.is_err();
                let command = result?;
                self.cancel();
                self.legacy_pickup = None;
                self.commands.truncate(self.committed);
                self.commands.push_str(&command);
                self.commit_commands();
                self.follow_work(look, Default::default());
            }
        }
        Ok(())
    }
}

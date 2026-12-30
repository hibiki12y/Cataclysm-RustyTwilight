//! Adjacent work is confirmed explicitly. Browsing and search take no time,
//! and the history stores an unfiltered row so it is independent of the UI.

pub(crate) mod browser;
#[cfg(test)]
mod machine_tests;
#[cfg(test)]
mod plumbing_tests;
mod takedown;
pub(crate) mod work;
pub use takedown::{BuildRow, TakedownNote};

use anyhow::{bail, ensure, Context, Result};
use crt_core::{
    community::WinchResult, gates, BuildSpecial, Construction, Direction, Disturbed, ItemInstance,
    Point,
};
use serde::{Deserialize, Serialize};

use super::{direction_for_key, interrupt::Task, rest::Look, step_key, Mode, Notice, Session};
use crate::mission::{Mission, Phase};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HomesteadInput {
    #[default]
    Inspect,
    Build,
    Till,
    Sow,
    Harvest,
    Fill,
    Switch,
    Wire,
    Move,
    Bash,
    Light,
    Douse,
    Card,
    Security,
    Gate,
    Fence,
    Descend,
    Disarm,
    Deploy,
    /// BN `examine` of a square that a Lua mod answers.
    Examine,
}

impl HomesteadInput {
    const ALL: [Self; 20] = [
        Self::Inspect,
        Self::Build,
        Self::Till,
        Self::Sow,
        Self::Harvest,
        Self::Fill,
        Self::Switch,
        Self::Wire,
        Self::Move,
        Self::Bash,
        Self::Light,
        Self::Douse,
        Self::Card,
        Self::Security,
        Self::Gate,
        Self::Fence,
        Self::Descend,
        Self::Disarm,
        Self::Deploy,
        Self::Examine,
    ];

    pub(crate) fn available(self, game: &Mission) -> bool {
        match self {
            Self::Card | Self::Gate | Self::Fence | Self::Descend => game.levels_enabled(),
            Self::Security => game.campaign.as_ref().is_some_and(|c| {
                use crate::mission::CampaignRules;
                match (game.region_name(), game.world.elevation()) {
                    ("physics_microlab", -2 | -4) => c.rules >= CampaignRules::Anomaly,
                    ("lab_mutagen_6_level", -1) => c.rules >= CampaignRules::LabRooms,
                    _ => false,
                }
            }),
            Self::Wire => {
                game.world.has_native_networks()
                    || game.world.local_wiring_enabled()
                        && game.world.has_bionic("bio_electrosense_voltmeter")
            }
            Self::Light | Self::Douse => game.world.weather().is_some(),
            Self::Disarm => game.world.traps_enabled(),
            Self::Deploy => game.world.trap_deployment_enabled(),
            #[cfg(feature = "lua")]
            Self::Examine => game.world.lua_examinable_nearby(),
            #[cfg(not(feature = "lua"))]
            Self::Examine => false,
            _ => true,
        }
    }

    fn key(self) -> char {
        match self {
            Self::Inspect => 'i',
            Self::Build => 'b',
            Self::Till => 't',
            Self::Sow => 's',
            Self::Harvest => 'h',
            Self::Fill => 'f',
            Self::Switch => 'v',
            Self::Wire => 'w',
            Self::Move => 'm',
            Self::Bash => 'x',
            Self::Light => 'l',
            Self::Douse => 'e',
            Self::Card => 'c',
            Self::Security => 'z',
            Self::Gate => 'g',
            Self::Fence => 'u',
            Self::Descend => 'n',
            Self::Disarm => 'y',
            Self::Deploy => 'o',
            Self::Examine => ';',
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildNews {
    /// A dig down met lava and left a pit.
    LavaBelow,
    /// A mine upward met lava or water.
    BlockedAbove,
    Curtains,
}

impl BuildNews {
    fn of(special: BuildSpecial, after: &str) -> Option<Self> {
        use crt_core::StairKind::*;
        match (special, after) {
            (BuildSpecial::Stairs(DigDown | MineDown), "t_pit") => Some(Self::LavaBelow),
            (BuildSpecial::Stairs(MineUp), "t_rock_floor") => Some(Self::BlockedAbove),
            (BuildSpecial::Curtains, _) => Some(Self::Curtains),
            _ => None,
        }
    }
}

fn no_leftovers(n: &u32) -> bool {
    *n == 0
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HomesteadReport {
    pub input: HomesteadInput,
    pub target: Point,
    pub destination: Option<Point>,
    pub moves: u64,
    pub completed: bool,
    pub harvested: usize,
    /// Pieces and charges of by-products that a finished construction left.
    #[serde(default, skip_serializing_if = "no_leftovers")]
    pub leftovers: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub winch: Option<crt_core::community::WinchResult>,
    /// Set when an unfinished construction of BN was taken down.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reclaimed: Option<crt_core::Reclaimed>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub takedown: Option<TakedownNote>,
    /// What a finished construction with a handler of BN has to tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub news: Option<BuildNews>,
    /// A pyromaniac's new fire was not enough.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unsated: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct HomesteadMenu {
    pub input: HomesteadInput,
    pub target: Direction,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub underfoot: bool,
    pub destination: Option<Direction>,
    pub filter: String,
    pub editing: bool,
    pub index: usize,
    pub detail: usize,
    number: Option<usize>,
    #[serde(skip)]
    pub blocked: bool,
    /// `-` asked once about the construction on the selected square.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub confirm: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    browser: Option<browser::Browser>,
}

impl Default for HomesteadMenu {
    fn default() -> Self {
        Self {
            input: HomesteadInput::Inspect,
            target: Direction::North,
            underfoot: false,
            destination: None,
            filter: String::new(),
            editing: false,
            index: 0,
            detail: 0,
            number: None,
            blocked: false,
            confirm: false,
            browser: None,
        }
    }
}

fn neighbor(game: &Mission, direction: Direction) -> Option<Point> {
    game.world
        .player()
        .neighbor(direction)
        .filter(|&p| game.world.map().at(p).is_some())
}

impl HomesteadMenu {
    pub fn square(&self, game: &Mission) -> Option<Point> {
        if self.input == HomesteadInput::Wire || self.underfoot {
            Some(game.world.player())
        } else {
            neighbor(game, self.target)
        }
    }

    /// The selected neighbour with an unfinished construction that the
    /// survivor sees. `>` and `-` act on it, before any paused job.
    pub fn site_square(&self, game: &Mission) -> Option<Point> {
        neighbor(game, self.target)
            .filter(|&p| game.world.can_see(p) && game.world.build_site(p).is_some())
    }

    pub fn destination_square(&self, game: &Mission) -> Option<Point> {
        neighbor(game, self.destination?)
    }

    pub fn seeds(&self, game: &Mission) -> Vec<ItemInstance> {
        game.world
            .instances()
            .filter(|it| {
                it.position.is_none()
                    && !it.equipped
                    && game
                        .world
                        .item_definition(it.kind)
                        .is_some_and(|def| def.seed.is_some())
            })
            .collect()
    }

    pub fn vessels(&self, game: &Mission) -> Vec<ItemInstance> {
        if let Some(p) = self
            .square(game)
            .filter(|&p| game.world.sprinkler_tank(p).is_some())
        {
            return game
                .world
                .instances()
                .filter(|it| game.world.tank_transfer(p, it.id) > 0)
                .collect();
        }
        let Some(liquid) = self.square(game).and_then(|p| game.world.source_liquid(p)) else {
            return Vec::new();
        };
        game.world
            .instances()
            .filter(|it| {
                it.position.map_or(true, |p| game.world.can_access_items(p))
                    && game.world.remaining_charges(it.id, liquid) > 0
            })
            .collect()
    }

    pub fn deployments<'a>(&self, game: &Mission<'a>) -> Vec<crt_core::TrapChoice<'a>> {
        self.square(game)
            .map_or_else(Vec::new, |p| game.world.trap_choices(p))
    }

    fn row_count(&self, game: &Mission) -> usize {
        match self.input {
            HomesteadInput::Build => self.rows(game).len(),
            HomesteadInput::Wire => 6,
            HomesteadInput::Sow => self.seeds(game).len(),
            HomesteadInput::Fill => self.vessels(game).len(),
            HomesteadInput::Deploy => self.deployments(game).len(),
            _ => 0,
        }
    }

    fn detail_count(&self, game: &Mission) -> usize {
        if self.input != HomesteadInput::Build {
            return 0;
        }
        let rows = self.rows(game);
        let Some(row) = rows.get(self.index) else {
            return 0;
        };
        let Some(req) = game
            .recipes()
            .and_then(|recipes| recipes.resolve(row.requirements()).ok())
        else {
            return 0;
        };
        let needs = super::CraftMenu::requirement_count(&req) + row.skills().len();
        match row {
            // A take-apart row lists its pieces before its requirements.
            BuildRow::Takedown(_) => needs + usize::from(needs > 0),
            BuildRow::Build(plan) => needs + Self::condition_count(game, plan),
        }
    }

    /// The detail rows that newer games add after the materials: diggable
    /// ground, darkness and one row for each by-product.
    fn condition_count(game: &Mission, plan: &Construction) -> usize {
        if !game.world.in_wave(gates::ITEMS_DECONSTRUCTION_CONDITIONS) {
            return 0;
        }
        let data = game.world.map().catalog();
        usize::from(plan.rules.needs_diggable)
            + usize::from(plan.rules.dark_craftable)
            + data.byproduct_ranges(plan).len()
    }

    pub fn valid(&self, game: &Mission, mode: Mode) -> bool {
        if mode != Mode::Homestead {
            return *self == Self::default();
        }
        if self.browser.is_some()
            || !game.world.settlement_enabled()
            || !self.input.available(game)
            || game.phase.finished()
            || game.recipes().is_none()
            || game.training().is_none()
            || neighbor(game, self.target).is_none()
            || self.underfoot
                && self.input != HomesteadInput::Examine
                && (!game.world.trap_deployment_enabled()
                    || !matches!(self.input, HomesteadInput::Deploy | HomesteadInput::Disarm))
            || (self.destination.is_some()
                && (self.input != HomesteadInput::Move || self.destination_square(game).is_none()))
            || (self.input != HomesteadInput::Build && (self.editing || !self.filter.is_empty()))
            || self.filter.len() > 64
            || !self
                .filter
                .chars()
                .all(|c| c == ' ' || c.is_ascii_graphic())
            || (self.editing && (self.number.is_some() || self.index != 0 || self.detail != 0))
            || (self.confirm && self.site_square(game).is_none() && !self.would_contaminate(game))
        {
            return false;
        }
        let count = self.row_count(game);
        self.index < count.max(1)
            && self.detail < self.detail_count(game).max(1)
            && self.number.map_or(true, |n| {
                count > 0 && self.detail == 0 && n.saturating_sub(1) == self.index
            })
    }

    fn select(&mut self, input: HomesteadInput) {
        *self = Self {
            input,
            target: self.target,
            ..Self::default()
        };
    }

    /// Whether the chosen vessel would spoil the clean water of its tank. BN
    /// asks before it pours.
    pub(crate) fn would_contaminate(&self, game: &Mission) -> bool {
        self.input == HomesteadInput::Fill
            && self.square(game).is_some_and(|p| {
                self.vessels(game)
                    .get(self.index)
                    .is_some_and(|v| game.world.pour_would_contaminate(p, v.id))
            })
    }

    fn command(&self, game: &Mission) -> Result<String> {
        let mut key = format!("|{}{}", step_key(self.target), self.input.key());
        if self.underfoot {
            key.push('5');
        }
        match self.input {
            HomesteadInput::Build => {
                let rows = self.rows(game);
                let row = rows.get(self.index).context("no matching construction")?;
                let number = takedown::number(game, row.id())? + 1;
                key.push_str(&format!("*{number}"));
            }
            HomesteadInput::Sow
            | HomesteadInput::Fill
            | HomesteadInput::Wire
            | HomesteadInput::Deploy => key.push_str(&format!("*{}", self.index + 1)),
            HomesteadInput::Move => {
                key.push(step_key(self.destination.context("choose a destination")?))
            }
            HomesteadInput::Inspect => bail!("choose a task"),
            _ => {}
        }
        // The first `.` asked about the mixing, the second one answered.
        if self.would_contaminate(game) {
            key.push('.');
        }
        key.push('.');
        Ok(key)
    }
}

impl<'a> Mission<'a> {
    pub(crate) fn ranch_winch(&self, at: Point) -> bool {
        self.campaign
            .as_ref()
            .is_some_and(|c| c.rules >= crate::mission::CampaignRules::RanchWinch)
            && self.world.ranch_winch(at)
    }

    pub fn homestead_report(&self) -> Option<&HomesteadReport> {
        self.campaign.as_ref()?.homestead_report.as_ref()
    }

    pub fn ledge_height(&self, point: Point) -> Option<u8> {
        self.campaign
            .as_ref()?
            .building
            .as_ref()?
            .ledge_height(&self.world, point)
    }

    /// The choice of the build menu that goes on with the paused job.
    fn paused_build(&self) -> Result<HomesteadMenu> {
        let world = &self.world;
        let job = world.current_build().context("nothing to build")?;
        ensure!(
            job.origin == world.player() && job.zone == world.active_zone(),
            "return to the building site"
        );
        let target = Direction::ALL
            .into_iter()
            .find(|&d| world.player().neighbor(d) == Some(job.target))
            .context("invalid work site")?;
        Ok(HomesteadMenu {
            input: HomesteadInput::Build,
            target,
            index: takedown::number(self, &job.blueprint)?,
            ..Default::default()
        })
    }

    pub(super) fn resume_build(&mut self) -> Result<()> {
        self.homestead(&self.paused_build()?)
    }

    fn homestead(&mut self, menu: &HomesteadMenu) -> Result<()> {
        use HomesteadInput::*;
        let mut target = menu.square(self).context("invalid work site")?;
        #[cfg(feature = "lua")]
        if menu.input == Examine {
            return self.examine_lua(target);
        }
        let destination = menu.destination_square(self);
        let training = self.training().context("missing skills")?;
        // Work can spend materials and time before its last fallible step.
        // Commit the entire world only after that operation succeeds.
        let mut next = self.world.clone();
        let mut harvested = 0;
        let mut winch = None;
        let mut unsated = false;
        let mut leftovers = 0;
        let mut takedown = None;
        let mut special = None;
        let completed = match menu.input {
            Inspect => bail!("choose a task"),
            Examine => bail!("no Lua mod to examine for"),
            Build => {
                let rows = menu.rows(self);
                let plan = *rows.get(menu.index).context("no matching construction")?;
                if let BuildRow::Build(plan) = plan {
                    special = plan.rules.special;
                }
                if plan.takedown() && self.levels_enabled() {
                    self.check_takedown_passages(target)?;
                }
                let recipes = self.recipes().context("missing recipes")?;
                let done = if next.mobility_enabled() {
                    next.construct_for(
                        target,
                        plan.id(),
                        &training.skills,
                        recipes,
                        600 * crt_core::MOVES_PER_TURN,
                    )?
                } else {
                    next.construct(target, plan.id(), &training.skills, recipes)?
                };
                leftovers = done.leftovers;
                takedown = done.takedown.map(|d| TakedownNote::new(&d));
                done.completed
            }
            Till => {
                next.till(target)?;
                next.map()
                    .at(target)
                    .is_some_and(|c| c.terrain.id == "t_dirtmound")
            }
            Sow => {
                let id = menu
                    .seeds(self)
                    .get(menu.index)
                    .context("no carried seeds")?
                    .id;
                next.sow(target, id)?;
                next.crop_at(target).is_some()
            }
            Fill => {
                let vessel = menu
                    .vessels(self)
                    .get(menu.index)
                    .context("no compatible vessel")?
                    .id;
                if next.sprinkler_tank(target).is_some() {
                    next.supply_sprinkler(target, vessel)?;
                } else {
                    next.fill_from_source(target, vessel)?;
                }
                true
            }
            Harvest => {
                harvested = next.harvest(target, training.level("survival"))?.len();
                true
            }
            Move => {
                next.move_furniture(target, destination.context("choose a destination")?)?;
                true
            }
            Wire => {
                next.toggle_wire(menu.index, self.recipes().context("missing recipes")?)?;
                true
            }
            Switch => {
                next.switch_appliance(target)?;
                true
            }
            Bash => next.bash_at(target)?,
            Light if next.lights_by_job() => {
                let (lit, wanting) = next.light_by_job_report(target, u32::MAX)?;
                unsated = wanting;
                lit
            }
            Light => {
                next.ignite_at(target)?;
                true
            }
            Gate if self.ranch_winch(target) => {
                let result = next.operate_ranch_winch(target)?;
                winch = Some(result);
                result.completed()
            }
            Gate => {
                next.toggle_gate(target)?;
                true
            }
            Fence => next.climb_fence(target)?,
            Disarm => next.disarm_trap(target)? == crt_core::TrapOutcome::Disarmed,
            Deploy => {
                let row = *menu
                    .deployments(self)
                    .get(menu.index)
                    .context("no carried trap tool")?;
                if let Some(center) = next.deploy_trap(target, row.instance, row.buried)? {
                    target = center;
                    true
                } else {
                    target = next.trap_event().context("missing trap contact")?.position;
                    false
                }
            }
            Descend => {
                let building = self
                    .campaign
                    .as_ref()
                    .and_then(|c| c.building.as_ref())
                    .context("this ledge has no reachable floor below")?;
                building.descend_ledge(&mut next, target)?;
                true
            }
            Security if next.armory_console(target) => next.unlock_armory(target)?,
            Security => next.unlock_firebreak(target)?,
            Card => {
                next.use_science_id(target)?;
                true
            }
            Douse => {
                next.extinguish_at(target)?;
                true
            }
        };
        if self.levels_enabled() && matches!(menu.input, Build | Move | Bash | Till | Sow | Harvest)
        {
            self.check_passages(&next, target)?;
            if let Some(to) = destination {
                self.check_passages(&next, to)?;
            }
        }
        let target = if menu.input == Descend {
            next.player()
        } else {
            target
        };
        let news = special.filter(|_| completed).and_then(|special| {
            let cell = next.map().at(target)?;
            BuildNews::of(special, &cell.terrain.id)
        });
        let moves = next.elapsed_moves() - self.world.elapsed_moves();
        self.finish_homestead(
            next,
            HomesteadReport {
                input: menu.input,
                target,
                destination,
                moves,
                completed,
                harvested,
                leftovers,
                winch,
                reclaimed: None,
                takedown,
                news,
                unsated,
            },
        )
    }

    /// Go on at a winch. True unless something disturbs it again.
    pub(super) fn winch_on(&mut self, rest: &Disturbed) -> Result<bool> {
        let &Disturbed::Winch { control, span } = rest else {
            bail!("not a winch");
        };
        let mut next = self.world.clone();
        let result = next.winch_on(rest)?;
        let report = HomesteadReport {
            input: HomesteadInput::Gate,
            target: control,
            destination: None,
            moves: next.elapsed_moves() - span.began(),
            completed: result.completed(),
            harvested: 0,
            leftovers: 0,
            winch: Some(result),
            reclaimed: None,
            takedown: None,
            news: None,
            unsated: false,
        };
        self.finish_homestead(next, report)?;
        Ok(result != WinchResult::Interrupted)
    }

    /// The callback tells its own result in the Lua messages, so no work
    /// report is kept.
    #[cfg(feature = "lua")]
    fn examine_lua(&mut self, target: Point) -> Result<()> {
        self.world.lua_examine_at(target)?;
        self.clear_work_reports();
        self.last = None;
        if self.world.hp() == 0 {
            self.phase = Phase::Dead;
        }
        Ok(())
    }

    /// Finish the unfinished construction at `target`, or take it down.
    fn work_site(&mut self, target: Point, take_down: bool) -> Result<()> {
        let skills = &self.training().context("missing skills")?.skills;
        let mut next = self.world.clone();
        let mut completed = false;
        let mut leftovers = 0;
        let mut reclaimed = None;
        let plan = self.world.build_site(target).and_then(|site| site.plan);
        let special = self
            .world
            .special_builds()
            .find(|p| Some(p.id.as_str()) == plan)
            .and_then(|p| p.rules.special);
        if take_down {
            reclaimed = Some(next.cancel_site(target)?);
        } else {
            let budget = 600 * crt_core::MOVES_PER_TURN;
            let report = next.resume_site(target, skills, budget)?;
            completed = report.completed;
            leftovers = report.leftovers;
        }
        if completed && self.levels_enabled() {
            self.check_passages(&next, target)?;
        }
        let news = special
            .filter(|_| completed)
            .and_then(|special| BuildNews::of(special, &next.map().at(target)?.terrain.id));
        let moves = next.elapsed_moves() - self.world.elapsed_moves();
        self.finish_homestead(
            next,
            HomesteadReport {
                input: HomesteadInput::Build,
                target,
                destination: None,
                moves,
                completed,
                harvested: 0,
                leftovers,
                winch: None,
                reclaimed,
                takedown: None,
                news,
                unsated: false,
            },
        )
    }

    fn finish_homestead(
        &mut self,
        next: crt_core::World<'a>,
        report: HomesteadReport,
    ) -> Result<()> {
        self.clear_work_reports();
        let campaign = self.campaign.as_mut().context("no campaign")?;
        campaign.homestead_report = Some(report);
        self.world = next;
        self.last = None;
        if self.world.hp() == 0 {
            self.phase = Phase::Dead;
        }
        Ok(())
    }
}

impl Session<'_> {
    pub(crate) fn homestead_info(&self) -> serde_json::Value {
        use serde_json::json;
        let menu = &self.homestead;
        let mut details = json!(menu);
        let game = &self.mission;
        if menu.browsing() {
            let choices = menu.projects(self);
            details["matches"] = json!(choices.len());
            details["plan"] = json!(choices.get(menu.index).map(|project| project.group()));
            return details;
        }
        if let Some(site) = menu
            .site_square(game)
            .and_then(|p| game.world.build_site(p))
        {
            details["site"] = json!({
                "plan": site.plan,
                "percent": site.percent,
                "left": site.left,
                "parts": site.parts,
            });
        }
        if let Some(pos) = menu.square(game) {
            let cell = game.world.map().at(pos).expect("validated menu square");
            details["position"] = json!(pos);
            if let Some(info) = game.world.network_info(pos) {
                details["network"] = info;
            }
            if let Some(height) = game.ledge_height(pos) {
                details["drop_levels"] = json!(height);
            }
            details["terrain"] = json!(cell.terrain.id);
            details["furniture"] = json!(cell.furniture.map(|f| &f.id));
            details["crop"] = json!(game.world.crop_at(pos));
            if game.world.traps_enabled() && game.world.can_see(pos) {
                details["trap"] = json!(game.world.known_trap(pos).map(|trap| &trap.id));
                details["can_disarm"] = json!(game.world.can_disarm_trap(pos));
            }
            if game.world.weather().is_some() && game.world.can_see(pos) {
                details["fields"] = json!(game
                    .world
                    .fields_at(pos)
                    .collect::<std::collections::BTreeMap<_, _>>());
            }
        }
        match menu.input {
            HomesteadInput::Wire => {
                details["wire"] = json!(game.world.wire_plan(menu.index));
            }
            HomesteadInput::Build => {
                let plans = menu.rows(game);
                details["matches"] = json!(plans.len());
                details["plan"] = json!(plans.get(menu.index).map(|p| p.id()));
            }
            HomesteadInput::Deploy => {
                let rows = menu.deployments(game);
                details["matches"] = json!(rows.len());
                details["deployment"] = json!(rows.get(menu.index));
            }
            HomesteadInput::Fill => {
                let vessels = menu.vessels(game);
                details["matches"] = json!(vessels.len());
                details["vessel"] = json!(vessels.get(menu.index).map(|v| v.id));
                if let Some(p) = menu
                    .square(game)
                    .filter(|&p| game.world.sprinkler_tank(p).is_some())
                {
                    details["sprinkler_tank"] = json!(game.world.sprinkler_tank(p));
                    details["transfer"] = json!(vessels
                        .get(menu.index)
                        .map(|v| game.world.tank_transfer(p, v.id)));
                }
                if let Some(p) = menu.square(game).filter(|&p| {
                    game.world.water_sources_enabled() && game.world.sprinkler_tank(p).is_none()
                }) {
                    if let Some(n) = game.world.water_poison_chance(p) {
                        details["poison_one_in"] = json!(n);
                    }
                    if let (Some(kind), Some(it)) =
                        (game.world.source_liquid(p), vessels.get(menu.index))
                    {
                        let n = game.world.remaining_charges(it.id, kind);
                        details["fill_charges"] = json!(n);
                        details["fill_moves"] = json!(game
                            .world
                            .elapsed_cost(u32::from(n) * crt_core::MOVES_PER_TURN));
                    }
                }
                details["liquid"] = json!(menu
                    .square(game)
                    .and_then(|p| game.world.source_liquid(p))
                    .map(|kind| game.world.item_id(kind)));
            }
            HomesteadInput::Sow => {
                let seeds = menu.seeds(game);
                details["matches"] = json!(seeds.len());
                details["seed_instance"] = json!(seeds.get(menu.index).map(|seed| seed.id));
            }
            _ => {}
        }
        details
    }

    pub(super) fn begin_homestead(&mut self) -> Result<()> {
        let game = &self.mission;
        ensure!(
            game.world.settlement_enabled()
                && !game.phase.finished()
                && game.recipes().is_some()
                && game.training().is_some(),
            "homestead unavailable"
        );
        let target = Direction::ALL
            .into_iter()
            .find(|&d| neighbor(game, d).is_some())
            .context("no adjacent tile")?;
        self.cancel();
        self.mode = Mode::Homestead;
        self.homestead.target = target;
        Ok(())
    }

    pub(super) fn homestead_key(&mut self, key: char) -> Result<()> {
        use HomesteadInput::*;
        if self.homestead.browsing() {
            return self.construction_key(key);
        }
        let site = self.homestead.site_square(&self.mission);
        let menu = &mut self.homestead;
        menu.blocked = false;
        let asked = std::mem::take(&mut menu.confirm);
        if menu.editing {
            match key {
                '.' | '/' => menu.editing = false,
                '\u{8}' => {
                    menu.filter.pop();
                }
                ch if (ch == ' ' || ch.is_ascii_graphic()) && menu.filter.len() < 64 => {
                    menu.filter.push(ch)
                }
                _ => bail!("invalid construction search"),
            }
            return Ok(());
        }
        match key {
            '-' if site.is_some() && !asked => menu.confirm = true,
            '>' | '-' if site.is_some() => {
                let command = format!("|{}{key}", step_key(menu.target));
                let command = match key {
                    '-' => command + "-",
                    _ => command,
                };
                if let Err(error) = self
                    .mission
                    .work_site(site.expect("visible site"), key == '-')
                {
                    menu.blocked = true;
                    return Err(error);
                }
                self.cancel();
                self.legacy_pickup = None;
                self.commands.truncate(self.committed);
                self.commands.push_str(&command);
                self.commit_commands();
            }
            '>' | '-' if self.mission.world.current_build().is_some() => {
                // A panel that is opened again selects the first neighbour,
                // which may hold a construction of BN. Record the selected
                // direction, so that a replay means the job again.
                let direction = self
                    .mission
                    .world
                    .has_build_sites()
                    .then(|| step_key(menu.target));
                let look = (key == '>').then(|| Look::new(&self.mission.world));
                if key == '-' {
                    self.mission.world.cancel_build();
                    self.mission.clear_work_reports();
                    self.mission.last = None;
                } else {
                    let resume = self.mission.paused_build()?;
                    if let Err(error) = self.mission.homestead(&resume) {
                        // Show the reason in the build panel. Nothing changed.
                        let gate = gates::ITEMS_DECONSTRUCTION_CONDITIONS;
                        if self.mission.world.in_wave(gate) {
                            *menu = resume;
                            menu.blocked = true;
                        }
                        return Err(error);
                    }
                }
                self.cancel();
                self.legacy_pickup = None;
                self.commands.truncate(self.committed);
                self.commands.push('|');
                self.commands.extend(direction);
                self.commands.push(key);
                if let Some(look) = look {
                    self.ask_about(&look, Task::Build);
                }
                self.commit_commands();
                // Older games replay without the words.
                if key == '-' && self.mission.world.in_wave(2) {
                    self.announce(Notice::BuildAbandoned);
                }
            }
            '|' => self.cancel(),
            '/' => {
                menu.select(Build);
                menu.editing = true;
            }
            '*' => {
                ensure!(menu.row_count(&self.mission) > 0, "no selectable rows");
                menu.index = 0;
                menu.detail = 0;
                menu.number = Some(0);
            }
            '0'..='9' if menu.number.is_some() => {
                let n = menu.number.unwrap() * 10 + (key as usize - '0' as usize);
                ensure!(
                    (1..=menu.row_count(&self.mission)).contains(&n),
                    "invalid row number"
                );
                menu.index = n - 1;
                menu.number = Some(n);
            }
            '5' if menu.input == Examine
                || matches!(menu.input, Deploy | Disarm)
                    && self.mission.world.trap_deployment_enabled() =>
            {
                menu.select(menu.input);
                menu.underfoot = true;
            }
            '1'..='9' => {
                let direction = direction_for_key(key).context("select a neighboring direction")?;
                if neighbor(&self.mission, direction).is_none() {
                    self.notice = Some(Notice::Kept(crate::messages::Message::new(
                        crate::view::marks::Tone::Warn,
                        "지도 밖 방향입니다.",
                        "That direction is outside the map.",
                    )));
                    bail!("outside the map");
                }
                if menu.input == Move {
                    menu.destination = Some(direction);
                } else {
                    if matches!(menu.input, Fill | Deploy | Disarm) {
                        menu.select(menu.input);
                    }
                    menu.target = direction;
                    if menu.input == Build && menu.number.is_none() {
                        menu.start_on_takedown(&self.mission);
                    }
                }
            }
            'j' | 'k' => {
                let len = menu.row_count(&self.mission);
                ensure!(len > 0, "no selectable rows");
                menu.index = (menu.index + if key == 'k' { len - 1 } else { 1 }) % len;
                menu.detail = 0;
                menu.number = None;
            }
            'a' | 'd' if menu.input == Build => {
                let len = menu.detail_count(&self.mission).max(1);
                menu.detail = (menu.detail + if key == 'a' { len - 1 } else { 1 }) % len;
                menu.number = None;
            }
            '.' if !asked && menu.number != Some(0) && menu.would_contaminate(&self.mission) => {
                menu.confirm = true;
            }
            '.' => {
                ensure!(menu.number != Some(0), "enter a row number");
                let command = menu.command(&self.mission)?;
                let look = Look::new(&self.mission.world);
                let builds = menu.input == Build;
                if let Err(error) = self.mission.homestead(menu) {
                    menu.blocked = true;
                    return Err(error);
                }
                self.cancel();
                self.legacy_pickup = None;
                self.commands.truncate(self.committed);
                self.commands.push_str(&command);
                if builds {
                    self.ask_about(&look, Task::Build);
                }
                self.commit_commands();
                if !builds {
                    self.follow_work(look, Default::default());
                }
            }
            _ => {
                let input = HomesteadInput::ALL
                    .into_iter()
                    .find(|input| input.key() == key && input.available(&self.mission))
                    .context("choose a task or close with |")?;
                menu.select(input);
                if input == Build {
                    menu.start_on_takedown(&self.mission);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// P, Q and R save, quit and restart in both live clients, so a task with
    /// one of them could never be chosen. R would discard the campaign.
    #[test]
    fn every_task_has_its_own_free_key() {
        let mut keys = std::collections::HashSet::new();
        for input in HomesteadInput::ALL {
            let key = input.key();
            assert!(!matches!(key, 'p'..='r'), "{input:?}");
            assert!(keys.insert(key), "{input:?}");
        }
    }
}

//! Navigation aids for the continuous valley map. All predictions run on a copy.

use std::collections::BTreeSet;

use crt_core::overmap::{Landscape, Overmap, Sector, Site, REGION_SIZE};
use crt_core::{Action, Direction, Item, Point, Survivor, World, Zombie, PLAYER_MAX_HP};
use unicode_width::UnicodeWidthStr;

use super::{seconds, Language, View, AMBER, DANGER, DIM, MINT, PALE, RUST, WATER};
use crate::controls::Session;
use crate::mission::{Mission, Phase};

pub(super) const SIDEBAR_COLS: u16 = 24;
const MAX_GUIDE_CACHE: usize = 4;

#[derive(Clone, Debug, Eq, PartialEq)]
struct GuideKey {
    zone: String,
    elevation: i8,
    target: Point,
    avoid: Option<Point>,
    adjacent_fallback: bool,
    passages_revision: u64,
    dynamic_sig: u64,
    is_running: bool,
    speed: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct CachedGuide {
    key: GuideKey,
    /// Ordered squares: `squares[0]` is route origin, `squares[i + 1]` is after `steps[i]`.
    squares: Vec<Point>,
    steps: Vec<Direction>,
    elapsed_at: Vec<u64>,
    stamina_at: Vec<Option<u32>>,
    walks_after_run_at: Vec<bool>,
}

fn fnv_mix(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash = (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn guide_avoid(game: &Mission, target: Point) -> Option<Point> {
    let world = &game.world;
    game.valley
        .as_ref()
        .filter(|_| !super::mapgen_area(game))
        .and_then(|v| {
            v.avoid_pickup.filter(|&pos| {
                pos != target
                    && world
                        .items_at(pos)
                        .iter()
                        .any(|&(kind, _)| Some(kind) == v.shelter_item)
            })
        })
}

fn guide_key(game: &Mission, target: Point) -> GuideKey {
    let world = &game.world;
    let avoid = guide_avoid(game, target);
    let zone = world.active_zone();
    let mut sig = 0xcbf2_9ce4_8422_2325_u64;
    for flag in [
        world.hp() > 0,
        world.boarded_vehicle().is_some(),
        world.is_riding(),
        world.webbed() > 0,
        world.mount_webbed() > 0,
        world.knocked_down(),
        world.mutation_powered("SHELL2"),
        world.hauling(),
        world.swim_cost().is_some_and(|cost| cost >= 500),
    ] {
        sig = fnv_mix(sig, &[u8::from(flag)]);
    }
    sig = fnv_mix(
        sig,
        &world
            .movement_cost(crt_core::MOVES_PER_TURN, false, false)
            .to_le_bytes(),
    );
    sig = fnv_mix(
        sig,
        &world
            .movement_cost(crt_core::MOVES_PER_TURN, true, false)
            .to_le_bytes(),
    );
    for v in world.vehicles().filter(|v| v.zone == zone) {
        sig = fnv_mix(sig, &v.id.to_le_bytes());
        sig = fnv_mix(sig, &v.origin.x.to_le_bytes());
        sig = fnv_mix(sig, &v.origin.y.to_le_bytes());
        sig = fnv_mix(sig, &[v.facing as u8]);
        let intact = v.parts.iter().filter(|p| p.hp > 0).count();
        sig = fnv_mix(sig, &intact.to_le_bytes());
    }
    for (p, _) in world.known_traps() {
        sig = fnv_mix(sig, &p.x.to_le_bytes());
        sig = fnv_mix(sig, &p.y.to_le_bytes());
    }
    GuideKey {
        zone: zone.to_owned(),
        elevation: world.elevation(),
        target,
        avoid,
        adjacent_fallback: !((game.in_sector() && game.sector_battery.is_none())
            || game.phase != Phase::FindBattery),
        passages_revision: world.map().passages_revision(),
        dynamic_sig: sig,
        is_running: world.is_running(),
        speed: world.speed(),
    }
}

impl CachedGuide {
    fn slice_for(&self, world: &World<'_>) -> Option<Guide> {
        let player = world.player();
        let idx = self
            .squares
            .iter()
            .take(self.steps.len())
            .position(|&p| p == player)?;
        let elapsed = world.elapsed_moves();
        let stamina = world.survivor().map(|s| s.stamina);
        let exact = elapsed == self.elapsed_at[idx] && stamina == self.stamina_at[idx];
        let walk_match = !self.key.is_running
            && !self.walks_after_run_at[idx]
            && elapsed % u64::from(crt_core::MOVES_PER_TURN)
                == self.elapsed_at[idx] % u64::from(crt_core::MOVES_PER_TURN);
        if !exact && !walk_match {
            return None;
        }
        let end = *self.elapsed_at.last()?;
        Some(Guide {
            path: self.squares[idx + 1..].iter().copied().collect(),
            first: self.steps[idx],
            moves: end.saturating_sub(self.elapsed_at[idx]),
            walks_after_run: self.walks_after_run_at[idx],
        })
    }
}

pub(super) struct Guide {
    pub path: BTreeSet<Point>,
    first: Direction,
    moves: u64,
    walks_after_run: bool,
}

impl Guide {
    #[cfg(test)]
    pub fn plan(game: &Mission) -> Option<Self> {
        Self::to(game, game.target()?)
    }

    pub(super) fn plan_cached(session: &Session) -> Option<Self> {
        Self::to_cached(session, session.mission.target()?)
    }

    pub(super) fn to_cached(session: &Session, target: Point) -> Option<Self> {
        let game = &session.mission;
        let key = guide_key(game, target);
        if let Ok(mut cache) = session.guide_cache.lock() {
            if let Some(pos) = cache.iter().position(|entry| entry.key == key) {
                if let Some(guide) = cache[pos].slice_for(&game.world) {
                    let entry = cache.remove(pos);
                    cache.push(entry);
                    return Some(guide);
                }
            }
        }
        let entry = Self::build_cached(game, key)?;
        let guide = entry.slice_for(&game.world);
        if let Ok(mut cache) = session.guide_cache.lock() {
            cache.retain(|existing| existing.key != entry.key);
            if cache.len() >= MAX_GUIDE_CACHE {
                cache.remove(0);
            }
            cache.push(entry);
        }
        guide
    }

    fn build_cached(game: &Mission, key: GuideKey) -> Option<CachedGuide> {
        let world = &game.world;
        let avoid = key.avoid;
        let route = world
            .walking_route_avoiding(key.target, avoid)
            .or_else(|| {
                if !key.adjacent_fallback {
                    return None;
                }
                Direction::ALL
                    .into_iter()
                    .filter_map(|dir| key.target.neighbor(dir))
                    .filter_map(|p| world.walking_route_avoiding(p, avoid))
                    .min_by_key(|route| route.moves)
            })?;
        route.steps.first()?;
        // Price the walking path with the selected pace, stamina and partial turn.
        // Enemies may move before we get there, so guidance excludes combat.
        let mut trial = world.navigation_copy();
        let mut squares = Vec::with_capacity(route.steps.len() + 1);
        let mut elapsed_at = Vec::with_capacity(route.steps.len() + 1);
        let mut stamina_at = Vec::with_capacity(route.steps.len() + 1);
        let mut stopped_at = Vec::with_capacity(route.steps.len());
        squares.push(trial.player());
        elapsed_at.push(trial.elapsed_moves());
        stamina_at.push(trial.survivor().map(|s| s.stamina));
        for &direction in &route.steps {
            // A stop on the last step still means we ran the entire route.
            stopped_at.push(world.is_running() && !trial.is_running());
            trial.apply(Action::Step(direction));
            squares.push(trial.player());
            elapsed_at.push(trial.elapsed_moves());
            stamina_at.push(trial.survivor().map(|s| s.stamina));
        }
        let mut walks_after_run_at = vec![false; route.steps.len()];
        let mut walked = false;
        for i in (0..route.steps.len()).rev() {
            walked |= stopped_at[i];
            walks_after_run_at[i] = walked;
        }
        Some(CachedGuide {
            key,
            squares,
            steps: route.steps,
            elapsed_at,
            stamina_at,
            walks_after_run_at,
        })
    }

    #[cfg(test)]
    pub(super) fn to(game: &Mission, target: Point) -> Option<Self> {
        let entry = Self::build_cached(game, guide_key(game, target))?;
        entry.slice_for(&game.world)
    }

    #[cfg(test)]
    pub(super) fn first(&self) -> Direction {
        self.first
    }

    pub(super) fn hint(&self, game: &Mission, language: Language) -> String {
        let tr = |ko, en| language.text(ko, en);
        let label = if !game.survival {
            tr("경로", "Route")
        } else if self.walks_after_run {
            tr("달리기→걷기", "Run→Walk")
        } else if game.world.is_running() {
            tr("달리기", "Run")
        } else {
            tr("도보", "Walk")
        };
        let dir = arrow(self.first);
        let time = seconds(self.moves);
        let mut text = format!("{dir}  {label}  {time} s");
        if text.width() > usize::from(SIDEBAR_COLS) {
            text = format!("{dir} {label} {time}s");
        }
        text
    }
}

fn address(square: Point) -> String {
    let sector = Overmap::sector_of(square);
    format!("{}{}", char::from(b'A' + sector.x as u8), sector.y + 1)
}

pub(super) fn offset(language: Language, from: Point, to: Point) -> String {
    let tr = |ko, en| language.text(ko, en);
    let mut axes = Vec::new();
    if to.x != from.x {
        let label = if to.x > from.x {
            tr("동", "E")
        } else {
            tr("서", "W")
        };
        axes.push(format!("{label} {}", from.x.abs_diff(to.x)));
    }
    if to.y != from.y {
        let label = if to.y > from.y {
            tr("남", "S")
        } else {
            tr("북", "N")
        };
        axes.push(format!("{label} {}", from.y.abs_diff(to.y)));
    }
    axes.join("  ")
}

pub(super) fn arrow(direction: Direction) -> char {
    use Direction::*;
    match direction {
        North => '↑',
        NorthEast => '↗',
        East => '→',
        SouthEast => '↘',
        South => '↓',
        SouthWest => '↙',
        West => '←',
        NorthWest => '↖',
    }
}

impl View {
    /// The gate belongs to the active map. Keep its coordinates before the
    /// BN id so a long map name cannot hide how to reach the crossing.
    pub(super) fn sector_hint(&self, game: &Mission, cols: u16) -> String {
        let id = game.sector_id().expect("sector destination");
        let gate = game.sector_gate().expect("connected gate");
        let key = if game.in_sector() {
            self.language.text("< 대피소로 귀환", "< Return to shelter")
        } else {
            self.language
                .text("> 대피소에서 진입", "> Enter at shelter")
        };
        let text = format!("  {key} ({},{})   {id}", gate.x, gate.y);
        self.paint(AMBER, super::fit_name(&text, usize::from(cols)))
    }

    pub(super) fn combat_stats(&self, game: &Mission) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let world = &game.world;
        if world.ranged_enabled() && world.wielded_ranged().is_some() {
            return super::fit_name(
                &format!(
                    "{} {}  {} {}",
                    tr("반동", "Recoil"),
                    world.recoil(),
                    tr("착용", "Worn"),
                    world.worn_armor_ids().count()
                ),
                usize::from(SIDEBAR_COLS),
            );
        }
        let damage = world.attack_damage();
        let duration = seconds(u64::from(world.elapsed_cost(world.attack_cost())));
        if world.combat_enabled() {
            // A strike now rolls damage. The weapon's accuracy modifier and
            // the elapsed cost are knowable before the player commits.
            let hit = self.to_hit(game, world.weapon());
            let layers = world.worn_armor_ids().count();
            return super::fit_name(
                &format!("{hit}/{duration}s  {} {layers}", tr("착용", "Worn")),
                usize::from(SIDEBAR_COLS),
            );
        }
        let armor = world.protection();
        let stats = format!(
            "{} {damage}/{duration}s  {} {armor}",
            tr("공격", "ATK"),
            tr("방어", "Armor")
        );
        if stats.width() <= usize::from(SIDEBAR_COLS) {
            stats
        } else {
            // Heavy custom weapons and encumbrance can push a swing past 1,000 s.
            let gap = if duration.len() > 6 { " " } else { "  " };
            format!(
                "{}{damage}/{duration}s{gap}{}{armor}",
                tr("공", "AT"),
                tr("방", "DF")
            )
        }
    }

    /// Keep the low-stamina warning visible without color, including in paused views.
    pub(super) fn stamina(&self, game: &Mission, survivor: Survivor) -> String {
        let maximum = game.world.stamina_max();
        let low = survivor.is_winded(maximum);
        let warning = if low {
            self.language.text(" 부족", " LOW")
        } else {
            ""
        };
        let points = format!("{}/{maximum}", survivor.stamina);
        let label = self.language.text("지구력", "Stamina");
        let mut text = format!("{label} {points}{warning}");
        if text.width() > usize::from(SIDEBAR_COLS) {
            // Modded maxima can require ten digits on both sides of the slash.
            text = format!("SP{}{points}", if low { '!' } else { ' ' });
        }
        self.paint(if low { DANGER } else { MINT }, text)
    }

    pub(super) fn health(&self, game: &Mission) -> String {
        if !game.survival {
            return String::new();
        }
        let hp = game.world.hp();
        let color = if hp <= PLAYER_MAX_HP / 4 {
            DANGER
        } else if hp <= PLAYER_MAX_HP / 2 {
            AMBER
        } else {
            MINT
        };
        let health = if game.world.injuries().is_some() {
            format!("{} {hp}%", self.language.text("생명력", "Vitals"))
        } else {
            format!("HP {hp}/{PLAYER_MAX_HP}")
        };
        format!(
            "{}  {} {}",
            self.paint(color, health),
            self.language.text("처치", "Kills"),
            game.world.survivor_kills()
        )
    }

    fn location(&self, region: &Overmap, here: Point) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let label = match region.sector(Overmap::sector_of(here)).unwrap().landscape {
            Landscape::Woods => tr("숲", "Woods"),
            Landscape::Meadow => tr("초지", "Meadow"),
            Landscape::River => tr("강변", "River"),
            Landscape::Bridge => tr("다리", "Bridge"),
            Landscape::Building(site) => match site {
                Site::Shelter => tr("대피소", "Shelter"),
                Site::Depot => tr("창고", "Depot"),
                Site::Tower => tr("중계탑", "Radio tower"),
                Site::Cabin => tr("오두막", "Cabin"),
            },
        };
        format!("{}  {label}", address(here))
    }

    pub(super) fn valley_sidebar(
        &self,
        game: &Mission,
        region: &Overmap,
        guide: Option<&Guide>,
        visible: &[&Zombie],
    ) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let here = game.world.player();
        let destination;
        let title = if let Some(id) = game.sector_id().filter(|_| !game.phase.finished()) {
            let gate = game.sector_gate().expect("connected valley");
            let text = if here == gate {
                format!("> {}  {id}", tr("진입", "Enter"))
            } else {
                format!("H {} ({},{})", tr("대피소", "Shelter"), gate.x, gate.y)
            };
            destination = super::fit_name(&text, usize::from(SIDEBAR_COLS));
            destination.as_str()
        } else if game.survival {
            tr("황혼 계곡  /  생존", "DUSK VALLEY  /  SURVIVAL")
        } else {
            tr("황혼 계곡", "DUSK VALLEY")
        };
        let mut labels = self.clock(game, title);
        labels.push(self.health(game));
        let location = self.location(region, here);
        let count = game.world.count(Item::Bandage);
        let bandages = tr("붕대", "Bandages");
        let supplies = if count == 0 { DIM } else { MINT };
        let reach = game.world.reach();
        let range = tr("사거리", "Reach");
        let survivor = game.world.survivor();
        if let Some(profile) = survivor {
            // At 56 × 21 even the last hit, a two-line enemy and the pile key must fit.
            labels.push(self.stamina(game, profile));
            let cost = game.world.stamina_cost();
            let mut strike = format!("{} -{cost}", tr("공격당", "Per hit"));
            if reach > 1 {
                strike.push_str(&format!(" / {range} {reach}"));
                if strike.width() > usize::from(SIDEBAR_COLS) {
                    strike = format!("-{cost}/{} / {range} {reach}", tr("타", "hit"));
                }
            }
            labels.push(
                self.held_gun(game)
                    .unwrap_or_else(|| self.paint(AMBER, strike)),
            );
            labels.push(self.paint(WATER, self.combat_stats(game)));
            labels.push(self.paint(PALE, format!("{location} @{},{}", here.x, here.y)));
            let pile = tr("& 묶음", "& Pile");
            let gap = if count < 10_000 { " " } else { "" };
            let number = format!("×{gap}{count}");
            // A long count first takes the space after the sign, and then
            // cuts the name, never the number.
            let room = usize::from(SIDEBAR_COLS)
                .saturating_sub(pile.width() + " !  ".width() + number.width());
            let sign = if bandages.width() > room { "!" } else { "! " };
            let name = super::fit_name(bandages, room + 2 - sign.len());
            let pile = self.paint(MINT, pile);
            let packs = self.paint(supplies, format!("{sign}{name} {number}"));
            labels.push(format!("{pile} {packs}"));
        } else {
            labels.push(self.paint(PALE, location));
            labels.push(if game.survival && reach > 1 {
                let reach = self.paint(AMBER, format!("/ {range} {reach}"));
                format!("@ ({},{})  {reach}", here.x, here.y)
            } else {
                format!("@  ({}, {})", here.x, here.y)
            });
            labels.push(if game.survival {
                self.paint(supplies, format!("!  {bandages} × {count}"))
            } else {
                String::new()
            });
        }
        // Keep the last contact separate from the totals in the log. Multiple enemies
        // can hit during a single action and the last one may be fully blocked.
        if let Some(part) = game.world.last_hit_part() {
            let part = self.language.body_part(part);
            let blocked = game.world.last_hit_blocked();
            labels.push(self.paint(
                if blocked > 0 { WATER } else { DANGER },
                if self.language.korean() {
                    format!("피격 {part} 막음 {blocked}")
                } else {
                    format!("Last  {part}  Block {blocked}")
                },
            ));
        }
        if let Some(target) = game.target() {
            let (marker, label, color) = if game.sector_battery.is_some() {
                ('*', tr("구역", "Sector"), AMBER)
            } else if game.phase == Phase::FindBattery {
                let name = if region.landmark(Site::Depot) == Some(target) {
                    tr("창고", "Depot")
                } else {
                    tr("배터리", "Cell")
                };
                ('*', name, AMBER)
            } else {
                ('>', tr("중계탑", "Tower"), MINT)
            };
            let site = format!("{marker}  {}  {label}", address(target));
            if survivor.is_some() || game.world.last_hit_part().is_some() {
                // One row for the target leaves both enemy rows visible at 56 × 21.
                labels.push(self.paint(color, format!("{site}  ({},{})", target.x, target.y)));
            } else {
                labels.push(self.paint(color, site));
                labels.push(format!("   ({}, {})", target.x, target.y));
            }
            labels.push(format!("   {}", offset(self.language, here, target)));
            labels.push(match guide {
                _ if game.sector_battery.is_some() && here == target => {
                    self.paint(AMBER, tr("> 배터리 회수", "> Retrieve battery"))
                }
                _ if game.phase == Phase::FindBattery
                    && game.sector_battery.is_none()
                    && game.world.can_access_items(target)
                    && (game.world.manual_pickup()
                        || here == target
                        || game
                            .world
                            .map()
                            .at(target)
                            .and_then(|cell| cell.move_cost())
                            .is_none()) =>
                {
                    self.paint(AMBER, tr("[,] 배터리 줍기", "[,] Pick up battery"))
                }
                Some(plan) => self.paint(MINT, plan.hint(game, self.language)),
                None => tr("G  경로 표시", "G  Show route").into(),
            });
        } else {
            labels.extend([
                self.paint(PALE, tr("임무 종료", "Mission ended")),
                tr("R  다시 도전", "R  Try again").into(),
                tr("M  지역 지도", "M  Overmap").into(),
                String::new(),
            ]);
        }
        if game.survival {
            if survivor.is_none() {
                labels.push(self.paint(WATER, self.combat_stats(game)));
            }
            if !game.phase.finished() {
                let distance = |p: Point| here.x.abs_diff(p.x).max(here.y.abs_diff(p.y));
                if let Some(zombie) = visible.iter().min_by_key(|z| distance(z.position)) {
                    let (symbol, color, name) = self.enemy(game, zombie.kind);
                    labels
                        .push(self.paint(color, super::fit_name(name, usize::from(SIDEBAR_COLS))));
                    let direction = offset(self.language, here, zombie.position);
                    let status = format!("{symbol}  {direction}  HP {}", zombie.hp);
                    let status = if status.width() > usize::from(SIDEBAR_COLS) {
                        format!("{symbol} {direction} HP {}", zombie.hp)
                    } else {
                        status
                    };
                    labels.push(self.paint(color, status));
                } else {
                    labels.push(self.paint(DIM, tr("보이는 좀비 없음", "No zombies in view")));
                }
            }
            if survivor.is_none() {
                labels.push(self.paint(MINT, tr("& 묶음  ! 붕대", "& Pile  ! Bandages")));
            }
            if visible.is_empty() && !game.phase.finished() {
                labels.push(tr("Z 일반  z 부패  B 강인", "Z Basic  z Rot  B Tough").into());
            }
        } else {
            labels.push(String::new());
        }
        labels.extend([
            tr("♣ 나무  ~ 물  = 다리", "♣ Tree  ~ Water = Bridge").into(),
            tr("+ 문   \" 창문  ░ 도로", "+ Door  \" Glass  ░ Road").into(),
        ]);
        labels
    }

    fn sector_icon(&self, sector: &Sector) -> String {
        use Landscape::*;
        use Site::*;
        let (color, symbol) = match sector.landscape {
            Building(Shelter) => (PALE, 'H'),
            Building(Cabin) => (RUST, 'C'),
            Building(Depot) => (AMBER, '*'),
            Building(Tower) => (MINT, '>'),
            Woods => (108, '♣'),
            Meadow => (DIM, '·'),
            Bridge if sector.road(Direction::East) => (AMBER, '╪'),
            Bridge => (AMBER, '╫'),
            River => (WATER, '≈'),
        };
        self.paint(color, symbol)
    }

    fn link(&self, region: &Overmap, p: Point, dir: Direction) -> String {
        let across = dir == Direction::East;
        let sector = region.sector(p).unwrap();
        let water = |s: &Sector| matches!(s.landscape, Landscape::River | Landscape::Bridge);
        if sector.road(dir) {
            self.paint(PALE, if across { "────" } else { "│" })
        } else if water(sector)
            && p.neighbor(dir)
                .and_then(|next| region.sector(next))
                .is_some_and(water)
        {
            self.paint(WATER, if across { "≈≈≈≈" } else { "≈" })
        } else if across {
            "    ".into()
        } else {
            " ".into()
        }
    }

    pub(super) fn overmap(&self, game: &Mission, region: &Overmap) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        // A sector uses its own local coordinates. Its connection remains
        // at the valley shelter, even when the survivor walks away from it.
        let here = if game.in_sector() {
            region.landmark(Site::Shelter).expect("valley shelter")
        } else {
            game.world.player()
        };
        let location = Overmap::sector_of(here);
        let depot = region.landmark(Site::Depot).unwrap_or(game.battery);
        let marker = if game.sector_battery.is_some() {
            region.landmark(Site::Shelter).expect("connected shelter")
        } else if game.phase == Phase::FindBattery {
            game.battery
        } else {
            depot
        };
        let cache = game
            .valley
            .as_ref()
            .filter(|_| !game.in_sector())
            .and_then(|v| v.cache)
            .filter(|&p| !game.world.items_at(p).is_empty());
        let label = |s: &str| format!("  {s}{}", " ".repeat(24usize.saturating_sub(s.width())));
        let mut rows = vec![
            self.paint(
                RUST,
                label(tr("황혼 계곡  /  지역 지도", "DUSK VALLEY  /  OVERMAP")),
            ),
            label(""),
            "     A    B    C    D    E".into(),
        ];
        for y in 0..REGION_SIZE {
            let mut row = format!("  {}  ", y + 1);
            let mut below = "     ".to_owned();
            for x in 0..REGION_SIZE {
                let p = Point { x, y };
                let sector = region.sector(p).unwrap();
                let icon = if p == location {
                    self.paint(AMBER, '@')
                } else if game.phase == Phase::FindBattery && p == Overmap::sector_of(marker) {
                    self.paint(AMBER, '*')
                } else if game.phase == Phase::FindBattery
                    && sector.landscape == Landscape::Building(Site::Depot)
                {
                    self.paint(DIM, 'D')
                } else if cache.is_some_and(|square| p == Overmap::sector_of(square)) {
                    self.paint(MINT, '&')
                } else {
                    self.sector_icon(sector)
                };
                row.push_str(&icon);
                if x + 1 < REGION_SIZE {
                    row.push_str(&self.link(region, p, Direction::East));
                }
                if y + 1 < REGION_SIZE {
                    below.push_str(&self.link(region, p, Direction::South));
                    if x + 1 < REGION_SIZE {
                        below.push_str("    ");
                    }
                }
            }
            rows.push(row);
            if y + 1 < REGION_SIZE {
                rows.push(below);
            }
        }
        rows.extend([
            label(""),
            label(tr("구역당 24 × 24칸", "24 × 24 per sector")),
        ]);
        let labels = [
            self.paint(PALE, self.location(region, here)),
            if game.in_sector() {
                let p = game.world.player();
                format!("@ {} ({},{})", tr("구역 내부", "In sector"), p.x, p.y)
            } else {
                format!("@  ({}, {})", here.x, here.y)
            },
            self.health(game),
            self.paint(
                AMBER,
                format!(
                    "*  {}  {}",
                    address(marker),
                    if game.sector_battery.is_some() {
                        tr("구역 배터리", "Sector battery")
                    } else if marker == depot {
                        tr("창고", "Depot")
                    } else {
                        tr("배터리", "Battery")
                    }
                ),
            ),
            if let Some(pos) = game.sector_battery {
                format!("   {} ({}, {})", tr("내부", "Inside"), pos.x, pos.y)
            } else {
                format!("   ({}, {})", marker.x, marker.y)
            },
            self.paint(
                MINT,
                format!(
                    ">  {}  {}",
                    address(game.relay),
                    tr("중계탑", "Radio tower")
                ),
            ),
            format!("   ({}, {})", game.relay.x, game.relay.y),
            cache
                .map(|p| {
                    self.paint(
                        MINT,
                        format!(
                            "&  {}  {} ({}, {})",
                            address(p),
                            tr("보급품", "Loot"),
                            p.x,
                            p.y
                        ),
                    )
                })
                .unwrap_or_default(),
            tr("H 대피소  C 오두막", "H Shelter  C Cabin").into(),
            tr("♣ 숲      · 초지", "♣ Woods    · Meadow").into(),
            tr("≈ 강      ─ 도로", "≈ River    ─ Road").into(),
            tr("╪ ╫ 다리", "╪ ╫ Bridge").into(),
            game.world
                .survivor()
                .map(|profile| self.stamina(game, profile))
                .unwrap_or_default(),
            format!(
                "{}  {} s",
                tr("남은 시간", "Time left"),
                seconds(game.remaining())
            ),
        ];
        for (row, label) in rows.iter_mut().zip(labels) {
            if !label.is_empty() {
                row.push_str("    ");
                row.push_str(&label);
            }
            row.truncate(row.trim_end().len());
        }
        rows
    }
}

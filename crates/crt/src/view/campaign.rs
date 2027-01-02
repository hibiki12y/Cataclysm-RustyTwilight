//! A region address identifies a whole map. Exit coordinates refer to tiles
//! on the current map, including when the valley connects to a smaller site.

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

use crt_core::overmap::{RegionCoord, RegionKind, Vertical, SECTOR_SIZE};
use crt_core::{Direction, Point};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::{
    fit_name,
    screen::{Line, Span},
    seconds,
    valley::{arrow, offset},
    Guide, Language, View, AMBER, DANGER, DIM, MINT, PALE, RUST, SIDEBAR_COLS, WATER,
};
use crate::controls::{MapView, NativeMissionHint, Session};
use crate::mission::{Mission, SIDES};

/// Plot a walk through the same terrain the survivor can inspect on the atlas.
/// A private path mark can lower a known tile's cost, never reveal a new tile.
pub(crate) fn scenario_route(game: &Session, target: [i32; 3]) -> Option<Vec<[i32; 3]>> {
    let mission = &game.mission;
    let world = &mission.world;
    if !mission.scenario_world()
        || mission.phase.finished()
        || world.boarded_vehicle().is_some()
        || world.is_riding()
    {
        return None;
    }
    let atlas = ScenarioAtlas::new(mission);
    let data = world.map().catalog();
    let mut types = HashMap::new();
    crt_core::overmap::walking_path(atlas.here, target, |at| {
        let (id, _) = atlas.known_terrain(at, |_| true)?;
        if at != atlas.here && game.map_notes.is_dangerous(at) {
            return None;
        }
        let kind = *types
            .entry(id)
            .or_insert_with(|| data.overmap_display(id).map(|t| t.0));
        Some((kind?, game.map_notes.is_path(at)))
    })
}

fn initially_known(
    origin: Option<[i32; 3]>,
    [x, y, z]: [i32; 3],
    radius: u32,
    circular: bool,
) -> bool {
    let Some([sx, sy, _]) = origin.filter(|_| z == 0) else {
        return false;
    };
    let dx = sx.abs_diff(x);
    let dy = sy.abs_diff(y);
    dx <= radius && dy <= radius && (!circular || dx * dx + dy * dy <= radius * radius)
}

/// The local area's visible and remembered squares can reveal portions of
/// several OMTs. Checking only an OMT's northwest corner misses buildings.
pub(super) struct ScenarioAtlas<'g, 'a> {
    game: &'g Mission<'a>,
    gaze: OnceCell<crt_core::Gaze<'g, 'a>>,
    here: [i32; 3],
    radius: u32,
    circular: bool,
    show_missions: bool,
    view: MapView,
}

impl<'g, 'a> ScenarioAtlas<'g, 'a> {
    pub(super) fn new(game: &'g Mission<'a>) -> Self {
        let world = &game.world;
        let [x, y] = world.atlas_position();
        let options = world.map().catalog().options();
        Self {
            game,
            gaze: OnceCell::new(),
            here: [x, y, i32::from(world.elevation())],
            radius: options.initial_visibility(),
            circular: options.bool("CIRCLEDIST").unwrap_or(true),
            show_missions: true,
            view: MapView::default(),
        }
    }

    /// The large map with the switches of the player.
    pub(super) fn charted(session: &'g Session<'a>) -> Self {
        let view = session.scenario_controls.map_view;
        Self {
            show_missions: !view.bare,
            view,
            ..Self::new(&session.mission)
        }
    }

    /// A forest trail looks like the forest around it when the player hides
    /// the trails.
    pub(super) fn drawn<'i>(&self, id: &'i str) -> &'i str {
        if self.view.no_trails && id.starts_with("forest_trail_") {
            "forest"
        } else {
            id
        }
    }

    /// The letter and the colour of a terrain by its full id.
    pub(super) fn sign(&self, id: &str) -> Option<(char, &'g str)> {
        let data = self.game.world.map().catalog();
        let use_code = || data.overmap_land_use(id).filter(|_| self.view.land_use);
        use_code().or_else(|| {
            data.overmap_display(id)
                .map(|(_, sign, color)| (sign, color))
        })
    }

    /// The names of the cities whose middle the survivor knows.
    pub(super) fn cities(&self, lang: Language, z: i32) -> Vec<([i32; 2], &'static str)> {
        if z != 0 || self.view.no_cities {
            return Vec::new();
        }
        let cities = self.game.world.scenario_cities();
        cities
            .filter(|([x, y], _)| self.known_id([*x, *y, 0]).is_some())
            .map(|(at, [en, ko])| (at, lang.text(ko, en)))
            .collect()
    }

    /// Like BN's overmap, show tracked vehicles only on known surface
    /// squares. Resolve names at the cursor so a rename is visible at once.
    pub(super) fn vehicle_marks(
        &self,
        lang: Language,
        center: [i32; 3],
        [width, height]: [u16; 2],
    ) -> crate::map_notes::VehicleMarks {
        let mut marks = crate::map_notes::VehicleMarks::default();
        if center[2] != 0 || self.view.bare {
            return marks;
        }
        let world = &self.game.world;
        for (at, v) in world.tracked_vehicles() {
            if at[0].abs_diff(center[0]) <= u32::from(width / 2)
                && at[1].abs_diff(center[1]) <= u32::from(height / 2)
                && self.known_id(at).is_some()
            {
                marks.at.insert(at);
                if at == center {
                    marks.names.push(lang.vehicle_name(world, v).into_owned());
                }
            }
        }
        marks
    }

    /// A custom waypoint takes priority in the sidebar. It does not change
    /// which tiles a mission has revealed.
    pub(super) fn with_mission_markers(mut self, show: bool) -> Self {
        self.show_missions = show;
        self
    }

    fn seen(&self, at: [i32; 3]) -> bool {
        let world = &self.game.world;
        if world.remembered_overmap_tile(at) {
            return true;
        }
        let Some([xs, mut ys]) = world.map().overmap_tile_bounds(at) else {
            return false;
        };
        let gaze = self.gaze.get_or_init(|| world.gaze());
        ys.any(|y| xs.clone().any(|x| gaze.sees(Point { x, y })))
    }

    /// The sidebar follows the survivor even while the large map is panned.
    pub(super) fn tile(&self, lang: Language, dx: i32, dy: i32) -> Option<AtlasTile<'g>> {
        self.tile_at(lang, self.here, dx, dy)
    }

    /// The sidebar highlights the terrain symbol where the survivor stands
    /// instead of replacing it with an at sign.
    pub(super) fn standing_symbol(&self) -> Option<char> {
        let world = &self.game.world;
        let id = world.scenario_terrain(self.here)?;
        let (_, glyph, _) = world.map().catalog().overmap_display(id)?;
        (glyph.width() == Some(1) && !super::screen::unprintable(glyph)).then_some(glyph)
    }

    /// Search can reject a terrain type before consulting the survivor's
    /// memory. A matching tile must still pass the chart's visibility check.
    fn known_terrain(
        &self,
        at: [i32; 3],
        accepts: impl FnOnce(&'g str) -> bool,
    ) -> Option<(&'g str, bool)> {
        let world = &self.game.world;
        let id = world.scenario_terrain(at)?;
        if !accepts(id) {
            return None;
        }
        let objective = world.scenario_mission_at(at);
        let charted = world.chart_shows(at, id);
        if at != self.here
            && !initially_known(world.scenario_origin(), at, self.radius, self.circular)
            && !charted
            && !objective
            && !world.scenario_mission_reveals(at)
            && !self.seen(at)
        {
            return None;
        }
        Some((id, objective))
    }

    /// The full id of a square the survivor knows.
    pub(super) fn known_id(&self, at: [i32; 3]) -> Option<&'g str> {
        self.known_terrain(at, |_| true).map(|(id, _)| id)
    }

    pub(super) fn tile_at(
        &self,
        lang: Language,
        [cx, cy, z]: [i32; 3],
        dx: i32,
        dy: i32,
    ) -> Option<AtlasTile<'g>> {
        let at = [cx.checked_add(dx)?, cy.checked_add(dy)?, z];
        let (id, objective) = self.known_terrain(at, |_| true)?;
        let data = self.game.world.map().catalog();
        let id = self.drawn(id);
        let mut tile = match data.overmap_display(id).zip(self.sign(id)) {
            Some(((key, ..), (glyph, color))) => {
                let name = lang.named(data, crt_core::Named::OvermapTerrain, key);
                let (fg, bg) = map_colors(color);
                let glyph = if glyph.width() == Some(1) && !super::screen::unprintable(glyph) {
                    glyph
                } else {
                    '?'
                };
                AtlasTile {
                    name,
                    glyph,
                    fg,
                    bg,
                    target: false,
                }
            }
            None => AtlasTile::marker(lang.text("미확인", "Unknown"), '?', DIM),
        };
        if at == self.here {
            tile = AtlasTile::marker(tile.name, '@', AMBER);
        } else if objective && self.show_missions {
            tile = AtlasTile::marker(tile.name, '*', 1);
            tile.target = true;
        }
        Some(tile)
    }
}

#[derive(Clone, Copy)]
pub(super) struct AtlasTile<'a> {
    pub name: &'a str,
    pub glyph: char,
    pub fg: u8,
    pub bg: Option<u8>,
    pub target: bool,
}

impl<'a> AtlasTile<'a> {
    fn marker(name: &'a str, glyph: char, fg: u8) -> Self {
        Self {
            name,
            glyph,
            fg,
            bg: None,
            target: false,
        }
    }

    fn span(self) -> Span {
        Span {
            text: self.glyph.to_string(),
            fg: Some(self.fg),
            bg: self.bg,
        }
    }
}

/// The letters of city names over the squares around `center`, as
/// `draw_city_labels` puts them. A wide letter also covers the square after
/// it, which then holds nothing. A name that does not fit is left out, and so
/// is one right under the cursor.
fn city_letters(
    cities: &[([i32; 2], &str)],
    center: [i32; 2],
    [wide, high]: [i32; 2],
) -> HashMap<[i32; 2], Option<char>> {
    let mut letters = HashMap::new();
    for ([x, y], name) in cities {
        let width = name.width() as i32;
        let (dx, dy) = (x - center[0] - width / 2, y - center[1]);
        let fits = dx >= -wide && dx + width <= wide + 1 && dy.abs() <= high;
        if !fits || dy.abs() <= 1 && (dx - 1..=dx + width).contains(&0) {
            continue;
        }
        let mut at = dx;
        for letter in name.chars() {
            let end = at + letter.width().unwrap_or(0) as i32;
            letters.extend((at..end).map(|n| ([n, dy], (n == at).then_some(letter))));
            at = end;
        }
    }
    letters
}

/// BN's normal, inverted and highlighted color names use the first 16
/// entries of the browser's xterm palette. A highlight has a blue backdrop.
pub(super) fn map_colors(name: &str) -> (u8, Option<u8>) {
    fn index(name: &str) -> Option<u8> {
        Some(match name {
            "black" => 0,
            "red" => 1,
            "green" => 2,
            "brown" => 3,
            "blue" => 4,
            "magenta" => 5,
            "cyan" => 6,
            "light_gray" => 7,
            "dark_gray" => 8,
            "light_red" => 9,
            "light_green" => 10,
            "yellow" => 11,
            "light_blue" => 12,
            "pink" => 13,
            "light_cyan" => 14,
            "white" => 15,
            _ => return None,
        })
    }
    if let Some(bg) = name.strip_prefix("i_").and_then(index) {
        // BN's inverted black and dark gray use black-on-white pair 32.
        return (
            0,
            Some(match bg {
                0 => 7,
                8 => 15,
                _ => bg,
            }),
        );
    }
    if let Some(fg) = name.strip_prefix("h_").and_then(index) {
        return (fg, Some(4));
    }
    let name = name.strip_prefix("c_").unwrap_or(name);
    if let Some(fg) = index(name) {
        return (fg, None);
    }
    if let Some((fg, bg)) = name.rsplit_once('_') {
        if let (Some(fg), Some(bg)) = (index(fg), index(bg)) {
            return (fg, Some(bg % 8));
        }
    }
    (PALE, None)
}

/// A visible pet may follow once its owner clears the landing. Tied,
/// immobile or hidden animals must not turn a warning into a promise.
pub(super) fn led_stair_pet(game: &Mission) -> bool {
    let world = &game.world;
    world.native_pet_stairs_enabled()
        && world.monsters().iter().any(|m| {
            world
                .pet_leash(m)
                .is_some_and(|leash| leash.leading && !leash.tied)
                && world.native_animal_following(m) == Some(true)
        })
}

pub(super) struct Exit {
    pub direction: Direction,
    pub position: Point,
    key: char,
    destination: RegionCoord,
}

/// The letter of a region that only a map item has shown, by its kind.
fn atlas(game: &Mission, coord: RegionCoord) -> Option<char> {
    game.map_shows(coord).then(|| match game.kind_of(coord) {
        RegionKind::City => 'C',
        RegionKind::Road => 'R',
        RegionKind::Wilderness => 'W',
        RegionKind::Valley | RegionKind::Special => 'S',
    })
}

/// Query the four boundaries once per view. The map can contain hundreds
/// of visible tiles, but only the gate at each boundary permits crossing.
pub(super) fn exits(game: &Mission) -> Vec<Exit> {
    if game.campaign.is_none() || game.scenario_world() || game.tutorial().is_some() {
        return Vec::new();
    }
    SIDES
        .into_iter()
        .zip(['W', 'D', 'S', 'A'])
        .filter_map(|(direction, key)| {
            Some(Exit {
                direction,
                key,
                position: game.region_exit(direction)?,
                destination: game.region_coord().neighbor(direction)?,
            })
        })
        .collect()
}

impl Language {
    /// Search displayed names alone, including the bundled Korean and English
    /// names. Resolve aliases once per terrain type, across all its rotations.
    pub(crate) fn find_overmap_terrain(
        self,
        game: &Mission,
        [x, y, z]: [i32; 3],
        radius: i32,
        mut matches: impl FnMut(&str) -> bool,
    ) -> Vec<[i32; 3]> {
        let atlas = ScenarioAtlas::new(game);
        let data = game.world.map().catalog();
        let languages = [self, Self::En, crate::translate::Tongue::bundled_korean()];
        // Most cells share a raw terrain id. Several ids can in turn share
        // a display key, such as the different connections of one road.
        let mut by_id = HashMap::new();
        let mut by_key = HashMap::new();
        let mut matches_id = |id: &str| {
            let Some((key, _, _)) = data.overmap_display(id) else {
                return false;
            };
            *by_key.entry(key).or_insert_with(|| {
                let kind = crt_core::Named::OvermapTerrain;
                // Language::named falls back to the raw id for a missing name.
                data.display_name_entry(kind, key).is_some()
                    && matches(&languages.map(|lang| lang.named(data, kind, key)).join("\n"))
            })
        };
        let mut hits = Vec::new();
        for ty in y.saturating_sub(radius)..=y.saturating_add(radius) {
            for tx in x.saturating_sub(radius)..=x.saturating_add(radius) {
                let at = [tx, ty, z];
                let known = atlas
                    .known_terrain(at, |id| *by_id.entry(id).or_insert_with(|| matches_id(id)));
                if known.is_some() {
                    hits.push(at);
                }
            }
        }
        hits
    }

    /// Use the BN terrain record even when the atlas has added a rotation
    /// or a road connection suffix. Named sections take precedence.
    pub(super) fn scenario_name<'a>(self, game: &'a Mission, at: [i32; 3]) -> &'a str {
        let data = game.world.map().catalog();
        game.world
            .scenario_terrain(at)
            .and_then(|id| data.overmap_display(id))
            .map_or_else(
                || self.text("미확인", "Unknown"),
                |(base, _, _)| self.named(data, crt_core::Named::OvermapTerrain, base),
            )
    }

    /// Public position for players and followers. Local coordinates repeat
    /// across maps, so resolve the actual map that owns this square first.
    pub(super) fn scenario_place(self, game: &Mission, zone: &str, at: Point) -> String {
        let Some([x, y, z]) = game
            .world
            .zone_map(zone)
            .and_then(|map| map.absolute_position(at))
        else {
            return self.text("다른 지역", "Elsewhere").to_owned();
        };
        let side = i32::from(SECTOR_SIZE);
        let (x, y) = (x.div_euclid(side), y.div_euclid(side));
        let name = self.scenario_name(game, [x, y, z]);
        format!("{name} ({x},{y}) Z{z:+}")
    }

    pub(super) fn region<'a>(self, game: &'a Mission, at: RegionCoord) -> &'a str {
        if game.scenario_world() {
            return self.scenario_name(game, [at.x, at.y, i32::from(game.world.elevation())]);
        }
        if game.scenario_region() == Some(at) {
            if let Some(profile) = game.character() {
                return self.named(
                    game.world.map().catalog(),
                    crt_core::Named::StartLocation,
                    &profile.location,
                );
            }
        }
        if game.bn_world().is_some() {
            return self.text("특수 지역", "Special");
        }
        match game.kind_of(at) {
            RegionKind::Valley if game.scenario_region().is_some() => {
                self.text("주변 지역", "Outskirts")
            }
            RegionKind::Valley => self.text("황혼 계곡", "Dusk Valley"),
            RegionKind::City => self.text("도시", "City"),
            RegionKind::Road => self.text("도로", "Road"),
            RegionKind::Wilderness => self.text("야생지", "Wilderness"),
            RegionKind::Special => self.text("특수 지역", "Special"),
        }
    }

    fn cardinal(self, direction: Direction) -> &'static str {
        match direction {
            Direction::North => self.text("북쪽", "North"),
            Direction::East => self.text("동쪽", "East"),
            Direction::South => self.text("남쪽", "South"),
            Direction::West => self.text("서쪽", "West"),
            _ => unreachable!("exits are cardinal"),
        }
    }
}

fn address(c: RegionCoord) -> String {
    format!("({},{})", c.x, c.y)
}

fn padded(text: &str, width: usize) -> String {
    format!("{text}{}", " ".repeat(width.saturating_sub(text.width())))
}

impl Language {
    pub(crate) fn travel_destination(self, path: &[[i32; 3]]) -> String {
        let Some([x, y, z]) = path.last() else {
            return String::new();
        };
        let count = path.len();
        let unit = self.text("칸", if count == 1 { " tile" } else { " tiles" });
        format!(
            "{} ({x},{y}) Z{z:+} · {count}{unit}",
            self.text("목적지", "Destination")
        )
    }
}

/// Marker glyph for a custom overmap waypoint relative to the displayed floor.
fn waypoint_glyph(target_z: i32, current_z: i32) -> char {
    match target_z.cmp(&current_z) {
        std::cmp::Ordering::Equal => '*',
        std::cmp::Ordering::Greater => '^',
        std::cmp::Ordering::Less => 'v',
    }
}

fn waypoint_label(lang: Language, [wx, wy, wz]: [i32; 3], current_z: i32) -> String {
    let marker = waypoint_glyph(wz, current_z);
    format!("{marker} {} ({wx},{wy}) Z{wz:+}", lang.text("목표", "WP"))
}

impl View {
    /// Only the local terminal may put the owner's route in the text grid.
    /// Web snapshots carry it separately so spectators see the plain chart.
    pub(super) fn terminal_chart(
        &self,
        game: &Session,
        cols: u16,
        rows: u16,
        lines: &mut Vec<String>,
    ) {
        use crate::map_notes::TravelError;
        let lang = self.language;
        let travel = &game.map_travel;
        let center = game.overmap_center();
        let action = if game.at_travel_destination() {
            lang.text("W 출발 확인", "W Confirm")
        } else {
            lang.text("W 경로 미리보기", "W Preview route")
        };
        let status = match travel.error {
            Some(TravelError::Dangerous) => lang
                .text(
                    "목적지가 직접 표시한 위험 구역 안에 있습니다.",
                    "That destination is inside a danger area you marked.",
                )
                .into(),
            Some(TravelError::Unreachable) => lang
                .text(
                    "목적지까지 가는 경로가 없습니다.",
                    "No route to that destination.",
                )
                .into(),
            Some(TravelError::Blocked) => lang
                .text("지금은 이동할 수 없습니다.", "You cannot travel right now.")
                .into(),
            None if travel.path.is_empty() => {
                let note = game.map_notes.at(center);
                note.map_or_else(String::new, |note| note.shown(lang).text)
            }
            None => lang.travel_destination(&travel.path),
        };
        let waypoint = game
            .overmap_waypoint
            .map(|at| waypoint_label(lang, at, center[2]));
        if !status.is_empty() || waypoint.is_some() || lines[2].is_empty() {
            let text = match (waypoint.as_deref(), status.is_empty()) {
                (Some(wp), true) => format!(" {action}  {wp}"),
                (Some(wp), false) => format!(" {action}  {wp}  {status}"),
                (None, _) => format!(" {action}  {status}"),
            };
            lines[2] = self.paint(AMBER, fit_name(&text, usize::from(cols)));
        }
        lines.extend(self.scenario_chart(game, cols, rows, center, Some(&travel.path)));
    }

    /// Fit an odd number of columns and rows around the inspection cursor.
    /// Panning never changes the survivor's position or the revealed area.
    /// Only the local terminal gives a `path`. It also writes the names of the
    /// cities, which a browser draws itself.
    pub(super) fn scenario_chart(
        &self,
        session: &Session,
        cols: u16,
        rows: u16,
        center: [i32; 3],
        path: Option<&[[i32; 3]]>,
    ) -> Vec<String> {
        let game = &session.mission;
        let lang = self.language;
        let atlas = ScenarioAtlas::charted(session);
        let [x, y, z] = center;
        let unseen = AtlasTile::marker(lang.text("미탐색", "Unexplored"), '#', 8);
        let focus = ScenarioAtlas::new(game)
            .tile_at(lang, center, 0, 0)
            .unwrap_or(unseen);
        let step = if session.overmap_fast {
            format!("  ×{}", session.overmap_step())
        } else {
            String::new()
        };
        // Reserve twenty columns for the legend, three rows for the frame
        // header, one for the cursor and one for the controls.
        let radius_x = i32::from(cols.saturating_sub(21) / 2).min(127);
        let radius_y = i32::from(rows.saturating_sub(6) / 2).min(90);
        // Private web overlays travel separately from the public text grid.
        let vehicles = if path.is_some() {
            atlas.vehicle_marks(
                lang,
                center,
                [(radius_x * 2 + 1) as u16, (radius_y * 2 + 1) as u16],
            )
        } else {
            Default::default()
        };
        let mut header = format!(
            "{}   ({x},{y}) Z{z:+}{step}  {}",
            lang.text("지역 지도", "OVERMAP"),
            focus.name,
        );
        if !vehicles.names.is_empty() {
            header.push_str(" · ");
            header.push_str(&vehicles.names.join(", "));
        }
        let mut lines = vec![self.paint(AMBER, fit_name(&header, usize::from(cols)))];
        let mut legend = vec![
            AtlasTile::marker(lang.text("현재 위치", "You"), '@', AMBER),
            unseen,
        ];
        let view = session.scenario_controls.map_view;
        let overlays = game.world.in_wave(crt_core::gates::UI_OVERMAP_OVERLAYS);
        let [px, py, _] = session.overmap_player();
        let sight = game.world.overmap_sight_range();
        let weather_overlay = if overlays && view.show_weather && z >= 0 {
            game.world.weather().and_then(|w| {
                let (glyph, color) = game.world.map().catalog().weather_map_display(&w.id)?;
                let (fg, bg) = map_colors(color);
                Some((glyph, fg, bg, u32::from(sight.saturating_mul(2))))
            })
        } else {
            None
        };
        let hordes: HashMap<[i32; 3], u16> = if overlays && !view.bare && !view.no_hordes {
            game.world
                .overmap_hordes(z)
                .into_iter()
                .filter(|h| {
                    let dx = h.at[0].abs_diff(px);
                    let dy = h.at[1].abs_diff(py);
                    dx * dx + dy * dy <= u32::from(sight) * u32::from(sight)
                })
                .map(|h| (h.at, h.size))
                .collect()
        } else {
            HashMap::new()
        };
        let cities = path
            .filter(|_| weather_overlay.is_none())
            .map_or_else(Vec::new, |_| atlas.cities(lang, z));
        let labels = city_letters(&cities, [x, y], [radius_x, radius_y]);
        // The marks of the player are as private as the route.
        let marks = path.map(|_| &session.map_notes);
        let waypoint = marks.and(session.overmap_waypoint);
        if let Some([_, _, wz]) = waypoint {
            let label = match wz.cmp(&z) {
                std::cmp::Ordering::Equal => lang.text("웨이포인트", "Waypoint"),
                std::cmp::Ordering::Greater => lang.text("웨이포인트(위)", "Waypoint above"),
                std::cmp::Ordering::Less => lang.text("웨이포인트(아래)", "Waypoint below"),
            };
            legend.insert(1, AtlasTile::marker(label, waypoint_glyph(wz, z), DANGER));
        }
        let notes: HashMap<_, _> = marks
            .filter(|_| !view.bare)
            .into_iter()
            .flat_map(|marks| marks.iter())
            .filter(|note| note.z == z)
            .map(|note| (note.position(), note.shown(lang)))
            .collect();
        let path = path.filter(|_| !view.bare).unwrap_or_default();
        let route: HashSet<_> = path.iter().copied().collect();
        let mut grid = Vec::new();
        for dy in -radius_y..=radius_y {
            let mut row = Line::new();
            for dx in -radius_x..=radius_x {
                match labels.get(&[dx, dy]) {
                    Some(Some(letter)) => {
                        row.push(Span {
                            text: letter.to_string(),
                            fg: Some(0),
                            bg: Some(11),
                        });
                        continue;
                    }
                    Some(None) => continue,
                    None => {}
                }
                let known = atlas.tile_at(lang, center, dx, dy);
                let mut tile = known.unwrap_or(unseen);
                if tile.target {
                    if !legend.iter().any(|entry| entry.target) {
                        legend.insert(
                            1,
                            AtlasTile {
                                name: lang.text("임무 목적지", "Mission target"),
                                ..tile
                            },
                        );
                    }
                } else if tile.glyph != '@' && !legend.iter().any(|entry| entry.name == tile.name) {
                    legend.push(tile);
                }
                let at = [x.saturating_add(dx), y.saturating_add(dy), z];
                if let Some((wglyph, wfg, wbg, wrange)) = weather_overlay {
                    let wx = at[0].abs_diff(px);
                    let wy = at[1].abs_diff(py);
                    if tile.glyph != '@' && wx * wx + wy * wy <= wrange * wrange {
                        tile.glyph = wglyph;
                        tile.fg = wfg;
                        tile.bg = wbg;
                    }
                }
                if vehicles.at.contains(&at) && tile.glyph != '@' && !tile.target {
                    tile.glyph = 'c';
                    tile.fg = 6;
                    tile.bg = None;
                    let label = lang.text("추적 차량", "Tracked vehicle");
                    if !legend.iter().any(|entry| entry.name == label) {
                        legend.insert(1, AtlasTile::marker(label, 'c', 6));
                    }
                }
                if let Some(&size) = hordes.get(&at).filter(|_| known.is_some()) {
                    if tile.glyph != '@' && !tile.target {
                        tile.glyph = if size > 6 { 'Z' } else { 'z' };
                        tile.fg = 2;
                        let hlabel = if size > 6 {
                            lang.text("큰 무리", "Large horde")
                        } else {
                            lang.text("무리", "Horde")
                        };
                        if !legend.iter().any(|entry| entry.name == hlabel) {
                            legend.push(AtlasTile::marker(hlabel, tile.glyph, 2));
                        }
                    }
                }
                if let Some(marks) = marks.filter(|_| !tile.target && tile.glyph != '@') {
                    if known.is_some() {
                        if marks.is_explored(at) {
                            tile.fg = 8;
                        }
                        if !view.bare && marks.is_path(at) {
                            tile.glyph = '!';
                            tile.fg = 12;
                        }
                        if route.contains(&at) {
                            tile.glyph = if path.last() == Some(&at) { 'X' } else { '+' };
                            tile.fg = MINT;
                        }
                    }
                    // Only a note can cover a square that nobody has seen.
                    if let Some(note) = notes.get(&at) {
                        tile.glyph = note.glyph;
                        tile.fg = map_colors(note.color).0;
                    }
                }
                if let Some([wx, wy, wz]) = waypoint {
                    if at[0] == wx && at[1] == wy && (tile.glyph != '@' || wz != z) {
                        tile.glyph = waypoint_glyph(wz, z);
                        tile.fg = DANGER;
                    }
                }
                if dx == 0 && dy == 0 {
                    tile.bg = Some(4);
                    tile.fg = if tile.glyph == '@' { AMBER } else { 15 };
                }
                // At the widest scale a single row can contain 255 unseen
                // tiles. Encode each run of one color only once.
                match row.last_mut() {
                    Some(span) if span.fg == Some(tile.fg) && span.bg == tile.bg => {
                        span.text.push(tile.glyph);
                    }
                    _ => row.push(tile.span()),
                }
            }
            grid.push(self.painted(&row));
        }
        let space = usize::from(cols).saturating_sub((radius_x * 2 + 1) as usize + 5);
        for (row, tile) in grid.iter_mut().zip(legend) {
            let marker = if self.color {
                tile.span().escaped()
            } else {
                tile.glyph.to_string()
            };
            row.push_str(&format!("   {marker} {}", fit_name(tile.name, space)));
        }
        lines.extend(grid);
        let journal = game.world.community_enabled() && !game.phase.finished();
        let mut keys = String::new();
        if let Some(marks) = marks {
            // The most useful ones first. F1 lists them all.
            for (offered, ko, en) in [
                (true, "m / Esc 닫기", "m / Esc close"),
                (true, "F1 더 보기", "F1 more"),
                (true, "N 메모", "N note"),
                (true, "/ 찾기", "/ search"),
                (true, "0 중심", "0 center"),
                (true, "< > 층", "< > floor"),
                (true, "f 고속", "f fast"),
                (marks.at(center).is_some(), "D 메모 삭제", "D delete note"),
                (marks.iter().next().is_some(), "L 메모 리스트", "L notes"),
                (journal, "M 임무", "M missions"),
                (true, "E 탐사 완료", "E explored"),
                (true, "P 여행 경로", "P path"),
                (true, "c 웨이포인트", "c waypoint"),
                (true, "O 표시 덮기", "O overlays"),
                (true, "A 지형 코드", "A land use"),
                (true, "C 도시", "C cities"),
                (true, "T 오솔길", "T trails"),
                (overlays, "H 무리", "H hordes"),
                (overlays, "w 날씨", "w weather"),
            ] {
                let hint = lang.text(ko, en);
                let gap = if keys.is_empty() { "" } else { "  " };
                if offered && keys.width() + gap.len() + hint.width() <= usize::from(cols) {
                    keys.push_str(gap);
                    keys.push_str(hint);
                }
            }
        } else {
            keys.push_str(lang.text(
                "m / Esc 닫기  방향키 이동  0 중심  f 고속  < > 층",
                "m / Esc close  Arrows pan  0 center  f fast  < > floor",
            ));
            if journal && cols >= 68 {
                keys.push_str(lang.text("  M 임무", "  M missions"));
            }
        }
        lines.push(fit_name(&keys, usize::from(cols)));
        lines
    }

    pub(super) fn region_title(&self, game: &Mission) -> String {
        if game.scenario_world() {
            return self.language.scenario_place(
                game,
                game.world.active_zone(),
                game.world.player(),
            );
        }
        if let Some(save) = game.bn_world() {
            let player = game.world.player();
            if let Some([x, y, z]) = game
                .world
                .map()
                .absolute_position(player)
                .or_else(|| save.world_position(player))
            {
                let terrain = save
                    .terrain_on_map(player, game.world.map())
                    .or_else(|| game.world.drawn_terrain(player))
                    .map(|id| {
                        self.language.named(
                            game.world.map().catalog(),
                            crt_core::Named::OvermapTerrain,
                            id,
                        )
                    })
                    .unwrap_or("?");
                return format!("BN  {terrain}  ({x},{y}) Z{z:+}");
            }
        }
        let here = game.region_coord();
        let mut title = format!("{}  {}", self.language.region(game, here), address(here));
        if game.levels_enabled() || game.tutorial().is_some() {
            title.push_str(&format!("  Z{:+}", game.world.elevation()));
        }
        if game.region_kind() != RegionKind::Valley && game.scenario_region() != Some(here) {
            title.push_str("  ");
            title.push_str(self.language.named(
                game.world.map().catalog(),
                crt_core::Named::OvermapTerrain,
                game.region_name(),
            ));
        }
        title
    }

    pub(super) fn campaign_sidebar(
        &self,
        session: &Session,
        exits: &[Exit],
        guide: Option<&Guide>,
    ) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let game = &session.mission;
        let here = game.world.player();
        let status = if let Some(needs) = game.world.needs() {
            format!("{} kcal", needs.stored_kcal)
        } else {
            format!("{} s", seconds(game.world.elapsed_moves()))
        };
        let mut lines = vec![self.paint(
            PALE,
            fit_name(
                &format!("@ {},{}   {status}", here.x, here.y),
                usize::from(SIDEBAR_COLS),
            ),
        )];
        if let Some(needs) = game.world.needs() {
            lines.push(self.needs_hud_with_drugs(needs, &game.world));
        }
        if let Some(mana) = super::snapshot::sidebar_mana(&game.world) {
            let points = format!("{}/{}", mana.value, mana.max);
            let label = tr("마나", "Mana");
            let label = if label.width() + 1 + points.len() > usize::from(SIDEBAR_COLS) {
                "MP"
            } else {
                label
            };
            lines.push(self.paint(WATER, format!("{label} {points}")));
        }
        if game.phase.finished() {
            return lines;
        }
        if game.world.senses_enabled() {
            lines.extend(self.senses_hud(session));
        }
        if game.world.passenger_only() {
            lines.push(tr("동승 중", "Passenger aboard").into());
            lines.push(tr("$B 하차", "$B exit").into());
            return lines;
        }
        if game.scenario_world() {
            if let Some(at @ [wx, wy, wz]) = session.overmap_waypoint {
                let [px, py, pz] = session.overmap_player();
                let color = if [wx, wy, wz] == [px, py, pz] {
                    AMBER
                } else {
                    DANGER
                };
                lines.push(self.paint(
                    color,
                    fit_name(
                        &waypoint_label(self.language, at, pz),
                        usize::from(SIDEBAR_COLS),
                    ),
                ));
            }
            if let Some(hint) = self.stair_hint(game) {
                lines.push(self.paint(MINT, hint.replace('[', ">").replace(']', "<")));
            }
            lines.push(
                if game.world.community_enabled() {
                    tr("m 지역 지도   M 임무", "m map   M missions")
                } else {
                    tr("m 지역 지도", "m map")
                }
                .into(),
            );
            return lines;
        }
        if let Some(route) = session.overmap_route() {
            lines.push(self.paint(
                AMBER,
                format!(
                    "{} ({},{}) [{}]",
                    tr("경로", "Route"),
                    route.destination.x,
                    route.destination.y,
                    route.legs.len()
                ),
            ));
        }
        if game.native_driver() {
            lines.push(tr("BN 경계는 동서남북", "N/E/S/W at BN borders").into());
            lines.push(tr("직진 또는 후진", "Forward or reverse").into());
            return lines;
        }
        let selected = exits
            .iter()
            .find(|exit| Some(exit.direction) == session.guide_exit);
        let nearest = exits.iter().min_by_key(|exit| {
            let p = exit.position;
            p.x.abs_diff(here.x).max(p.y.abs_diff(here.y))
        });
        let stairs = self.stair_hint(game);
        let Some(exit) = selected.or(nearest).filter(|_| !game.stair_guide_enabled()) else {
            if let Some(hint) = stairs {
                lines.push(self.paint(MINT, hint));
            }
            if game.stair_guide_enabled() {
                if let Some(at) = session.guide_stair {
                    lines.push(self.paint(AMBER, self.stair_label(game, at)));
                    if let Some(plan) = guide {
                        lines.push(self.paint(MINT, plan.hint(game, self.language)));
                    } else if at != here {
                        lines.push(self.paint(RUST, tr("경로 없음", "No route")));
                    }
                    lines.push(tr("G 다음  > 자동 이동", "G next  > auto-walk").into());
                } else {
                    lines.push(tr("G 계단 선택  M 지도", "G stairs  M map").into());
                }
            } else if game.tutorial().is_none() {
                lines.push(tr("M 지역 지도", "M map").into());
            }
            return lines;
        };
        let gate = exit.position;
        let direction = self.language.cardinal(exit.direction);
        let marker = arrow(exit.direction);
        let label = tr("출구", "exit");
        lines.push(self.paint(
            if selected.is_some() { AMBER } else { WATER },
            format!("{marker} {direction} {label} ({},{})", gate.x, gate.y),
        ));
        // The selected route survives a crossing. The new arrival gate
        // must still explain how to step back across the same boundary.
        if let Some(at) = exits.iter().find(|exit| exit.position == here) {
            let kind = if game.bn_world().is_some() {
                tr("BN 저장 구역", "Saved BN area")
            } else {
                self.language.region(game, at.destination)
            };
            let marker = arrow(at.direction);
            lines.push(if game.world.active_explosives().is_empty() {
                self.paint(MINT, format!("[{}] {marker} {kind}", at.key))
            } else {
                self.paint(RUST, tr("폭발 후 이동 가능", "Wait for the blast"))
            });
        }
        if let Some(plan) = guide {
            lines.push(self.paint(MINT, plan.hint(game, self.language)));
        } else if gate != here && selected.is_some() {
            lines.push(self.paint(RUST, tr("경로 없음", "No route")));
        } else if gate != here {
            lines.push(offset(self.language, here, gate));
        }
        lines.push(if let Some(hint) = stairs {
            self.paint(MINT, hint)
        } else if selected.is_some() && guide.is_some() {
            tr("G 다음  > 자동 이동", "G next  > auto-walk").into()
        } else {
            tr("G 출구 선택  M 지도", "G cycle exits  M map").into()
        });
        lines
    }

    fn stair_label(&self, game: &Mission, at: Point) -> String {
        let cell = game
            .world
            .map()
            .at(at)
            .expect("selected stair is on this floor");
        let symbol = match (Vertical::Up.available(cell), Vertical::Down.available(cell)) {
            (true, true) => "↕",
            (true, false) => "↑",
            (false, true) => "↓",
            (false, false) => "?",
        };
        format!(
            "{symbol} {} ({},{})",
            self.language.text("계단", "Stairs"),
            at.x,
            at.y
        )
    }

    /// The first page follows the selection. All reachable and blocked
    /// stairs remain selectable, even when the terminal has only 21 rows.
    fn stair_list(&self, session: &Session) -> Vec<String> {
        let game = &session.mission;
        if !game.stair_guide_enabled() || game.phase.finished() {
            return Vec::new();
        }
        let tr = |ko, en| self.language.text(ko, en);
        let known: Vec<_> = session.known_stairs().collect();
        let selected = known.iter().position(|&p| Some(p) == session.guide_stair);
        let floor = game.world.elevation();
        let mut lines = vec![self.paint(
            PALE,
            format!(
                "  Z{floor:+}   {}  {}",
                tr("발견한 계단", "Known stairs"),
                known.len()
            ),
        )];
        let first = selected
            .unwrap_or(0)
            .saturating_sub(1)
            .min(known.len().saturating_sub(3));
        for &at in known.iter().skip(first).take(3) {
            let active = Some(at) == session.guide_stair;
            let marker = if active { '*' } else { ' ' };
            let hint = if at == game.world.player() {
                tr("현재 위치", "Here").to_owned()
            } else if active {
                Guide::to_cached(session, at).map_or_else(
                    || tr("경로 없음", "No route").to_owned(),
                    |p| p.hint(game, self.language),
                )
            } else {
                offset(self.language, game.world.player(), at)
            };
            lines.push(self.paint(
                if active { AMBER } else { WATER },
                format!("  {marker} {}  {hint}", self.stair_label(game, at)),
            ));
        }
        if !known.is_empty() {
            lines.push(
                tr(
                    "  G 계단 순환   M 지도 닫기   > 자동 이동",
                    "  G cycle stairs   M close map   > auto-walk",
                )
                .into(),
            );
        }
        lines
    }

    pub(super) fn stair_hint(&self, game: &Mission) -> Option<&'static str> {
        if !game.levels_enabled() {
            return None;
        }
        let tr = |ko, en| self.language.text(ko, en);
        let down = game.can_travel_vertical(Vertical::Down);
        let up = game.can_travel_vertical(Vertical::Up);
        let riding = game.world.native_mount_stairs_enabled() && game.world.is_riding();
        if !game.phase.finished() {
            let push_down = game.stair_push_plan(Vertical::Down).is_some();
            let push_up = game.stair_push_plan(Vertical::Up).is_some();
            let pass_down = down && game.world.native_stair_bypass(Vertical::Down).is_some();
            let pass_up = up && game.world.native_stair_bypass(Vertical::Up).is_some();
            match (push_down, push_up) {
                (true, false) if pass_up => {
                    return Some(tr("[ 적 확인  ] 통과", "[ check  ] pass"))
                }
                (false, true) if pass_down => {
                    return Some(tr("[ 통과  ] 적 확인", "[ pass  ] check"))
                }
                (true, true) => return Some(tr("[ ] 적 통과 확인", "[ ] Check landing")),
                (true, false) if up => return Some(tr("[ 적 확인  ] 상승", "[ check   ] up")),
                (false, true) if down => return Some(tr("[ 하강  ] 적 확인", "[ down   ] check")),
                (true, false) => return Some(tr("[ 적 통과 확인", "[ Check landing")),
                (false, true) => return Some(tr("] 적 통과 확인", "] Check landing")),
                (false, false) => {}
            }
            if riding || pass_down || pass_up {
                return match (down, up) {
                    (true, true) if pass_down && pass_up => Some(if riding {
                        tr("[ ] 적 옆으로 통과", "[ ] Ride past enemy")
                    } else {
                        tr("[ ] 적 옆으로 통과", "[ ] Pass enemy")
                    }),
                    (true, true) if pass_down => Some(tr("[ 적 통과  ] 상승", "[ pass  ] up")),
                    (true, true) if pass_up => Some(tr("[ 하강  ] 적 통과", "[ down  ] pass")),
                    (true, false) if pass_down => Some(if riding {
                        tr("[ 적 옆으로 하강", "[ Ride down past enemy")
                    } else {
                        tr("[ 적 옆으로 하강", "[ Pass enemy down")
                    }),
                    (false, true) if pass_up => Some(if riding {
                        tr("] 적 옆으로 상승", "] Ride up past enemy")
                    } else {
                        tr("] 적 옆으로 상승", "] Pass enemy up")
                    }),
                    (true, true) => Some(tr("[ 기승 하강  ] 상승", "[ ride down  ] up")),
                    (true, false) => Some(tr("[ 기승 하강", "[ Ride down")),
                    (false, true) => Some(tr("] 기승 상승", "] Ride up")),
                    (false, false) => [Vertical::Down, Vertical::Up]
                        .into_iter()
                        .find_map(|dir| game.world.mount_stair_block(dir))
                        .map(|block| match block {
                            crt_core::MountStairBlock::Stairs => {
                                tr("계단 앞에서 내리기", "Dismount for stairs")
                            }
                            crt_core::MountStairBlock::Ladder => {
                                tr("사다리 앞에서 내리기", "Dismount for ladder")
                            }
                        }),
                };
            }
        }
        let lift = game
            .world
            .map()
            .at(game.world.player())
            .is_some_and(|c| c.terrain.id == "t_elevator");
        match (down, up) {
            (true, true) if lift => Some(tr("[ 승강기 하강  ] 상승", "[ lift down  ] up")),
            (true, true) => Some(tr("[ 아래로  ] 위로", "[ down   ] up")),
            (true, false) if lift => Some(tr("[ 승강기 하강", "[ lift down")),
            (false, true) if lift => Some(tr("] 승강기 상승", "] lift up")),
            (true, false) => Some(tr("[ 아래층으로", "[ downstairs")),
            (false, true) if game.one_way_ascent() => {
                Some(tr("] 위로 (복귀 불가)", "] up (one way)"))
            }
            (false, true) => Some(tr("] 위층으로", "] upstairs")),
            (false, false) => None,
        }
    }

    /// Center a small chart on the current region. A selected destination
    /// retains its visited marker even with terminal colors turned off.
    pub(crate) fn campaign_map(&self, session: &Session, cols: u16, rows: u16) -> Vec<String> {
        self.campaign_map_with_notes(session, cols, rows, &session.map_notes)
    }

    pub(super) fn campaign_map_with_notes(
        &self,
        session: &Session,
        cols: u16,
        rows: u16,
        notes: &crate::map_notes::MapNotes,
    ) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let game = &session.mission;
        if game.scenario_world() {
            return self.scenario_chart(session, cols, rows, session.overmap_center(), None);
        }
        let here = game.region_coord();
        let player = game.world.player();
        if let Some(save) = game.bn_world() {
            let hint = game
                .world
                .npcs()
                .flat_map(|n| {
                    n.quests()
                        .filter_map(move |q| session.native_mission_hint(n, q))
                })
                .min_by_key(NativeMissionHint::priority);
            let destination = hint.as_ref().and_then(NativeMissionHint::destination);
            let title = hint.as_ref().map_or_else(String::new, |hint| {
                let mark = if destination.is_some() { "* " } else { "" };
                let space = usize::from(cols).saturating_sub(mark.len());
                let goal = self.language.native_mission_goal(hint, space);
                self.paint(AMBER, format!("{mark}{}", fit_name(&goal, space)))
            });
            // The regular BN title uses map squares. Put the player's
            // overmap address next to it when the goal uses that scale.
            let current = destination
                .and_then(|_| game.world.map().absolute_position(player))
                .map_or_else(String::new, |[x, y, _]| {
                    format!("  @ OMT ({},{})", x.div_euclid(24), y.div_euclid(24))
                });
            let region = fit_name(
                &self.region_title(game),
                usize::from(cols).saturating_sub(current.len()),
            );
            let mut lines = vec![self.paint(RUST, format!("{region}{current}")), title];
            let width = (usize::from(cols) / 5).clamp(3, 20);
            for y in 0..5 {
                let mut line = String::new();
                for x in 0..5 {
                    let selected = (x, y) == (player.x / 24, player.y / 24);
                    let at = Point {
                        x: x * 24,
                        y: y * 24,
                    };
                    let label = save
                        .terrain_on_map(at, game.world.map())
                        .or_else(|| game.world.drawn_terrain(at))
                        .unwrap_or("?");
                    let target = destination.is_some_and(|tile| {
                        game.world
                            .map()
                            .absolute_position(at)
                            .is_some_and(|[x, y, z]| {
                                tile == [x.div_euclid(24), y.div_euclid(24), z]
                            })
                    });
                    let tile = game.world.atlas_tile(at);
                    let mapped = game
                        .world
                        .chart_shows([tile[0], tile[1], i32::from(game.world.elevation())], label);
                    let marker = match (selected, target) {
                        (true, true) => "@*",
                        (true, false) => "@",
                        (false, true) => "*",
                        _ if mapped => "+",
                        _ => " ",
                    };
                    let cell = format!("{marker}{}", fit_name(label, width - marker.len()));
                    let color = if selected || target { AMBER } else { MINT };
                    line.push_str(&self.paint(color, padded(&cell, width)));
                }
                lines.push(line);
            }
            // Reuse the separator so the stair keys still fit on a short terminal.
            let warning = match game.world.native_stair_animals_staying() {
                Some(n) if n > 0 && !game.phase.finished() => {
                    let text = if led_stair_pet(game) {
                        if self.language.korean() {
                            format!("이 층 동물 {n} · 계단을 벗어나면 따라올 수 있음")
                        } else {
                            format!("Pets here {n} · Move away so led pets can follow")
                        }
                    } else {
                        let label = tr("이 층에 남는 동물", "Animals staying on this floor");
                        format!("{label} {n}")
                    };
                    self.paint(AMBER, fit_name(&text, usize::from(cols)))
                }
                _ => String::new(),
            };
            lines.push(warning);
            let driving = game.native_driver();
            if game.world.passenger_only() {
                lines.push(tr("동승 중   $B 하차", "Passenger   $B exit").into());
            } else if driving {
                lines.push(
                    tr(
                        "저장된 경계는 동서남북으로 직진 또는 후진",
                        "Drive across saved borders along N/E/S/W.",
                    )
                    .into(),
                );
            } else if let Some(hint) = self.stair_hint(game) {
                lines.push(hint.into());
            }
            if save.includes_regions() {
                for (direction, key) in SIDES.into_iter().zip(['W', 'D', 'S', 'A']) {
                    if let Some((from, [x, y, z])) = game.world.native_exit(direction) {
                        lines.push(fit_name(
                            &format!(
                                "{}{key} {} ({},{})  →  BN ({x},{y}) Z{z:+}",
                                if driving {
                                    tr("도보 ", "On foot ")
                                } else {
                                    ""
                                },
                                arrow(direction),
                                from.x,
                                from.y
                            ),
                            usize::from(cols),
                        ));
                    }
                }
            }
            if !driving {
                lines.extend(self.stair_list(session));
            }
            lines.push(
                if game.world.charts().next().is_none() {
                    tr(
                        "@ 현재 위치   ? 지도 없음   M 닫기   Q 종료",
                        "@ current tile   ? no map   M close   Q quit",
                    )
                } else {
                    tr(
                        "@ 현재  + 지도로 안 곳  ? 지도 없음  M 닫기  Q 종료",
                        "@ here  + mapped  ? no map  M close  Q quit",
                    )
                }
                .into(),
            );
            return lines;
        }
        let sightings = if !session.scenario_controls.map_view.no_hordes {
            game.world.horde_sightings()
        } else {
            Vec::new()
        };
        let marker = |region| {
            notes.get(region).map(|n| n.symbol).or_else(|| {
                sightings
                    .iter()
                    .find(|s| s.region == region)
                    .map(|s| match s.large {
                        Some(true) => 'Z',
                        Some(false) => 'z',
                        None => '?',
                    })
            })
        };
        let visited: HashSet<_> = game.visited_regions().collect();
        let exits = exits(game);
        let selected = exits
            .iter()
            .find(|exit| Some(exit.direction) == session.guide_exit);
        let count = visited.len();
        let mut lines = vec![self.paint(
            RUST,
            format!(
                "  {}   {} {count}",
                if game.character_options().is_some_and(|o| o.map_start) {
                    tr("지역 지도", "OVERMAP")
                } else {
                    tr("캠페인 지도", "CAMPAIGN MAP")
                },
                tr("방문 지역", "Visited")
            ),
        )];
        let legend = [
            self.paint(AMBER, tr("@  현재 지역", "@  Current region")),
            self.paint(MINT, tr("●  방문한 지역", "●  Visited")),
            self.paint(WATER, tr("+  미방문 이웃", "+  Unvisited neighbor")),
            if game.stair_guide_enabled() {
                self.paint(AMBER, tr("* 선택한 계단", "* Selected stairs"))
            } else {
                self.paint(AMBER, tr("[*] 선택한 출구", "[*] Selected exit"))
            },
            if game.levels_enabled() {
                tr("[ 아래로   ] 위로", "[ down   ] up").into()
            } else {
                String::new()
            },
            format!(
                "{} ({},{})",
                tr("현재 위치", "Local tile"),
                player.x,
                player.y
            ),
            self.paint(MINT, tr("일시 정지", "PAUSED")),
        ];
        let radius = i32::from((rows.saturating_sub(15) / 2).clamp(3, 4));
        for dy in -radius..=radius {
            let mut line = String::from("  ");
            for dx in -radius..=radius {
                let coord = here
                    .x
                    .checked_add(dx)
                    .zip(here.y.checked_add(dy))
                    .map(|(x, y)| RegionCoord::new(x, y));
                let (color, glyph) = match (coord, coord.and_then(marker)) {
                    (Some(p), _) if p == here => (AMBER, '@'),
                    (Some(p), _) if game.is_rock_border(p) => (PALE, '#'),
                    (_, Some(glyph)) => (RUST, glyph),
                    (Some(p), _) if visited.contains(&p) => (MINT, '●'),
                    (Some(p), _) => match atlas(game, p) {
                        Some(glyph) => (PALE, glyph),
                        None if exits.iter().any(|e| e.destination == p) => (WATER, '+'),
                        None => (DIM, '·'),
                    },
                    _ => (DIM, '·'),
                };
                if selected.is_some_and(|e| Some(e.destination) == coord) {
                    line.push_str(&self.paint(AMBER, format!("[{glyph}]")));
                } else {
                    line.push_str(&self.paint(color, format!(" {glyph} ")));
                }
            }
            if let Some(label) = usize::try_from(dy + 3).ok().and_then(|i| legend.get(i)) {
                line.push_str("   ");
                line.push_str(label);
            }
            lines.push(line.trim_end().to_owned());
        }
        lines.push(if game.world.charts().next().is_none() {
            self.paint(
                DIM,
                format!("  {}", "─".repeat(usize::from(cols.saturating_sub(4)))),
            )
        } else {
            let key = tr(
                "지도로 안 곳: C 도시 R 도로 W 자연 S 특수",
                "Mapped: C city  R road  W wild  S special",
            );
            self.paint(PALE, format!("  {key}"))
        });
        if game.levels_enabled() && game.world.elevation() != 0 {
            lines.push(format!(
                "  {}",
                tr(
                    "지상에서만 다른 지역으로 이동할 수 있습니다.",
                    "Travel between regions on the surface."
                )
            ));
            if let Some(hint) = self.stair_hint(game) {
                lines.push(self.paint(MINT, format!("  {hint}")));
            } else if !game.phase.finished() {
                lines.push(format!(
                    "  {}",
                    tr(
                        "계단이나 사다리 위로 이동하세요.",
                        "Stand on stairs or a ladder to change floors."
                    )
                ));
            }
            lines.extend(self.stair_list(session));
            lines.push(format!(
                "  {}",
                tr(
                    "M / Esc 돌아가기   P 저장   R 재시작   Q 종료",
                    "M / Esc back   P save   R restart   Q quit"
                )
            ));
            return lines;
        }
        lines.push(self.paint(
            PALE,
            format!(
                "   {}{}{}{}{}",
                padded(tr("방향", "Direction"), 10),
                padded(tr("출구 좌표", "Exit tile"), 10),
                padded(tr("도착 지역", "Region"), 12),
                padded(tr("경로", "Via"), 6),
                tr("지역 좌표", "Address")
            ),
        ));
        for exit in &exits {
            let active = Some(exit.direction) == session.guide_exit;
            let marker = if active { '*' } else { ' ' };
            let seen = if visited.contains(&exit.destination) {
                '●'
            } else {
                '+'
            };
            let label = format!(
                "{} {} {}",
                exit.key,
                arrow(exit.direction),
                self.language.cardinal(exit.direction)
            );
            let tile = format!("({},{})", exit.position.x, exit.position.y);
            let via = if game.road(exit.direction) {
                tr("도로", "Road")
            } else {
                tr("샛길", "Trail")
            };
            let line = format!(
                " {marker} {}{}{}{}{} {seen}",
                padded(&label, 10),
                padded(&tile, 10),
                padded(
                    &fit_name(self.language.region(game, exit.destination), 11),
                    12
                ),
                padded(via, 6),
                address(exit.destination)
            );
            lines.push(self.paint(
                if active { AMBER } else { PALE },
                fit_name(&line, usize::from(cols)),
            ));
        }
        if game.world.hordes_enabled() {
            let here_marker = marker(here)
                .map(|key| format!(" @ {key}  "))
                .unwrap_or_default();
            let text = tr(
                "z 무리  Z 큰 무리  ? 이웃 소문",
                "z horde  Z large horde  ? rumor",
            );
            lines.push(self.paint(RUST, format!("  {here_marker}{text}")));
        } else {
            lines.push(String::new());
        }
        if !game.phase.finished() {
            lines.push(
                tr(
                    " 출구에서 해당 방향으로 한 걸음 더 이동하세요.",
                    " Step outward from the exit tile to cross.",
                )
                .into(),
            );
            lines.push(
                tr(
                    " M/Esc 닫기   G 출구 순환   > 선택한 출구로 자동 이동",
                    " M/Esc close   G cycle exits   > auto-walk",
                )
                .into(),
            );
        }
        if !notes.is_empty() {
            for note in notes.iter().take(3) {
                let text = format!(
                    " {} ({},{}) {}",
                    note.symbol, note.coord.x, note.coord.y, note.text
                );
                lines.push(self.paint(MINT, fit_name(&text, usize::from(cols))));
            }
        }
        if let Some(route) = session.overmap_route() {
            let text = format!(
                " {} ({},{}) · {} {}",
                tr("자동 이동:", "Auto-travel:"),
                route.destination.x,
                route.destination.y,
                route.legs.len(),
                tr("지역 남음", "regions left")
            );
            lines.push(self.paint(AMBER, fit_name(&text, usize::from(cols))));
        }
        lines.push(
            tr(
                " M / Esc 돌아가기   P 저장   R 재시작   Q 종료",
                " M / Esc back   P save   R restart   Q quit",
            )
            .into(),
        );
        lines
    }
}

#[cfg(test)]
mod atlas_tests {
    use crt_core::{Survivor, Wave};

    use crate::controls::Session;
    use crate::mission::Start;
    use crate::view::{Language, View};

    /// Check actual BN records so an omitted field in the lazy file reader
    /// cannot silently turn every building, bridge and path into one glyph.
    #[test]
    fn overmap_uses_the_bn_palette_and_oriented_symbols() {
        let (data, _) = crate::client::tests::checkout();
        for (id, glyph, color) in [
            ("field", '.', "brown"),
            ("forest_water", 'F', "cyan"),
            ("bridge_east", '─', "white"),
            ("bridgehead_ground_west", '>', "white"),
            ("forest_trail_nsw", '┤', "green"),
            ("sewer_end_north", '│', "green"),
            ("road_nesw_manhole", '┼', "yellow"),
            ("empty_rock", '%', "dark_gray"),
        ] {
            let (_, ch, ink) = data.overmap_display(id).unwrap();
            assert_eq!((ch, ink), (glyph, color), "{id}");
        }
        assert_eq!(super::map_colors("dark_gray"), (8, None));
        assert_eq!(super::map_colors("i_black"), (0, Some(7)));
        assert_eq!(super::map_colors("i_dark_gray"), (0, Some(15)));
        assert_eq!(super::map_colors("i_light_red"), (0, Some(9)));
        assert_eq!(super::map_colors("h_yellow"), (11, Some(4)));
        assert_eq!(super::map_colors("c_light_cyan_magenta"), (14, Some(5)));
        assert_eq!(super::map_colors("light_green_yellow"), (10, Some(3)));
    }

    /// BN initially reveals the surface around the spawn even for a roof
    /// start. Check both distance rules, signed coordinates and hidden floors.
    #[test]
    fn initial_reveal_stays_on_the_starting_surface() {
        let start = Some([-11, -4, 1]);
        let known = |at| super::initially_known(start, at, 15, true);
        assert!(known([-2, 8, 0]));
        assert!(known([-26, -4, 0]));
        assert!(!known([-27, -4, 0]));
        assert!(!known([-11, -4, 1]));
        assert!(!known([-11, -4, -1]));
        assert!(!known([4, 11, 0]));
        assert!(super::initially_known(start, [4, 11, 0], 15, false));
        assert!(!super::initially_known(start, [-2, -4, 0], 3, false));
        assert!(!known([i32::MAX, i32::MIN, 0]));
    }

    fn shelter() -> Session<'static> {
        use crt_core::character::CharacterOptions;

        let (data, maps) = crate::client::tests::checkout();
        let character = CharacterOptions {
            map_start: true,
            name: Some("Robin".into()),
            location: Some("sloc_shelter".into()),
            ..Default::default()
        };
        let start = Start {
            campaign: true,
            scenario_world: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            character: Some(&character),
            ..Default::default()
        };
        Session::new(start.build(data, Some(maps)).unwrap())
    }

    /// A path mark neither reveals hidden terrain nor overrides a danger
    /// note. Use the shelter's real map and check that planning costs no turn.
    #[test]
    fn scenario_route_uses_the_survivors_chart_and_private_danger_marks() {
        use crate::view::scenario_route;

        let mut game = shelter();
        let here @ [x, y, z] = game.overmap_player();
        let now = game.mission.world.elapsed_moves();
        let near = [x + 1, y, z];
        assert_eq!(scenario_route(&game, here), None);
        assert_eq!(scenario_route(&game, [x + 1, y, z + 1]), None);
        assert_eq!(scenario_route(&game, near), Some(vec![near]));
        game.map_notes.toggle_path(near);
        game.map_notes.write(near, "Keep out".into()).unwrap();
        game.map_notes.mark_danger(near, Some(0)).unwrap();
        assert_eq!(scenario_route(&game, near), None);
        game.map_notes.mark_danger(near, None).unwrap();
        assert_eq!(scenario_route(&game, near), Some(vec![near]));

        let hidden = [x + 16, y, z];
        game.map_notes.toggle_path(hidden);
        assert!(game.map_notes.is_path(hidden));
        assert_eq!(scenario_route(&game, hidden), None);
        assert_eq!(game.mission.world.elapsed_moves(), now);
        assert_eq!(game.overmap_player(), here);
        assert!(game.commands().is_empty());
        assert_eq!(scenario_route(&session(), near), None);
    }

    /// Inspect a distant floor, then reopen the map. Only the large view
    /// should move, and neither panning nor unseen terrain can affect play.
    #[test]
    fn scenario_map_inspection_preserves_position_visibility_and_time() {
        use crate::client::status::Status;
        use crate::view::{screen::plain, snapshot::Snapshot};

        let mut game = shelter();
        let [x, y] = game.mission.world.atlas_position();
        let start = [x, y, 0];
        let now = game.mission.world.elapsed_moves();
        let snapshot = |g: &Session| Snapshot::new(g, Status::default(), Language::En);
        game.key('m').unwrap();
        let centered = snapshot(&game);
        assert_eq!(centered.screen.body.len(), 31);
        let row = plain(&centered.screen.body[15].line);
        assert_eq!(row.chars().nth(31), Some('@'));
        assert_eq!(row.chars().nth(62), Some('#'));
        assert_eq!(game.overmap_center(), start);
        game.key('u').unwrap();
        assert_eq!(game.overmap_center(), [x + 1, y - 1, 0]);
        let panned = snapshot(&game);
        let row = plain(&panned.screen.body[16].line);
        assert_eq!(row.chars().nth(30), Some('@'));
        assert_eq!(centered.overmap_mini, panned.overmap_mini);
        game.key('f').unwrap();
        game.key('4').unwrap();
        assert_eq!(game.overmap_center(), [x - 4, y - 1, 0]);
        game.key('>').unwrap();
        assert_eq!(game.overmap_center(), [x - 4, y - 1, -1]);
        for _ in 0..12 {
            game.key('>').unwrap();
        }
        assert_eq!(game.overmap_center(), [x - 4, y - 1, -10]);
        let below = snapshot(&game);
        let title = plain(&below.screen.body[0].line);
        assert!(
            title.contains("Z-10") && title.contains("Unexplored"),
            "{title}"
        );
        let row = plain(&below.screen.body[15].line);
        assert!(row.starts_with(&"#".repeat(63)));
        assert!(below.screen.body[15]
            .line
            .iter()
            .any(|span| span.text == "#" && span.bg == Some(4)));
        assert_eq!(centered.overmap_mini, below.overmap_mini);
        for _ in 0..22 {
            game.key('<').unwrap();
        }
        assert_eq!(game.overmap_center(), [x - 4, y - 1, 10]);
        assert!(game.key('g').is_err());
        assert_eq!(game.overmap_center(), [x - 4, y - 1, 10]);
        game.key('0').unwrap();
        assert_eq!(game.overmap_center(), start);
        assert_eq!(game.overmap_step(), 5);
        game.key('j').unwrap();
        game.cancel();
        game.key('m').unwrap();
        assert_eq!(game.overmap_step(), 1);
        assert_eq!(snapshot(&game).screen.body, centered.screen.body);
        assert_eq!(game.mission.world.atlas_position(), [x, y]);
        assert_eq!(game.mission.world.elapsed_moves(), now);
        assert!(game.commands().is_empty());
    }

    /// Start in a real shelter. The action list, overmap, minimap, and HUD
    /// must agree on the current terrain without offering old region gates.
    #[test]
    fn scenario_map_uses_actual_overmap_terrain_and_no_exit_shortcuts() {
        use crate::client::status::Status;
        use crate::view::{marks::Shape, snapshot::Snapshot};
        use unicode_width::UnicodeWidthStr;

        let mut game = shelter();
        let data = game.mission.world.map().catalog();
        let [x, y] = game.mission.world.atlas_position();
        assert!(game.mission.scenario_world());
        assert!(super::exits(&game.mission).is_empty());
        for language in [Language::Ko, Language::En] {
            let snap = Snapshot::new(&game, Status::default(), language);
            assert!(snap.guide.is_none());
            assert_eq!(snap.scene.guided, 0);
            assert!(!snap
                .scene
                .marks
                .iter()
                .any(|mark| matches!(mark.shape, Shape::Arrow { .. })));
            assert!(snap.actions.iter().any(|a| a.key == Some('m')));
            assert!(snap.actions.iter().any(|a| a.key == Some('M')));
            assert!(!snap.actions.iter().any(|a| a.key == Some('g')));
            let place = snap.hud.place.unwrap();
            assert_eq!([place.x, place.y], [x, y]);
            assert_ne!(place.label, language.text("미확인", "Unknown"));
            let mini = snap.overmap_mini.unwrap();
            assert_eq!(mini.kind, "scenario");
            assert_eq!((mini.width, mini.height, mini.tiles.len()), (9, 9, 81));
            assert!(mini
                .tiles
                .iter()
                .all(|tile| tile.mapped && tile.label.is_some()));
            for tile in mini.tiles.iter().filter(|tile| !tile.here && !tile.target) {
                let at = [x + i32::from(tile.x) - 4, y + i32::from(tile.y) - 4, 0];
                let id = game.mission.world.scenario_terrain(at).unwrap();
                let (_, glyph, ink) = data.overmap_display(id).unwrap();
                let (fg, bg) = super::map_colors(ink);
                assert_eq!(
                    (tile.glyph, tile.fg, tile.bg),
                    (glyph, Some(fg), bg),
                    "{id}"
                );
            }
            let tile = &mini.tiles[40];
            // BN highlights the terrain where the survivor stands.
            let id = game.mission.world.scenario_terrain([x, y, 0]).unwrap();
            let (_, glyph, _) = data.overmap_display(id).unwrap();
            assert!(tile.here && tile.glyph == glyph && glyph != '@');
            assert_eq!(tile.label.as_deref(), Some(place.label.as_str()));
        }
        game.key('m').unwrap();
        assert_eq!(game.mode, crate::controls::Mode::Overmap);
        for language in [Language::Ko, Language::En] {
            for (cols, rows) in [(56, 21), (80, 24), (84, 34)] {
                let lines = chart(&game, language, cols, rows);
                assert!(lines.len() + 3 <= usize::from(rows));
                assert!(lines.iter().all(|line| line.width() <= usize::from(cols)));
                let screen = lines.join("\n");
                assert!(screen.contains(language.text("지역 지도", "OVERMAP")));
                assert!(screen.contains(&format!("({x},{y}) Z+0")), "{screen}");
                assert!(!screen.contains(language.text("출구", "exit")), "{screen}");
                assert!(!screen.contains(language.text("황혼 계곡", "Dusk Valley")));
            }
        }
        game.key('M').unwrap();
        assert_eq!(game.mode, crate::controls::Mode::Community);
        assert!(game.commands().is_empty());
    }

    fn session() -> Session<'static> {
        let (data, maps) = crate::client::tests::checkout();
        let start = Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        Session::new(start.build(data, Some(maps)).unwrap())
    }

    /// Reading needs light, which the core tests cover. Show what the road map
    /// names, as a reading here would.
    fn show_roads(session: &mut Session) {
        let world = &mut session.mission.world;
        let catalog = world.map().catalog();
        let kind = catalog.item_kind("roadmap").unwrap();
        let uses = &catalog.item_definition("roadmap").unwrap().uses;
        let crt_core::UseRule::RevealMap(map) = &uses["reveal_map"].rule else {
            panic!("{kind:?}");
        };
        let at = world.atlas_position();
        assert!(world.reveal_terrain(at, map.radius, &map.terrain));
    }

    fn chart(session: &Session, language: Language, cols: u16, rows: u16) -> Vec<String> {
        let view = View {
            language,
            color: false,
        };
        view.campaign_map(session, cols, rows)
    }

    /// What: reading a road map marks regions on the campaign chart by their kind.
    /// Why: they must differ from visited ones and fit both terminal sizes. How:
    /// read the map in the shelter and compare the chart before and after.
    #[test]
    fn a_read_map_marks_the_chart() {
        let mut run = session();
        if !run.mission.world.in_wave(crt_core::gates::W_ATLAS) {
            run.mission.world.enable_wave(Wave::CURRENT).unwrap();
        }
        let before = chart(&run, Language::En, 80, 24);
        assert!(!before.iter().any(|line| line.contains("Mapped:")));

        show_roads(&mut run);

        for language in [Language::En, Language::Ko] {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let lines = chart(&run, language, cols, rows);
                assert!(lines.len() <= usize::from(rows), "{lines:#?}");
                let key = match language {
                    Language::En => "Mapped: C city",
                    _ => "지도로 안 곳",
                };
                assert!(lines.iter().any(|line| line.contains(key)), "{lines:#?}");
                // The roads through the valley lead to roads and cities.
                assert!(
                    lines
                        .iter()
                        .any(|line| line.contains(" C ") || line.contains(" R ")),
                    "{lines:#?}"
                );
            }
        }
    }

    /// An imported BN game with one known overmap tile, at the middle of the chart.
    fn imported() -> Session<'static> {
        let (data, maps) = crate::client::tests::checkout();
        let root = std::env::temp_dir().join(format!("crt-atlas-import-{}", std::process::id()));
        std::fs::create_dir_all(root.join("maps/-1.-1.0")).unwrap();
        let character = serde_json::json!({"turn":123,"player":{"id":1,"name":"Kai",
            "abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000}});
        let map = serde_json::json!([{"version":30,"coordinates":[-1,-1,0],
            "terrain":[["t_floor",144]]}]);
        let path = root.join("test.sav");
        std::fs::write(&path, format!("# version 30\n{character}")).unwrap();
        std::fs::write(root.join("maps/-1.-1.0/-1.-1.0.map"), map.to_string()).unwrap();
        let save = crt_core::BnSave::load_world(&path, data).unwrap();
        std::fs::remove_dir_all(root).unwrap();
        let mut source = serde_json::to_value(save).unwrap();
        source["nearby"]["actors"]["labels"] = serde_json::json!({"7": "road_ns", "8": "forest"});
        let save = serde_json::from_value(source).unwrap();
        let mut game = Start {
            campaign: true,
            seed: Some(42),
            bn_import: Some(&save),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap();
        let setup = crate::compat::Options::default()
            .setup(data, None, Some(save))
            .unwrap();
        crate::compat::activate(&mut game, data, setup, &[]).unwrap();
        Session::new(game)
    }

    /// What: an imported map marks only tiles that the save knows. Why: CRT has
    /// no other terrain there, and must not invent regions. How: a road and a
    /// forest are known, the other tiles are "?"; read a road map.
    #[test]
    fn an_imported_map_marks_only_known_tiles() {
        let mut run = imported();
        let before = chart(&run, Language::En, 80, 24)[2..7].join("\n");
        assert_eq!(before.matches('+').count(), 0, "{before}");
        show_roads(&mut run);
        let grid = chart(&run, Language::En, 80, 24)[2..7].join("\n");
        assert!(grid.contains("+road_ns"), "{grid}");
        assert_eq!(grid.matches('+').count(), 1, "{grid}");
        assert_eq!(grid.matches('?').count(), 23, "{grid}");
    }
}

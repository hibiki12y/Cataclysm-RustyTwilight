//! BN `game::print_all_tile_info`, the window that takes the place of the
//! sidebar while the survivor looks around.

use serde::Serialize;

use super::*;
use crate::view::{campaign::map_colors, chart};

const GRAY: u8 = 7;
const DARK: u8 = 8;
const WHITE: u8 = 15;

/// One paragraph. `right` stands at the end of its first text row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SheetLine {
    pub text: String,
    pub fg: u8,
    /// The health bar in front of a name, in tenths.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bar: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right: Option<(String, u8)>,
    /// A figure that starts right after the names of a table.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mid: Option<(String, u8)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct LookSheet {
    pub at: [i32; 3],
    /// Light on a seen square, for the same words as the sidebar.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light: Option<u8>,
    pub lines: Vec<SheetLine>,
    pub fast: bool,
}

impl SheetLine {
    pub(crate) fn new(text: impl Into<String>, fg: u8) -> Self {
        Self {
            text: text.into(),
            fg,
            bar: None,
            right: None,
            mid: None,
        }
    }
}

/// Health in tenths. The page draws the same bar as for the limbs, and the
/// exact number of another creature stays on the server.
fn health_bar(hp: u32, max: u32) -> u8 {
    (u64::from(hp) * 10).div_ceil(u64::from(max.max(1))).min(10) as u8
}

fn feature_name(language: Language, flag: &str) -> &'static str {
    let (ko, en) = match flag {
        "BASHABLE" => ("파괴 가능.", "Smashable."),
        "DIGGABLE" => ("땅파기 가능.", "Diggable."),
        "PLOWABLE" => ("개간 가능.", "Plowable."),
        "ROUGH" => ("울퉁불퉁함.", "Rough."),
        "UNSTABLE" => ("불안정함.", "Unstable."),
        "SHARP" => ("날카로움.", "Sharp."),
        "FLAT" => ("평평함.", "Flat."),
        "ROOF" => ("지붕입니다.", "Roof."),
        "EASY_DECONSTRUCT" => ("간단함.", "Simple."),
        "MOUNTABLE" => ("거치할 수 있음.", "Mountable."),
        "SUPPORTS_ROOF" => ("지붕을 떠받칩니다.", "Supports a roof."),
        "COLLAPSES" => ("붕괴에 취약합니다.", "Prone to collapse."),
        "CLIMBABLE" => ("타고 오를 수 있습니다.", "Climbable."),
        "SEALED" => ("봉인되어있습니다.", "Sealed."),
        "FIRE_CONTAINER" => ("화재원입니다.", "Fire source."),
        "LIQUIDCONT" => ("액체를 보관합니다.", "Holds liquids."),
        "CAN_SIT" => ("이곳에 앉을 수 있습니다.", "Can sit here."),
        _ => ("낮음.", "Short."),
    };
    language.text(ko, en)
}

impl Look<'_, '_> {
    fn ink(&self, id: &str) -> u8 {
        let look = self.world().map().catalog().tile_look(id);
        look.map_or(GRAY, |look| map_colors(&look.color).0)
    }

    fn blank(lines: &mut Vec<SheetLine>) {
        if lines.last().is_some_and(|line| !line.text.is_empty()) {
            lines.push(SheetLine::new("", GRAY));
        }
    }

    /// The terrain block of any seen square. `cost` is empty when the
    /// viewer cannot know it, as beside a neighboring area's vehicle.
    fn sheet_ground(&self, cell: crt_core::Cell<'_>, lines: &mut Vec<SheetLine>) {
        let (name, detail) = self.ground(cell.terrain);
        lines.push(SheetLine::new(name, self.ink(&cell.terrain.id)));
        if !detail.is_empty() {
            lines.push(SheetLine::new(detail, GRAY));
        }
        if let Some(furniture) = cell.furniture {
            let name = self.view.ground_name(furniture).to_owned();
            lines.push(SheetLine::new(name, self.ink(&furniture.id)));
            let detail = self.description(Described::Furniture, &furniture.id);
            if !detail.is_empty() {
                lines.push(SheetLine::new(detail, GRAY));
            }
        }
    }

    /// An older import knows the place of its squares from the save alone.
    fn absolute(&self, at: Point) -> Option<[i32; 3]> {
        let saved = || self.mission.bn_world()?.world_position(at);
        self.world().map().absolute_position(at).or_else(saved)
    }

    /// The overmap terrain of a square on an imported map.
    fn imported_place(&self, at: Point) -> Option<&str> {
        let save = self.mission.bn_world()?;
        save.terrain_on_map(at, self.world().map())
            .or_else(|| self.world().drawn_terrain(at))
    }

    fn sheet_place(&self, [x, y, z]: [i32; 3], local: Option<Point>, cost: String) -> SheetLine {
        let omt = [x.div_euclid(24), y.div_euclid(24), z];
        let name = self
            .world()
            .scenario_terrain(omt)
            .or_else(|| self.imported_place(local?))
            .and_then(|id| chart::place(self.world(), self.view.language, id));
        let (name, fg) = name.unwrap_or_default();
        let mut line = SheetLine::new(name, fg);
        let shut = cost == self.move_cost_text(None);
        line.right = (!cost.is_empty()).then_some((cost, if shut { 9 } else { GRAY }));
        line
    }

    /// Rows that hold a short label and a name keep both, except for what
    /// speaks for itself in BN: items, traps, fields and creatures.
    fn sheet_row(&self, row: PanelRow, lines: &mut Vec<SheetLine>) {
        let labels = [
            self.tr("물품", "Item"),
            self.tr("함정", "Trap"),
            self.tr("지대", "Field"),
            self.tr("생물", "Creature"),
        ];
        let named = row
            .cells
            .first()
            .is_some_and(|c| labels.contains(&c.as_str()));
        let text = row.cells[usize::from(named)..].join(" ");
        let text = text.trim();
        if !text.is_empty() {
            lines.push(SheetLine::new(text, GRAY));
        }
    }

    fn sheet_local(&self, at: Point, lines: &mut Vec<SheetLine>) {
        let world = self.world();
        let Some(cell) = world.map().at(at) else {
            return;
        };
        let place = self.absolute(at).unwrap_or_default();
        let cost = self.move_cost_text(world.look_cost(at));
        lines.push(self.sheet_place(place, Some(at), cost));
        self.sheet_ground(cell, lines);
        if let Some(traits) = world.square_traits(at) {
            for (percent, ko, en) in [
                (traits.concealment, "은폐", "Concealment"),
                (traits.cover, "엄폐", "Cover"),
            ] {
                if percent > 0 {
                    lines.push(SheetLine::new(
                        format!("{}: {percent}%", self.tr(ko, en)),
                        DARK,
                    ));
                }
            }
            let words: Vec<_> = traits
                .features
                .into_iter()
                .map(|flag| feature_name(self.view.language, flag))
                .collect();
            if !words.is_empty() {
                lines.push(SheetLine::new(words.join(" "), DARK));
            }
        }
        Self::blank(lines);
        if at == world.player() {
            self.sheet_survivor(lines);
        }
        for row in self.square_rows(at) {
            match Key::read(row.id) {
                Some(Key::Line(_, 0 | 1)) => {}
                Some(Key::Monster(id)) => {
                    if let Some(m) = world
                        .monsters()
                        .iter()
                        .find(|m| world.monster_row_id(m) == id && m.position == at && m.hp > 0)
                    {
                        self.sheet_monster(m, lines);
                    }
                }
                Some(Key::Npc(id)) => {
                    if let Some(npc) = world.npc(id) {
                        self.sheet_resident(npc, lines);
                    }
                }
                Some(Key::Vehicle(..)) => {
                    Self::blank(lines);
                    lines.push(SheetLine::new(row.cells[1..].join(" "), WHITE));
                    for (open, part) in world.mount_part_list(at) {
                        let close = match open {
                            '(' => ')',
                            '[' => ']',
                            other => other,
                        };
                        let name = self.view.language.vehicle_part_name(world, part);
                        lines.push(SheetLine::new(format!("{open}{name}{close}"), GRAY));
                    }
                    Self::blank(lines);
                }
                Some(Key::Line(_, line)) if (16..40).contains(&line) => {
                    let text = row.detail.clone();
                    lines.push(SheetLine::new(text, GRAY));
                }
                Some(Key::Text(_)) => {}
                _ => self.sheet_row(row, lines),
            }
        }
    }

    fn sheet_survivor(&self, lines: &mut Vec<SheetLine>) {
        let world = self.world();
        let you = self.tr("당신", "You");
        let name = self
            .mission
            .survivor_name()
            .map_or_else(|| you.to_owned(), |name| format!("{you} ({name})"));
        let mut line = SheetLine::new(name, WHITE);
        if let Some(injuries) = world.injuries() {
            let (hp, max) = injuries.parts().fold((0, 0), |(hp, max), (_, part)| {
                (hp + u32::from(part.hp), max + u32::from(part.max_hp))
            });
            line.bar = Some(health_bar(hp, max));
        }
        lines.push(line);
        if let Some(kind) = world.weapon() {
            let weapon = self.view.language.item_name_of(world, kind);
            lines.push(SheetLine::new(
                format!("{} {weapon}", self.tr("들고 있는 것:", "Wielding:")),
                GRAY,
            ));
        }
        let worn: Vec<_> = world
            .worn_armor_ids()
            .filter_map(|id| world.instance(id))
            .map(|it| self.name(it))
            .collect();
        if !worn.is_empty() {
            lines.push(SheetLine::new(
                format!("{} {}", self.tr("착용:", "Wearing:"), worn.join(", ")),
                GRAY,
            ));
        }
        Self::blank(lines);
    }

    fn sheet_monster(&self, m: &crt_core::Monster<'_>, lines: &mut Vec<SheetLine>) {
        let look = self.world().monster_look(&self.gaze, m);
        let mut line = SheetLine::new(self.name_of_monster(m), self.ink(m.kind.id()));
        if !self.world().inattentive() {
            line.bar = Some(health_bar(m.hp.into(), m.max_hp().into()));
        }
        line.right = look.attitude.map(|mood| {
            let (fg, name) = self.view.reaction(mood);
            (name.to_owned(), fg)
        });
        lines.push(line);
        lines.push(if look.sees_you {
            SheetLine::new(
                self.tr(
                    "당신의 현재 위치를 볼 수 있습니다.",
                    "Can see to your current location",
                ),
                1,
            )
        } else {
            SheetLine::new(
                self.tr(
                    "당신의 현재 위치를 볼 수 없습니다.",
                    "Can't see to your current location",
                ),
                2,
            )
        });
        if !self.world().inattentive() {
            lines.push(SheetLine::new(
                pace_name(self.view.language, look.pace),
                GRAY,
            ));
        }
        lines.push(SheetLine::new(
            self.description(Described::Monster, m.kind.id()),
            GRAY,
        ));
        Self::blank(lines);
    }

    fn sheet_resident(&self, npc: &crt_core::community::Npc, lines: &mut Vec<SheetLine>) {
        let world = self.world();
        let language = self.view.language;
        let name = self.view.inspected_resident(self.mission, &npc.name);
        let hostile = npc.hostile && !world.inattentive();
        let fg = match (hostile, world.is_player_ally(npc.id)) {
            (true, _) => 1,
            (_, true) => 2,
            _ => GRAY,
        };
        let mut line = SheetLine::new(name, fg);
        if !world.inattentive() {
            line.bar = Some(health_bar(npc.hp.into(), npc.max_hp().into()));
        }
        lines.push(line);
        lines.push(SheetLine::new(
            crate::view::community::resident_attitude(world, npc, language),
            if hostile { 1 } else { 11 },
        ));
        for text in crate::view::community::resident_gear(world, npc, language) {
            lines.push(SheetLine::new(text, GRAY));
        }
        Self::blank(lines);
    }

    fn sheet(&self, cursor: MapCursor) -> Option<LookSheet> {
        let world = self.world();
        let [x, y, z] = self.absolute(world.player())?;
        let [cx, cy] = cursor.relative();
        let at = [
            x + i32::from(cx) - i32::from(world.player().x),
            y + i32::from(cy) - i32::from(world.player().y),
            z + i32::from(cursor.dz),
        ];
        let mut lines = Vec::new();
        let mut light = None;
        if cursor.dz != 0 {
            let (rows, cell) = self.opening_subjects(cursor);
            if let Some(cell) = cell {
                lines.push(self.sheet_place(at, None, String::new()));
                self.sheet_ground(cell, &mut lines);
                Self::blank(&mut lines);
                for row in rows {
                    if matches!(Key::read(row.id), Some(Key::Text(_))) {
                        self.sheet_row(row, &mut lines);
                    }
                }
            }
        } else if let Some(target) = cursor.edge {
            let squares = self
                .mission
                .scenario_maps()
                .map(|maps| self.gaze.scenario_edges(maps))
                .unwrap_or_default();
            let shown = squares.into_iter().find_map(|square| match square {
                EdgeSquare::Shown { at, cell, .. } if at == target => Some((square, cell)),
                _ => None,
            });
            if let Some((square, cell)) = shown {
                let mut rows = self.edge_square_rows(Some(square));
                let cost = rows
                    .first()
                    .and_then(|row| row.cells.get(2).cloned())
                    .unwrap_or_default();
                lines.push(self.sheet_place(at, None, cost));
                self.sheet_ground(cell, &mut lines);
                Self::blank(&mut lines);
                rows.retain(|row| !matches!(Key::read(row.id), Some(Key::Text(0 | 1))));
                for row in rows {
                    self.sheet_row(row, &mut lines);
                }
            }
        } else if self.gaze.sees(cursor.at) {
            light = Some(world.ambient_light_at(cursor.at));
            self.sheet_local(cursor.at, &mut lines);
        }
        if lines.is_empty() {
            lines.push(SheetLine::new(self.tr("보이지 않음.", "Unseen."), GRAY));
        }
        while lines.last().is_some_and(|line| line.text.is_empty()) {
            lines.pop();
        }
        Some(LookSheet {
            at,
            light,
            lines,
            fast: cursor.fast,
        })
    }
}

/// The text of the look window, for the player's own web client.
pub(crate) fn sheet(game: &Session, language: Language) -> Option<LookSheet> {
    let cursor = game.sheet_cursor()?;
    let mission = &game.mission;
    Look {
        view: View {
            language,
            color: false,
        },
        mission,
        gaze: mission.world.gaze(),
    }
    .sheet(cursor)
}

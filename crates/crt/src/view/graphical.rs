//! Reuse the terminal's localized action reports and exact path planner
//! without formatting a second copy of the map for every camera movement.

pub(crate) use super::flames::on_fire;
use super::{campaign, Language, Mission, Point, Session, View};

pub(crate) fn heading(d: crt_core::Direction) -> char {
    super::valley::arrow(d)
}
use crt_core::{FieldKind, World};
use std::collections::HashSet;

/// Use the same priority as the terminal hazard marker. Never reveal
/// fire or gas at a remembered square behind a wall or smoke plume.
pub(crate) fn hazard(world: &World, pos: Point) -> Option<(FieldKind, u8)> {
    if !world.can_see(pos) {
        return None;
    }
    world
        .fields_at(pos)
        .max_by_key(|(kind, n)| (*kind == FieldKind::Fire, *n, *kind))
}

pub(crate) struct Panel {
    pub text: String,
    pub route: HashSet<Point>,
    pub flames: Option<String>,
    pub vehicle: Option<String>,
    pub trap: Option<String>,
}

impl Panel {
    pub fn new(session: &Session, language: Language) -> Self {
        let view = View {
            language,
            color: false,
        };
        let text = view.frame_content(session, 84, 24, false);
        let route = View::guide(session, &campaign::exits(&session.mission))
            .map(|guide| guide.path)
            .unwrap_or_default();
        let vehicle = view.vehicle_feedback(&session.mission, 95);
        Self {
            text,
            route,
            flames: view.flame_line(&session.mission, 95),
            vehicle,
            trap: view.trap_feedback(&session.mission, 95),
        }
    }
}

impl View {
    pub(crate) fn inspect(&self, mission: &Mission, pos: Point) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let world = &mission.world;
        let visible = world.can_see(pos);
        if world.senses_enabled() && !visible {
            return if let Some(ch) = world.remembered(pos) {
                format!("{}  {ch}", tr("기억 속 지형", "Remembered terrain"))
            } else {
                tr("보이지 않습니다.", "Out of sight").into()
            };
        }
        let Some(cell) = world.map().at(pos) else {
            return String::new();
        };
        let obj = cell.furniture.unwrap_or(cell.terrain);
        let terrain = match obj.id.as_str() {
            "t_floor" => tr("바닥", "Floor"),
            "t_grass" => tr("풀밭", "Grass"),
            "t_dirt" => tr("흙길", "Dirt"),
            "t_wall" => tr("벽", "Wall"),
            "t_door_c" => tr("닫힌 문", "Closed door"),
            "t_door_o" => tr("열린 문", "Open door"),
            "t_window" => tr("창문", "Window"),
            "f_table" => tr("탁자", "Table"),
            "f_bed" => tr("침대", "Bed"),
            "f_chair" => tr("의자", "Chair"),
            "f_counter" => tr("조리대", "Counter"),
            "f_bookcase" => tr("책장", "Bookcase"),
            _ => &obj.name,
        };
        if visible {
            if let Some(monster) = world.monsters().iter().find(|m| m.position == pos) {
                return format!(
                    "{}  {} HP{}",
                    self.live_monster(mission, monster).2,
                    monster.hp,
                    if on_fire(world, monster) {
                        tr("  불붙음", "  On fire")
                    } else {
                        ""
                    }
                );
            }
            if let Some(npc) = world.npc_at(pos) {
                return format!(
                    "{}  {} HP  {}",
                    npc.name,
                    npc.hp,
                    if npc.hostile {
                        tr("적대", "Hostile")
                    } else {
                        tr("이웃", "Neighbor")
                    }
                );
            }
            if let Some((kind, level)) = hazard(world, pos) {
                return format!("{} {level} / {terrain}", self.language.field_name(kind));
            }
            if let Some(body) = world.corpses().find(|c| c.position == pos) {
                return format!("{}  {}", tr("시체", "Corpse"), body.monster);
            }
            if let Some(v) = world.vehicle_at(pos) {
                return format!("{}  {}  #{}", tr("차량", "Vehicle"), v.prototype, v.id);
            }
            if let Some(trap) = world.known_trap(pos) {
                let hint = if world.can_disarm_trap(pos) {
                    tr("  우클릭 해체 준비", "  Right-click to inspect")
                } else {
                    ""
                };
                return format!("{} / {terrain}{hint}", self.language.trap_name(trap));
            }
            if let Some(&(item, n)) = world.items_at(pos).first() {
                return format!("{terrain} / {} ×{n}", self.item(mission, item).1);
            }
        }
        terrain.to_owned()
    }
}

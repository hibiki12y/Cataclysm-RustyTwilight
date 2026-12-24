//! The text about one square for a front end that draws its own map.
use crt_core::{FieldKind, World};

use super::{fit_name, flames::on_fire, Mission, Point, View};

/// Use the same priority as the terminal hazard marker. Never reveal
/// fire or gas at a remembered square behind a wall or smoke plume.
pub(crate) fn hazard(world: &World, pos: Point) -> Option<(FieldKind, u8)> {
    if !world.gaze().sees(pos) {
        return None;
    }
    world.shown_field(pos)
}

#[cfg(feature = "graphics")]
pub(crate) fn heading(d: crt_core::Direction) -> char {
    super::valley::arrow(d)
}

impl View {
    /// The short name of a terrain or furniture.
    pub(super) fn ground_name<'a>(&self, obj: &'a crt_core::Definition) -> &'a str {
        let tr = |ko, en| self.language.text(ko, en);
        match obj.id.as_str() {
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
            "t_stairs_up" | "t_stairs_down" | "t_stairs_down_no_roof" => tr("계단", "Stairs"),
            "t_stairs_up_underwater" | "t_stairs_down_underwater" => {
                tr("물속 계단", "Underwater stairs")
            }
            "t_wood_stairs_up" | "t_wood_stairs_down" => tr("나무 계단", "Wooden stairs"),
            "t_ladder_up" | "t_ladder_down" | "t_ladder_up_down" => tr("사다리", "Ladder"),
            _ => &obj.name,
        }
    }

    pub(crate) fn inspect(&self, mission: &Mission, pos: Point) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let world = &mission.world;
        let gaze = world.gaze();
        let visible = gaze.sees(pos);
        if world.antennae_sense(pos) {
            return tr("생물의 기척", "You sense a critter.").into();
        }
        if world.senses_enabled() && !visible {
            if world.warmth().contains(&pos) {
                return tr("뭔가 따뜻한 것이 보입니다.", "You see something warm.").into();
            }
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
        let terrain = self.ground_name(obj);
        if visible {
            let creature = world
                .monsters()
                .iter()
                .find(|m| m.position == pos && gaze.sees_creature(m));
            if let Some(monster) = creature {
                // BN shows no health to an inattentive survivor.
                let health = if world.inattentive() {
                    String::new()
                } else {
                    format!("  {} HP", monster.hp)
                };
                return format!(
                    "{}{health}{}",
                    self.live_monster(mission, monster).2,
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
            let field = hazard(world, pos)
                .map(|(kind, level)| format!("{} {level}", self.language.field_name(kind)));
            let thing = if let Some(body) = world
                .corpses()
                .find(|c| c.position == pos && gaze.sees_items(pos))
            {
                Some(format!("{}  {}", tr("시체", "Corpse"), body.monster))
            } else if let Some(v) = world.vehicle_at(pos) {
                let door = match world.vehicle_door(pos) {
                    Some(true) => tr("  열린 문", "  open door"),
                    Some(false) => tr("  닫힌 문", "  closed door"),
                    None => "",
                };
                let notes = self
                    .language
                    .part_notes(world.vehicle_stain(pos), world.vehicle_label(pos));
                Some(fit_name(
                    &format!(
                        "{}  {}  #{}{door}{notes}",
                        tr("차량", "Vehicle"),
                        self.language.vehicle_name(v),
                        v.id
                    ),
                    54,
                ))
            } else if let Some(trap) = gaze.known_trap(pos) {
                let hint = if world.can_disarm_trap(pos) {
                    tr("  우클릭 해체 준비", "  Right-click to inspect")
                } else {
                    ""
                };
                Some(format!(
                    "{} / {terrain}{hint}",
                    self.language.trap_name(trap)
                ))
            } else {
                world
                    .items_at(pos)
                    .first()
                    .filter(|_| gaze.sees_items(pos))
                    .map(|&(item, n)| format!("{terrain} / {} ×{n}", self.item(mission, item).1))
            };
            // A danger comes before everything else. A stain comes last, so
            // a line that is too long loses the stain and not the thing.
            return match (thing, field) {
                (Some(thing), None) => thing,
                (Some(thing), Some(stain)) if !world.harmful_field(pos) => {
                    format!("{thing} / {stain}")
                }
                (_, Some(field)) => format!("{field} / {terrain}"),
                (None, None) => terrain.to_owned(),
            };
        }
        terrain.to_owned()
    }
}

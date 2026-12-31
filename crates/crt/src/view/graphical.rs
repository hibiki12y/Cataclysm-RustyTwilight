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
        self.language.terrain_or_furniture_name(obj)
    }

    /// Older shelter survivors can have an occupation in place of a name.
    pub(super) fn inspected_resident<'a>(&self, mission: &'a Mission, name: &'a str) -> &'a str {
        if mission.scenario_world() {
            self.language.resident_name(&mission.world, name)
        } else {
            name
        }
    }

    pub(crate) fn inspect(&self, mission: &Mission, pos: Point) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let world = &mission.world;
        let gaze = world.gaze();
        let visible = gaze.sees(pos);
        if world.electrosense().contains(&pos) {
            return tr(
                "전자기 개체가 있는게 느껴집니다.",
                "You sense an electric critter.",
            )
            .into();
        }
        if world.antennae_sense(pos) {
            return tr("어떤 개체가 있는게 느껴집니다.", "You sense a critter.").into();
        }
        if world.senses_enabled() && !visible {
            if world.warmth().contains(&pos) {
                return tr("무언가 따뜻한 것이 느껴집니다.", "You see something warm.").into();
            }
            return if let Some(ch) = world.remembered(pos) {
                let kind = Self::memory_top(world, world.remembered_kind(pos));
                self.memory_text("  ", ch, kind)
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
                    self.inspected_resident(mission, &npc.name),
                    npc.hp,
                    if npc.hostile {
                        tr("적대적", "Hostile")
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
                let monster = self
                    .language
                    .monster_name_by_id(world.map().catalog(), &body.monster);
                Some(format!("{}  {monster}", tr("시체", "Corpse")))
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
                        self.language.vehicle_name(world, v),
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
                    .map(|&(item, n)| {
                        let units = world
                            .ground_instances_at(pos)
                            .filter(|it| it.kind == item)
                            .map(|it| world.item_units(it.id))
                            .fold(0_u32, u32::saturating_add);
                        let shown = units.max(n);
                        format!("{terrain} / {} ×{shown}", self.item(mission, item).1)
                    })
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

#[cfg(test)]
mod tests {
    use crate::{
        client::tests::shelter,
        controls::gear_testing::give,
        view::{Language, View},
    };
    use crt_core::Action;

    /// What: map hover/LOOK tooltip displays summed `item_units` for
    /// count-by-charges stacks (`nail ×4` -> `nail ×2`) while single items stay `×1`.
    /// Why: issue #315 showed `nail ×1` because `items_at` counts physical batches.
    /// How: drop 4 nails on the shelter floor, inspect in EN and KO, pick up 2
    /// nails, inspect again, and check a single rock shows `×1`.
    #[test]
    fn map_tooltip_counts_units_for_charge_stacks_and_single_items() {
        let mut game = shelter();
        let nails = give(&mut game, "nail");
        let here = game.mission.world.player();
        // Drop 4 of the 100-charge nail pack underfoot.
        assert!(matches!(
            game.mission.world.apply(Action::DropCharges {
                id: nails,
                count: 4,
                position: here,
            }),
            crt_core::Outcome::Dropped(_)
        ));

        let en = View {
            language: Language::En,
            color: false,
        };
        let ko = View {
            language: Language::Ko,
            color: false,
        };
        let tip_en = en.inspect(&game.mission, here);
        let tip_ko = ko.inspect(&game.mission, here);
        assert!(tip_en.ends_with("×4"), "{tip_en}");
        assert!(tip_ko.ends_with("×4"), "{tip_ko}");

        // Pick up 2 nails via the real pickup menu.
        let mut desk = crate::client::tests::Table::new(&game);
        let ground_nail = game
            .mission
            .world
            .ground_instances_at(here)
            .find(|it| game.mission.world.item_id(it.kind) == "nail")
            .unwrap()
            .id;
        desk.done(
            crate::client::Command::Action {
                id: "pickup".into(),
            },
            &mut game,
        );
        game.menu.id = Some(ground_nail);
        desk.press(crate::client::Input::Char('2'), &mut game);
        desk.press(crate::client::Input::Right, &mut game);
        desk.press(crate::client::Input::Enter, &mut game);
        let tip_en = en.inspect(&game.mission, here);
        let tip_ko = ko.inspect(&game.mission, here);
        assert!(tip_en.ends_with("×2"), "{tip_en}");
        assert!(tip_ko.ends_with("×2"), "{tip_ko}");

        // A single non-charge item on an open adjacent tile still reports ×1.
        let adj = crt_core::Direction::ALL
            .into_iter()
            .find_map(|d| {
                here.neighbor(d)
                    .filter(|&p| game.mission.world.can_drop_at(p))
            })
            .expect("open adjacent tile");
        game.mission.world.place_single_by_id(adj, "rock").unwrap();
        let rock_tip = en.inspect(&game.mission, adj);
        assert!(rock_tip.ends_with("×1"), "{rock_tip}");
    }
}

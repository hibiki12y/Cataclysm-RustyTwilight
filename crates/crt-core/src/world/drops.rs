//! Resolve a monster's item groups independently of combat and map generation.
//! The caller keeps the draw with the monster until it dies on a playable tile.

use std::collections::BTreeMap;

use anyhow::{Context, Result};

use super::{Item, World};
use crate::{character::StartingItem, random::Random, Catalog, Point};

const DROP_SEED: u64 = 0x6472_6f70_7300_0001;

impl Catalog {
    /// Roll one monster's death drops using a per-spawn seed. Preserve group
    /// order and separate stacks, with the same raw counts as map placements.
    /// Use a full catalog because mission-only loading omits named item groups.
    pub fn monster_loot(&self, kind: &str, seed: u64) -> Result<Vec<(Item, u16)>> {
        let monster = self
            .monster_definition(kind)
            .with_context(|| format!("unknown monster {kind}"))?;
        let entries = self
            .roll_death_drops(
                monster.death_drops.as_deref(),
                &monster.extra_death_drops,
                &mut Random(seed ^ DROP_SEED),
            )
            .with_context(|| format!("{kind} death_drops"))?;

        self.physical_loot(kind, entries)
    }

    pub(super) fn held_loot(
        &self,
        def: &crate::MonsterDefinition,
        seed: u64,
    ) -> Result<Vec<(Item, u16)>> {
        match def
            .tactics
            .monster_weapon
            .as_deref()
            .filter(|g| self.item_groups.contains(g))
        {
            Some(group) => self.monster_weapon_loot(group, seed),
            None => Ok(Vec::new()),
        }
    }

    pub(super) fn monster_weapon_loot(&self, group: &str, seed: u64) -> Result<Vec<(Item, u16)>> {
        let entries =
            self.roll_death_drops(Some(group), &[], &mut Random(seed ^ 0x7765_6170_6f6e_7301))?;
        self.physical_loot(group, entries)
    }

    fn physical_loot(&self, kind: &str, entries: Vec<(String, u32)>) -> Result<Vec<(Item, u16)>> {
        // Reject a draw that cannot fit even in an otherwise empty world.
        let mut totals = BTreeMap::new();
        let mut loot = Vec::with_capacity(entries.len());
        for (id, count) in entries {
            if !self.spawn_enabled(crate::SpawnKind::Item, &id) {
                continue;
            }
            let item = self
                .item_kind(&id)
                .with_context(|| format!("{kind} death_drops: unknown item {id}"))?;
            let overflow = || format!("{kind} death_drops: too many {id} items");
            let count = u16::try_from(count).with_context(overflow)?;
            let total = totals.entry(item).or_insert(0_u16);
            *total = total.checked_add(count).with_context(overflow)?;
            loot.push((item, count));
        }
        Ok(loot)
    }
}

impl World<'_> {
    /// Place all of a slain monster's loot on its final square. A rejected
    /// stack must leave both existing items and the next physical id intact.
    pub fn drop_monster_loot(&mut self, position: Point, loot: &[(Item, u16)]) -> Result<()> {
        self.drop_monster_items(position, loot, &[], &[])
    }

    /// A failed placement must roll back the entire death, including
    /// gear, salvage and any rounds merged into an existing ground stack.
    pub(super) fn drop_monster_items(
        &mut self,
        position: Point,
        loot: &[(Item, u16)],
        gear: &[StartingItem],
        salvage: &[StartingItem],
    ) -> Result<()> {
        if loot.is_empty() && gear.is_empty() && salvage.is_empty() {
            return Ok(());
        }
        let place = if self.native_companions_enabled()
            && self.ridden_animal().is_some_and(|m| m.position == position)
        {
            Self::place_ground_stack
        } else {
            Self::place_item
        };
        let previous = self.items.clone();
        let result = (|| -> Result<()> {
            for &(item, count) in loot {
                place(self, position, item, count)?;
            }
            if !gear.is_empty() {
                self.place_bn_stack(position, gear)?;
            }
            self.place_overflowing(position, salvage, true)?;
            Ok(())
        })();
        if result.is_err() {
            self.items = previous;
        }
        result.with_context(|| format!("monster loot at {position:?}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, MapLibrary, MapSpec, Outcome, SpawnKind};
    use serde_json::{json, Value};
    use std::path::Path;
    use std::sync::OnceLock;

    fn checkout() -> &'static (Catalog, MapLibrary) {
        static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load_with_maps(&root).unwrap()
        })
    }

    fn catalog(monsters: Vec<Value>) -> Catalog {
        let mut records = vec![
            json!({"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2}),
            json!({"type":"GENERIC","id":"wood"}),
            json!({"type":"GENERIC","id":"stone"}),
            json!({"type":"item_group","id":"bundle","subtype":"collection",
                   "entries":[{"item":"wood","count":2},{"item":"stone"}]}),
            json!({"type":"MONSTER","abstract":"base","name":"test","symbol":"X","hp":20,"speed":100,
                   "vision_night":3,"default_faction":"zombie","melee_dice":1,"melee_dice_sides":2}),
        ];
        records.extend(monsters);
        Catalog::from_json(&serde_json::to_string(&records).unwrap()).unwrap()
    }

    /// An extension adds a separate group to the inherited draw. Replacing
    /// death_drops clears both the original group and its appended entries.
    #[test]
    fn drops_preserve_order_across_inheritance_and_extensions() {
        let data = catalog(vec![
            json!({"type":"MONSTER","id":"plain","copy-from":"base"}),
            json!({"type":"MONSTER","id":"parent","copy-from":"plain","death_drops":"bundle"}),
            json!({"type":"MONSTER","id":"child","copy-from":"parent",
                   "extend":{"death_drops":{"subtype":"collection","items":["wood","stone"]}}}),
            json!({"type":"MONSTER","id":"grandchild","copy-from":"child",
                   "death_drops":[{"item":"stone"},{"item":"wood"}],"extend":{"death_drops":"bundle"}}),
            json!({"type":"MONSTER","id":"empty","copy-from":"grandchild","death_drops":{}}),
        ]);
        let wood = data.item_kind("wood").unwrap();
        let stone = data.item_kind("stone").unwrap();
        assert!(data.monster_loot("plain", 42).unwrap().is_empty());
        assert_eq!(
            data.monster_loot("child", 42).unwrap(),
            [(wood, 2), (stone, 1), (wood, 1), (stone, 1)]
        );
        // The inline array is a distribution. The first tickets are 16 and 189.
        for (seed, first) in [(42, stone), (0, wood)] {
            assert_eq!(
                data.monster_loot("grandchild", seed).unwrap(),
                [(first, 1), (wood, 2), (stone, 1)]
            );
        }
        assert!(data.monster_loot("empty", 42).unwrap().is_empty());
    }

    /// A string names a group even when an item has the same id. Check
    /// references in every inline alternative and reject oversized draws early.
    #[test]
    fn bad_loot_reports_the_monster_and_the_failing_reference_or_count() {
        for (source, reason) in [
            (json!("wood"), "unknown item group wood"),
            (
                json!({"entries":[{"item":"wood"},{"item":"typo","prob":1}]}),
                "unknown item typo",
            ),
            (json!([{"item":"wood","count":65536}]), "too many wood"),
            (
                json!({"subtype":"collection","entries":[{"item":"wood","count":65535},{"item":"wood"}]}),
                "too many wood",
            ),
            (
                json!({"groups":[{"group":"EMPTY_GROUP","count":65535}]}),
                "expansion too large",
            ),
        ] {
            let data = catalog(vec![
                json!({"type":"MONSTER","id":"broken","copy-from":"base","death_drops":source}),
            ]);
            let error = data.monster_loot("broken", 42).unwrap_err();
            let message = format!("{error:#}");
            assert!(
                message.contains("broken") && message.contains(reason),
                "{message}"
            );
        }
        assert!(catalog(vec![]).monster_loot("absent", 42).is_err());
    }

    /// A later stack can exceed a world-wide quantity limit. A failed draw
    /// must not spend physical ids or leave the earlier items on the ground.
    #[test]
    fn placement_failure_rolls_back_the_entire_drop() {
        let data = catalog(vec![]);
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"floor"})).unwrap();
        let player = Point { x: 0, y: 0 };
        let dest = Point { x: 1, y: 0 };
        let other = Point { x: 2, y: 0 };
        let mut world = World::new(spec.build(&data).unwrap(), player).unwrap();
        let wood = data.item_kind("wood").unwrap();
        let stone = data.item_kind("stone").unwrap();
        world.place_item(other, stone, u16::MAX).unwrap();
        let loot = [(wood, 2), (stone, 1)];
        assert!(world.drop_monster_loot(dest, &loot).is_err());
        assert!(world.items_at(dest).is_empty());
        assert_eq!(world.items_at(other), [(stone, u16::MAX)]);
        assert!(world.drop_monster_loot(player, &[(wood, 1)]).is_err());
        world
            .drop_monster_loot(dest, &[(wood, 2), (wood, 1)])
            .unwrap();
        assert_eq!(world.items_at(dest), [(wood, 3)]);
        let first = u64::from(u16::MAX) + 1;
        assert_eq!(world.instance(first).unwrap().kind, wood);
        assert_eq!(
            world.apply(Action::Pickup(first + 1)),
            Outcome::PickedUp(wood)
        );
        assert_eq!(world.items_at(dest), [(wood, 2)]);
        assert_eq!(world.instance(first + 1).unwrap().position, None);
        assert_eq!(world.instance(first + 2).unwrap().position, Some(dest));
        assert_eq!(world.instance(first + 3), None);
    }

    /// Use BN's generated prison square and the prisoner's real group. The
    /// guaranteed uniform pieces must keep their ids when picked up separately.
    #[test]
    fn prisoner_uniform_can_be_recovered_from_its_mapgen_square() {
        let (data, maps) = checkout();
        let area = maps
            .build_populated(data, "prison_1_b_9_hidden", 42)
            .unwrap();
        let prisoner = area
            .spawns
            .iter()
            .find(|s| s.kind == SpawnKind::Monster && s.id == "mon_zombie_prisoner")
            .unwrap();
        assert_eq!(prisoner.position, Point { x: 20, y: 12 });
        let mut world = World::new(area.map, Point { x: 19, y: 12 }).unwrap();
        for spawn in area.spawns.iter().filter(|s| s.kind == SpawnKind::Item) {
            world.place_spawn(spawn).unwrap();
        }
        let loot = data.monster_loot(&prisoner.id, 42).unwrap();
        let before = world.instances().count();
        world.drop_monster_loot(prisoner.position, &loot).unwrap();
        assert_eq!(loot, data.monster_loot(&prisoner.id, 42).unwrap());
        for (offset, name) in [(1, "striped_shirt"), (2, "striped_pants")] {
            let id = before as u64 + offset;
            let item = world.instance(id).unwrap();
            assert_eq!(world.item_id(item.kind), name);
            assert_eq!(item.position, Some(prisoner.position));
            assert_eq!(
                world.apply(Action::Pickup(id)),
                Outcome::PickedUp(item.kind)
            );
            assert_eq!(world.instance(id).unwrap().position, None);
        }
    }

    /// Check named groups and inline rules on every resolved BN monster.
    /// Drop them in isolated worlds so one death cannot affect the next.
    #[test]
    fn checkout_monster_drops_fit_the_item_registry() {
        let (data, _) = checkout();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":[".."],"fill_ter":"t_floor"})).unwrap();
        let map = spec.build(data).unwrap();
        let position = Point { x: 1, y: 0 };
        for monster in data.monster_definitions() {
            for seed in [0, 42] {
                let loot = data.monster_loot(&monster.id, seed).unwrap();
                let mut world = World::new(map.clone(), Point { x: 0, y: 0 }).unwrap();
                world.drop_monster_loot(position, &loot).unwrap();
                let count: u32 = loot.iter().map(|(_, n)| u32::from(*n)).sum();
                let placed: u32 = world
                    .items_at(position)
                    .iter()
                    .map(|(_, n)| u32::from(*n))
                    .sum();
                assert_eq!(count, placed, "{} seed {seed}", monster.id);
            }
        }
    }
}

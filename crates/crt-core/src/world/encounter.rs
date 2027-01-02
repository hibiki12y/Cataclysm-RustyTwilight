//! Convert validated mapgen placements to physical items and live monsters.
use super::{gates, items::has_flag, Item, Monster, World};
use crate::{
    Catalog, Cell, GeneratedMap, Map, MonsterAttitude, MonsterDefinition, Point, Spawn, SpawnKind,
    ZombieKind,
};
use anyhow::{ensure, Context, Result};
use std::collections::HashSet;

impl MonsterDefinition {
    /// Apply the water restrictions from monster::will_move_to to a passable tile.
    pub(crate) fn allows_water_depth(&self, cell: Cell<'_>) -> bool {
        let aquatic = self.flags.contains("AQUATIC");
        if aquatic && !has_flag(cell, "SWIMMABLE") {
            return false;
        }
        !has_flag(cell, "DEEP_WATER")
            || self.flags.contains("FLIES")
            || (!self.flags.contains("ELECTRONIC")
                && (aquatic || self.flags.contains("SWIMS") || self.flags.contains("NO_BREATHE")))
    }
}

impl World<'_> {
    /// A monster's current attitude to the survivor, including Being Watched.
    pub fn monster_attitude(&self, monster: &Monster<'_>) -> MonsterAttitude {
        self.monster_attitude_from(monster, self.player)
    }

    /// Looking through a peephole changes the distance but not the survivor's effects.
    pub(super) fn monster_attitude_from(
        &self,
        monster: &Monster<'_>,
        from: Point,
    ) -> MonsterAttitude {
        self.monster_attitude_at_distance(monster, monster.distance_from(from))
    }

    pub(super) fn monster_attitude_at_distance(
        &self,
        monster: &Monster<'_>,
        distance: u16,
    ) -> MonsterAttitude {
        if self.in_wave(gates::MONSTER_ATTENTION) {
            self.combat_attitude_at_distance(monster, distance)
        } else {
            monster.attitude_at_distance(distance, false)
        }
    }

    /// Older games already applied attention during pursuit and attacks.
    pub(super) fn combat_attitude(&self, monster: &Monster<'_>) -> MonsterAttitude {
        self.combat_attitude_at_distance(monster, monster.distance_from(self.player))
    }

    pub(super) fn combat_attitude_at_distance(
        &self,
        monster: &Monster<'_>,
        distance: u16,
    ) -> MonsterAttitude {
        // BN resolves friendly before NETHER_ATTENTION, even for an imported pet.
        let attention = self.has_attention()
            && (!self.in_wave(gates::MONSTER_ATTENTION) || !monster.bn_friendly());
        monster.attitude_at_distance(distance, attention)
    }

    /// Whether a monster of `def` can stand on `p` without overlapping a
    /// vehicle, disallowed water depth, or an unsupported tile.
    pub(in crate::world) fn can_monster_stand(
        &self,
        def: Option<&MonsterDefinition>,
        p: Point,
    ) -> bool {
        let Some(cell) = self.map.at(p) else {
            return false;
        };
        self.map.standing_cost(p).is_some()
            && def.map_or(true, |d| d.allows_water_depth(cell))
            && self.vehicle_at(p).is_none()
    }
}

impl<'a> Monster<'a> {
    /// Construct a full-health actor without rolling equipment. Fixed
    /// valley creatures, summons and revivals all start without loot.
    pub(super) fn new(
        slot: usize,
        position: Point,
        kind: ZombieKind<'a>,
        stats: crate::ZombieStats,
    ) -> Self {
        Self {
            spawn_index: slot,
            spell_effects: Vec::new(),
            summon: None,
            hallucination: None,
            mission_pet: None,
            starting_pet: false,
            mapgen_friendly: false,
            hub_turret: false,
            rescue_dog: false,
            position,
            kind,
            definition: None,
            hp: stats.hp,
            timers: Default::default(),
            native: None,
            deployed: None,
            offspring: None,
            matured: false,
            stats,
            credit: 0,
            last_seen: None,
            bleeding: 0,
            bleed_seconds: 0,
            loot: Vec::new(),
            held: Vec::new(),
        }
    }

    pub(super) fn from_definition(
        slot: usize,
        position: Point,
        def: &'a MonsterDefinition,
    ) -> Self {
        Self {
            definition: Some(def),
            ..Self::new(slot, position, ZombieKind::Dynamic(&def.id), def.stats())
        }
    }

    /// Bind inventory and held gear to one spawn draw. Rebuilding the
    /// original actor must use the same draw without advancing the world RNG.
    pub(super) fn spawned(
        slot: usize,
        position: Point,
        def: &'a MonsterDefinition,
        data: &Catalog,
        seed: u64,
    ) -> Result<Self> {
        Ok(Self {
            loot: data.monster_loot(&def.id, seed)?,
            held: data.held_loot(def, seed)?,
            ..Self::from_definition(slot, position, def)
        })
    }
}

impl Monster<'_> {
    /// Whether the creature belongs to the survivor, what BN marks with a
    /// `friendly` value or the pet effect. A wild monster whose faction likes
    /// people does not.
    pub(super) fn on_survivors_side(&self) -> bool {
        if self.timers.friendly_until.is_some() {
            return true;
        }
        if self.hub_turret && self.kind.id() == "mon_robofac_turret_light" {
            return self.hp >= self.stats.hp;
        }
        self.pledged() || self.bn_friendly()
    }

    /// Sides that never turn on the survivor again.
    fn pledged(&self) -> bool {
        self.mission_pet.is_some()
            || self.timers.thrall
            || self.is_rescue_dog()
            || self.tamed_by_feeding()
            || self.summon.as_ref().is_some_and(|s| s.friendly())
    }

    /// The conditions that decide attitude before consulting the faction relation
    /// and mood table.
    fn fixed_attitude(&self) -> Option<MonsterAttitude> {
        if self.timers.friendly_until.is_some() {
            return Some(MonsterAttitude::Friend);
        }
        if self.hub_turret && self.kind.id() == "mon_robofac_turret_light" {
            return Some(if self.hp < self.stats.hp {
                MonsterAttitude::Attack
            } else {
                MonsterAttitude::Friend
            });
        }
        if self.pledged() {
            return Some(MonsterAttitude::Friend);
        }
        // A monster that has just attacked keeps away. A friend stays a friend.
        if self.retreat_until().is_some() && !self.bn_friendly() {
            return Some(MonsterAttitude::Flee);
        }
        // Permanent hostile summons must not inherit a neutral base faction.
        if self.summon_until() == Some(u64::MAX) {
            return Some(MonsterAttitude::Attack);
        }
        #[cfg(feature = "lua")]
        match (self.kind.id(), self.lua_value("lua_ai_mode")) {
            ("mon_lua_ai_debug", Some("ignore")) => return Some(MonsterAttitude::Ignore),
            ("mon_lua_ai_debug", Some("follow")) => return Some(MonsterAttitude::Follow),
            ("mon_lua_ai_debug", Some("attack")) => return Some(MonsterAttitude::Attack),
            ("mon_lua_dancer", _) if self.timers.lua.is_some() => {
                return Some(if self.lua_value("lua_dance_angry") == Some("1") {
                    MonsterAttitude::Attack
                } else {
                    MonsterAttitude::Ignore
                })
            }
            _ => (),
        }
        None
    }

    /// Attitude at a point without character effects. For the survivor use
    /// [`World::monster_attitude`].
    pub fn attitude(&self, at: Point) -> MonsterAttitude {
        self.attitude_at_distance(self.distance_from(at), false)
    }

    fn distance_from(&self, at: Point) -> u16 {
        at.x.abs_diff(self.position.x)
            .max(at.y.abs_diff(self.position.y))
    }

    /// Across a map boundary the survivor may be west or north of coordinate
    /// zero. Use the real distance instead of folding it into a local Point.
    pub(in crate::world) fn attitude_at_distance(
        &self,
        distance: u16,
        attention: bool,
    ) -> MonsterAttitude {
        if let Some(fixed) = self.fixed_attitude() {
            return fixed;
        }
        self.definition.map_or(MonsterAttitude::Attack, |def| {
            if super::mood::nether_attack(def, attention) {
                return MonsterAttitude::Attack;
            }
            // A card swipe or payment changes only the friendly flag.
            def.reaction_with_mood(self.hp, distance, self.mood())
        })
    }

    /// Attitude toward a person of `faction` standing on `at`.
    pub(in crate::world) fn attitude_to_person(
        &self,
        at: Point,
        faction: &str,
        relation: crate::FactionRelation,
    ) -> MonsterAttitude {
        if let Some(fixed) = self.fixed_attitude() {
            return fixed;
        }
        self.definition.map_or(MonsterAttitude::Attack, |def| {
            let mood = self.mood();
            if mood.friendly {
                return MonsterAttitude::Friend;
            }
            let distance = self.distance_from(at);
            let remembered = if faction == "player" {
                mood.player_anger
            } else {
                self.anger_towards(faction)
            };
            def.reaction_to(relation, remembered, self.hp, distance, mood)
        })
    }

    /// The saved base speed of a native creature, excluding temporary modifiers.
    pub fn native_speed(&self) -> Option<u16> {
        self.native.as_ref().map(|_| self.stats.speed)
    }

    /// The creature's individual speed after a death spawn. A split
    /// fragment can differ from both its parent and its species template.
    pub fn offspring_speed(&self) -> Option<u16> {
        self.offspring.map(|_| self.stats.speed)
    }

    /// The spawn-time draw is part of the checkpoint's rules, even before a kill.
    pub fn death_loot(&self) -> &[(Item, u16)] {
        &self.loot
    }

    /// Stable spawn slot on this map, unaffected when earlier monsters leave.
    pub fn spawn_index(&self) -> usize {
        self.spawn_index
    }
}

fn proximity(p: Point, origin: Point) -> (u16, u32, u16, u16) {
    let dx = p.x.abs_diff(origin.x);
    let dy = p.y.abs_diff(origin.y);
    (dx.max(dy), u32::from(dx) + u32::from(dy), p.y, p.x)
}

fn combat_definition<'a>(data: &'a Catalog, id: &str) -> Result<&'a MonsterDefinition> {
    let def = data
        .monster_definition(id)
        .with_context(|| format!("missing combat definition for {id}"))?;
    ensure!(
        def.hp > 0 && def.attack_cost > 0,
        "invalid hp or attack_cost for {id}"
    );
    Ok(def)
}

/// A generated marker can land inside a NOITEM wall. Use BN's two-tile
/// overflow radius, while keeping items in legitimate sealed storage.
fn item_position(map: &Map<'_>, passable: &[Point], item: &Spawn, ruin: bool) -> Result<Point> {
    let pos = item.position;
    let cell = map
        .at(pos)
        .context("item placement outside encounter map")?;
    let liquid = map
        .catalog()
        .item_definition(&item.id)
        .is_some_and(|d| d.liquid);
    if liquid && super::items::stores_fuel(&cell.terrain.id) {
        return Ok(pos);
    }
    if map.supported(cell)
        && (cell.terrain.cost > 0
            || has_flag(cell, "PLACE_ITEM")
            || (!ruin && !has_flag(cell, "NOITEM")))
    {
        return Ok(pos);
    }
    passable
        .iter()
        .copied()
        .filter(|&p| {
            proximity(p, pos).0 <= 2
                && map.sees(pos, p)
                && map.at(p).is_some_and(|c| {
                    !["NOITEM", "SEALED", "DESTROY_ITEM"]
                        .iter()
                        .any(|f| has_flag(c, f))
                })
        })
        .min_by_key(|&p| proximity(p, pos))
        .with_context(|| format!("no room for {} near {pos:?}", item.id))
}

enum Start {
    Encounter,
    Sector,
    Ruin,
    Frontier(Point),
    Vault,
}

impl<'a> World<'a> {
    pub fn monster_definition(&self, kind: ZombieKind<'_>) -> Option<&'a MonsterDefinition> {
        self.map.catalog().monster_definition(kind.id())
    }

    /// Return the cached definition on `actor`, falling back to catalog lookup.
    pub(in crate::world) fn monster_def<'b>(
        &self,
        actor: &Monster<'b>,
    ) -> Option<&'b MonsterDefinition>
    where
        'a: 'b,
    {
        actor
            .definition
            .or_else(|| self.monster_definition(actor.kind))
    }

    /// Number of requested actors with no open tile in the three-square radius.
    pub fn unplaced_monsters(&self) -> u64 {
        self.unplaced_monsters
    }

    /// Resolve the id from this map's catalog, including zero-dice and stationary species.
    /// A rejected spawn must not consume a loot roll.
    pub fn spawn_monster(&mut self, position: Point, id: &str) -> Result<()> {
        self.spawn_native_monster(position, id, false).map(drop)
    }

    pub(super) fn spawn_native_monster(
        &mut self,
        position: Point,
        id: &str,
        ridden: bool,
    ) -> Result<usize> {
        self.spawn_defined(position, combat_definition(self.map.catalog(), id)?, ridden)
    }

    /// A monster of a BN save. Its own flags decide where it may be, so
    /// `apply` gives it the saved state before the square is tested.
    pub(super) fn spawn_saved_monster(
        &mut self,
        position: Point,
        id: &str,
        ridden: bool,
        apply: impl FnOnce(&mut Monster<'a>) -> Result<()>,
    ) -> Result<usize> {
        let def = combat_definition(self.map.catalog(), id)?;
        let mut rolls = self.drop_rolls;
        let seed = rolls.next();
        let data = self.map.catalog();
        let slot = self.next_monster_slot();
        let mut actor = Monster::spawned(slot, position, def, data, seed)?;
        apply(&mut actor)?;
        let rock = self.in_wave(crate::world::gates::COMBAT_TEMPLE_TRAPS)
            && self
                .map
                .at(position)
                .is_some_and(crate::world::traps::temple_rock);
        let footing = rock || self.map.perch(position);
        let spared = actor
            .native
            .as_ref()
            .is_some_and(|m| m.drops_nothing_more());
        let index = self.insert_monster_at(actor, ridden, footing)?;
        if !spared {
            self.record_drop_state(slot, def, seed)?;
        }
        self.drop_rolls = rolls;
        Ok(index)
    }

    fn spawn_defined(
        &mut self,
        position: Point,
        def: &'a MonsterDefinition,
        ridden: bool,
    ) -> Result<usize> {
        ensure!(
            self.map
                .at(position)
                .is_some_and(|c| def.allows_water_depth(c)),
            "invalid habitat for {} at {position:?}",
            def.id
        );
        let mut rolls = self.drop_rolls;
        let seed = rolls.next();
        let data = self.map.catalog();
        let slot = self.next_monster_slot();
        let actor = Monster::spawned(slot, position, def, data, seed)?;
        let index = self.insert_monster(actor, ridden)?;
        self.record_drop_state(slot, def, seed)?;
        self.drop_rolls = rolls;
        Ok(index)
    }

    /// Keep the first occupant of each marked square in place. Additional
    /// members of a pack spread to nearby free squares in a stable order.
    pub fn from_encounter(generated: GeneratedMap<'a>, seed: u64) -> Result<Self> {
        Self::from_populated(generated, seed, Start::Encounter)
    }

    /// Quiet maps are useful supply stops. Keep the stricter monster
    /// requirement for standalone combat encounters.
    pub fn from_sector(generated: GeneratedMap<'a>, seed: u64) -> Result<Self> {
        Self::from_populated(generated, seed, Start::Sector)
    }

    pub(crate) fn from_vault(generated: GeneratedMap<'a>, seed: u64) -> Result<Self> {
        Self::from_populated(generated, seed, Start::Vault)
    }

    /// Original office loot rectangles overlap solid rock in the ruin.
    /// Keep BN's overflow radius and discard only impossible placements.
    pub(crate) fn from_ruin(generated: GeneratedMap<'a>, seed: u64) -> Result<Self> {
        Self::from_populated(generated, seed, Start::Ruin)
    }

    /// Place packs and supplies before checking the requested entrance.
    /// Routes into a site must agree on actor order and their seeded drops.
    pub fn from_frontier(generated: GeneratedMap<'a>, seed: u64, arrival: Point) -> Result<Self> {
        Self::from_populated(generated, seed, Start::Frontier(arrival))
    }

    fn from_populated(generated: GeneratedMap<'a>, seed: u64, start: Start) -> Result<Self> {
        let GeneratedMap { map, mut spawns } = generated;
        spawns.retain(|s| map.catalog().spawn_enabled(s.kind, &s.id));
        let passable: Vec<_> = (0..map.height())
            .flat_map(|y| (0..map.width()).map(move |x| Point { x, y }))
            .filter(|&p| map.standing_cost(p).is_some())
            .collect();
        let mut groups = Vec::new();
        let mut occupied = HashSet::new();
        if matches!(start, Start::Ruin) {
            use crate::overmap::Vertical;
            // Crowded basement packs must not occupy an unseen landing.
            occupied.extend(passable.iter().copied().filter(|&p| {
                map.at(p)
                    .is_some_and(|c| Vertical::Up.available(c) || Vertical::Down.available(c))
            }));
        }
        for group in spawns.iter().filter(|s| s.kind == SpawnKind::Monster) {
            // Validate even a group that will be entirely crowded out.
            let def = combat_definition(map.catalog(), &group.id)?;
            ensure!(
                group.count > 0,
                "empty monster group at {:?}",
                group.position
            );
            let cell = map.at(group.position).with_context(|| {
                format!("monster {} outside map at {:?}", group.id, group.position)
            })?;
            let anchor = map.standing_cost(group.position).is_some()
                && def.allows_water_depth(cell)
                && occupied.insert(group.position);
            groups.push((group, def, anchor));
        }
        ensure!(
            !matches!(start, Start::Encounter) || !groups.is_empty(),
            "no monsters on this map and seed"
        );
        let mut actors = Vec::new();
        let mut unplaced = 0_u64;
        for (group, def, anchor) in groups {
            for index in 0..group.count {
                let candidate = if anchor && index == 0 {
                    Some(group.position)
                } else {
                    passable
                        .iter()
                        .copied()
                        .filter(|p| !occupied.contains(p) && proximity(*p, group.position).0 <= 3)
                        .filter(|&p| map.at(p).is_some_and(|c| def.allows_water_depth(c)))
                        .min_by_key(|&p| proximity(p, group.position))
                };
                let Some(position) = candidate else {
                    // BN stops placing this pack once all nearby tiles are full.
                    unplaced += u64::from(group.count - index);
                    break;
                };
                occupied.insert(position);
                actors.push((position, def, group.friendly));
            }
        }
        ensure!(
            !matches!(start, Start::Encounter) || !actors.is_empty(),
            "no room for any monsters on this map"
        );
        // Random rectangles in the vault can hit solid rock. An item with
        // no legal destination in the BN overflow radius does not spawn.
        let ruin = matches!(start, Start::Ruin);
        for item in spawns.iter_mut().filter(|s| s.kind == SpawnKind::Item) {
            match item_position(&map, &passable, item, ruin) {
                Ok(at) => {
                    item.position = at;
                    occupied.insert(at);
                }
                Err(_)
                    if (matches!(start, Start::Vault)
                        || (ruin && item.id != "template_photonics"))
                        && map.at(item.position).is_some() =>
                {
                    item.count = 0;
                }
                Err(error) => return Err(error),
            }
        }
        if matches!(start, Start::Ruin | Start::Vault) {
            spawns.retain(|s| s.kind != SpawnKind::Item || s.count > 0);
        }
        // Starting on a supply would silently skip automatic pickup.
        let player = if let Start::Frontier(point) = start {
            ensure!(
                passable.contains(&point) && !occupied.contains(&point),
                "blocked frontier entrance {point:?}"
            );
            point
        } else {
            let first = actors.first().map(|actor| actor.0);
            let center = Point {
                x: map.width() / 2,
                y: map.height() / 2,
            };
            passable
                .into_iter()
                .filter(|p| !occupied.contains(p))
                .min_by_key(|&p| {
                    (
                        first.is_some_and(|target| !map.sees(p, target)),
                        proximity(p, first.unwrap_or(center)),
                    )
                })
                .context("no free encounter starting square")?
        };
        let mut world = Self::new(map, player)?;
        world.seed_combat(seed);
        world.unplaced_monsters = unplaced;
        for item in spawns.iter().filter(|s| s.kind == SpawnKind::Item) {
            world
                .place_spawn(item)
                .with_context(|| format!("placing {} at {:?}", item.id, item.position))?;
        }
        for (position, def, friendly) in actors {
            let index = world.spawn_defined(position, def, false)?;
            if friendly {
                world.zombies[index].mapgen_friendly = true;
            }
        }
        // Check total quantities up front. No gameplay action can create
        // another copy of an item in this closed encounter.
        let mut probe = world.navigation_copy();
        for actor in world.monsters() {
            probe.drop_monster_loot(actor.position, actor.death_loot())?;
        }
        Ok(world)
    }
}

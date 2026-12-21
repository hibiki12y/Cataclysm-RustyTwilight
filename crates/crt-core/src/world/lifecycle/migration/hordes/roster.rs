//! A bounded ring of the eight actual city centers around the valley.
//! Split each city budget by BN's non-diffuse radial density, then draw
//! GROUP_ZOMBIE with the same subgroup, pack and cost rules as mapgen.
use super::*;
use crate::{fingerprint::Fingerprint, SpawnKind};

#[derive(Clone, Debug)]
pub(super) struct Entry {
    pub(super) id: String,
    pub(super) speed: u16,
    pub(super) hp: u16,
    loot: Vec<(Item, u16)>,
    held: Vec<(Item, u16)>,
}

impl Hordes {
    pub(super) fn new(data: &Catalog, seed: u64) -> Result<Self> {
        let mut rolls = Random(seed ^ 0x686f_7264_6573_0001);
        let mut drops = Random(seed ^ 0x686f_7264_6573_0002);
        let frontier = Frontier::new(seed);
        let mut roster = Vec::new();
        let mut packs = Vec::new();
        let mut rules = Fingerprint::new();
        rules.record(&(seed, PERIOD, LIMIT))?;
        for x in -1..=1 {
            for y in -1..=1 {
                // A frontier city is a 3x3 cluster around its arterial
                // junction, i.e. BN size one. The center strip is the valley.
                if x == 0 && y == 0 || rolls.below(16) == 0 {
                    continue;
                }
                let hub = frontier.city_center(RegionCoord::new(x * 7, y * 7));
                let center = Submap::center(hub);
                for dx in -1i64..=1 {
                    for dy in -1i64..=1 {
                        // Radius floor(1*2.5) = 2. Distance is truncated
                        // before the falloff. At distance two density is zero.
                        let pop = if dx == 0 && dy == 0 { 80.0 } else { 40.0 }
                            / (4.0 * std::f64::consts::PI + 1.0);
                        let quantity = pop as u64
                            + u64::from(rolls.below(10000) < (pop.fract() * 10000.0) as u64);
                        let mut members = Vec::new();
                        for spawn in data.groups.horde_population(quantity, &mut rolls)? {
                            let Some(def) = data.monster_definition(&spawn.id) else {
                                continue;
                            };
                            if !data.spawn_enabled(SpawnKind::Monster, &spawn.id)
                                || def.hp == 0
                                || def.attack_cost == 0
                                || def.speed == 0
                            {
                                continue;
                            }
                            ensure!(
                                spawn.count as usize <= LIMIT - roster.len(),
                                "horde population exceeds campaign limit"
                            );
                            for _ in 0..spawn.count {
                                let seed = drops.next();
                                let loot = data.monster_loot(&def.id, seed)?;
                                let held = data.held_loot(def, seed)?;
                                rules.record(&(def, &def.combat, seed))?;
                                for stacks in [&loot, &held] {
                                    rules.record(
                                        &stacks
                                            .iter()
                                            .map(|(i, n)| (data.item_id(*i), n))
                                            .collect::<Vec<_>>(),
                                    )?;
                                }
                                members.push(roster.len() as u16);
                                roster.push(Entry {
                                    id: def.id.clone(),
                                    speed: def.speed,
                                    hp: def.hp,
                                    loot,
                                    held,
                                });
                            }
                        }
                        if !members.is_empty() {
                            let pos = Submap(center.0 + dx, center.1 + dy);
                            packs.push(Pack {
                                pos,
                                target: center.offset(&mut rolls, 10),
                                interest: 30,
                                city: rolls.below(2) == 0,
                                members,
                            });
                        }
                    }
                }
            }
        }
        rules.record(&packs)?;
        Ok(Hordes {
            rules: rules.finish(),
            rolls,
            packs,
            wounded: BTreeMap::new(),
            roster: Arc::new(roster),
        })
    }

    pub(in crate::world::lifecycle::migration) fn original<'a>(
        &self,
        data: &'a Catalog,
        uid: usize,
        slot: usize,
    ) -> Result<Monster<'a>> {
        let record = self.roster.get(uid).context("unknown horde spawn")?;
        let def = data
            .monster_definition(&record.id)
            .context("missing horde actor")?;
        let mut actor = Monster::from_definition(slot, Point { x: 0, y: 0 }, def);
        actor.hp = record.hp;
        actor.loot = record.loot.clone();
        actor.held = record.held.clone();
        Ok(actor)
    }
}

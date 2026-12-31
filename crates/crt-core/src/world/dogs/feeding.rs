//! iuse::petfood spends a turn after choosing a square. The chosen
//! serving only disappears when it is eaten, including by a dog thing.
use super::{Monster, World, MOVES_PER_TURN};
use crate::{
    fingerprint::Fingerprint, gates, random::Random, BodyPart, DamageType, DamageUnit, Direction,
    InjuryKind, ItemDefinition, ItemInstance, Outcome, Side,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

const SECOND: u64 = MOVES_PER_TURN as u64;
const BOND_DURATION: u64 = 8 * 3600 * SECOND;
const MAX_BOND: u8 = 10;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct FeedingRules {
    pub(in crate::world) rules: u64,
    rolls: Random,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct BondChange {
    level: u8,
    until: u64,
}

impl BondChange {
    /// BN's `pet_bonding` is an effect, which stands still inside a carrier.
    pub(in crate::world) fn postpone(&mut self, caught: u64, by: u64) {
        if self.until > caught {
            self.until = self.until.saturating_add(by);
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct PetBond {
    pub bond_level: u8,
    pub bonding_seconds: u64,
    pub bonded_character_id: Option<i32>,
}

/// Outcome of offering pet food to a resident (`iuse::petfood`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResidentFeedingOutcome {
    Declined,
    Tolerated,
    Angered,
}

/// A dog thing can steal a serving without becoming a pet.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PetFeedingOutcome {
    Fed,
    Tamed,
    Stolen,
    Declined,
    Refused,
    /// It was a hallucination. The food is still there.
    Vanished,
}

/// All carried portions stay selectable, including ones the animal refuses.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PetFeeding {
    pub tame: bool,
    pub well_fed_seconds: u64,
    pub food_ids: Vec<u64>,
    pub accepted_ids: Vec<u64>,
    pub can_feed: bool,
    pub bond_level: u8,
    pub bonding_seconds: u64,
    pub bonded_character_id: Option<i32>,
}

fn pet_food(d: &ItemDefinition) -> bool {
    d.kind == "COMESTIBLE" && d.use_actions.contains("PETFOOD")
}

impl Monster<'_> {
    pub(in crate::world) fn can_accept_pet_food(&self) -> bool {
        self.summon.is_none() && self.definition.is_some_and(|d| !d.petfood.food.is_empty())
    }

    fn initial_bond(&self) -> BondChange {
        let native = self.native.as_ref();
        BondChange {
            level: native.map_or(0, |n| n.pet_bond_level),
            until: match u64::from(native.and_then(|n| n.pet_bonding).unwrap_or(0)) * SECOND {
                0 => 0,
                end => end + self.timers.held,
            },
        }
    }

    fn bond(&self) -> BondChange {
        self.timers.pet_bond.unwrap_or_else(|| self.initial_bond())
    }
}

impl World<'_> {
    pub fn enable_native_pet_feeding(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.native_pet_armor_enabled()
                && self.pet_feeding.is_none(),
            "pet feeding requires a new native campaign with pet armor"
        );
        let data = self.map.catalog();
        let mut hash = Fingerprint::new();
        hash.record(&self.native_avatar_id)?;
        for def in data
            .monster_definitions()
            .filter(|d| !d.petfood.food.is_empty())
        {
            hash.record(&(&def.id, &def.petfood))?;
        }
        for def in data.item_definitions().filter(|d| pet_food(d)) {
            hash.record(&(&def.id, &def.petfood, def.default_charges))?;
        }
        self.pet_feeding = Some(FeedingRules {
            rules: hash.finish(),
            rolls: Random(self.combat.0 ^ 0x7065_745f_626f_6e64),
        });
        Ok(())
    }

    pub fn native_pet_feeding_enabled(&self) -> bool {
        self.pet_feeding.is_some()
    }

    // A native level-ten companion retains its owner. Only reaching the
    // maximum during this campaign assigns the current character's id.
    pub(super) fn bond_state(&self, m: &Monster<'_>) -> PetBond {
        let bond = m.bond();
        let owner = if m.timers.pet_bond.is_some() && bond.level == MAX_BOND {
            self.native_avatar_id
        } else {
            m.native.as_ref().and_then(|n| n.bonded_character_id)
        };
        PetBond {
            bond_level: bond.level,
            bonding_seconds: bond
                .until
                .saturating_sub(self.elapsed_moves)
                .div_ceil(SECOND),
            bonded_character_id: owner,
        }
    }

    pub fn pet_bond(&self, m: &Monster<'_>) -> Option<PetBond> {
        if !self.native_pet_feeding_enabled() || !self.can_see(m.position) {
            return None;
        }
        let state = self.bond_state(m);
        (m.leash_pet() || state.bond_level != 0 || state.bonding_seconds != 0).then_some(state)
    }

    /// A repeated interaction while the effect lasts has a one-in-three
    /// chance to add a level. BN extends the old deadline on success.
    pub(super) fn on_pet_bonding(&mut self, index: usize) {
        self.on_pet_bonding_at(index, self.elapsed_moves);
    }

    pub(super) fn on_pet_bonding_at(&mut self, index: usize, at: u64) {
        let Some(rules) = self.pet_feeding.as_mut() else {
            return;
        };
        let m = &mut self.zombies[index];
        let bond = m.bond();
        if bond.until > at && rules.rolls.below(3) != 0 || bond.level >= MAX_BOND {
            return;
        }
        m.timers.pet_bond = Some(BondChange {
            level: bond.level + 1,
            until: bond.until.max(at).saturating_add(BOND_DURATION),
        });
    }

    pub(in crate::world) fn validate_pet_bond(&self, m: &Monster<'_>) -> Result<()> {
        let Some(bond) = m.timers.pet_bond else {
            return Ok(());
        };
        let old = m.initial_bond();
        // A bond that ran out before a stay in a carrier did not move.
        let earliest = old.until.saturating_sub(m.timers.held);
        let gained = u64::from(bond.level.saturating_sub(old.level));
        let duration = gained * BOND_DURATION;
        ensure!(
            self.native_pet_feeding_enabled()
                && m.summon.is_none()
                && (m.leash_pet_in_save()
                    || self.lapsed_pay_bot(m)
                    || self.fungal_monsters_enabled()
                        && m.definition.is_some_and(|d| d.species.contains("FUNGUS")))
                && self.elapsed_moves > 0
                && gained > 0
                && bond.level <= MAX_BOND
                && (earliest.saturating_add(duration)
                    ..=old.until.max(self.elapsed_moves).saturating_add(duration))
                    .contains(&bond.until),
            "invalid pet bond"
        );
        Ok(())
    }

    fn offered_food(&self, it: ItemInstance) -> Option<&ItemDefinition> {
        if it.position.is_some() || it.equipped || self.conjured_seconds(it.id).is_some() {
            return None;
        }
        let kind = self.contents(it.id).map_or(it.kind, |c| c.kind);
        self.item_definition(kind).filter(|d| pet_food(d))
    }

    fn permits_feeding(&self, m: &Monster<'_>) -> bool {
        let Some(def) = m.definition else {
            return false;
        };
        let diet = &def.petfood;
        // iuse::petfood replaces the verdict on each successive trait set.
        let trust = diet
            .tamer_traits
            .last()
            .map_or(true, |set| set.iter().any(|id| self.has_mutation(id)));
        m.can_accept_pet_food()
            && !self.has_mutation("PROF_FERAL")
            && trust
            && i32::from(self.skill(diet.tame_skill.as_deref().unwrap_or("survival")))
                >= diet.tame_min_skill
    }

    fn accepts_food(&self, m: &Monster<'_>, food: &ItemDefinition) -> bool {
        m.definition
            .is_some_and(|d| !d.petfood.food.is_disjoint(&food.petfood))
            && self.permits_feeding(m)
    }

    pub fn pet_feeding(&self, dir: Direction) -> Option<PetFeeding> {
        self.pet_feeding?;
        let m = &self.zombies[self.adjacent_companion(dir)?];
        let mut food_ids = Vec::new();
        let mut accepted_ids = Vec::new();
        for it in self.instances() {
            if let Some(food) = self.offered_food(it) {
                food_ids.push(it.id);
                if self.accepts_food(m, food) {
                    accepted_ids.push(it.id);
                }
            }
        }
        let bond = self.bond_state(m);
        Some(PetFeeding {
            tame: m.leash_pet(),
            well_fed_seconds: m
                .well_fed_until()
                .saturating_sub(self.elapsed_moves)
                .div_ceil(SECOND),
            food_ids,
            can_feed: !accepted_ids.is_empty(),
            accepted_ids,
            bond_level: bond.bond_level,
            bonding_seconds: bond.bonding_seconds,
            bonded_character_id: bond.bonded_character_id,
        })
    }

    /// A dog thing bites the right hand before asking about a second
    /// serving. Gloves cover the hit and the right arm owns the HP pool.
    fn dog_thing_bite(&mut self) -> bool {
        let rolls = &mut self.pet_feeding.as_mut().expect("enabled").rolls;
        let raw = 1 + rolls.below(10) as u16;
        let steals = rolls.below(5) == 0;
        let part = BodyPart::ArmR;
        let mut unit = DamageUnit {
            kind: DamageType::Cut,
            amount: raw,
            penetration: 0,
        };
        let mut incoming = raw;
        if self.combat_enabled() {
            let worn = self.protect(part, &mut unit, Some(Side::Right), 100);
            incoming = raw.saturating_add(worn.added);
            if self.natural_body() {
                let site = crate::BodySite::HandR;
                unit.amount = self.passive_protect(site, part, &unit, worn.left, 100) as u16;
            } else {
                self.implant_protect(part, &mut unit, 100);
                self.shell_protect(part, &mut unit, 100);
                unit.mitigate(u32::from(self.mutation_armor(unit.kind)));
                unit.mitigate(self.current_bonuses().damage(unit.kind).armor.max(0) as u32);
            }
        }
        self.blocked_damage = incoming.saturating_sub(unit.amount);
        self.last_hit = Some((part, self.blocked_damage));
        self.receive_damage(part, unit.amount, InjuryKind::Cut);
        steals
    }

    /// Selecting a missing portion fails without spending a turn. Refusing
    /// an extra meal or offering an unsuitable food still takes one second.
    pub fn feed_pet(&mut self, dir: Direction, id: u64, confirm: bool) -> Result<u32> {
        self.offer_pet_food(dir, id, confirm)
            .map(|_| MOVES_PER_TURN)
    }

    /// Resolve the offer before advancing the clock. The animal may move,
    /// be killed or change species during that same turn.
    pub fn offer_pet_food(
        &mut self,
        dir: Direction,
        id: u64,
        confirm: bool,
    ) -> Result<PetFeedingOutcome> {
        use PetFeedingOutcome::*;
        ensure!(
            self.native_pet_feeding_enabled() && self.hp > 0 && !self.is_riding(),
            "pet feeding unavailable"
        );
        let food = self
            .instance(id)
            .and_then(|it| self.offered_food(it))
            .context("no carried pet food")?;
        let target = self
            .adjacent_companion(dir)
            .filter(|&i| self.accepts_food(&self.zombies[i], food));
        let load = self.load();
        let elapsed = self.elapsed_cost(MOVES_PER_TURN);
        self.clear_action_feedback();
        self.reset_aim();
        let phantom = self
            .adjacent_companion(dir)
            .is_some_and(|i| self.vanish_hallucination(i));
        let outcome = if phantom {
            Vanished
        } else if let Some(i) = target {
            let tame = self.zombies[i].leash_pet();
            if self.zombies[i].kind.id() == "mon_dog_thing" && self.dog_thing_bite() {
                self.consume_pet_food(id);
                Stolen
            } else if tame && !confirm && self.zombies[i].well_fed_until() > self.elapsed_moves {
                Declined
            } else {
                self.zombies[i].accept_food(self.elapsed_moves);
                self.consume_pet_food(id);
                self.on_pet_bonding(i);
                if tame {
                    Fed
                } else {
                    let (slot, mon) = (
                        self.zombies[i].spawn_index,
                        self.zombies[i].kind.id().to_owned(),
                    );
                    self.lua_monster_tame(slot, &mon);
                    Tamed
                }
            }
        } else {
            Refused
        };
        self.advance_clock(Outcome::Waited, MOVES_PER_TURN, elapsed, load);
        Ok(outcome)
    }

    /// Offer carried pet food to an adjacent resident (`iuse::petfood`).
    /// Without `confirm`, nothing is consumed and no time is spent.
    /// Allies always tolerate it; other residents tolerate it 90% of the time
    /// and become angry 10% of the time.
    pub fn offer_resident_pet_food(
        &mut self,
        dir: Direction,
        id: u64,
        confirm: bool,
    ) -> Result<ResidentFeedingOutcome> {
        ensure!(
            self.in_wave(gates::PET_HABITS) && self.hp > 0 && !self.is_riding(),
            "resident pet feeding unavailable"
        );
        let _food = self
            .instance(id)
            .and_then(|it| self.offered_food(it))
            .context("no carried pet food")?;
        let at = self.player.neighbor(dir).context("no adjacent square")?;
        let npc = self.npc_at(at).context("no resident there")?;
        ensure!(!self.is_hallu_npc(npc.id), "no resident there");
        ensure!(!npc.hostile, "resident is hostile");
        let resident_id = npc.id;
        let ally = self.is_ally(npc);
        if !confirm {
            return Ok(ResidentFeedingOutcome::Declined);
        }
        let mut rng = Random(
            self.combat.0
                ^ self.elapsed_moves
                ^ (u64::from(resident_id) << 16)
                ^ 0x7065_745f_6e70_6321,
        );
        let outcome = if ally || rng.below(10) < 9 {
            ResidentFeedingOutcome::Tolerated
        } else {
            self.anger(resident_id);
            ResidentFeedingOutcome::Angered
        };
        self.consume_pet_food(id);
        let load = self.load();
        let elapsed = self.elapsed_cost(MOVES_PER_TURN);
        self.clear_action_feedback();
        self.reset_aim();
        self.advance_clock(Outcome::Waited, MOVES_PER_TURN, elapsed, load);
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::FeedingRules;
    use crate::{random::Random, Catalog, MapSpec, Point, Survivor, Wave, World};
    use serde_json::json;

    /// Checks: `offer_resident_pet_food` refuses hostile residents, declines
    /// without consuming when unconfirmed, lets allies always tolerate it,
    /// and gives non-allies both `Tolerated` and `Angered` across seeds.
    #[test]
    fn resident_pet_food_rules() {
        use super::ResidentFeedingOutcome::*;
        use crate::{Direction, MOVES_PER_TURN};
        let data = crate::catalog::checkout::data();
        let make = |seed: u64, ally: bool, hostile: bool| {
            let cell = crate::Cell {
                terrain: data.terrain("t_dirt").unwrap(),
                furniture: None,
            };
            let mut w = crate::World::new(
                crate::Map::from_cells(data, 3, 3, vec![cell; 9]),
                crate::Point { x: 1, y: 1 },
            )
            .unwrap();
            w.set_survivor(crate::Survivor::new(data)).unwrap();
            w.enable_wave(crate::Wave::CURRENT).unwrap();
            w.enable_settlement(crate::Calendar::default()).unwrap();
            w.enable_lifecycle(seed).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_environment(crate::Calendar::default(), 8).unwrap();
            w.enable_thermoregulation().unwrap();
            w.enable_needs().unwrap();
            w.enable_senses(crate::Calendar::default()).unwrap();
            w.enable_community(data.community_catalog().unwrap())
                .unwrap();
            let npc_id = w
                .spawn_npc("NPC_evac_shelter_survivor", crate::Point { x: 2, y: 1 })
                .unwrap();
            if ally {
                w.npc_mut(npc_id).duty = crate::world::community::Duty::Follow;
            }
            if hostile {
                w.npc_mut(npc_id).hostile = true;
            }
            let food_id = w
                .place_single_by_id(crate::Point { x: 1, y: 0 }, "dogfood")
                .unwrap();
            w.apply(crate::Action::Step(crate::Direction::North));
            w.apply(crate::Action::Pickup(food_id));
            w.apply(crate::Action::Step(crate::Direction::South));
            (w, npc_id, food_id)
        };

        // Unconfirmed: Declined, food kept, clock unchanged.
        let (mut w, _, food_id) = make(42, false, false);
        let before = w.elapsed_moves;
        assert_eq!(
            w.offer_resident_pet_food(Direction::East, food_id, false)
                .unwrap(),
            Declined
        );
        assert_eq!(w.elapsed_moves, before);
        assert!(w.instance(food_id).is_some());

        // Hostile resident is rejected.
        let (mut hostile_w, _, food_id) = make(42, false, true);
        assert!(hostile_w
            .offer_resident_pet_food(Direction::East, food_id, true)
            .is_err());

        // Ally always tolerates, spends 1 serving and 1 second.
        for seed in 0..20 {
            let (mut w, _, food_id) = make(seed, true, false);
            let before = w.elapsed_moves;
            let charges_before = w.pack_charges(food_id).unwrap_or(1);
            assert_eq!(
                w.offer_resident_pet_food(Direction::East, food_id, true)
                    .unwrap(),
                Tolerated
            );
            assert_eq!(w.elapsed_moves, before + u64::from(MOVES_PER_TURN));
            let charges_after = w
                .instance(food_id)
                .map_or(0, |it| w.pack_charges(it.id).unwrap_or(1));
            assert_eq!(charges_after, charges_before - 1);
        }

        // Non-ally tolerates ~90% and gets angry ~10% across seeds.
        let (mut tolerated, mut angered) = (0, 0);
        for seed in 0..40 {
            let (mut w, npc_id, food_id) = make(seed, false, false);
            w.combat = Random(seed);
            match w
                .offer_resident_pet_food(Direction::East, food_id, true)
                .unwrap()
            {
                Tolerated => {
                    assert!(!w.npc(npc_id).unwrap().hostile);
                    tolerated += 1;
                }
                Angered => {
                    assert!(w.npc(npc_id).unwrap().hostile);
                    angered += 1;
                }
                Declined => panic!("unexpected decline"),
            }
        }
        assert!(tolerated > 0 && angered > 0, "{tolerated}/{angered}");
    }

    /// What: a hallucination that is offered food vanishes, and the food stays.
    /// Why: BN `iuse::petfood` does this, and a tamed one kept a bond that was
    /// gone with it. How: offer dog food to an imagined dog.
    #[test]
    fn a_fed_hallucination_vanishes() {
        let data = crate::catalog::checkout::data();
        let map: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(map.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        let at = Point { x: 1, y: 0 };
        let food = w.place_single_by_id(at, "dogfood").unwrap();
        w.apply(crate::Action::Step(crate::Direction::East));
        w.apply(crate::Action::Pickup(food));
        w.pet_leashes = true;
        w.pet_feeding = Some(FeedingRules {
            rules: 0,
            rolls: Random(1),
        });
        w.spawn_hallucination("mon_dog", Point { x: 2, y: 0 })
            .unwrap();
        let before = (w.pack_charges(food), w.elapsed_moves);
        let outcome = w.offer_pet_food(crate::Direction::East, food, false);
        assert_eq!(outcome.unwrap(), super::PetFeedingOutcome::Vanished);
        assert!(w.zombies.is_empty());
        let after = before.1 + u64::from(crate::MOVES_PER_TURN);
        assert_eq!((w.pack_charges(food), w.elapsed_moves), (before.0, after));
    }

    /// Checks: a bite that a relic makes worse counts nothing as blocked. Why:
    /// ARMOR may be positive, and the damage then exceeds the bite. How: the
    /// bite of a dog thing with ARMOR_CUT +20.
    #[test]
    fn a_relic_can_make_a_bite_worse() {
        let records = json!([
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
            {"type":"GENERIC","id":"charm","relic_data":{"passive_effects":[
                {"values":[{"value":"ARMOR_CUT","add":20}]}]}}
        ]);
        let data = Catalog::from_json(&records.to_string()).unwrap();
        let map: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"floor"})).unwrap();
        let mut w = World::new(map.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        let charm = data.item_kind("charm").unwrap();
        w.place_item(Point { x: 1, y: 0 }, charm, 1).unwrap();
        w.apply(crate::Action::Step(crate::Direction::East));
        let id = w.instances().next().expect("charm").id;
        w.apply(crate::Action::Pickup(id));
        w.pet_feeding = Some(FeedingRules {
            rules: 0,
            rolls: Random(1),
        });
        w.dog_thing_bite();
        assert!(w.damage_taken() > 20);
        assert_eq!(w.blocked_damage(), 0);
    }
}

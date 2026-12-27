//! BN's Electroshock Unit. A landed blow or a contact retaliation pays
//! the trigger cost once. Neither the switch nor a miss consumes charge.

use super::{AttackReport, Combatant, Impact};
use crate::{
    random::Random,
    world::{community::Swing, mood::Culprit},
    BodyPart, DamageType, DamageUnit, MonsterCondition, Outcome, ResidentAil, World,
};

const SHOCK: &str = "bio_shock";

impl World<'_> {
    /// Also used by electronic handcuffs. Running out leaves the switch on.
    pub(in crate::world) fn electroshock_cost(&self) -> Option<u64> {
        if !self.bionic_active(SHOCK) {
            return None;
        }
        let cost = u64::from(self.map.catalog().bionic(SHOCK)?.trigger_j);
        (self.bionic_power_j() >= cost).then_some(cost)
    }

    /// A separate draw from the state of the blow. No combat, armor or
    /// injury stream advances and a refused blow needs no random rollback.
    fn shock_amount(&self) -> u16 {
        let roll = self.combat_rules.as_ref().expect("combat enabled").rolls.0;
        let mut rng = Random(
            0x6269_6f73_686f_636b
                ^ roll
                ^ self.elapsed_moves.rotate_left(17)
                ^ self.bionic_power_j().rotate_left(32),
        );
        5 + rng.below(6) as u16
    }

    /// BN tests the actual weapon in hand even when a technique kicks.
    /// Combine electricity before armor to pay its resistance only once.
    pub(in crate::world) fn shock_swing(
        &self,
        swings: &mut Vec<Swing>,
        retaliation: bool,
    ) -> Option<u64> {
        let cost = self.electroshock_cost()?;
        if !retaliation
            && (self.piloting_mech()
                || self.weapon().is_some_and(|item| {
                    !self.item_definition(item).is_some_and(|def| def.conductive)
                }))
        {
            return None;
        }
        let amount = f32::from(self.shock_amount());
        if let Some(electric) = swings.iter_mut().find(|s| s.kind == DamageType::Electric) {
            electric.amount += amount;
        } else {
            swings.push(Swing {
                kind: DamageType::Electric,
                amount,
                multiplier: 1.,
                armor: 1.,
                penetration: 0,
            });
        }
        Some(cost)
    }

    /// The victim only suffers the speed and accuracy penalties when
    /// electricity penetrates. Armor and immunity never refund the trigger.
    pub(in crate::world) fn finish_shock(
        &mut self,
        cost: u64,
        report: &AttackReport,
        monster: Option<usize>,
    ) {
        self.drain_bionic_power_j(cost);
        let Some(row) = report
            .damage
            .iter()
            .find(|d| d.kind == DamageType::Electric && d.dealt > 0)
        else {
            return;
        };
        let seconds = u32::from(row.dealt.max(2));
        if let Some(slot) = monster {
            if self.monster_index(slot).is_some() {
                let _ = self.afflict_monster(slot, MonsterCondition::Zapped, seconds, 1);
            }
        } else if let Combatant::Resident(id) = report.defender {
            self.afflict_resident(id, ResidentAil::Zapped, seconds);
        }
    }

    /// A block counter can already have killed the attacker or moved it to
    /// another index. Only its original spawn slot can receive this shock.
    pub(super) fn shock_monster_attacker(&mut self, slot: usize) {
        let Some(cost) = self.electroshock_cost() else {
            return;
        };
        let Some(index) = self.monster_index(slot) else {
            return;
        };
        let defender = Combatant::Monster(self.zombies[index].kind.id().to_owned());
        let mut report = AttackReport::landed(Combatant::Player, defender);
        report.retaliation = true;
        let unit = DamageUnit {
            kind: DamageType::Electric,
            amount: self.shock_amount(),
            penetration: 0,
        };
        self.monster_hit_units(index, &mut report, Impact::ordinary(&[unit]));
        let mut blasts = Default::default();
        let outcome = self.land_harm(index, Culprit::Character, |world| {
            world.damage_monster(index, &mut report, &mut blasts)
        });
        if outcome != Outcome::Blocked {
            self.finish_shock(cost, &report, Some(slot));
            self.combat_state().record(report);
            blasts.resolve(self);
        }
    }

    /// BN Character::on_hit always aims at the attacking person's torso.
    pub(in crate::world) fn shock_resident_attacker(&mut self, id: u32) {
        if self.electroshock_cost().is_none()
            || self.is_hallu_npc_id(id)
            || !self.npc(id).is_some_and(|npc| npc.alive())
        {
            return;
        }
        let mut report = AttackReport::landed(Combatant::Player, Combatant::Resident(id));
        report.part = Some(BodyPart::Torso);
        report.retaliation = true;
        self.hit_resident_swings(id, report, Vec::new(), false, true, self.elapsed_moves);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::implants, MapSpec, Point, Survivor, Wave};
    use anyhow::Result;
    use serde_json::json;

    const HERE: Point = Point { x: 2, y: 1 };
    const FOE: Point = Point { x: 3, y: 1 };

    fn starter() -> Result<World<'static>> {
        let data = implants();
        let map: MapSpec = serde_json::from_value(
            json!({"rows":[".......",".......","......."],"fill_ter":"t_floor"}),
        )?;
        let mut world = World::new(map.build(data)?, HERE)?;
        world.enable_wave(Wave::CURRENT)?;
        world.set_survivor(Survivor::new(data))?;
        world.enable_injuries()?;
        world.enable_combat()?;
        world.enable_starting_surgery(&["bio_power_storage", SHOCK], 8)?;
        Ok(world)
    }

    fn equipped(id: Option<&str>, monster: &str) -> Result<World<'static>> {
        let mut world = starter()?;
        if let Some(id) = id {
            let kind = implants().item_kind(id).unwrap();
            let item = world.give_starting_item(kind)?;
            world.wield_starting_item(item)?;
        }
        world.spawn_monster(FOE, monster)?;
        Ok(world)
    }

    /// Repeat identical blows with the switch off and on. A hit with a
    /// metal weapon or bare hands spends 2 kJ without changing the roll or
    /// attack time. A wooden bat and misses leave power and damage alone.
    #[test]
    fn electroshock_uses_the_primary_weapon_and_only_spends_on_hits() -> Result<()> {
        for (weapon, conducts) in [(None, true), (Some("crowbar"), true), (Some("bat"), false)] {
            let start = equipped(weapon, "mon_zombie_brute")?;
            let mut seen = [false; 2];
            for seed in 0..100 {
                let mut ordinary = start.clone();
                ordinary.seed_combat(seed);
                let mut powered = ordinary.clone();
                powered.set_bionic(SHOCK, true)?;
                let before = ordinary.bionic_power_j();
                assert_eq!(powered.bionic_power_j(), before);
                let (mut cost, mut baseline) = (0, 0);
                let result = ordinary.combat_strike(0, &mut baseline, false);
                assert_eq!(powered.combat_strike(0, &mut cost, false), result);
                assert_eq!(cost, baseline);
                assert_eq!(ordinary.combat_state().rolls, powered.combat_state().rolls);
                let hit = result == Outcome::Hit;
                seen[usize::from(hit)] = true;
                if hit && conducts {
                    let attack = &powered.combat_report().unwrap().attacks[0];
                    let electric = attack
                        .damage
                        .iter()
                        .find(|d| d.kind == DamageType::Electric)
                        .unwrap();
                    assert!((5..=10).contains(&electric.raw));
                    assert_eq!(
                        ordinary.monsters()[0].hp - powered.monsters()[0].hp,
                        electric.dealt
                    );
                    assert_eq!(powered.bionic_power_j(), before - 2000);
                    assert!(powered
                        .monster_conditions(&powered.monsters()[0])
                        .iter()
                        .any(|e| e.kind == MonsterCondition::Zapped && e.remaining_moves == 200));
                } else {
                    assert_eq!(ordinary.combat_report(), powered.combat_report());
                    assert_eq!(powered.bionic_power_j(), before);
                }
                if seen == [true, true] {
                    break;
                }
            }
            assert_eq!(seen, [true, true], "{weapon:?}");
        }
        Ok(())
    }

    /// A counter targets the original attacker's spawn slot and can kill it.
    /// Electricity cannot jump to a bystander that moves into the vacated index.
    #[test]
    fn electroshock_retaliation_kills_only_the_melee_attacker() -> Result<()> {
        let mut start = equipped(Some("bat"), "mon_zombie")?;
        start.spawn_monster(Point { x: 4, y: 1 }, "mon_zombie")?;
        start.zombies[0].hp = 1;
        start.set_bionic(SHOCK, true)?;
        let power = start.bionic_power_j();
        let bystander = start.zombies[1].spawn_index;
        let slot = start.zombies[0].spawn_index;
        for seed in 0..100 {
            let mut world = start.clone();
            world.seed_combat(seed);
            if !world.monster_strike(0, 0, None) {
                assert_eq!(world.bionic_power_j(), power);
                continue;
            }
            assert_eq!(world.monsters().len(), 1);
            assert_eq!(world.monsters()[0].spawn_index, bystander);
            let report = world.combat_report().unwrap().attacks.last().unwrap();
            assert!(report.retaliation);
            assert_eq!(report.damage[0].kind, DamageType::Electric);
            assert_eq!(report.damage[0].dealt, 1);
            world.shock_monster_attacker(slot);
            assert_eq!(world.bionic_power_j(), power - 2000);
            return Ok(());
        }
        panic!("no melee hit");
    }

    /// Immunity still costs one trigger. A projectile and a remaining
    /// reserve below the trigger threshold cannot discharge the implant.
    #[test]
    fn electroshock_respects_immunity_projectiles_and_the_last_joule() -> Result<()> {
        let mut world = equipped(None, "mon_zombie_brute_shocker")?;
        world.set_bionic(SHOCK, true)?;
        let hp = world.monsters()[0].hp;
        let power = world.bionic_power_j();
        assert!((0..100).any(|seed| {
            world.seed_combat(seed);
            world.monster_strike(0, 0, Some(crate::SpecialAttack::Acid))
        }));
        assert_eq!(world.bionic_power_j(), power);
        world.drain_bionic_power_j(power - 2000);
        let slot = world.zombies[0].spawn_index;
        world.shock_monster_attacker(slot);
        assert_eq!(world.bionic_power_j(), 0);
        assert_eq!(world.monsters()[0].hp, hp);
        assert!(world.monster_conditions(&world.monsters()[0]).is_empty());
        assert_eq!(world.add_bionic_power_j(1999), 1999);
        world.shock_monster_attacker(slot);
        assert_eq!(world.bionic_power_j(), 1999);
        assert!(world.bionic_active(SHOCK));
        Ok(())
    }

    /// Save a living attacker with the electrical debuff and compare the
    /// next discharge after reload, including its report and the reserve.
    #[test]
    fn electroshock_roundtrips_status_charge_and_damage() -> Result<()> {
        let mut start = equipped(None, "mon_zombie_brute")?;
        start.seed_combat(42);
        let mut world = start.clone();
        world.set_bionic(SHOCK, true)?;
        let slot = world.zombies[0].spawn_index;
        world.shock_monster_attacker(slot);
        let saved = serde_json::to_value(world.snapshot()?)?;
        let mut restored = start;
        restored.restore_snapshot(&serde_json::from_value(saved.clone())?, |_| unreachable!())?;
        assert_eq!(serde_json::to_value(restored.snapshot()?)?, saved);
        world.shock_monster_attacker(slot);
        restored.shock_monster_attacker(slot);
        assert_eq!(world.combat_report(), restored.combat_report());
        assert_eq!(world.bionic_power_j(), restored.bionic_power_j());
        Ok(())
    }

    /// Trigger the same cuff checks with just enough power and one joule
    /// short. Only a successful escape pays for a single discharge.
    #[test]
    fn electroshock_cuffs_use_the_trigger_cost_not_the_switch_cost() -> Result<()> {
        let mut world = starter()?;
        let id = world.give_starting_item(implants().item_kind("e_handcuffs").unwrap())?;
        world.activate_ehandcuffs(id, 1000)?;
        world.set_bionic(SHOCK, true)?;
        world.drain_bionic_power_j(world.bionic_power_j() - 2000);
        let mut short = world.clone();
        short.drain_bionic_power_j(1);
        for second in 1..=100 {
            world.tick_combat_tools(second - 1, second);
            short.tick_combat_tools(second - 1, second);
            assert!(short.cuffs_state(id).is_some());
            assert_eq!(short.bionic_power_j(), 1999);
            if world.cuffs_state(id).is_none() {
                assert_eq!(world.bionic_power_j(), 0);
                return Ok(());
            }
            assert_eq!(world.bionic_power_j(), 2000);
        }
        panic!("no successful escape");
    }

    /// A JSON bite uses a separate contact path. Even a fully absorbed
    /// contact should trigger one discharge without a second attack roll.
    #[test]
    fn electroshock_counters_a_contact_actor() -> Result<()> {
        let mut world = equipped(None, "mon_zombie")?;
        world.set_bionic(SHOCK, true)?;
        let before = world.bionic_power_j();
        let kind = crate::SpecialAttack::Bite;
        let mut bite = implants()
            .monster_definition("mon_zombie")
            .unwrap()
            .tactics
            .contacts[&kind]
            .clone();
        bite.accuracy = Some(100);
        bite.damage.clear();
        assert!(world.contact_strike(0, kind, &bite, 0));
        let hits = &world.combat_report().unwrap().attacks;
        assert_eq!(hits.len(), 2);
        assert!(hits[0].damage.is_empty());
        assert!(hits[1].retaliation);
        assert_eq!(world.bionic_power_j(), before - 2000);
        Ok(())
    }

    /// An attacking resident takes a torso hit, loses agility and carries
    /// the debuff through a save. An edited retaliation must be rejected.
    #[test]
    fn electroshock_resident_torso_and_save_validation() -> Result<()> {
        let mut start = starter()?;
        let people = crate::community::CommunityCatalog::from_json(
            &json!([
                {"type":"faction","id":"camp","name":"camp","likes_u":9,"respects_u":5},
                {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
                {"type":"npc","id":"guard","name_suffix":"guard","class":"helper","faction":"camp"}
            ])
            .to_string(),
        )?;
        let cars = crate::vehicles::VehicleCatalog::from_json("[]")?;
        start.enable_vehicles(&cars, crate::Calendar::default())?;
        start.enable_community(&people)?;
        let id = start.spawn_npc("guard", FOE)?;
        let mut world = start.clone();
        world.set_bionic(SHOCK, true)?;
        let hp = world.npc(id).unwrap().part_hp(BodyPart::Torso);
        world.shock_resident_attacker(id);
        let hit = &world.combat_report().unwrap().attacks[0];
        assert!(hit.retaliation);
        assert_eq!(hit.part, Some(BodyPart::Torso));
        assert_eq!(
            hp - world.npc(id).unwrap().part_hp(BodyPart::Torso),
            hit.damage[0].dealt
        );
        assert_eq!(world.resident_ails(id)[&ResidentAil::Zapped], 200);
        assert_eq!(world.resident_agility(id, 0), 0.);
        let mut saved = serde_json::to_value(world.snapshot()?)?;
        let mut restored = start.clone();
        restored.restore_snapshot(&serde_json::from_value(saved.clone())?, |_| unreachable!())?;
        assert_eq!(world.resident_ails(id), restored.resident_ails(id));
        let before = restored.bionic_power_j();
        assert!((0..100).any(|seed| {
            restored.seed_combat(seed);
            restored.strike_npc(FOE, &mut 0) == Outcome::Hit
        }));
        let hit = &restored.combat_report().unwrap().attacks[0];
        assert!(!hit.retaliation);
        assert!(hit
            .damage
            .iter()
            .any(|row| row.kind == DamageType::Electric && (5..=10).contains(&row.raw)));
        assert_eq!(restored.bionic_power_j(), before - 2000);
        saved["combat"]["report"]["attacks"][0]["part"] = json!("head");
        assert!(start
            .restore_snapshot(&serde_json::from_value(saved)?, |_| unreachable!())
            .is_err());
        Ok(())
    }

    /// Running the switch costs no time or charge by itself. While another
    /// condition persists, expiring the shock restores its old save rules.
    #[test]
    fn electroshock_idle_and_expiration_preserve_other_conditions() -> Result<()> {
        let mut idle = starter()?;
        let power = idle.bionic_power_j();
        idle.set_bionic(SHOCK, true)?;
        assert_eq!(idle.elapsed_moves(), 0);
        idle.work(500)?;
        assert!(idle.bionic_active(SHOCK));
        assert_eq!(idle.bionic_power_j(), power);

        let mut start = equipped(None, "mon_zombie")?;
        let mut world = start.clone();
        let slot = world.zombies[0].spawn_index;
        world.afflict_monster(slot, MonsterCondition::Slimed, 60, 1)?;
        let state = |w: &World| serde_json::to_value(&w.zombies[0].timers.state.conditions);
        let previous = state(&world)?;
        let speed = world.monster_speed(&world.monsters()[0], 0);
        world.set_bionic(SHOCK, true)?;
        world.shock_monster_attacker(slot);
        assert!(world.monster_speed(&world.monsters()[0], 0) < speed);
        world.set_bionic(SHOCK, false)?;
        world.work(400)?;
        assert_eq!(state(&world)?, previous);
        start.restore_snapshot(&world.snapshot()?, |_| unreachable!())?;
        assert_eq!(state(&start)?, previous);
        Ok(())
    }
}

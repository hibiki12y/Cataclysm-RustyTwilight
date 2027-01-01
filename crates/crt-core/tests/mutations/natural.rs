//! The body under the clothes: natural armor, natural attacks and the burden
//! of mutations, with numbers from BN.
use super::*;
use crt_core::{
    character::CharacterProfile, Action, AttackReport, BodySite, Combatant, DamageReport,
    DamageType, HitResult, Wave, ZombieStats,
};

/// The shipped data with the death drops of monsters, which the mission
/// data lacks.
fn full() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load_with_maps(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
            .0
    })
}

/// A game with the given abilities. The monster, if any, is added later.
struct Body {
    strength: u8,
    dexterity: u8,
    unarmed: u8,
    swimming: u8,
    wave: Option<Wave>,
}

const PLAIN: Body = Body {
    strength: 8,
    dexterity: 8,
    unarmed: 0,
    swimming: 0,
    wave: Some(Wave::CURRENT),
};
/// Dexterity 20 and unarmed 2 make every attack with a chance up to 22 certain.
const SURE: Body = Body {
    dexterity: 20,
    unarmed: 2,
    ..PLAIN
};

impl Body {
    fn world(&self, traits: &[&str], seed: u64) -> World<'static> {
        let d = full();
        let mut survivor = Survivor::new(d);
        survivor.strength = self.strength;
        survivor.dexterity = self.dexterity;
        let mut profile = CharacterProfile::valley(survivor, 0);
        for (skill, level) in [("unarmed", self.unarmed), ("swimming", self.swimming)] {
            profile.skills.insert(skill.into(), level);
        }
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["........"],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(d).unwrap(), p(0)).unwrap();
        w.set_survivor(profile.survivor(d)).unwrap();
        w.seed_combat(seed);
        if let Some(wave) = self.wave {
            w.enable_wave(wave).unwrap();
        }
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_senses(Calendar::new(0, 0, 30).unwrap()).unwrap();
        w.enable_mobility(self.swimming).unwrap();
        w.enable_training(&profile).unwrap();
        w.enable_mutations(traits).unwrap();
        w.enable_combat().unwrap();
        w
    }

    fn facing(&self, traits: &[&str], seed: u64, monster: &str) -> World<'static> {
        let mut w = self.world(traits, seed);
        w.spawn_monster(p(1), monster).unwrap();
        w
    }

    /// The first seed whose blow and one natural attack both land.
    fn landed(&self, traits: &[&str], monster: &str) -> World<'static> {
        (0..200)
            .find_map(|seed| {
                let mut w = self.facing(traits, seed, monster);
                w.apply(Step(East));
                natural(&w)
                    .iter()
                    .any(|a| a.result == HitResult::Hit)
                    .then_some(w)
            })
            .expect("a natural hit")
    }
}

fn attacks(w: &World<'_>) -> Vec<AttackReport> {
    w.combat_report().map_or(vec![], |r| r.attacks.clone())
}
fn natural(w: &World<'_>) -> Vec<AttackReport> {
    attacks(w)
        .into_iter()
        .filter(|a| a.mutation.is_some())
        .collect()
}
fn raw(rows: &[DamageReport]) -> Vec<(DamageType, u16)> {
    rows.iter().map(|r| (r.kind, r.raw)).collect()
}

fn resume(made: &dyn Fn() -> World<'static>, w: &World<'_>) -> World<'static> {
    let mut next = made();
    next.restore_snapshot(
        &serde_json::from_value(save(w)).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(save(&next), save(w));
    next
}

/// What: all 38 shipped mutations with armor and the STAB and sum rules. Why:
/// armor must reach exactly the parts and types of the data. How: each one
/// alone against its own record, then literal values of BN.
#[test]
fn every_shipped_armor_counts_once_for_its_part() {
    let armored: Vec<_> = real()
        .mutations()
        .filter(|m| !m.traits.armor.is_empty())
        .collect();
    assert_eq!(armored.len(), 38);
    for m in armored {
        let w = PLAIN.world(&[&m.id], 1);
        for site in BodySite::ALL {
            for kind in DamageType::ALL {
                let looked_up = if kind == DamageType::Stab {
                    DamageType::Cut
                } else {
                    kind
                };
                let value = m
                    .traits
                    .armor
                    .get(&site)
                    .and_then(|row| row.get(&looked_up))
                    .map_or(0., |&n| n.max(0.));
                assert_eq!(
                    w.mutation_resistance(site, kind),
                    value,
                    "{} {site:?}",
                    m.id
                );
            }
        }
    }
    let at = |ids: &[&str], site, kind| PLAIN.world(ids, 1).mutation_resistance(site, kind);
    use BodySite::{ArmL, Eyes, FootL, Head, LegL, Torso};
    use DamageType::{Acid, Bash, Cut, Heat, Stab};
    assert_eq!(at(&["SCALES"], Torso, Bash), 3.);
    assert_eq!(at(&["THINSKIN"], Torso, Cut), 0.);
    assert_eq!(at(&["THICK_SCALES", "THINSKIN"], Torso, Cut), 8.);
    assert_eq!(at(&["HOOVES"], FootL, Bash), 10.);
    assert_eq!(at(&["HOOVES"], LegL, Bash), 0.);
    assert_eq!(at(&["SHELL2"], Torso, Bash), 9.);
    assert_eq!(at(&["SHELL2"], Torso, Stab), 17.);
    assert_eq!(at(&["SHELL2"], ArmL, Stab), 0.);
    assert_eq!(at(&["BARK"], Torso, Heat), 1.);
    assert_eq!(at(&["VISCOUS"], Torso, Acid), 2.);
    assert_eq!(at(&["SEESLEEP"], Eyes, Cut), 3.);
    assert_eq!(at(&["SEESLEEP"], Head, Cut), 0.);
}

/// A blow of ten bashing damage from an unarmored attacker.
const BLOW: ZombieStats = ZombieStats {
    hp: 500,
    speed: 100,
    attack_cost: 100,
    vision_night: 8,
    melee_dice: 10,
    melee_dice_sides: 1,
};

/// The first hit on the survivor, with the world after it.
fn hit_by(body: &Body, traits: &[&str]) -> (World<'static>, DamageReport) {
    let mut w = body.world(traits, 42);
    w.spawn_zombie(p(1), BLOW).unwrap();
    for _ in 0..60 {
        w.apply(Action::Wait);
        let hit = attacks(&w)
            .iter()
            .find(|a| a.defender == Combatant::Player && a.result == HitResult::Hit)
            .map(|a| a.damage[0]);
        if let Some(row) = hit {
            return (w, row);
        }
    }
    panic!("no hit");
}

/// What: a real blow against scales and weak bones. Why: armor reduces each
/// hit once and the bones multiply what is left, then BN truncates once. How:
/// ten bashing damage, a reload, and the same blow in an earlier wave.
#[test]
fn natural_armor_and_bones_change_a_real_blow() {
    for (traits, raw, dealt) in [
        (&["SCALES"][..], 10, 7),
        (&["THICK_SCALES", "THINSKIN"], 10, 2),
        (&["THINSKIN"], 10, 10),
        (&["LIGHT_BONES"], 14, 14),
        (&["HOLLOW_BONES"], 18, 18),
        (&["LIGHT_BONES", "HOLLOW_BONES"], 25, 25),
        (&["SCALES", "LIGHT_BONES"], 14, 9),
    ] {
        let (w, row) = hit_by(&PLAIN, traits);
        assert_eq!((row.raw, row.dealt), (raw, dealt), "{traits:?}");
        assert_eq!(row.blocked, raw - dealt);
        let made = || {
            let mut w = PLAIN.world(traits, 42);
            w.spawn_zombie(p(1), BLOW).unwrap();
            w
        };
        resume(&made, &w);
    }
    let old = Body {
        wave: Wave::of_release("0.209.0"),
        ..PLAIN
    };
    for traits in [&["SCALES"][..], &["LIGHT_BONES"]] {
        let (_, row) = hit_by(&old, traits);
        assert_eq!((row.raw, row.dealt), (10, 10), "{traits:?}");
    }
}

/// What: the raw damage of all 27 shipped mutations with attacks. Why: each
/// record must strike with BN's numbers, its conditions included. How: certain
/// triggers against a zombie at strength 8.
#[test]
fn all_shipped_attacks_deal_their_damage() {
    use DamageType::{Bash, Cut, Stab};
    let expected: [(&str, &[(DamageType, u16)]); 27] = [
        ("ARM_TENTACLES", &[(Bash, 3)]),
        ("ARM_TENTACLES_4", &[(Bash, 11)]),
        ("ARM_TENTACLES_8", &[(Bash, 25)]),
        ("ANTLERS", &[(Bash, 6)]),
        ("BEAK", &[(Stab, 15)]),
        ("BEAK_PECK", &[(Stab, 60)]),
        ("FANGS", &[(Stab, 20)]),
        ("FANGS_SPIDER", &[(Stab, 22)]),
        ("HOOVES", &[(Bash, 26)]),
        ("HORNS", &[(Bash, 8)]),
        ("HORNS_CURLED", &[(Bash, 36)]),
        ("HORNS_POINTED", &[(Stab, 38)]),
        ("INCISORS", &[(Cut, 3), (Bash, 3)]),
        ("MANDIBLES", &[(Cut, 12)]),
        ("MUZZLE", &[(Cut, 4)]),
        ("MUZZLE_BEAR", &[(Cut, 5)]),
        ("MUZZLE_LONG", &[(Stab, 18)]),
        ("RABBIT_FEET", &[(Bash, 12)]),
        ("RAP_TALONS", &[(Cut, 36)]),
        ("SABER_TEETH", &[(Stab, 33)]),
        ("SHARKTEETH", &[(Stab, 25)]),
        ("TAIL_CLUB", &[(Bash, 24)]),
        ("TAIL_SNAKE_OK", &[(Bash, 8)]),
        ("TAIL_STING", &[(Stab, 24)]),
        ("TAIL_THICK", &[(Bash, 8)]),
        ("VINES2", &[(Bash, 8)]),
        ("VINES3", &[(Bash, 12)]),
    ];
    assert_eq!(
        real()
            .mutations()
            .filter(|m| !m.traits.attacks.is_empty())
            .count(),
        expected.len()
    );
    for (id, rows) in expected {
        let w = SURE.landed(&[id], "mon_zombie");
        let hits = natural(&w);
        assert_eq!(hits.len(), 1, "{id}");
        assert_eq!(raw(&hits[0].damage), rows, "{id}");
        assert_eq!(hits[0].mutation.as_ref().unwrap().id, id);
        // The natural attack is on record before the blow that brought it.
        assert!(attacks(&w)[1].mutation.is_none(), "{id}");
    }
}

/// What: skill and dexterity in the trigger, blockers and covered parts. Why:
/// BN draws first, then asks for blockers, and draws nothing for a covered
/// part. How: the share of horns that strike at unarmed 0 and 4, then fangs
/// beside a muzzle and under a mask.
#[test]
fn triggers_follow_skill_conditions_and_cover() {
    for (unarmed, low, high) in [(0, 0.34, 0.46), (4, 0.54, 0.66)] {
        let body = Body { unarmed, ..PLAIN };
        let (mut blows, mut struck) = (0, 0);
        for seed in 0..900 {
            let mut w = body.facing(&["HORNS"], seed, "mon_zombie");
            w.apply(Step(East));
            if attacks(&w).iter().any(|a| {
                a.mutation.is_none()
                    && a.attacker == Combatant::Player
                    && a.result != HitResult::Miss
                    && a.result != HitResult::Dodge
            }) {
                blows += 1;
                struck += natural(&w).len();
            }
        }
        let share = struck as f64 / f64::from(blows);
        assert!(share > low && share < high, "{unarmed}: {share}");
    }
    let w = SURE.landed(&["FANGS", "MUZZLE"], "mon_zombie");
    let made: Vec<_> = natural(&w)
        .iter()
        .map(|a| a.mutation.clone().unwrap())
        .map(|m| (m.id, m.attack))
        .collect();
    assert_eq!(made, [("FANGS".to_owned(), 1)]);
    let masked = |traits: &[&str], seed| {
        let mut w = SURE.world(traits, seed);
        w.enable_environment(Calendar::new(0, 0, 30).unwrap(), seed)
            .unwrap();
        let mask = full().item_kind("mask_hockey").unwrap();
        let id = w.give_starting_item(mask).unwrap();
        assert!(matches!(
            w.apply(Action::ToggleInstance(id)),
            Outcome::Worn(_)
        ));
        w.spawn_monster(p(1), "mon_zombie").unwrap();
        w.apply(Step(East));
        w
    };
    for seed in 0..20 {
        let (fangs, none) = (masked(&["FANGS"], seed), masked(&[], seed));
        assert!(natural(&fangs).is_empty());
        assert_eq!(
            save(&fangs)["combat"]["rolls"],
            save(&none)["combat"]["rolls"]
        );
    }
    assert!((0..20).any(|seed| !natural(&masked(&["HORNS"], seed)).is_empty()));
}

/// What: the causes that cost a tentacle. Why: a two-handed weapon or a
/// restricting item takes one of the attacks. How: four tentacles with a free
/// hand, with a shield and with a pike.
#[test]
fn a_hand_that_is_busy_costs_one_tentacle() {
    let held = |item: &str, wield: bool| {
        (0..200)
            .find_map(|seed| {
                let mut w = SURE.world(&["ARM_TENTACLES_4"], seed);
                let id = w
                    .give_starting_item(full().item_kind(item).unwrap())
                    .unwrap();
                if wield {
                    let outcome = w.apply(Action::ToggleInstance(id));
                    assert!(matches!(outcome, Outcome::Worn(_) | Outcome::Wielded(_)));
                }
                w.spawn_monster(p(1), "mon_zombie").unwrap();
                w.apply(Step(East));
                natural(&w)
                    .iter()
                    .find(|a| a.result == HitResult::Hit)
                    .map(|a| a.damage[0].raw)
            })
            .unwrap()
    };
    assert_eq!(held("shield_wooden", false), 11);
    assert_eq!(held("shield_wooden", true), 7);
    assert_eq!(held("pike", true), 7);
}

/// What: a technique of a martial art beside horns. Why: BN adds no technique
/// bonus to a natural attack. How: a blow with a boxing cross chosen keeps the
/// data damage of the horns.
#[test]
fn techniques_add_nothing_to_natural_attacks() {
    let w = (0..300)
        .find_map(|seed| {
            let mut w = SURE.world(&["HORNS_CURLED"], seed);
            w.enable_martial_arts(2, &["style_boxing"]).unwrap();
            w.set_martial_style(Some("style_boxing")).unwrap();
            let base = w.attack_damage();
            w.set_technique(Some("tec_boxing_cross")).unwrap();
            assert!(w.attack_damage() > base);
            w.spawn_monster(p(1), "mon_zombie").unwrap();
            w.apply(Step(East));
            (natural(&w).iter().any(|a| a.result == HitResult::Hit)).then_some(w)
        })
        .expect("a horn");
    let hit = natural(&w).into_iter().find(|a| a.result == HitResult::Hit);
    assert_eq!(raw(&hit.unwrap().damage), [(DamageType::Bash, 36)]);
}

/// What: a kill by horns. Why: the blow must not take health from a corpse,
/// and a second monster must stay as it is. How: a zombie with 30 health
/// against 36 damage.
#[test]
fn a_natural_kill_ends_the_blow() {
    let made = || {
        let mut w = SURE.facing(&["HORNS_CURLED"], 3, "mon_zombie");
        w.spawn_monster(p(5), "mon_zombie").unwrap();
        w
    };
    let w = (3..200)
        .find_map(|seed| {
            let mut w = made();
            w.seed_combat(seed);
            let mut state = save(&w);
            state["zones"][0]["monsters"][0]["hp"] = json!(30);
            w.restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
                .unwrap();
            (w.apply(Step(East)) == Outcome::Killed
                && natural(&w).iter().any(|a| a.result == HitResult::Hit))
            .then_some(w)
        })
        .expect("a horn kill");
    assert_eq!(natural(&w)[0].damage[0].dealt, 30);
    let blow = attacks(&w)
        .into_iter()
        .find(|a| a.mutation.is_none() && a.attacker == Combatant::Player)
        .unwrap();
    assert!(blow.damage.iter().all(|r| r.dealt == 0));
    assert_eq!(w.damage_dealt(), 30);
    assert_eq!(w.monsters().len(), 1);
}

/// What: retaliation, time and practice for natural hits. Why: each natural
/// hit can shock, costs no extra time and teaches unarmed once. How: horns
/// against an electric zombie, and the clock beside a survivor without them.
#[test]
fn each_natural_hit_can_shock_and_takes_no_time() {
    let w = SURE.landed(&["HORNS_CURLED"], "mon_zombie_electric");
    let shocks = attacks(&w).iter().filter(|a| a.retaliation).count();
    // Two arms for the horns and two for the blow.
    assert_eq!(shocks, 4);
    for seed in 0..10 {
        let mut horned = SURE.facing(&["HORNS_CURLED"], seed, "mon_zombie");
        let mut plain = SURE.facing(&[], seed, "mon_zombie");
        horned.apply(Step(East));
        plain.apply(Step(East));
        assert_eq!(
            save(&horned)["elapsed_moves"],
            save(&plain)["elapsed_moves"]
        );
    }
    // A pipe keeps the blow itself away from the unarmed skill.
    let taught = (0..50).any(|seed| {
        let mut w = PLAIN.world(&["HORNS_CURLED"], seed);
        let pipe = w
            .give_starting_item(full().item_kind("pipe").unwrap())
            .unwrap();
        w.apply(Action::ToggleInstance(pipe));
        w.spawn_monster(p(1), "mon_zombie").unwrap();
        let unarmed = |w: &World<'_>| {
            let training = save(w)["training"].clone();
            (
                training["skills"]["unarmed"].clone(),
                training["practice"]["unarmed"].clone(),
            )
        };
        let before = unarmed(&w);
        w.apply(Step(East));
        let landed = natural(&w).iter().any(|a| a.result == HitResult::Hit);
        assert!(landed || unarmed(&w) == before);
        landed && unarmed(&w) != before
    });
    assert!(taught);
}

/// The sheet previews the minimum for empty hands without rolling combat
/// damage. Compare a skilled survivor's claws and slime while a
/// weapon, a shield or gloves leave two, one or no hands unrestricted.
#[test]
fn empty_hand_rating_uses_only_unrestricted_hands() {
    let claws = SURE.world(&["CLAWS_RAT", "SLIME_HANDS"], 42);
    // Unarmed 2, plus 6 cut, 1 skill bonus and at least 5 slime damage per hand.
    assert_eq!(claws.empty_hand_base_damage(), 26);
    for (item, hands) in [("pipe", 2), ("shield_wooden", 1), ("gloves_leather", 0)] {
        let mut w = SURE.world(&["SLIME_HANDS"], 42);
        let id = w
            .give_starting_item(full().item_kind(item).unwrap())
            .unwrap();
        assert!(matches!(
            w.apply(Action::ToggleInstance(id)),
            Outcome::Worn(_) | Outcome::Wielded(_)
        ));
        let old = save(&w);
        assert_eq!(w.empty_hand_base_damage(), 2 + hands * 5, "{item}");
        assert_eq!(save(&w), old);
    }
}

/// A mod can give a random bash bonus or require activating a mutation.
/// With an inactive second mutation, both hands use only the first minimum.
#[test]
fn empty_hand_rating_skips_inactive_attacks() {
    let data = Catalog::from_json(
        &json!([
            {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":"."},
            {"type":"mutation","id":"palm","rand_bash_bonus":{"min":3,"max":9}},
            {"type":"mutation","id":"claw","cut_dmg_bonus":8,"flags":["NEED_ACTIVE_TO_MELEE"]}
        ])
        .to_string(),
    )
    .unwrap();
    let mut w = bare(&data, false);
    w.enable_mutations(&["palm", "claw"]).unwrap();
    assert_eq!(w.empty_hand_base_damage(), 6);
}

/// Reading the sheet after a dodge must respect spent attempts without
/// resetting combat or its random draws. Reload the same survivor before
/// and after the turn boundary with one attempt spent.
#[test]
fn effective_dodge_reads_only_the_current_turn() {
    let mut w = SURE.world(&[], 42);
    w.apply(Action::Wait);
    assert_eq!(w.elapsed_moves(), 100);
    for (turn, expected) in [(0, 5.), (1, 3.)] {
        let mut saved = save(&w);
        saved["combat"]["dodge_turn"] = json!(turn);
        saved["combat"]["dodges"] = json!(1);
        let mut resumed = SURE.world(&[], 42);
        resumed
            .restore_snapshot(
                &serde_json::from_value(saved.clone()).unwrap(),
                |_| unreachable!(),
            )
            .unwrap();
        assert_eq!(resumed.effective_dodge(), expected);
        assert_eq!(save(&resumed), saved);
    }
}

/// What: the burden of the legs and torso on dodge, and athletics. Why: BN
/// takes clothing and mutation burden from dodge and the athletics skill from
/// every burden. How: the dodge roll against a blow at dexterity 12.
#[test]
fn burden_lowers_dodge() {
    let dodge = |body: &Body, traits: &[&str], jacket: bool| {
        let mut w = body.world(traits, 42);
        if jacket {
            let kind = full().item_kind("jacket_leather").unwrap();
            let id = w.give_starting_item(kind).unwrap();
            w.apply(Action::ToggleInstance(id));
        }
        w.spawn_zombie(p(1), BLOW).unwrap();
        let shown = w.effective_dodge();
        w.apply(Action::Wait);
        for _ in 0..5 {
            if let Some(a) = attacks(&w).iter().find(|a| a.defender == Combatant::Player) {
                assert_eq!(a.dodge_roll, (shown * 5.) as i32);
                return a.dodge_roll;
            }
            w.apply(Action::Wait);
        }
        panic!("no attack");
    };
    let nimble = Body {
        dexterity: 12,
        ..PLAIN
    };
    let swimmer = Body {
        swimming: 5,
        ..nimble
    };
    let old = Body {
        wave: Wave::of_release("0.209.0"),
        ..nimble
    };
    assert_eq!(dodge(&nimble, &[], false), 15);
    // CHITIN3 takes a point of dexterity. Legs and torso 10: 2.67 - 20/20 - 10/10.
    assert_eq!(dodge(&nimble, &["CHITIN3"], false), 3);
    assert_eq!(dodge(&swimmer, &["CHITIN3"], false), 8);
    // A leather jacket alone burdens the torso by 15.
    assert_eq!(dodge(&nimble, &[], true), 7);
    assert_eq!(dodge(&swimmer, &[], true), 10);
    assert_eq!(dodge(&old, &[], true), 15);
    assert_eq!(dodge(&old, &["CHITIN3"], false), 15);
}

/// What: the 19 unconditional and 9 covered burdens on all twelve parts. Why:
/// dodge, attacks and shooting read these sums. How: each mutation bare
/// against its record, then covered parts under clothes that fit or not.
#[test]
fn all_shipped_burdens_reach_their_part() {
    let burdened: Vec<_> = real()
        .mutations()
        .filter(|m| !m.traits.encumbrance_always.is_empty())
        .chain(
            real()
                .mutations()
                .filter(|m| !m.traits.encumbrance_covered.is_empty()),
        )
        .collect();
    assert_eq!(burdened.len(), 28);
    for m in burdened {
        let w = PLAIN.world(&[&m.id], 1);
        for site in BodySite::ALL {
            let n = m.traits.encumbrance_always.get(&site).map_or(0, |&n| n);
            assert_eq!(w.site_encumbrance(site), n as u32, "{} {site:?}", m.id);
        }
    }
    let worn = |body: &Body, traits: &[&str], item: &str| {
        let mut w = body.world(traits, 1);
        let id = w
            .give_starting_item(full().item_kind(item).unwrap())
            .unwrap();
        w.apply(Action::ToggleInstance(id));
        w
    };
    use BodySite::{FootL, HandL, HandR, Head, LegL, Torso};
    let gloves = worn(&PLAIN, &["WEBBED"], "gloves_leather");
    assert_eq!(PLAIN.world(&["WEBBED"], 1).site_encumbrance(HandL), 0);
    assert_eq!(gloves.site_encumbrance(HandL), 60);
    assert_eq!(gloves.hand_encumbrance(crt_core::Side::Right), 60);
    let swimmer = Body {
        swimming: 5,
        ..PLAIN
    };
    assert_eq!(
        worn(&swimmer, &["WEBBED"], "gloves_leather").site_encumbrance(HandR),
        55
    );
    let suit = worn(&PLAIN, &[], "suit");
    for (site, n) in [(Torso, 15), (LegL, 15), (Head, 0), (HandL, 0), (FootL, 0)] {
        assert_eq!(suit.site_encumbrance(site), n, "{site:?}");
    }
    let spell_arm = worn(&PLAIN, &["ARACHNID_ARMS"], "jacket_leather");
    assert_eq!(spell_arm.arm_encumbrance(crt_core::Side::Left), 55);
    assert_eq!(spell_arm.clothing_encumbrance(crt_core::BodyPart::ArmR), 55);
    let slow = PLAIN.world(&["ARM_TENTACLES"], 1);
    assert_eq!(slow.attack_cost(), PLAIN.world(&[], 1).attack_cost() + 30);
}

/// What: athletics that is learned during play. Why: BN reads the present
/// skill on every calculation. How: practice swimming, then reload.
#[test]
fn athletics_counts_at_once_and_after_a_reload() {
    let made = || PLAIN.world(&["CHITIN3"], 1);
    let mut w = made();
    assert_eq!(w.site_encumbrance(BodySite::Torso), 10);
    w.practice("swimming", 100_000, 10);
    let level = u32::from(w.skill("swimming"));
    assert!(level > 0);
    assert_eq!(w.site_encumbrance(BodySite::Torso), 10 - level.min(10));
    let next = resume(&made, &w);
    assert_eq!(next.site_encumbrance(BodySite::Torso), 10 - level.min(10));
}

/// What: the stored natural attack and its checks. Why: a save in the middle
/// of a fight must continue the same way and reject records that the rules
/// cannot make. How: reload, play on in both, then forge single fields.
#[test]
fn a_natural_strike_survives_a_reload() {
    let made = || SURE.facing(&["HORNS_CURLED"], 7, "mon_zombie_brute");
    let mut w = made();
    while natural(&w).is_empty() {
        w.apply(Step(East));
    }
    let mut next = resume(&made, &w);
    for _ in 0..3 {
        w.apply(Step(East));
        next.apply(Step(East));
    }
    assert_eq!(save(&w), save(&next));
    let good = save(&SURE.landed(&["HORNS_CURLED"], "mon_zombie"));
    let target = || SURE.facing(&["HORNS_CURLED"], 0, "mon_zombie");
    target()
        .restore_snapshot(
            &serde_json::from_value(good.clone()).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    let row = "/combat/report/attacks/0";
    for (field, value) in [
        ("mutation", json!({"id":"unknown","attack":0})),
        ("mutation", json!({"id":"HORNS_CURLED","attack":9})),
        ("result", json!("critical")),
        ("result", json!("miss")),
        ("attack_roll", json!(-99)),
        ("technique", json!("tec_boxing_cross")),
        ("retaliation", json!(true)),
        ("part", json!("torso")),
        ("attacker", json!({"monster":"mon_zombie"})),
        ("defender", json!("player")),
    ] {
        let mut bad = good.clone();
        bad.pointer_mut(row).unwrap()[field] = value;
        let refused = serde_json::from_value(bad)
            .map_err(anyhow::Error::from)
            .and_then(|s| target().restore_snapshot(&s, |_| unreachable!()));
        assert!(refused.is_err(), "{field}");
    }
    let mut twice = good.clone();
    let damage = twice.pointer_mut(row).unwrap()["damage"]
        .as_array_mut()
        .unwrap();
    damage.push(damage[0].clone());
    assert!(target()
        .restore_snapshot(&serde_json::from_value(twice).unwrap(), |_| unreachable!())
        .is_err());
}

/// What: the fingerprint of the new data. Why: changed armor or attacks would
/// change a running game, and older games must keep their bytes. How: forge
/// and remove the number, and look at an earlier campaign.
#[test]
fn body_numbers_guard_the_data() {
    let made = || PLAIN.world(&["SCALES"], 1);
    let state = save(&made());
    assert!(state["mutations"]["body"].is_u64());
    for body in [json!(1), Value::Null] {
        let mut bad = state.clone();
        bad["mutations"]["body"] = body;
        assert!(made()
            .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
            .is_err());
    }
    let old = Body {
        wave: Wave::of_release("0.209.0"),
        ..PLAIN
    };
    let mut w = old.facing(&["SCALES", "HORNS_CURLED"], 5, "mon_zombie");
    w.apply(Step(East));
    assert!(save(&w)["mutations"].get("body").is_none());
    assert!(natural(&w).is_empty());
    let mut bad = save(&w);
    bad["mutations"]["body"] = state["mutations"]["body"].clone();
    assert!(old
        .world(&["SCALES", "HORNS_CURLED"], 5)
        .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
        .is_err());
}

/// What: the burden of torso and hands on a throw. Why: shooting and throwing
/// read the same sums as dodge. How: the same chitin with and without the
/// athletics that takes its burden away.
#[test]
fn burden_slows_a_throw() {
    let cost = |swimming| {
        let body = Body { swimming, ..PLAIN };
        let mut w = body.world(&["CHITIN3"], 1);
        w.enable_ranged().unwrap();
        let rock = w
            .give_starting_item(full().item_kind("rock").unwrap())
            .unwrap();
        w.throw_preview(rock, p(4)).unwrap().move_cost
    };
    // Torso 10 and half of the two hands at 10.
    assert_eq!(cost(0) - cost(10), 20);
}

/// What: the burden of the arms on the spread of a shot. Why: BN adds a fifth
/// of both arms to the dispersion and athletics lowers the burden. How: CHITIN3
/// gives each arm 10, which swimming 10 removes. The skills of shooting stay
/// the same, so the spread differs by 20 / 5, and the preview shows its
/// maximum, which is twice the sum.
#[test]
fn burden_widens_a_shot() {
    let spread = |swimming| {
        let body = Body { swimming, ..PLAIN };
        let mut w = body.world(&["CHITIN3"], 1);
        w.enable_ranged().unwrap();
        let mut take = |name: &str| {
            let id = w.place_single_by_id(p(1), name).unwrap();
            w.apply(Action::Pickup(id));
            id
        };
        let gun = take("shotgun_s");
        take("shot_00");
        w.apply(Action::ToggleInstance(gun));
        w.apply(Action::Reload);
        w.shot_preview(p(4)).unwrap().dispersion
    };
    assert_eq!(spread(0) - spread(10), 8);
}

/// What: horns against a hostile resident. Why: BN attacks people with them
/// too, and the record must load again. How: strike a bandit beside the
/// survivor until a horn is on record.
#[test]
fn horns_strike_a_hostile_resident_too() {
    let people = full().community_catalog().unwrap();
    let made = || {
        let mut w = SURE.world(&["HORNS_CURLED"], 3);
        w.enable_community(people).unwrap();
        w
    };
    let mut w = made();
    w.spawn_npc("bandit", p(1)).unwrap();
    w.apply(Step(East));
    let horns = natural(&w);
    assert_eq!(horns.len(), 1);
    assert_eq!(raw(&horns[0].damage), [(DamageType::Bash, 36)]);
    assert!(matches!(horns[0].defender, Combatant::Resident(_)));
    let mut next = made();
    next.restore_snapshot(&serde_json::from_value(save(&w)).unwrap(), |_| {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["........"],"fill_ter":"t_floor"})).unwrap();
        World::new(spec.build(full()).unwrap(), p(0))
    })
    .unwrap();
    assert_eq!(save(&next), save(&w));
}

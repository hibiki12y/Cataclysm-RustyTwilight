//! The amounts of BN and the places in a fight that hand them out.
use super::*;
use crate::{
    catalog::checkout::{checkout, data},
    character::{CharacterProfile, Predator, Training},
    world::rules::Wave,
    BodyPart, Calendar, Combatant, HitResult, MapSpec, Outcome, Point, Survivor,
};
use serde_json::json;

const AT: Point = Point { x: 2, y: 1 };
const FOE: Point = Point { x: 3, y: 1 };
const OLD: &str = "0.209.0";

struct Setup {
    weapon: Option<&'static str>,
    monster: &'static str,
    traits: &'static [&'static str],
    skills: &'static [(&'static str, u8)],
    dexterity: u8,
    wave: Wave,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            weapon: None,
            monster: "mon_zombie",
            traits: &[],
            skills: &[],
            dexterity: 8,
            wave: Wave::CURRENT,
        }
    }
}

fn world(setup: Setup) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(
        json!({"rows":[".......",".......","......."],"fill_ter":"t_floor"}),
    )
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), AT).unwrap();
    w.enable_wave(setup.wave).unwrap();
    let survivor = Survivor {
        melee: 0,
        dexterity: setup.dexterity,
        ..Survivor::new(data())
    };
    w.set_survivor(survivor).unwrap();
    w.enable_injuries().unwrap();
    w.seed_combat(1);
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_weapon_attacks().unwrap();
    if !setup.traits.is_empty() {
        w.enable_mutations(setup.traits).unwrap();
    }
    if let Some(name) = setup.weapon {
        let kind = data().item_kind(name).unwrap();
        let id = w.give_starting_item(kind).unwrap();
        w.wield_starting_item(id).unwrap();
    }
    w.spawn_monster(FOE, setup.monster).unwrap();
    let mut profile = CharacterProfile::valley(survivor, 0);
    for &(skill, level) in setup.skills {
        profile.skills.insert(skill.into(), level);
    }
    w.enable_training(&profile).unwrap();
    w
}

fn learned(w: &World<'_>, skill: &str) -> u32 {
    w.training()
        .unwrap()
        .practice
        .get(skill)
        .copied()
        .unwrap_or(0)
}

/// Blow of the survivor with the given seed, and what came of it.
fn swing(base: &World<'static>, seed: u64) -> (World<'static>, HitResult) {
    let mut w = base.clone();
    w.seed_combat(seed);
    let mut cost = 0;
    assert_ne!(w.combat_strike(0, &mut cost, false), Outcome::Blocked);
    let result = w.combat_report().unwrap().attacks[0].result;
    (w, result)
}

fn swing_that(base: &World<'static>, landed: bool) -> World<'static> {
    (0..500)
        .map(|seed| swing(base, seed))
        .find(|(_, r)| matches!(r, HitResult::Hit | HitResult::Critical) == landed)
        .expect("both results occur")
        .0
}

/// Bile that is traced asks for the size of a rider, so it needs mount rules.
fn mounts(base: &mut World<'static>) {
    let calendar = Calendar::new(0, 12, 14).unwrap();
    base.enable_environment(calendar, 1).unwrap();
    base.enable_thermoregulation().unwrap();
    base.enable_hazard_fields().unwrap();
    base.enable_web_fields().unwrap();
    base.enable_mobility(0).unwrap();
    base.enable_animal_mounts(175).unwrap();
}

/// Attack of the monster with the given seed.
fn attacked(
    base: &World<'static>,
    seed: u64,
    special: Option<SpecialAttack>,
) -> (World<'static>, i32, i32, HitResult) {
    let mut w = base.clone();
    w.seed_combat(seed);
    w.monster_strike(0, 0, special);
    let (attack, dodge, result) = {
        let hit = &w.combat_report().unwrap().attacks[0];
        (hit.attack_roll, hit.dodge_roll, hit.result)
    };
    (w, attack, dodge, result)
}

fn seed_where(
    base: &World<'static>,
    special: Option<SpecialAttack>,
    wanted: impl Fn(i32, i32) -> bool,
) -> World<'static> {
    (0..3000)
        .map(|seed| attacked(base, seed, special))
        .find(|(_, a, d, _)| wanted(*a, *d))
        .expect("the wanted roll occurs")
        .0
}

/// Checks the raw amounts of melee_train for every roll, from the item values
/// of the shipped weapons, so the shares follow BN's ceil.
#[test]
fn awards_split_the_weapon_damage_as_bn() {
    let of = |name: &str, attack: Option<&str>| {
        let def = data().item_definition(name).unwrap();
        Lesson::of(Some(def), attack.map(|a| &def.melee_attacks[a]))
    };
    let row = |lesson: Lesson, landed, roll| {
        lesson
            .awards(landed, |_, _| roll)
            .into_iter()
            .collect::<Vec<_>>()
    };
    let amounts = |lesson: Lesson, landed, skill: &str| {
        let (lo, hi) = bounds(landed);
        (lo..=hi)
            .map(|r| {
                row(lesson, landed, r)
                    .into_iter()
                    .find(|a| a.0 == skill)
                    .map_or(0, |a| a.1)
            })
            .collect::<Vec<_>>()
    };
    let bat = of("bat", None);
    assert_eq!(amounts(bat, false, "bashing"), [2, 3, 4, 5]);
    assert_eq!(amounts(bat, true, "bashing"), [5, 6, 7, 8, 9, 10]);
    assert_eq!(amounts(bat, false, "melee"), [1, 2, 2, 3]);
    assert_eq!(amounts(bat, true, "melee"), [3, 3, 4, 4, 5, 5]);
    let knife = of("knife_combat", None);
    assert_eq!(amounts(knife, true, "stabbing"), [5, 6, 7, 8, 9, 9]);
    assert_eq!(amounts(knife, true, "bashing"), [1; 6]);
    assert_eq!(amounts(knife, false, "cutting"), [0; 4]);
    let katana = of("katana", None);
    assert_eq!(amounts(katana, true, "cutting"), [5, 6, 7, 7, 8, 9]);
    assert_eq!(amounts(katana, true, "bashing"), [1, 1, 1, 2, 2, 2]);
    let halberd = of("halberd", None);
    assert_eq!(amounts(halberd, false, "cutting"), [2, 3, 3, 4]);
    assert_eq!(amounts(halberd, true, "bashing"), [2, 2, 2, 3, 3, 3]);
    let sweep = of("zweihander", Some("CUT"));
    assert_eq!(amounts(sweep, true, "cutting"), [4, 5, 5, 6, 7, 7]);
    let thrust = of("zweihander", Some("THRUST_REACH"));
    assert_eq!(amounts(thrust, true, "stabbing"), [4, 4, 5, 6, 6, 7]);
    assert_eq!(amounts(thrust, false, "bashing"), [1, 2, 2, 2]);
    // Each number is its own draw, in the order melee, cut, stab, bash.
    let mut rolls = [5, 6, 7, 10].into_iter();
    assert_eq!(
        knife.awards(true, |_, _| rolls.next().unwrap()),
        [
            ("melee", 3),
            ("cutting", 0),
            ("stabbing", 7),
            ("bashing", 1)
        ]
    );
}

/// Fists and UNARMED_WEAPON items teach melee and unarmed alone, whatever
/// damage they deal. Only the physical kinds count in the shares.
#[test]
fn unarmed_lessons_and_physical_shares() {
    let knuckles = data().item_definition("knuckle_steel").unwrap();
    for lesson in [Lesson::of(None, None), Lesson::of(Some(knuckles), None)] {
        let mut rolls = [5, 9].into_iter();
        assert_eq!(
            lesson.awards(true, |_, _| rolls.next().unwrap()),
            [("melee", 3), ("unarmed", 9)]
        );
    }
    let mixed = Lesson::Weapon {
        cut: 0,
        stab: 4,
        bash: 1,
    };
    assert_eq!(
        mixed.awards(true, |_, _| 10),
        [
            ("melee", 5),
            ("cutting", 0),
            ("stabbing", 8),
            ("bashing", 2)
        ]
    );
}

/// Every class of special attack, the amounts of its two lessons and BN's
/// use of the plain species skill for its own dodge checks.
#[test]
fn contacts_price_the_dodge_and_the_hit() {
    use SpecialAttack::*;
    let pair = |l: Option<DodgeLesson>| l.map(|l| (l.amount, l.cap));
    for special in [None, Some(Bite), Some(Smash), Some(Slam)] {
        let c = Contact::of(special, false);
        assert_eq!(pair(c.dodged(4, 4.0)), Some((8, 4)), "{special:?}");
        assert_eq!(pair(c.struck(4.0)), Some((4, 4)), "{special:?}");
    }
    for special in [Grab, GrabDrag, RangedPull] {
        let c = Contact::of(Some(special), false);
        assert_eq!(pair(c.dodged(4, 4.0)), Some((16, 8)));
        assert_eq!(c.struck(4.0), None);
    }
    let mech = Contact::of(Some(Smash), true);
    assert_eq!(
        (pair(mech.dodged(4, 4.0)), mech.struck(4.0)),
        (Some((16, 8)), None)
    );
    // A pit bull at training level 1 has melee 5.0 from a species value of 4.
    let lunge = Contact::of(Some(Lunge), false);
    assert_eq!(pair(lunge.dodged(4, 5.0)), Some((16, 8)));
    assert_eq!(pair(lunge.struck(5.0)), Some((5, 5)));
    assert_eq!(pair(Contact::of(None, false).dodged(4, 5.0)), Some((10, 5)));
    let barf = data()
        .monster_definition("mon_zombie_soldier_acid_3")
        .unwrap()
        .combat
        .melee_skill;
    assert_eq!(
        pair(Contact::of(Some(AcidBarf), false).dodged(barf, 0.0)),
        Some((52, 26))
    );
    let bile = Contact::of(Some(Boomer), false);
    assert_eq!(
        (pair(bile.dodged(0, 0.0)), bile.struck(9.0)),
        (Some((10, 5)), None)
    );
    for special in [Tazer, Acid, AcidAccurate, SpitSap] {
        let c = Contact::of(Some(special), false);
        assert_eq!((c.dodged(4, 4.0), c.struck(4.0)), (None, None));
    }
}

fn trainee(traits: &[&str], known: &[(&str, u8)], focus: u16, seed: u64) -> Training {
    let mut profile = CharacterProfile::valley(Survivor::new(data()), 0);
    profile.skills = known.iter().map(|&(s, l)| (s.to_owned(), l)).collect();
    profile.traits = traits.iter().map(|&t| t.to_owned()).collect();
    let mut t = Training::new(&profile, seed);
    t.focus = focus;
    t
}

/// The PRED flags multiply combat skills only, PRED4 spares the fraction of
/// focus loss, and SAVANT gives an unknown skill its turn in the choice.
#[test]
fn predator_and_savant_change_the_lesson() {
    let flags = |two, three, four| Some(Predator { two, three, four });
    let mut t = trainee(&[], &[], 100, 5);
    assert_eq!(t.gain_as("bashing", 10, 10, flags(false, true, false)), 20);
    let mut t = trainee(&[], &[], 100, 5);
    assert_eq!(t.gain_as("bashing", 10, 10, flags(false, false, true)), 30);
    let mut t = trainee(&[], &[], 100, 5);
    assert_eq!(t.gain_as("bashing", 10, 10, flags(false, true, true)), 60);
    let mut t = trainee(&[], &[], 100, 5);
    assert_eq!(t.gain_as("dodge", 10, 10, flags(true, true, true)), 10);
    let doubled = (0..3000)
        .filter(|&seed| {
            trainee(&[], &[], 100, seed).gain_as("bashing", 10, 10, flags(true, false, false)) == 20
        })
        .count();
    assert!((900..1100).contains(&doubled), "{doubled}");
    for seed in 0..100 {
        let mut t = trainee(&[], &[], 150, seed);
        t.gain_as("bashing", 10, 10, flags(false, false, true));
        assert_eq!(t.focus, 149);
    }
    let drains = (0..100)
        .map(|seed| {
            let mut t = trainee(&[], &[], 150, seed);
            t.gain_as("dodge", 10, 10, flags(false, false, true));
            150 - t.focus
        })
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(drains.into_iter().collect::<Vec<_>>(), [1, 2]);
    let savant = |skill, predator| {
        trainee(&["SAVANT"], &[("melee", 0)], 100, 1).gain_as(skill, 1, 10, predator)
    };
    assert_eq!(savant("bashing", None), 0);
    assert_eq!(savant("bashing", Some(Predator::default())), 1);
    assert_eq!(savant("unarmed", Some(Predator::default())), 0);
}

/// A real blow teaches: the combat knife gives stabbing and bashing, a bat
/// bashing, fists unarmed, and the old flat melee award is gone. A miss gives
/// the smaller numbers, and an old wave gives nothing but no new skill.
#[test]
fn a_blow_teaches_the_skills_of_its_weapon() {
    for (weapon, rose, absent) in [
        (Some("knife_combat"), "stabbing", "cutting"),
        (Some("bat"), "bashing", "unarmed"),
        (None, "unarmed", "bashing"),
        (Some("knuckle_steel"), "unarmed", "bashing"),
    ] {
        let base = world(Setup {
            weapon,
            ..Setup::default()
        });
        let hit = swing_that(&base, true);
        assert!((3..=5).contains(&learned(&hit, "melee")), "{weapon:?}");
        assert!(learned(&hit, rose) > 0, "{weapon:?}");
        assert_eq!(learned(&hit, absent), 0, "{weapon:?}");
        let miss = swing_that(&base, false);
        assert!((1..=3).contains(&learned(&miss, "melee")), "{weapon:?}");
        assert!((1..=5).contains(&learned(&miss, rose)), "{weapon:?}");
    }
    let old = world(Setup {
        weapon: Some("bat"),
        wave: Wave::of_release(OLD).unwrap(),
        ..Setup::default()
    });
    let hit = swing_that(&old, true);
    assert_eq!(learned(&hit, "melee"), 0);
    assert_eq!(learned(&hit, "bashing"), 0);
}

/// Critical hits, the killing blow and a blow that armor stops all train like
/// an ordinary hit. Only the level cap ends a weapon lesson.
#[test]
fn critical_kill_armor_and_level_caps() {
    let bat = |monster, skills| {
        world(Setup {
            weapon: Some("bat"),
            monster,
            skills,
            ..Setup::default()
        })
    };
    let base = bat("mon_zombie", &[]);
    let (crit, _) = (0..3000)
        .map(|seed| swing(&base, seed))
        .find(|(_, r)| *r == HitResult::Critical)
        .unwrap();
    assert!((3..=5).contains(&learned(&crit, "melee")));
    let mut dying = base.clone();
    dying.zombies[0].hp = 1;
    let killed = swing_that(&dying, true);
    assert!(killed.zombies.is_empty() || killed.zombies[0].hp == 0);
    assert!((3..=5).contains(&learned(&killed, "melee")));
    let armored = swing_that(&bat("mon_tankbot", &[]), true);
    let report = armored.combat_report().unwrap().attacks[0].clone();
    assert!(report.damage.iter().all(|d| d.dealt == 0), "{report:?}");
    assert!(learned(&armored, "bashing") >= 4);
    // A miss teaches up to level 5, a hit up to level 10.
    assert!(
        learned(
            &swing_that(&bat("mon_zombie", &[("bashing", 5)]), false),
            "bashing"
        ) > 0
    );
    assert_eq!(
        learned(
            &swing_that(&bat("mon_zombie", &[("bashing", 6)]), false),
            "bashing"
        ),
        0
    );
    assert!(
        learned(
            &swing_that(&bat("mon_zombie", &[("bashing", 9)]), true),
            "bashing"
        ) > 0
    );
    assert_eq!(
        learned(
            &swing_that(&bat("mon_zombie", &[("bashing", 10)]), true),
            "bashing"
        ),
        0
    );
}

/// A forced-unarmed kick with a sword in the hand trains unarmed when it
/// lands and cutting when it misses, because the miss swings the sword.
#[test]
fn a_kick_with_a_sword_trains_unarmed() {
    let kick = data()
        .techniques()
        .find(|t| t.id == "tec_taekwondo_roundhouse")
        .unwrap();
    assert!(kick.force_unarmed);
    let mut base = world(Setup {
        weapon: Some("katana"),
        ..Setup::default()
    });
    base.enable_martial_arts(5, &["style_taekwondo"])
        .unwrap_or(());
    base.enable_martial_techniques().unwrap_or(());
    base.enable_martial_selection().unwrap_or(());
    base.enable_equipment_blocks().unwrap_or(());
    base.enable_martial_conditions().unwrap_or(());
    assert!(base.martial_conditions_enabled());
    let used = |seed| {
        let mut w = base.clone();
        w.seed_combat(seed);
        w.strike_with_technique(0, Some(kick), 0, None, false, None);
        let result = w.combat_report().unwrap().attacks[0].result;
        (w, matches!(result, HitResult::Hit | HitResult::Critical))
    };
    let (hit, _) = (0..500).map(used).find(|x| x.1).unwrap();
    assert!(learned(&hit, "unarmed") > 0);
    assert_eq!(learned(&hit, "cutting"), 0);
    let (miss, _) = (0..500).map(used).find(|x| !x.1).unwrap();
    assert_eq!(learned(&miss, "unarmed"), 0);
    assert!(learned(&miss, "cutting") > 0);
}

/// A dodged zombie blow gives dodge 8 with cap 4, a hit 4, and a tie both.
#[test]
fn an_attack_on_the_survivor_teaches_dodge() {
    let base = world(Setup::default());
    let dodged = seed_where(&base, None, |a, d| a < d);
    assert_eq!(learned(&dodged, "dodge"), 8);
    let struck = seed_where(&base, None, |a, d| a > d);
    assert_eq!(learned(&struck, "dodge"), 4);
    let tie = seed_where(&base, None, |a, d| a == d);
    let both = learned(&tie, "dodge");
    assert!((11..=12).contains(&both), "{both}");
    let capped = world(Setup {
        skills: &[("dodge", 5)],
        ..Setup::default()
    });
    let none = seed_where(&capped, None, |a, d| a < d);
    assert_eq!(learned(&none, "dodge"), 0);
}

/// BN cuts the finished spread, so attack 12 against dodge 11.25 dodges and
/// hits. Dexterity 9 with no dodge skill gives that avoidance. A comparison of
/// the rounded values (12 against 11) would give the hit alone, which is 4.
#[test]
fn a_fraction_of_dodge_gives_both_lessons() {
    let base = world(Setup {
        dexterity: 9,
        ..Setup::default()
    });
    let w = seed_where(&base, None, |a, d| d == 11 && a == 12);
    assert!(learned(&w, "dodge") >= 11);
}

/// Specials with their own dodge check give one of the two lessons. A grab
/// that holds is followed by an ordinary blow with its own lesson.
#[test]
fn special_attacks_follow_their_own_checks() {
    use SpecialAttack::*;
    let base = world(Setup::default());
    for special in [Lunge, AcidBarf, Grab, GrabDrag] {
        let miss = seed_where(&base, Some(special), |a, d| a < d);
        assert_eq!(learned(&miss, "dodge"), 16, "{special:?}");
    }
    for special in [Lunge, AcidBarf] {
        let tie = seed_where(&base, Some(special), |a, d| a == d);
        assert_eq!(learned(&tie, "dodge"), 4, "{special:?}");
    }
    let held = seed_where(&base, Some(Grab), |a, d| a > d);
    assert_eq!(learned(&held, "dodge"), 0);
    let report = &held.combat_report().unwrap().attacks[0];
    assert!(report.damage.iter().all(|d| d.dealt == 0));
    for seed in 0..200 {
        let (w, ..) = attacked(&base, seed, Some(Boomer));
        assert_eq!(learned(&w, "dodge"), 10);
    }
    let mut w = held.clone();
    let slot = w.zombies[0].spawn_index;
    w.blow_after_grab(slot, 0);
    assert_eq!(w.combat_report().unwrap().attacks.len(), 2);
    assert!(learned(&w, "dodge") > 0);
    let mut weak = held;
    weak.zombies[0].stats.melee_dice = 0;
    weak.blow_after_grab(slot, 0);
    assert_eq!(weak.combat_report().unwrap().attacks.len(), 1);
}

/// use_special takes hold and strikes: the paid GRAB leaves two reports and
/// an old wave one.
#[test]
fn a_grab_action_strikes_after_the_hold() {
    let act = |wave| {
        let base = world(Setup {
            monster: "mon_zombie_nemesis",
            wave,
            ..Setup::default()
        });
        (0..500)
            .map(|seed| {
                let mut w = base.clone();
                w.seed_combat(seed);
                w.use_special(0, SpecialAttack::Grab, 0);
                w
            })
            .find(|w| w.grabbed())
            .unwrap()
    };
    assert_eq!(act(Wave::CURRENT).combat_report().unwrap().attacks.len(), 2);
    let old = act(Wave::of_release(OLD).unwrap());
    assert_eq!(old.combat_report().unwrap().attacks.len(), 1);
    assert_eq!(learned(&old, "dodge"), 0);
}

/// GRAB_DRAG takes hold and strikes once. While it still holds, BN takes no
/// new hold, so only the drag attack itself is logged.
#[test]
fn a_held_survivor_gets_no_second_blow() {
    let base = world(Setup {
        monster: "mon_zombie_grappler",
        ..Setup::default()
    });
    let mut w = (0..500)
        .map(|seed| {
            let mut w = base.clone();
            w.seed_combat(seed);
            w.use_special(0, SpecialAttack::GrabDrag, 0);
            w
        })
        .find(|w| w.grabbed() && w.hp > 0)
        .unwrap();
    assert_eq!(w.combat_report().unwrap().attacks.len(), 2);
    w.clear_action_feedback();
    let lesson = learned(&w, "dodge");
    let dodges = w.combat_state().dodges;
    for seed in 0..200 {
        let mut again = w.clone();
        again.seed_combat(seed);
        let dodges = again.combat_state().dodges.min(dodges);
        again.use_special(0, SpecialAttack::GrabDrag, 1);
        assert_eq!(learned(&again, "dodge"), lesson, "{seed}");
        assert_eq!(again.combat_state().dodges, dodges, "{seed}");
        let attacks = &again.combat_report().unwrap().attacks;
        assert_eq!(attacks.len(), 1);
        assert_eq!(attacks[0].result, HitResult::Hit);
    }
}

/// GRAB_DRAG holds before it strikes, as BN does: a survivor whom the blow
/// kills is already held. The low torso and head make the blow fatal.
#[test]
fn a_grab_drag_holds_before_its_blow() {
    let mut base = world(Setup {
        monster: "mon_zombie_grappler",
        ..Setup::default()
    });
    for part in [BodyPart::Head, BodyPart::Torso] {
        let left = base.injuries().unwrap().part(part).hp;
        base.injure(part, left - 1).unwrap();
    }
    let w = (0..3000)
        .map(|seed| {
            let mut w = base.clone();
            w.seed_combat(seed);
            w.use_special(0, SpecialAttack::GrabDrag, 0);
            w
        })
        .find(|w| w.hp == 0)
        .expect("a fatal blow");
    assert!(w.grabbed());
}

/// BN calls on_dodge for traced bile too: a spent dodge and the lesson, whether
/// the bile lands or not. Trace the spray directly for many seeds.
#[test]
fn traced_bile_is_a_dodge_event() {
    let mut base = world(Setup {
        monster: "mon_boomer",
        ..Setup::default()
    });
    mounts(&mut base);
    for seed in 0..50 {
        let mut w = base.clone();
        w.seed_combat(seed);
        let dodges = w.combat_state().dodges;
        w.monster_projectile(0, SpecialAttack::Boomer, 0);
        assert_eq!(w.combat_state().dodges, dodges + 1, "{seed}");
        assert_eq!(learned(&w, "dodge"), 10, "{seed}");
    }
}

/// An adjacent boomer can be countered after its bile, traced or not. The
/// crane style has a dodge counter, which needs 2 levels of unarmed.
#[test]
fn adjacent_bile_allows_a_dodge_counter() {
    let mut base = world(Setup {
        monster: "mon_boomer",
        skills: &[("unarmed", 5)],
        ..Setup::default()
    });
    base.enable_martial_arts(5, &["style_crane"]).unwrap();
    base.set_martial_style(Some("style_crane")).unwrap();
    base.enable_martial_techniques().unwrap();
    mounts(&mut base);
    let countered = |w: &World<'_>| {
        let attacks = &w.combat_report().unwrap().attacks;
        attacks.iter().any(|a| a.attacker == Combatant::Player)
    };
    for seed in 0..20 {
        let mut traced = base.clone();
        traced.seed_combat(seed);
        traced.monster_projectile(0, SpecialAttack::Boomer, 0);
        assert!(countered(&traced), "traced {seed}");
        let (plain, ..) = attacked(&base, seed, Some(SpecialAttack::Boomer));
        assert!(countered(&plain), "plain {seed}");
    }
}

/// Mod data can give values whose products pass 32 bits. The amounts stop at
/// the largest number instead of an overflow.
#[test]
fn huge_catalog_values_do_not_overflow() {
    let huge = i32::MAX as u32;
    let lesson = Lesson::Weapon {
        cut: huge,
        stab: 0,
        bash: huge,
    };
    let awards = lesson.awards(true, |_, hi| hi);
    assert_eq!(awards[1], ("cutting", 5));
    assert_eq!(awards[3], ("bashing", 5));
    let dodged = Contact::Contest.dodged(1, f32::MAX).unwrap();
    assert_eq!((dodged.amount, dodged.cap), (u32::MAX, u8::MAX));
}

/// The lesson of a real blow uses the attack that was swung. The zweihander
/// cuts an adjacent zombie and thrusts at one two squares away, and only the
/// thrust teaches stabbing.
#[test]
fn a_blow_teaches_the_attack_that_was_swung() {
    for (spot, rose, absent) in [
        (FOE, "cutting", "stabbing"),
        (Point { x: 4, y: 1 }, "stabbing", "cutting"),
    ] {
        let mut base = world(Setup {
            weapon: Some("zweihander"),
            ..Setup::default()
        });
        base.zombies[0].position = spot;
        let hit = swing_that(&base, true);
        assert!(learned(&hit, rose) > 0, "{rose}");
        assert_eq!(learned(&hit, absent), 0, "{absent}");
    }
}

/// bio_cqb leaves only the lesson of a failed dodge.
#[test]
fn cqb_keeps_only_the_failed_dodge() {
    let mut base = world(Setup {
        weapon: Some("bat"),
        ..Setup::default()
    });
    base.bionics =
        serde_json::from_value(json!({"rules":0,"installed":{},"active":["bio_cqb"],"power":0}))
            .unwrap();
    assert!(base.bionic_active("bio_cqb"));
    let hit = swing_that(&base, true);
    assert_eq!(learned(&hit, "melee"), 0);
    assert_eq!(learned(&hit, "bashing"), 0);
    let dodged = seed_where(&base, None, |a, d| a < d);
    assert_eq!(learned(&dodged, "dodge"), 0);
    let struck = seed_where(&base, None, |a, d| a > d);
    assert_eq!(learned(&struck, "dodge"), 4);
}

/// The blow that kills the survivor still teaches the dodge.
#[test]
fn a_fatal_blow_still_teaches() {
    let mut base = world(Setup::default());
    for part in [BodyPart::Head, BodyPart::Torso] {
        let left = base.injuries().unwrap().part(part).hp;
        base.injure(part, left - 1).unwrap();
    }
    let w = (0..3000)
        .map(|seed| attacked(&base, seed, None).0)
        .find(|w| w.hp == 0)
        .unwrap();
    assert_eq!(learned(&w, "dodge"), 4);
}

/// A new level is told with BN's note on a lesson that is now too simple,
/// and the next action forgets it. PRED3 doubles the first lesson.
#[test]
fn gains_are_recorded_and_cleared() {
    let mut base = world(Setup {
        skills: &[("dodge", 4)],
        ..Setup::default()
    });
    let training = base.training.as_mut().unwrap();
    training.practice.insert("dodge".into(), 2_499);
    training.experience += 2_499;
    let w = seed_where(&base, None, |a, d| a < d);
    let gain = &w.training().unwrap().skill_gains()[0];
    assert_eq!(
        (gain.skill.as_str(), gain.level, gain.trivial),
        ("dodge", 5, true)
    );
    let mut next = w.clone();
    next.clear_action_feedback();
    assert!(next.training().unwrap().skill_gains().is_empty());
    let pred = world(Setup {
        weapon: Some("bat"),
        traits: &["PRED3"],
        ..Setup::default()
    });
    assert!((6..=10).contains(&learned(&swing_that(&pred, true), "melee")));
}

/// A resident is struck with the same lesson as a monster, and a hostile
/// resident teaches dodge with the level of its melee skill.
#[test]
fn residents_teach_and_are_taught() {
    let (catalog, _) = checkout();
    let rules = catalog.community_catalog().unwrap();
    let owner = rules.templates().keys().next().unwrap().clone();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":[".....",".....","....."],"fill_ter":"t_floor"}))
            .unwrap();
    let mut levels = std::collections::BTreeSet::new();
    let mut hit = false;
    let mut saw_hit = false;
    let mut saw_dodge_xp = false;
    for seed in 0..16 {
        let mut w = World::new(spec.build(catalog).unwrap(), AT).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        let survivor = Survivor {
            melee: 0,
            ..Survivor::new(catalog)
        };
        w.set_survivor(survivor).unwrap();
        w.enable_injuries().unwrap();
        w.seed_combat(seed);
        w.enable_combat().unwrap();
        w.enable_lifecycle(42).unwrap();
        w.enable_community(rules).unwrap();
        let id = w.spawn_npc(&owner, FOE).unwrap();
        w.clear_npc_gear(id);
        w.populate_residents(None, 42).unwrap();
        w.enable_training(&CharacterProfile::valley(survivor, 0))
            .unwrap();
        w.enable_teacher_skills(seed).unwrap();
        // A stranger has nothing to learn yet, so every level above 0 shows.
        let level = w
            .teachable_skills(id)
            .unwrap()
            .iter()
            .find(|s| s.id == "melee")
            .map_or(0, |s| s.teacher);
        w.npc_mut(id).hostile = true;
        let mut struck = w.clone();
        if struck.strike_npc(FOE, &mut 0) == Outcome::Missed {
            assert!((1..=3).contains(&learned(&struck, "melee")));
            assert!((2..=5).contains(&learned(&struck, "unarmed")));
        } else {
            hit = true;
            assert!((3..=5).contains(&learned(&struck, "melee")));
            assert!(learned(&struck, "unarmed") >= 4);
        }
        w.advance_npc_turn();
        let blow = w
            .combat_report()
            .and_then(|r| {
                r.attacks
                    .iter()
                    .find(|a| a.attacker == crate::Combatant::Resident(id))
            })
            .expect("resident swings");
        let gained = learned(&w, "dodge");
        let unit = u32::from(level);
        match blow.result {
            crate::HitResult::Hit | crate::HitResult::Critical => {
                assert!(w.damage_taken() > 0);
                // A tie in BN's dodge test gives both on_dodge (2*level) and
                // on_hit (level).
                assert!(gained == unit || gained == 3 * unit, "{gained} vs {unit}");
                saw_hit = true;
            }
            crate::HitResult::Dodge => {
                assert_eq!(w.damage_taken(), 0);
                assert_eq!(gained, 2 * unit);
            }
            crate::HitResult::Miss => {
                assert_eq!(w.damage_taken(), 0);
                assert!(gained == 0 || gained == 2 * unit, "{gained} vs {unit}");
            }
        }
        saw_dodge_xp |= gained > 0;
        levels.insert(level);
    }
    assert!(hit);
    assert!(saw_hit, "expected at least one landed resident blow");
    assert!(saw_dodge_xp, "expected dodge XP from a resident blow");
    assert!(levels.iter().any(|&l| l > 0), "{levels:?}");
}

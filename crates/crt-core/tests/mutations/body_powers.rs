//! Hibernation, grazing, nectar, antennae, wings and the chimera shell.
use super::*;
use crt_core::{Action::Wait, BodyPower, Meal, ShellForm, Wave, ZombieStats};

const HOUR: u32 = 3600 * 100;
const ZOMBIE: ZombieStats = ZombieStats {
    hp: 80,
    speed: 100,
    attack_cost: 100,
    vision_night: 3,
    melee_dice: 1,
    melee_dice_sides: 1,
};

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// A survivor with `traits` on a small map. `day` picks the season; a season
/// has 14 days.
fn land(traits: &[&str], day: u16, wave: Option<Wave>) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [
            "............",
            "tlg,dukSPw..",
            "............",
        ],
        "fill_ter": "t_floor",
        "terrain": {
            "t": "t_grass_tall", "l": "t_grass_long", "g": "t_grass", ",": "t_grass_golf",
            "d": "t_dirt", "u": "t_underbrush", "k": "t_shrub", "S": "t_shrub_rose",
            "P": "t_grass", "w": "t_wall"
        },
        "furniture": { "P": "f_mutpoppy" }
    }))
    .unwrap();
    let mut w = World::new(spec.build(real()).unwrap(), at(0, 1)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(Survivor::new(real())).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    w.enable_environment(Calendar::new(day, 12, 14).unwrap(), 42)
        .unwrap();
    w.enable_settlement(Calendar::new(day, 12, 14).unwrap())
        .unwrap();
    w.enable_mutations(traits).unwrap();
    w
}

fn new(traits: &[&str]) -> World<'static> {
    land(traits, 0, Some(Wave::CURRENT))
}

fn walk_to(w: &mut World, x: u16) {
    while w.player().x < x {
        assert_eq!(w.apply(Step(East)), Outcome::Moved);
    }
}

fn restore(w: &mut World, value: Value) -> anyhow::Result<()> {
    w.restore_snapshot(&serde_json::from_value(value)?, |_| unreachable!())
}

/// Put `kcal` into the body of 17500 and empty the stomach.
fn fill(needs: &mut Value, kcal: i64) {
    needs["stored_kcal"] = json!(kcal);
    needs["stomach_kcal"] = json!(0);
    needs["hunger"] = json!(17500 - kcal);
}

/// Change saved needs, the only way to set them from outside.
fn set_needs(w: &mut World, edit: impl Fn(&mut Value)) {
    let mut value = save(w);
    edit(&mut value["needs"]);
    restore(w, value).unwrap();
}

fn ground<'a>(w: &World<'a>, x: u16) -> &'a str {
    &w.map().at(at(x, 1)).unwrap().terrain.id
}

fn stored(w: &World) -> i32 {
    w.needs().unwrap().stored_kcal + w.needs().unwrap().stomach_kcal
}

/// Switch both grazing powers on and eat along the row: brush gives 174 kcal
/// and grass 70, each takes six and a half seconds, and the ground is grazed down one
/// step as in BN.
#[test]
fn grazing_eats_the_ground() {
    let mut w = new(&["GRAZER", "RUMINANT"]);
    set_needs(&mut w, |n| fill(n, 5000));
    assert!(w.graze().is_err(), "nothing is switched on");
    w.toggle_body_power(BodyPower::Grazer).unwrap();
    for (x, after, meal, kcal) in [
        (0, "t_grass_long", Meal::Grass, 70),
        (1, "t_grass", Meal::Grass, 70),
        (2, "t_dirt", Meal::Grass, 70),
        (5, "t_grass", Meal::Underbrush, 174),
        (6, "t_grass", Meal::Underbrush, 174),
    ] {
        walk_to(&mut w, x);
        let (food, time) = (stored(&w), w.elapsed_moves());
        assert_eq!(w.graze().unwrap(), meal);
        assert_eq!(ground(&w, x), after);
        // 400 moves to tear it off and 250 to eat it, as BN's eat does.
        let paid = 65_000u64.div_ceil(u64::from(w.speed()));
        assert!(paid.abs_diff(w.elapsed_moves() - time) <= 20, "650 moves");
        assert!((stored(&w) - food - kcal).abs() <= 10, "{x}");
        if x == 2 {
            walk_to(&mut w, 3);
            let short = w.graze().unwrap_err().to_string();
            assert_eq!(short, "This grass is too short to graze.");
        }
    }
    let grazed = w.clone();
    let mut fresh = new(&["GRAZER", "RUMINANT"]);
    restore(&mut fresh, save(&grazed)).unwrap();
    assert_eq!(save(&fresh), save(&grazed));
    assert!(fresh.body_power_on(BodyPower::Grazer));
}

/// A ruminant eats only brush and shrubs, and a full stomach refuses without
/// changing the ground.
#[test]
fn a_ruminant_leaves_the_grass() {
    let mut w = new(&["RUMINANT"]);
    set_needs(&mut w, |n| fill(n, 17500));
    w.toggle_body_power(BodyPower::Ruminant).unwrap();
    assert!(w.graze().is_err(), "tall grass");
    walk_to(&mut w, 5);
    let before = save(&w);
    assert!(w.graze().unwrap_err().to_string().contains("too full"));
    assert_eq!(save(&w), before);
}

/// Stand by the poppy. Without a beak or proboscis nothing happens; with one
/// the drink takes thirty seconds, adds 20 fatigue and a painkiller of seven
/// minutes. Nectar is a food in BN: a beak eats it (130 kcal and 450 moves
/// more), a proboscis takes only drinks and gets nothing. Winter kills the
/// flower.
#[test]
fn poppy_nectar() {
    for id in ["PROBOSCIS", "BEAK_HUM"] {
        let (power, kcal, moves) = if id == "PROBOSCIS" {
            (BodyPower::Proboscis, 0, 300_000u64)
        } else {
            (BodyPower::BeakHum, 130, 345_000)
        };
        let mut w = new(&[id]);
        set_needs(&mut w, |n| fill(n, 5000));
        walk_to(&mut w, 7);
        assert!(w.drink_nectar(at(8, 1)).is_err(), "not switched on");
        w.toggle_body_power(power).unwrap();
        assert!(w.drink_nectar(at(10, 1)).is_err(), "out of reach");
        let (food, time) = (stored(&w), w.elapsed_moves());
        let fatigue = w.needs().unwrap().fatigue;
        let report = w.drink_nectar(at(8, 1)).unwrap();
        assert!(report.poppy);
        assert_eq!(report.refused, kcal == 0);
        let paid = moves.div_ceil(u64::from(w.speed()));
        assert!(paid.abs_diff(w.elapsed_moves() - time) <= 100, "30 seconds");
        assert!((stored(&w) - food - kcal).abs() <= 10, "{id}");
        assert!((20..=22).contains(&(w.needs().unwrap().fatigue - fatigue)));
        let dose = w.native_modifiers().find(|m| m.id == "pkill2");
        assert!(dose.is_some(), "the poppy dulls pain");
        assert!(w.map().at(at(8, 1)).unwrap().furniture.is_some());
        let mut fresh = new(&[id]);
        restore(&mut fresh, save(&w)).unwrap();
        fresh.apply(Wait);
        w.apply(Wait);
        assert_eq!(save(&w), save(&fresh));
    }
    let mut w = land(&["PROBOSCIS"], 42, Some(Wave::CURRENT));
    set_needs(&mut w, |n| fill(n, 5000));
    w.toggle_body_power(BodyPower::Proboscis).unwrap();
    walk_to(&mut w, 7);
    assert!(!w.nectar_ready(at(8, 1)));
}

/// A full and watered sleeper indoors: no weather or illness can wake it.
fn den() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(real()).unwrap(), at(0, 0)).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(real())).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_mutations(&["HIBERNATE"]).unwrap();
    set_needs(&mut w, |n| {
        fill(n, 17500);
        n["thirst"] = json!(0);
    });
    w
}

/// A tulip has nectar only in the seasons that its harvest lists. A season
/// lasts 14 days, so day 42 is winter; a dahlia dies then too.
#[test]
fn flowers_by_season() {
    for (flower, day, ready) in [
        ("f_flower_tulip", 0, true),
        ("f_flower_tulip", 42, false),
        ("f_sunflower", 0, false),
        ("f_sunflower", 14, true),
        ("f_dahlia", 28, true),
        ("f_dahlia", 42, false),
    ] {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": ["P."], "fill_ter": "t_floor",
            "terrain": {"P": "t_grass"}, "furniture": {"P": flower}
        }))
        .unwrap();
        let mut w = World::new(spec.build(real()).unwrap(), at(1, 0)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(real())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_settlement(Calendar::new(day, 12, 14).unwrap())
            .unwrap();
        w.enable_mutations(&["PROBOSCIS"]).unwrap();
        set_needs(&mut w, |n| fill(n, 5000));
        w.toggle_body_power(BodyPower::Proboscis).unwrap();
        assert_eq!(w.nectar_ready(at(0, 0)), ready, "{flower} on day {day}");
    }
}

/// Lie down full and watered: the body hibernates for days at half the hunger
/// and a fourteenth of the thirst, and being rested does not wake it. A hungry
/// body only sleeps.
#[test]
fn hibernation() {
    let mut w = new(&["HIBERNATE"]);
    let mut awake = new(&["HIBERNATE"]);
    for actor in [&mut w, &mut awake] {
        set_needs(actor, |n| {
            fill(n, 17500);
            n["thirst"] = json!(0);
            n["fatigue"] = json!(500);
        });
    }
    assert!(w.hibernate().is_err());
    w.toggle_body_power(BodyPower::Hibernate).unwrap();
    assert!(w.hibernation_ready());
    let mut hungry = w.clone();
    set_needs(&mut hungry, |n| fill(n, 9000));
    assert!(!hungry.hibernation_ready());
    let (food, time) = (stored(&w), w.elapsed_moves());
    w.sleep(10 * HOUR).unwrap();
    let slept = w.elapsed_moves() - time;
    assert!(
        (u64::from(10 * HOUR) - 100..=u64::from(10 * HOUR)).contains(&slept),
        "{slept}"
    );
    let spent = food - stored(&w);
    let thirst = w.needs().unwrap().thirst;
    awake.sleep(10 * HOUR).unwrap();
    // Ten hours cost about 1040 kcal and 120 thirst awake to the powers.
    assert!((450..=600).contains(&spent), "{spent}");
    assert!((1..=20).contains(&thirst), "{thirst}");
    assert!(awake.needs().unwrap().thirst >= 100 || awake.elapsed_moves() < w.elapsed_moves());
    let mut long = den();
    long.toggle_body_power(BodyPower::Hibernate).unwrap();
    let mut fresh = long.clone();
    restore(&mut fresh, save(&long)).unwrap();
    for actor in [&mut long, &mut fresh] {
        assert!(actor.hibernate().unwrap());
        let slept = actor.elapsed_moves() / u64::from(HOUR);
        assert!(slept > 100, "days pass, not {slept} hours");
    }
    assert_eq!(save(&long), save(&fresh));
}

/// The antennae feel a monster behind a wall within five squares, not farther
/// away and not one that flies.
#[test]
fn antennae() {
    let mut w = new(&["ANTENNAE"]);
    walk_to(&mut w, 8);
    w.spawn_zombie(at(10, 1), ZOMBIE).unwrap();
    assert!(!w.can_see(at(10, 1)), "the wall hides it");
    assert!(w.antennae_sense(at(10, 1)));
    let mut plain = new(&[]);
    walk_to(&mut plain, 8);
    plain.spawn_zombie(at(10, 1), ZOMBIE).unwrap();
    assert!(!plain.antennae_sense(at(10, 1)));
    assert!(!w.antennae_sense(at(11, 1)), "an empty square");
}

/// Wings cost stamina when they open and are refused to an exhausted body.
#[test]
fn wings_cost_stamina() {
    for (id, power, cost) in [
        ("WINGS_BIRD", BodyPower::WingsBird, 100),
        ("WINGS_BAT", BodyPower::WingsBat, 150),
        ("WINGS_BUTTERFLY", BodyPower::WingsButterfly, 125),
    ] {
        let mut w = new(&[id]);
        let stamina = w.survivor().unwrap().stamina;
        w.toggle_body_power(power).unwrap();
        assert_eq!(w.survivor().unwrap().stamina, stamina - cost);
        assert_eq!(w.flying(), Some(power));
        let mut fresh = new(&[id]);
        restore(&mut fresh, save(&w)).unwrap();
        assert_eq!(fresh.flying(), Some(power));
        w.toggle_body_power(power).unwrap();
        assert_eq!(w.flying(), None);
        let mut value = save(&w);
        value["survivor"]["stamina"] = json!(900);
        restore(&mut w, value).unwrap();
        assert!(w.toggle_body_power(power).is_err());
    }
}

/// Change the armor, save, and change it back. Each way costs 100 moves and a
/// bad save is refused.
#[test]
fn shell_changes_and_stays() {
    let mut w = new(&["SUBDERMALARMOR"]);
    assert_eq!(w.shell_form(), Some(ShellForm::Subdermal));
    w.morph_shell().unwrap();
    assert_eq!(w.elapsed_moves(), 100);
    assert_eq!(w.shell_form(), Some(ShellForm::Chimera));
    assert!(w.has_mutation("CHIMERAARMOR"));
    assert!(!w.has_mutation("SUBDERMALARMOR"));
    let mut fresh = new(&["SUBDERMALARMOR"]);
    restore(&mut fresh, save(&w)).unwrap();
    assert_eq!(fresh.shell_form(), Some(ShellForm::Chimera));
    fresh.morph_shell().unwrap();
    assert_eq!(fresh.shell_form(), Some(ShellForm::Subdermal));
    let body = save(&fresh)["mutations"]["body_powers"].clone();
    assert!(body.get("morphed").is_none() && body["changes"] == json!([0, 100]));
    let mut bad = save(&w);
    bad["mutations"]["body_powers"]["morphed"] = json!(["GILLS"]);
    assert!(restore(&mut fresh, bad).is_err());
}

/// A campaign of an earlier release keeps the traits but none of the powers,
/// and its snapshot holds nothing new.
#[test]
fn earlier_campaigns_do_not_change() {
    let ids = ["SUBDERMALARMOR", "GRAZER", "ANTENNAE", "HIBERNATE"];
    let mut w = land(&ids, 0, Wave::of_release("0.209.0"));
    assert!(w.body_powers().next().is_none());
    assert_eq!(w.shell_form(), None);
    assert!(w.toggle_body_power(BodyPower::Grazer).is_err());
    assert!(w.morph_shell().is_err());
    assert!(save(&w)["mutations"].get("body_powers").is_none());
    assert!(!w.antennae_sense(at(1, 1)));
    w.apply(Wait);
    assert!(save(&w)["mutations"].get("body_powers").is_none());
}

/// `land` with the mutation history of a campaign: a load replays every dose.
fn evolved(traits: &[&str], seed: u64) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".P"], "fill_ter": "t_floor",
        "terrain": {"P": "t_grass"}, "furniture": {"P": "f_mutpoppy"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(real()).unwrap(), at(0, 0)).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(real())).unwrap();
    w.seed_combat(seed);
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_settlement(Calendar::new(0, 12, 14).unwrap())
        .unwrap();
    w.enable_mutations(traits).unwrap();
    w.enable_mutation_progression().unwrap();
    w.enable_mutation_powers().unwrap();
    w
}

fn reloads(w: &World, traits: &[&str], seed: u64) {
    let mut fresh = evolved(traits, seed);
    restore(&mut fresh, save(w)).unwrap();
    assert_eq!(save(&fresh), save(w));
}

/// The addiction draw of the poppy must not move the stream of the doses, or
/// the load, which replays the doses, refuses the save.
#[test]
fn poppy_save_of_a_history_loads() {
    for (id, power) in [
        ("PROBOSCIS", BodyPower::Proboscis),
        ("BEAK_HUM", BodyPower::BeakHum),
    ] {
        let mut w = evolved(&[id], 42);
        set_needs(&mut w, |n| fill(n, 5000));
        w.toggle_body_power(power).unwrap();
        w.drink_nectar(at(1, 0)).unwrap();
        reloads(&w, &[id], 42);
    }
}

/// Take serum in the chimera form, where skin mutations are allowed, and in
/// the other form. After each step the save must load: the replay needs the
/// form that the armor had at each dose.
#[test]
fn doses_in_both_forms_load() {
    let traits = ["SUBDERMALARMOR"];
    let mut skins = 0;
    for seed in 1..=8 {
        let mut w = evolved(&traits, seed);
        let data = w.map().catalog();
        w.give_starting_item(data.item_kind("syringe").unwrap())
            .unwrap();
        let serum = data.item_kind("iv_mutagen_raptor").unwrap();
        let doses: Vec<_> = (0..6)
            .map(|_| w.give_starting_injection(serum).unwrap())
            .collect();
        for (i, dose) in doses.into_iter().enumerate() {
            if i % 2 == 0 {
                w.morph_shell().unwrap();
                reloads(&w, &traits, seed);
            }
            w.inject_mutagen(dose).unwrap();
            reloads(&w, &traits, seed);
        }
        skins += w
            .mutations()
            .filter(|m| m.id != "SUBDERMALARMOR" && m.types.contains("SKIN"))
            .count();
        // Back to the first form with what was gained in the other one.
        if w.shell_form() == Some(ShellForm::Chimera) {
            w.morph_shell().unwrap();
            reloads(&w, &traits, seed);
        }
        assert_eq!(w.shell_form(), Some(ShellForm::Subdermal));
    }
    assert!(skins > 0, "no dose gave a skin in the chimera form");
}

/// A proboscis takes no grass, but BN tears it off all the same.
#[test]
fn a_proboscis_grazes_for_nothing() {
    let mut w = new(&["GRAZER", "PROBOSCIS"]);
    set_needs(&mut w, |n| fill(n, 5000));
    w.toggle_body_power(BodyPower::Grazer).unwrap();
    assert!(w.graze_refused());
    let (food, time) = (stored(&w), w.elapsed_moves());
    w.graze().unwrap();
    assert_eq!(ground(&w, 0), "t_grass_long");
    assert!(food - stored(&w) <= 10 && stored(&w) <= food);
    let paid = 40_000u64.div_ceil(u64::from(w.speed()));
    assert!(paid.abs_diff(w.elapsed_moves() - time) <= 20, "400 moves");
}

/// A gas mask covers the mouth, so no nectar can be drunk through it.
#[test]
fn a_mask_stops_the_drink() {
    let mut w = new(&["BEAK_HUM"]);
    let kind = w.map().catalog().item_kind("mask_gas").unwrap();
    let mask = w.give_starting_item(kind).unwrap();
    set_needs(&mut w, |n| fill(n, 5000));
    w.toggle_body_power(BodyPower::BeakHum).unwrap();
    walk_to(&mut w, 7);
    assert!(w.nectar_ready(at(8, 1)));
    assert_eq!(
        w.apply(crt_core::Action::ToggleInstance(mask)),
        Outcome::Worn(kind)
    );
    let refusal = w.nectar_refusal(at(8, 1)).unwrap_err().to_string();
    assert_eq!(refusal, "something covers your mouth");
}

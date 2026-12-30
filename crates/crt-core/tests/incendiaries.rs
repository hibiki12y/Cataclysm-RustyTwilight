//! Molotov cocktails, acid bombs, incendiary grenades and firecrackers.
//! Exercises real BN JSON data across throwing, lighting, burning out, salvos,
//! save/reload parity, refused tampered saves and older-wave isolation.
use crt_core::{
    character::CharacterProfile, Action, Calendar, Catalog, FieldKind, MapSpec, Outcome, Point,
    Survivor, UseDenial, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

const HOME: Point = Point { x: 7, y: 7 };

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn yard(wave: Wave, rows: Vec<String>, seed: u64) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_thconc_floor",
        "terrain": { "#": "t_wall" },
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HOME).unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    w.seed_combat(seed);
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_needs().unwrap();
    let profile = CharacterProfile::valley(w.survivor().unwrap(), 15);
    w.enable_training(&profile).unwrap();
    w.enable_settlement(noon).unwrap();
    w.enable_environment(noon, seed).unwrap();
    w.enable_senses(noon).unwrap();
    w
}

fn open(wave: Wave, seed: u64) -> World<'static> {
    yard(wave, vec![".".repeat(15); 15], seed)
}

fn older() -> Wave {
    Wave::of_release("0.209.0").unwrap()
}

fn give(w: &mut World<'_>, id: &str) -> u64 {
    let kind = data().item_kind(id).unwrap();
    let item = w.give_starting_item(kind).unwrap();
    if id == "lighter" {
        let _ = w.set_initial_charge(item, 20);
    }
    item
}

fn slot_for(w: &World<'_>, item: u64, action: &str) -> usize {
    w.item_uses()
        .into_iter()
        .find(|u| u.item == item && u.action.action == action)
        .unwrap_or_else(|| panic!("missing action {action} on item {item}"))
        .slot
}

fn count_id(w: &World<'_>, id: &str) -> usize {
    w.instances().filter(|it| w.item_id(it.kind) == id).count()
}

fn field_squares(w: &World<'_>, kind: FieldKind) -> Vec<(Point, u8)> {
    let mut out = Vec::new();
    for y in 0..15u16 {
        for x in 0..15u16 {
            let p = at(x, y);
            let level = w.field_at(p, kind);
            if level > 0 {
                out.push((p, level));
            }
        }
    }
    out
}

fn reload_from(base: &World<'static>, current: &World<'_>) -> World<'static> {
    let snap = current.snapshot().unwrap();
    let mut next = base.clone();
    next.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    next
}

fn refuse_snapshot(base: &World<'_>, current: &World<'_>, edit: impl FnOnce(&mut Value)) {
    let mut json = serde_json::to_value(current.snapshot().unwrap()).unwrap();
    edit(&mut json);
    let snap = serde_json::from_value(json).unwrap();
    let mut next = base.clone();
    assert!(next.restore_snapshot(&snap, |_| unreachable!()).is_err());
}

/// What: light a Molotov with a lighter, throw it at open ground, a wall, a
/// map corner and a zombie, throw an unlit one, double-burst one square and
/// smash a lit one on the survivor. Why: covers acceptance 1 end-to-end.
/// How: real BN items on a 15×15 concrete floor.
#[test]
fn molotov_lights_throws_bursts_and_smashes() {
    let mut w = open(Wave::CURRENT, 11);
    let molotov = give(&mut w, "molotov");
    let molotov2 = give(&mut w, "molotov_lit");
    let unlit = give(&mut w, "molotov");
    let lighter = give(&mut w, "lighter");
    let before = w.tool_charges(lighter).unwrap();
    let slot = slot_for(&w, molotov, "transform");
    let report = w.use_item(molotov, slot).unwrap();
    assert_eq!(w.item_id(report.after), "molotov_lit");
    assert_eq!(report.moves, 75);
    assert_eq!(w.tool_charges(lighter).unwrap(), before - 1);
    assert_eq!(w.item_id(w.instance(molotov).unwrap().kind), "molotov_lit");

    let target = at(11, 7);
    assert_eq!(
        w.apply(Action::Throw {
            id: molotov,
            target
        }),
        Outcome::Thrown
    );
    let hit1 = w.ranged_report().unwrap().impact;
    assert!(w.instance(molotov).is_none());
    let fires = field_squares(&w, FieldKind::Fire);
    assert_eq!(fires.len(), 9);
    for (p, level) in &fires {
        assert!((1..=3).contains(level));
        assert!(p.x.abs_diff(hit1.x) <= 1 && p.y.abs_diff(hit1.y) <= 1);
    }

    // Second Molotov near the same square feeds total fuel via `Fields::feed`
    // (negative age), even though `gather` may redistribute fuel to neighbors
    // on the throw's clock tick.
    let mut waited = w.clone();
    let t_before = w.elapsed_moves();
    assert_eq!(
        w.apply(Action::Throw {
            id: molotov2,
            target
        }),
        Outcome::Thrown
    );
    let hit2 = w.ranged_report().unwrap().impact;
    let spent = (w.elapsed_moves() - t_before) as u32;
    waited.advance_time(spent).unwrap();
    let sum_age = |world: &World<'_>| -> i64 {
        fires
            .iter()
            .filter_map(|&(p, _)| world.signed_field_age_at(p, FieldKind::Fire))
            .sum()
    };
    assert!(
        hit2.x.abs_diff(hit1.x) <= 2 && hit2.y.abs_diff(hit1.y) <= 2,
        "second Molotov scattered away: {hit2:?} vs {hit1:?}"
    );
    assert!(
        sum_age(&w) < sum_age(&waited),
        "total fuel was not fed: {} >= {}",
        sum_age(&w),
        sum_age(&waited)
    );

    // Unlit Molotov lands intact with no fire.
    let drop_at = at(4, 7);
    assert_eq!(
        w.apply(Action::Throw {
            id: unlit,
            target: drop_at
        }),
        Outcome::Thrown
    );
    assert_eq!(w.instance(unlit).unwrap().position, Some(drop_at));
    assert_eq!(w.field_at(drop_at, FieldKind::Fire), 0);

    // Without a lighter: NoFire denial and nothing spent.
    let mut no_fire = open(Wave::CURRENT, 12);
    let m = give(&mut no_fire, "molotov");
    let denied = no_fire
        .item_uses()
        .into_iter()
        .find(|u| u.item == m && u.action.action == "transform")
        .unwrap()
        .denial;
    assert_eq!(denied, Some(UseDenial::NoFire));

    // Corner throw clips cleanly to the 4 existing squares.
    let mut corner = open(Wave::CURRENT, 13);
    let m1 = give(&mut corner, "molotov_lit");
    let m2 = give(&mut corner, "molotov_lit");
    assert_eq!(
        corner.apply(Action::Throw {
            id: m1,
            target: at(1, 1)
        }),
        Outcome::Thrown
    );
    assert_eq!(
        corner.apply(Action::Throw {
            id: m2,
            target: at(0, 0)
        }),
        Outcome::Thrown
    );
    assert_eq!(
        (0..=1)
            .flat_map(|x| (0..=1).map(move |y| at(x, y)))
            .filter(|&p| corner.field_at(p, FieldKind::Fire) > 0)
            .count(),
        4
    );

    // Smash on yourself costs 0 moves, destroys the item and lights the 3×3.
    // Smashing a second one with 0 moves elapsed must feed duration without
    // raising intensity on any of the 9 squares.
    let mut self_hit = open(Wave::CURRENT, 14);
    let m1 = give(&mut self_hit, "molotov_lit");
    let m2 = give(&mut self_hit, "molotov_lit");
    let slot = slot_for(&self_hit, m1, "MOLOTOV_LIT");
    let t0 = self_hit.elapsed_moves();
    let r = self_hit.use_item(m1, slot).unwrap();
    assert_eq!(r.moves, 0);
    assert_eq!(self_hit.elapsed_moves(), t0);
    assert!(self_hit.instance(m1).is_none());
    let first_fires = field_squares(&self_hit, FieldKind::Fire);
    assert_eq!(first_fires.len(), 9);
    let slot2 = slot_for(&self_hit, m2, "MOLOTOV_LIT");
    self_hit.use_item(m2, slot2).unwrap();
    assert_eq!(self_hit.elapsed_moves(), t0);
    for (p, level) in first_fires {
        assert_eq!(self_hit.field_at(p, FieldKind::Fire), level);
        assert!(self_hit.signed_field_age_at(p, FieldKind::Fire).unwrap() < 0);
    }
}

/// What: verify a wall inside a Molotov's 3×3 catches fire too.
/// Why: `iuse::molotov_lit` places fire without LOS or passability checks.
/// How: place a wall next to the landing square and throw a lit Molotov.
#[test]
fn molotov_ignites_walls_in_radius() {
    let mut rows = vec![".".repeat(15); 15];
    rows[7].replace_range(10..11, "#");
    let mut w = yard(Wave::CURRENT, rows, 21);
    let m = give(&mut w, "molotov_lit");
    assert_eq!(
        w.apply(Action::Throw {
            id: m,
            target: at(11, 7)
        }),
        Outcome::Thrown
    );
    assert!(w.field_at(at(10, 7), FieldKind::Fire) > 0);
    assert_eq!(field_squares(&w, FieldKind::Fire).len(), 9);
}

/// What: check that a lit Molotov goes out after 6 seconds, and that a single
/// firecracker and pack match BN's sounds, charge preservation and T=7 quirk.
/// Why: covers acceptance 2. How: advance time turn by turn and sample 200 seeds.
#[test]
fn molotov_goes_out_and_firecrackers_follow_bn() {
    let mut w = open(Wave::CURRENT, 30);
    let m = give(&mut w, "molotov");
    let _lighter = give(&mut w, "lighter");
    let slot = slot_for(&w, m, "transform");
    w.use_item(m, slot).unwrap();
    let t0 = w.elapsed_moves();
    w.advance_time((500 - (t0 % 100)) as u32).unwrap();
    assert_eq!(w.item_id(w.instance(m).unwrap().kind), "molotov_lit");
    w.advance_time(200).unwrap();
    assert_eq!(w.item_id(w.instance(m).unwrap().kind), "molotov");

    // Single firecracker: 40 at 1s and 2s, 80 at 3s, gone, no fields.
    let mut w = open(Wave::CURRENT, 31);
    let fc = give(&mut w, "firecracker");
    let lighter = give(&mut w, "lighter");
    let before = w.tool_charges(lighter).unwrap();
    let slot = slot_for(&w, fc, "FIRECRACKER");
    let r = w.use_item(fc, slot).unwrap();
    assert_eq!(r.moves, 0);
    assert_eq!(w.tool_charges(lighter).unwrap(), before - 1);
    let heard = |w: &World<'_>, volume: u8| {
        let att = w.weather().map_or(0, |wt| wt.sound_attenuation);
        volume.saturating_sub(att)
    };
    w.advance_time(100).unwrap();
    assert_eq!(w.sound_at(HOME), heard(&w, 40));
    w.advance_time(100).unwrap();
    assert_eq!(w.sound_at(HOME), heard(&w, 40));
    w.advance_time(100).unwrap();
    assert_eq!(w.sound_at(HOME), heard(&w, 80));
    assert!(w.instance(fc).is_none());
    assert!(field_squares(&w, FieldKind::Fire).is_empty());

    // Pack over 200 seeds: 30 at 1s and 2s, salvos from 3s on, lighter kept,
    // total 25 or 26 (BN's T=7 quirk) and last bang in turn 7, 8 or 9.
    let mut saw_25 = false;
    let mut saw_26 = false;
    let mut saw_7 = false;
    let mut saw_8 = false;
    for seed in 0..200u64 {
        let mut w = open(Wave::CURRENT, seed);
        let pack = give(&mut w, "firecracker_pack");
        let lighter = give(&mut w, "lighter");
        let before = w.tool_charges(lighter).unwrap();
        let slot = slot_for(&w, pack, "FIRECRACKER_PACK");
        w.use_item(pack, slot).unwrap();
        assert_eq!(w.tool_charges(lighter).unwrap(), before);
        w.advance_time(100).unwrap();
        assert_eq!(w.sound_at(HOME), heard(&w, 30));
        w.advance_time(100).unwrap();
        assert_eq!(w.sound_at(HOME), heard(&w, 30));
        let mut total = 0u16;
        let mut last = 0u64;
        for turn in 3..=10u64 {
            w.advance_time(100).unwrap();
            if let Some(r) = w.ranged_report() {
                assert_eq!(r.projectile, "firecracker_pack_act");
                assert_eq!(w.sound_at(HOME), heard(&w, 80));
                total += r.pellets;
                last = turn;
            }
            if w.instance(pack).is_none() {
                break;
            }
        }
        assert!(matches!(total, 25 | 26), "seed={seed} total={total}");
        assert!((7..=9).contains(&last), "seed={seed} last={last}");
        saw_25 |= total == 25;
        saw_26 |= total == 26;
        saw_7 |= last == 7;
        saw_8 |= last == 8;
    }
    assert!(saw_25 && saw_26 && saw_7 && saw_8);
}

/// What: throw an acid bomb and pull the pin on an incendiary grenade.
/// Why: covers acceptance 3 (acid 3×3 without RNG, incendiary 5×5 cloud,
/// center smoke, fire rays up to 5, volume 71, empty canister returned).
/// How: real BN items on a 15×15 floor.
#[test]
fn acid_bomb_and_incendiary_grenade_leave_expected_fields() {
    let mut w = open(Wave::CURRENT, 50);
    let acid = give(&mut w, "acidbomb");
    assert!(!w.item_uses().iter().any(|u| u.item == acid));
    let target = at(10, 7);
    assert_eq!(w.apply(Action::Throw { id: acid, target }), Outcome::Thrown);
    assert!(w.instance(acid).is_none());
    let pools = field_squares(&w, FieldKind::Acid);
    assert_eq!(pools.len(), 9);
    assert!(pools.iter().all(|&(_, level)| level == 3));

    // Incendiary grenade: pull pin, drop, walk away, tick 1..5s at 40, off at 6s.
    let mut w = open(Wave::CURRENT, 51);
    let inc = give(&mut w, "grenade_inc");
    let slot = slot_for(&w, inc, "transform");
    w.use_item(inc, slot).unwrap();
    assert_eq!(w.item_id(w.instance(inc).unwrap().kind), "grenade_inc_act");
    assert_eq!(w.charge_stats(inc).unwrap().fuse, 6);
    for s in 1..=5u64 {
        w.advance_time(100).unwrap();
        assert_eq!(w.sound_at(HOME), 40, "s={s}");
    }
    assert!(w.instance(inc).is_some());
    w.advance_time(100).unwrap();
    assert!(w.instance(inc).is_none());
    assert_eq!(count_id(&w, "canister_empty"), 1);
    assert_eq!(field_squares(&w, FieldKind::Incendiary).len(), 25);
    assert!(w.field_at(HOME, FieldKind::Smoke) >= 3);
    assert_eq!(w.sound_at(HOME), 71);
    let fires = field_squares(&w, FieldKind::Fire);
    assert!(fires
        .iter()
        .any(|&(p, _)| p.x.abs_diff(HOME.x) <= 1 && p.y.abs_diff(HOME.y) <= 1));
    assert!(fires
        .iter()
        .all(|&(p, _)| p.x.abs_diff(HOME.x) <= 5 && p.y.abs_diff(HOME.y) <= 5));

    // A throw pulls no pin: the grenade lies there and does nothing.
    let mut w = open(Wave::CURRENT, 52);
    let inc = give(&mut w, "grenade_inc");
    let target = at(10, 7);
    assert_eq!(w.apply(Action::Throw { id: inc, target }), Outcome::Thrown);
    assert!(w.active_explosives().is_empty());
    let lies = w.instance(inc).unwrap();
    assert_eq!(
        (w.item_id(lies.kind), lies.position),
        ("grenade_inc", Some(target))
    );
}

/// What: save and reload mid-fuse and mid-salvo, refuse tampered saves and
/// verify wave 0.209.0 leaves every new tool inert. Why: covers acceptance 4
/// and backward compatibility. How: compare snapshots and error paths.
#[test]
fn save_reload_refusal_and_older_wave() {
    let base = open(Wave::CURRENT, 70);
    let mut w = base.clone();
    let pack = give(&mut w, "firecracker_pack");
    let _lighter = give(&mut w, "lighter");
    let slot = slot_for(&w, pack, "FIRECRACKER_PACK");
    w.use_item(pack, slot).unwrap();
    w.advance_time(350).unwrap();
    let mut reloaded = reload_from(&base, &w);
    while w.instance(pack).is_some() || reloaded.instance(pack).is_some() {
        w.advance_time(100).unwrap();
        reloaded.advance_time(100).unwrap();
        assert_eq!(w.ranged_report(), reloaded.ranged_report());
    }

    // Refused saves: rounds 27, rounds without fuse, rounds on grenade, bad grenade fuse.
    let mut g = base.clone();
    let inc = give(&mut g, "grenade_inc");
    let slot = slot_for(&g, inc, "transform");
    g.use_item(inc, slot).unwrap();
    refuse_snapshot(&base, &g, |snap| {
        snap["ranged"]["explosives"][0]["stats"]["fuse"] = json!(7);
    });
    refuse_snapshot(&base, &g, |snap| {
        snap["ranged"]["explosives"][0]["stats"]["fuse"] = json!(3);
    });
    refuse_snapshot(&base, &g, |snap| {
        snap["ranged"]["explosives"][0]["rounds"] = json!(1);
    });
    let mut p = base.clone();
    let pack = give(&mut p, "firecracker_pack");
    let _lighter = give(&mut p, "lighter");
    let slot = slot_for(&p, pack, "FIRECRACKER_PACK");
    p.use_item(pack, slot).unwrap();
    p.advance_time(300).unwrap();
    refuse_snapshot(&base, &p, |snap| {
        snap["ranged"]["explosives"][0]["rounds"] = json!(27);
    });

    // Older wave (0.209.0): no menu entries and thrown items land intact.
    let mut old = open(older(), 80);
    let m = give(&mut old, "molotov_lit");
    let a = give(&mut old, "acidbomb");
    let inc = give(&mut old, "grenade_inc");
    let fc = give(&mut old, "firecracker");
    let fcp = give(&mut old, "firecracker_pack");
    assert!(old.item_uses().into_iter().all(|u| u.item != m
        && u.item != a
        && u.item != inc
        && u.item != fc
        && u.item != fcp));
    assert_eq!(
        old.apply(Action::Throw {
            id: m,
            target: at(9, 7)
        }),
        Outcome::Thrown
    );
    assert_eq!(old.instance(m).unwrap().position, Some(at(9, 7)));
    assert_eq!(
        old.apply(Action::Throw {
            id: a,
            target: at(8, 7)
        }),
        Outcome::Thrown
    );
    assert_eq!(old.instance(a).unwrap().position, Some(at(8, 7)));
    assert!(field_squares(&old, FieldKind::Fire).is_empty());
    assert!(field_squares(&old, FieldKind::Acid).is_empty());
}

/// Light or arm the bomb `id` from the use menu and give its item.
fn armed(w: &mut World<'_>, id: &str, turns: Option<u16>) -> u64 {
    let bomb = give(w, id);
    let slot = slot_for(w, bomb, "transform");
    assert_eq!(w.use_asks_timer(bomb, slot), turns.is_some(), "{id}");
    let report = match turns {
        Some(turns) => w.use_item_timed(bomb, slot, turns).unwrap(),
        None => w.use_item(bomb, slot).unwrap(),
    };
    assert_ne!(report.before, report.after, "{id}");
    assert!(w.fuse_burning(bomb), "{id}");
    bomb
}

/// What: every bomb of BN's data that a hand can arm counts down in the hand
/// and goes off, and each lit one saves and loads. Why: the use menu refused
/// all of them, so a bomb worked only as a throw. How: arm one of each on a
/// new floor, take the fuse from `target_charges` and one turn more (BN takes
/// the first charge in the second turn), and reload right after the arming.
#[test]
fn every_bomb_is_armed_by_hand_and_goes_off() {
    let mut seen = 0;
    for def in data().item_definitions() {
        let rule = def.uses.values().find_map(|a| match &a.rule {
            crt_core::UseRule::Transform(rule) if rule.active => Some(rule),
            _ => None,
        });
        let Some(rule) = rule else { continue };
        let to = data().item_definition(&rule.target).unwrap();
        let bomb = to.uses.values().any(|a| a.action == "explosion");
        if !bomb || def.id.starts_with("debug_") {
            continue;
        }
        seen += 1;
        let mut w = open(Wave::CURRENT, 5);
        give(&mut w, "lighter");
        let base = w.clone();
        let id = armed(&mut w, &def.id, rule.set_timer.then_some(4));
        let left = w.charge_stats(id).unwrap().fuse;
        match (rule.set_timer, rule.target_charges) {
            (true, _) => assert_eq!(left, 5, "{}", def.id),
            (_, Some(charges)) => assert_eq!(u32::from(left), charges + 1, "{}", def.id),
            // BN draws the fuse of the makeshift grenade from 2 to 7.
            _ => assert!((3..=8).contains(&left), "{}: {left}", def.id),
        }
        let mut again = reload_from(&base, &w);
        assert_eq!(again.charge_stats(id), w.charge_stats(id), "{}", def.id);
        // The answer of a lit bomb is one more line of the use menu.
        let lit = w.item_uses().into_iter().find(|u| u.item == id);
        assert_eq!(lit.unwrap().denial, Some(UseDenial::Ticking), "{}", def.id);
        // Get rid of it: a throw, or a drop of what is too heavy to throw.
        for world in [&mut w, &mut again] {
            let target = at(3, 7);
            if world.throw_preview(id, target).is_ok() {
                assert_eq!(world.apply(Action::Throw { id, target }), Outcome::Thrown);
            } else {
                let position = world.player();
                assert!(matches!(
                    world.apply(Action::Drop {
                        id,
                        count: 1,
                        position
                    }),
                    Outcome::Dropped(_)
                ));
            }
            assert!(world.instance(id).unwrap().position.is_some(), "{}", def.id);
            assert!(world.fuse_burning(id), "{} went out", def.id);
            for _ in 0..u32::from(left) {
                if world.hp() > 0 {
                    world.advance_time(100).unwrap();
                }
            }
            assert!(world.instance(id).is_none(), "{} is a dud", def.id);
        }
    }
    assert_eq!(seen, 30);
}

/// What: the news of a blast has its squares, none behind a wall, and is gone
/// after the next action. Why: a client draws the fire of BN from it and must
/// not learn what lies out of sight. How: let a grenade go off in front of a
/// wall, an EMP in the open, then wait once.
#[test]
fn a_blast_shows_only_the_squares_in_sight() {
    use crt_core::BlastKind;
    let mut rows = vec![".".repeat(15); 15];
    rows[4] = "#".repeat(15);
    let mut w = yard(Wave::CURRENT, rows, 9);
    let id = armed(&mut w, "grenade", None);
    let target = at(7, 5);
    assert_eq!(w.apply(Action::Throw { id, target }), Outcome::Thrown);
    while w.fuse_burning(id) {
        assert!(w.blast_sights().is_empty());
        w.apply(Action::Wait);
    }
    let [sight] = w.blast_sights() else {
        panic!("{:?}", w.blast_sights());
    };
    assert_eq!(sight.kind, BlastKind::Fire);
    assert_eq!(
        (sight.radius, sight.fragment_range, sight.flames),
        (2, 7, 3)
    );
    assert_eq!(sight.squares[0], sight.center);
    let all = sight.squares.iter().chain(&sight.fragments);
    assert!(all.clone().count() > 20);
    for p in all {
        assert!(p.y >= 4, "a square behind the wall: {p:?}");
    }
    let mut w = open(Wave::CURRENT, 9);
    w.enable_robot_pulses(1).unwrap();
    let id = armed(&mut w, "grenade_emp", None);
    while w.fuse_burning(id) {
        w.apply(Action::Wait);
    }
    assert_eq!(w.blast_sights().len(), 1);
    assert_eq!(w.blast_sights()[0].kind, BlastKind::Emp);
    assert_eq!(w.blast_sights()[0].radius, 4);
    w.apply(Action::Wait);
    assert!(w.blast_sights().is_empty());
}

/// What: a blast that burns into view around a corner does not tell where its
/// middle is. Why: clients receive this square, and hidden places must not
/// reach them. How: throw a grenade through a gap, step aside until the wall
/// hides it, and compare the reported middle with the bomb.
#[test]
fn a_hidden_middle_of_a_blast_is_not_told() {
    let mut rows = vec![".".repeat(15); 15];
    rows[4] = format!("{0}.{0}", "#".repeat(7));
    // Three squares behind the gap not even its own fire shows the bomb.
    let thrown = (1..60).find_map(|seed| {
        let mut w = yard(Wave::CURRENT, rows.clone(), seed);
        let id = armed(&mut w, "grenade", None);
        let target = at(7, 1);
        assert_eq!(w.apply(Action::Throw { id, target }), Outcome::Thrown);
        let bomb = w.active_explosives()[0].position;
        (bomb == target).then_some((w, id, bomb))
    });
    let (mut w, id, bomb) = thrown.expect("a throw that hits");
    for _ in 0..3 {
        let step = Action::Step(crt_core::Direction::West);
        assert_eq!(w.apply(step), Outcome::Moved);
    }
    assert!(!w.can_see(bomb));
    while w.fuse_burning(id) {
        w.apply(Action::Wait);
    }
    let [sight] = w.blast_sights() else {
        panic!("{:?}", w.blast_sights());
    };
    assert_ne!(sight.center, bomb);
    let mut all = sight.squares.iter().chain(&sight.fragments);
    assert!(all.clone().any(|p| *p == sight.center));
    assert!(all.all(|p| *p != bomb));
}

/// What: the blast that kills the survivor is shown, and so are those that it
/// sets off, still without a square behind the wall. Why: BN draws a blast
/// without asking who is alive. How: hold a grenade beside a wall until it
/// kills, with explosive bolts on the squares around.
#[test]
fn a_deadly_blast_and_those_after_it_are_shown() {
    let mut rows = vec![".".repeat(15); 15];
    rows[5] = "#".repeat(15);
    let mut w = yard(Wave::CURRENT, rows, 9);
    let bolts = [at(6, 7), at(8, 7)];
    for p in bolts {
        w.place_item_by_id(p, "bolt_explosive", 5).unwrap();
    }
    let bomb = armed(&mut w, "grenade", None);
    while w.fuse_burning(bomb) {
        w.apply(Action::Wait);
    }
    assert_eq!(w.hp(), 0);
    let centers: Vec<_> = w.blast_sights().iter().map(|b| b.center).collect();
    assert_eq!(centers[0], HOME);
    assert!(centers.len() > 1, "nothing after the deadly blast");
    assert!(
        centers[1..].iter().all(|p| bolts.contains(p)),
        "{centers:?}"
    );
    for sight in w.blast_sights() {
        for p in sight.squares.iter().chain(&sight.fragments) {
            assert!(p.y >= 5, "a square behind the wall: {p:?}");
        }
    }
}

/// What: a blast that goes off out of sight after the death does not tell its
/// place. Why: a dead survivor's client keeps its map, and no hidden square may
/// reach it. How: a held grenade kills and sets off bolts in a gap of the wall,
/// and those set off bolts behind the wall.
#[test]
fn a_hidden_blast_after_the_death_is_not_told() {
    let mut rows = vec![".".repeat(15); 15];
    rows[5] = format!("{}.{}", "#".repeat(8), "#".repeat(6));
    let mut w = yard(Wave::CURRENT, rows, 9);
    let hidden = at(7, 4);
    for p in [at(8, 6), at(8, 5), hidden] {
        w.place_item_by_id(p, "bolt_explosive", 5).unwrap();
    }
    let behind = |w: &World<'_>| -> u16 {
        let bolts = w.instances().filter(|i| i.position == Some(hidden));
        bolts.filter_map(|i| w.pack_charges(i.id)).sum()
    };
    assert!(!w.can_see(hidden));
    let before = behind(&w);
    let bomb = armed(&mut w, "grenade", None);
    while w.fuse_burning(bomb) {
        w.apply(Action::Wait);
    }
    assert_eq!(w.hp(), 0);
    assert!(behind(&w) < before, "the hidden bolts did not go off");
    assert!(w.blast_sights().len() > 1);
    for sight in w.blast_sights() {
        let mut all = sight.squares.iter().chain(&sight.fragments);
        assert!(all.clone().any(|p| *p == sight.center));
        assert!(all.all(|p| *p != hidden), "{:?}", sight.center);
    }
}

/// What: a flashbang shows a ring of 8 squares and is heard as a boom, and
/// its ticks are heard before that. Why: BN draws this ring in white and plays
/// `flashbang`. How: hold one until it goes off.
#[test]
fn a_flash_shows_its_ring_and_is_heard() {
    use crt_core::{BlastKind, BombSound};
    let mut w = open(Wave::CURRENT, 9);
    let id = armed(&mut w, "flashbang", None);
    let mut ticks = 0;
    while w.fuse_burning(id) {
        let cries = w.bomb_cries().iter();
        ticks += cries
            .filter(|c| matches!(c.sound, BombSound::Tick(_)))
            .count();
        w.apply(Action::Wait);
    }
    assert!(ticks > 0);
    let rings: Vec<_> = w
        .blast_sights()
        .iter()
        .map(|b| (b.kind, b.radius))
        .collect();
    assert_eq!(rings, [(BlastKind::Flash, 8)]);
    assert!(w.bomb_cries().iter().any(|c| c.sound == BombSound::Flash));
}

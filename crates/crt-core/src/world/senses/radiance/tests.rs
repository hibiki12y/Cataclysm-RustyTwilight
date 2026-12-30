use super::*;
use crate::{catalog::checkout::data, map::Cell, Calendar, FieldKind, Wave};

const WIDTH: u16 = 40;

fn at(x: u16) -> Point {
    Point { x, y: 1 }
}

/// Midnight on an open road, three squares wide. The survivor stands at its
/// west end with a flashlight.
fn road(wave: Wave) -> World<'static> {
    let data = data();
    let ground = Cell {
        terrain: data.terrain("t_pavement").unwrap(),
        furniture: None,
    };
    let map = Map::from_cells(data, WIDTH, 3, vec![ground; usize::from(WIDTH) * 3]);
    let mut world = World::new(map, at(0)).unwrap();
    world.enable_wave(wave).unwrap();
    let midnight = Calendar::new(0, 0, 30).unwrap();
    world.enable_environment(midnight, 7).unwrap();
    world.enable_senses(midnight).unwrap();
    world.senses.as_mut().unwrap().light_on = true;
    veil_sky(&mut world, 1.);
    world
}

fn veil_sky(world: &mut World<'_>, sight_penalty: f32) {
    let sky = world.environment.as_mut().unwrap().current.as_mut();
    sky.unwrap().sight_penalty = sight_penalty;
}

fn shown(world: &World<'_>) -> usize {
    (1..WIDTH).filter(|&x| world.can_see(at(x))).count()
}

/// What: rain and smoke shorten the light of a flashlight and a shadow field
/// darkens its own square. Why: older games let a lamp shine through both and
/// ignore the shadow. How: change the weather or lay a field on the same road
/// and compare what the survivor sees and how bright a square is.
#[test]
fn rain_smoke_and_shadows_change_the_light_of_a_game() {
    let clear = road(Wave::CURRENT);
    assert_eq!(shown(&clear), 21);
    let mut rain = road(Wave::CURRENT);
    veil_sky(&mut rain, 1.3);
    assert!(shown(&rain) < 21);
    assert!(rain.light_at(at(5)) < clear.light_at(at(5)));

    let mut smoke = road(Wave::CURRENT);
    for y in 0..3 {
        let wall = Point { x: 3, y };
        smoke.place_field(wall, "fd_smoke", 3).unwrap();
    }
    assert!(smoke.light_at(at(5)) < clear.light_at(at(5)));
    assert!(shown(&smoke) < 21);

    let shadowed = |wave| {
        let mut world = road(wave);
        let bright = world.light_at(at(2));
        world.add_field(at(2), FieldKind::Shadow, 1).unwrap();
        (bright, world.light_at(at(2)), world.light_at(at(3)))
    };
    let (bright, dark, beside) = shadowed(Wave::CURRENT);
    assert!(dark < 10 && dark < beside && beside < bright);
}

/// What: games of the two public releases before this light keep theirs. Why:
/// their worlds go on, and a replay must not change. How: rain, smoke and a
/// shadow field on the road leave the light of the flashlight as it was.
#[test]
fn earlier_games_keep_their_light() {
    for release in ["0.212.0", "0.213.0", "0.214.0", "0.215.0", "0.216.0"] {
        let game = || road(Wave::of_release(release).unwrap());
        let clear = game();
        let mut rain = game();
        veil_sky(&mut rain, 1.3);
        let mut fields = game();
        fields.place_field(at(3), "fd_smoke", 3).unwrap();
        fields.add_field(at(2), FieldKind::Shadow, 1).unwrap();
        for x in 0..WIDTH {
            assert_eq!(rain.light_at(at(x)), clear.light_at(at(x)), "{release} {x}");
            assert_eq!(
                fields.light_at(at(x)),
                clear.light_at(at(x)),
                "{release} {x}"
            );
        }
    }
}

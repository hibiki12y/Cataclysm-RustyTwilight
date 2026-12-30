use crate::{
    work::{Order, Target, Worker},
    Action, Calendar, Catalog, Direction, MapSpec, Outcome, Point, Survivor, Wave, World,
    WorldSnapshot,
};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

const HERE: Point = Point { x: 1, y: 1 };
const BARS: Point = Point { x: 2, y: 1 };
const CELL: Point = Point { x: 3, y: 1 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

/// A cell behind bars, and a survivor with these mutations in front of it.
fn jail(wave: Wave, mutations: &[&str]) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["..#..", "..\"..", "..#.."], "fill_ter": "t_floor",
        "terrain": {"#": "t_wall", "\"": "t_bars"},
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_settlement(Calendar::new(0, 12, 14).unwrap())
        .unwrap();
    w.enable_mutations(mutations).unwrap();
    w
}

/// Whether the bars offer the way through, and the reason against it.
fn way(w: &World<'_>) -> Option<Result<(), String>> {
    let offer = w
        .examine_offers(BARS)
        .into_iter()
        .find(|o| o.job.id == "slip_bars")?;
    Some(offer.plan.map(|_| ()).map_err(|why| why.en))
}

fn slip(w: &mut World<'static>) {
    let order = Order {
        worker: Worker::Survivor,
        target: Target::Square(BARS),
        pick: String::new(),
        tool: None,
        answer: Default::default(),
    };
    w.start_work("slip_bars", order, u32::MAX).unwrap();
}

/// What: a body without a shape gets into the cell. Why: BN `iexamine::bars`
/// puts it between the bars in two seconds, from where it walks on. How: slip
/// in, save and load between the bars, then step out on the far side. Nobody
/// can step back into them.
#[test]
fn an_amorphous_body_slips_between_the_bars() {
    let mut w = jail(Wave::CURRENT, &["AMORPHOUS"]);
    assert_eq!(way(&w), Some(Ok(())));
    slip(&mut w);
    assert_eq!((w.player(), w.elapsed_moves()), (BARS, 200));
    let saved = serde_json::to_string(&w.snapshot().unwrap()).unwrap();
    let saved: WorldSnapshot = serde_json::from_str(&saved).unwrap();
    let mut again = jail(Wave::CURRENT, &["AMORPHOUS"]);
    again.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    assert_eq!(again.player(), BARS);
    assert!(again.walking_route(CELL).is_some());
    again.apply(Action::Step(Direction::East));
    assert_eq!(again.player(), CELL);
    again.apply(Action::Step(Direction::West));
    assert_eq!(again.player(), CELL);
}

/// What: the bars hold everybody else. Why: only the mutation makes the way,
/// and a game of an older release keeps its rules. How: ask for the offer
/// without the mutation, in an old game, and with a monster in the way.
#[test]
fn bars_hold_a_body_with_a_shape() {
    assert_eq!(way(&jail(Wave::CURRENT, &[])), None);
    let old = Wave::of_release("0.211.0").unwrap();
    assert_eq!(way(&jail(old, &["AMORPHOUS"])), None);

    // Rigid armor on the torso, the head and the feet catches on the bars.
    let mut w = jail(Wave::CURRENT, &["AMORPHOUS"]);
    let gear = ["armor_plate", "helmet_plate", "boots_plate"].map(|name| {
        let kind = data().item_kind(name).unwrap();
        (name, w.give_starting_item(kind).unwrap())
    });
    for (name, id) in gear {
        assert_eq!(way(&w), Some(Ok(())), "before {name}");
        let worn = w.apply(Action::ToggleInstance(id));
        assert!(matches!(worn, Outcome::Worn(_)), "{name}: {worn:?}");
    }
    assert!(way(&w).unwrap().is_err());
}

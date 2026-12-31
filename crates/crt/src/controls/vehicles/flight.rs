//! The words of BN for going up and down, and for the end of a fall.
use crate::{
    controls::{Mode, Session},
    messages::Message,
    view::{marks::Tone, names::said_languages, Language},
};
use crt_core::{
    vehicles::{Blocker, ClimbRefusal},
    Direction, World,
};

fn side(language: Language, direction: Direction) -> &'static str {
    use Direction::*;
    let (ko, en) = match direction {
        North => ("북쪽", "north"),
        NorthEast => ("북동쪽", "northeast"),
        East => ("동쪽", "east"),
        SouthEast => ("남동쪽", "southeast"),
        South => ("남쪽", "south"),
        SouthWest => ("남서쪽", "southwest"),
        West => ("서쪽", "west"),
        NorthWest => ("북서쪽", "northwest"),
    };
    language.text(ko, en)
}

fn blocker(world: &World<'_>, by: &Blocker, language: Language) -> String {
    let data = world.map().catalog();
    match by {
        Blocker::Ceiling => language.text("천장", "ceiling").to_owned(),
        Blocker::Place(id) => {
            let place = data.terrain(id).or_else(|| data.furniture(id));
            place.map_or_else(
                || id.clone(),
                |def| language.terrain_or_furniture_name(def).to_owned(),
            )
        }
        Blocker::Vehicle(id) => world.vehicle(*id).map_or_else(String::new, |v| {
            language.vehicle_name(world, v).into_owned()
        }),
        Blocker::Monster(id) => language.monster_name_by_id(data, id).to_owned(),
        Blocker::Person(name) => name.clone(),
    }
}

/// `check_heli_ascend`, `check_heli_descend` and `handle_action`.
pub(super) fn refusal(world: &World<'_>, refusal: &ClimbRefusal) -> Message {
    let (ko, en) = match refusal {
        ClimbRefusal::NoLift => (
            "이륙하려면 프로펠러가 필요합니다!",
            "You need a propeller to take off!",
        ),
        ClimbRefusal::Weak => (
            "기체가 충분한 양력을 얻지 못하고 있습니다!",
            "The craft struggles to generate enough lift!",
        ),
        ClimbRefusal::Landed => ("이미 착지해있습니다!", "You are already landed!"),
        ClimbRefusal::Obstacle => (
            "아래에 장애물이 있을 때 착지하려는 것은 위험할 수 있습니다.",
            "It would be unsafe to try and land when there are obstacles below you.",
        ),
        ClimbRefusal::Slope => (
            "평평하지 않은 장소에서 이륙하려는 것은 위험할 수 있습니다.",
            "It would be unsafe to try and take off from an uneven surface.",
        ),
        ClimbRefusal::Limit => (
            "더 높이 올라가려는 것은 위험할 수 있습니다.",
            "It would be unsafe to try and ascend further.",
        ),
        ClimbRefusal::Towing => (
            "견인줄을 풀기 전에는 이륙할 수 없습니다.",
            "You cannot take off with a tow line attached.",
        ),
        ClimbRefusal::Blocked { by, side: at } => {
            let [ko, en] = said_languages();
            let name = |language| blocker(world, by, language);
            let text = match at {
                None => [
                    format!("머리 위 {}에 가로막혀 상승할 수 없습니다.", name(ko)),
                    format!("Your ascent is blocked by {} directly above you.", name(en)),
                ],
                Some(at) => [
                    format!(
                        "{}의 {}에 가로막혀 상승할 수 없습니다.",
                        side(ko, *at),
                        name(ko)
                    ),
                    format!(
                        "Your ascent is blocked by {} to your {}.",
                        name(en),
                        side(en, *at)
                    ),
                ],
            };
            return Message::new(Tone::Warn, &text[0], &text[1]);
        }
    };
    Message::new(Tone::Warn, ko, en)
}

impl Session<'_> {
    /// Whether this key of the vehicle menu brings down a plane, which only
    /// its speed keeps in the air. BN asks about it. The engine of a moving
    /// vehicle cannot be turned off, so that key needs no question.
    pub(crate) fn lets_go(&self, key: char) -> bool {
        let world = &self.mission.world;
        self.mode == Mode::Vehicle
            && key == '0'
            && !world.passenger_only()
            && world
                .boarded_vehicle()
                .and_then(|v| world.flight_report(v.id))
                .is_some_and(|craft| craft.flying && craft.takeoff > 0)
    }

    pub(super) fn tell_climb(&mut self, up: bool) {
        let (ko, en) = if up {
            (
                "차량 고도를 상승시킵니다.",
                "You steer the vehicle into an ascent.",
            )
        } else {
            (
                "차량 고도를 하강시킵니다.",
                "You steer the vehicle into a descent.",
            )
        };
        self.tell(Message::new(Tone::Good, ko, en));
    }

    /// The end of a fall in the last action. True if there was one.
    pub(super) fn tell_plunge(&mut self) -> bool {
        let world = &self.mission.world;
        let Some(fall) = world.plunge() else {
            return false;
        };
        let Some(v) = world.vehicle(fall.vehicle) else {
            return false;
        };
        let [ko, en] = said_languages().map(|l| l.vehicle_name(world, v).into_owned());
        let floors = fall.floors;
        let mut ko = format!("{ko}이(가) {floors}층 아래로 추락했습니다.");
        let mut en = format!(
            "The {en} falls {floors} floor{}.",
            if floors == 1 { "" } else { "s" }
        );
        if fall.broken > 0 {
            ko.push_str(&format!(" 부품 {}개가 부서졌습니다.", fall.broken));
            en.push_str(&format!(" {} parts break.", fall.broken));
        }
        if fall.thrown {
            ko.push_str(" 충격으로 좌석에서 튕겨 나갑니다.");
            en.push_str(" The impact throws you out of your seat.");
        }
        self.tell(Message::new(Tone::Warn, &ko, &en));
        true
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        client::tests::{assert_same, checkout},
        controls::{panels::tests::replayed, Notice, Session},
        mission::Start,
        view::{Language, View},
    };
    use crt_core::{vehicles::VehicleAction, Direction, MapSpec, Point, Survivor, Wave, World};
    use serde_json::json;

    /// Somebody at the controls of a running helicopter on an open field.
    fn pilot() -> Session<'static> {
        pilot_of("SmallFlier1", Point { x: 20, y: 20 }, Direction::North)
    }

    fn pilot_of(craft: &str, at: Point, facing: Direction) -> Session<'static> {
        let (data, maps) = checkout();
        let start = Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        let mut initial = start.build(data, Some(maps)).unwrap();
        let rows = vec![".".repeat(60); 60];
        let spec: MapSpec =
            serde_json::from_value(json!({"rows": rows, "fill_ter": "t_pavement"})).unwrap();
        let beside =
            (at.y - 4..at.y + 5).flat_map(|y| (at.x - 4..at.x + 5).map(move |x| Point { x, y }));
        initial.world = beside
            .into_iter()
            .find_map(|player| {
                let mut world = World::new(spec.build(data).unwrap(), player).unwrap();
                world.enable_wave(Wave::CURRENT).unwrap();
                world.set_survivor(Survivor::new(data)).unwrap();
                world.enable_injuries().unwrap();
                world.enable_combat().unwrap();
                world.enable_ranged().unwrap();
                let clock = initial.calendar().unwrap();
                world.enable_senses(clock).unwrap();
                world.enable_settlement(clock).unwrap();
                let parts = data.vehicle_catalog().unwrap();
                world.enable_vehicles(parts, clock).unwrap();
                let id = world.spawn_vehicle(craft, at, facing, 100).ok()?;
                world.vehicle_action(id, VehicleAction::Board).ok()?;
                world.vehicle_action(id, VehicleAction::Start).unwrap();
                Some(world)
            })
            .unwrap();
        Session::new(initial)
    }

    fn last(game: &Session, language: Language) -> String {
        let (_, entry) = game.visible_messages().next().unwrap();
        entry.message.text(language).to_owned()
    }

    /// What: the stair keys at the controls take a helicopter up and down,
    /// with the words of BN, and the screen shows altitude and lift. Why: BN
    /// uses its level keys for this, and the browser sends the same keys. How:
    /// down on the ground, up twice, forward, down, and then a replay.
    #[test]
    fn the_level_keys_fly() {
        let mut game = pilot();
        let before = game.mission.world.elapsed_moves();
        game.key('[').unwrap();
        let Some(Notice::Kept(said)) = &game.notice else {
            panic!("a refusal tells why");
        };
        assert_eq!(said.text(Language::En), "You are already landed!");
        assert_eq!(game.mission.world.elapsed_moves(), before);
        assert_eq!(game.commands(), "", "nothing to replay");
        let mut game = pilot();
        game.key(']').unwrap();
        assert_eq!(game.mission.world.map().elevation(), 1);
        assert_eq!(
            last(&game, Language::En),
            "You steer the vehicle into an ascent."
        );
        assert_eq!(last(&game, Language::Ko), "차량 고도를 상승시킵니다.");
        assert_eq!(game.mission.world.elapsed_moves(), before + 100);
        for key in [']', 'w', '5', '['] {
            game.key(key).unwrap();
        }
        assert_eq!(game.mission.world.map().elevation(), 1);
        for (language, words) in [
            (Language::En, ["Altitude 1", "Lift"]),
            (Language::Ko, ["고도 1", "양력"]),
        ] {
            let view = View {
                language,
                color: false,
            };
            game.key('$').unwrap();
            let frame = view.frame(&game, 80, 24);
            for word in words {
                assert!(frame.contains(word), "{word}: {frame}");
            }
            game.key('$').unwrap();
        }
        assert_same(&game, &replayed(&game), "flight");
    }

    /// What: the vehicle window names the mass and the lift, before the engine
    /// runs too, and for a plane the speed at which it leaves the ground. Why:
    /// BN shows there whether a craft can fly at all. How: open the window of
    /// a parked plane and of a running helicopter.
    #[test]
    fn the_vehicle_window_names_the_lift() {
        let lines = |game: &Session, language| -> Vec<String> {
            let v = game.mission.world.boarded_vehicle().unwrap();
            super::super::inspection::flight_lines(&game.mission.world, v.id, language)
        };
        let game = pilot();
        let [mass, lift] = &lines(&game, Language::En)[..] else {
            panic!("a helicopter needs no run");
        };
        assert!(mass.starts_with("Mass "), "{mass}");
        assert!(lift.starts_with("Maximum Lift (act/idle) "), "{lift}");
        assert!(lift.ends_with("/0 kg"), "{lift}");
        let mut game = pilot_of("plane_small", Point { x: 9, y: 45 }, Direction::East);
        let world = &mut game.mission.world;
        world.vehicle_action(1, VehicleAction::Stop).unwrap();
        let lines = lines(&game, Language::Ko);
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines[2].starts_with("이륙 속도 "), "{lines:?}");
    }

    /// What: waiting at the controls of a helicopter that hangs in the air
    /// takes a turn, and it stays there. Letting it go asks nothing, because
    /// its rotors carry it on. Why: only a plane falls without a pilot.
    #[test]
    fn a_hovering_pilot_can_wait_and_let_go() {
        let mut game = pilot();
        game.key(']').unwrap();
        let before = game.mission.world.elapsed_moves();
        game.key('5').unwrap();
        assert_eq!(game.mission.world.elapsed_moves(), before + 100);
        game.key('$').unwrap();
        assert!(!game.lets_go('0'));
        game.key('0').unwrap();
        assert!(game.mission.world.passenger_only());
        game.cancel();
        assert_eq!(game.mission.world.map().elevation(), 1);
        assert_same(&game, &replayed(&game), "a passenger");
    }

    /// What: the pilot of a flying plane is asked before letting go of the
    /// controls. Why: BN asks, because the plane then crashes. How: take off,
    /// press the key, answer no and then yes, and wait for the crash. A no
    /// costs nothing, and a replay of the crash ends the same.
    #[test]
    fn a_plane_asks_before_it_loses_its_pilot() {
        use crate::client::{tests::Table, Command, Input, Question};
        let mut game = pilot_of("plane_small", Point { x: 9, y: 45 }, Direction::East);
        while game.mission.world.climb_refusal(1, true).is_some() {
            game.key('w').unwrap();
        }
        game.key(']').unwrap();
        assert_eq!(game.mission.world.map().elevation(), 1);
        let mut table = Table::new(&game);
        table.press(Input::Char('$'), &mut game);
        let before = game.commands().to_owned();
        table.press(Input::Char('0'), &mut game);
        assert_eq!(game.question, Some(Question::LetGo('0')));
        table.done(Command::Answer { yes: false }, &mut game);
        assert_eq!(game.commands(), before);
        table.press(Input::Char('0'), &mut game);
        table.done(Command::Answer { yes: true }, &mut game);
        assert!(game.mission.world.passenger_only());
        game.cancel();
        for _ in 0..12 {
            if game.mission.world.map().elevation() > 0 {
                game.key('.').unwrap();
            }
        }
        assert_eq!(game.mission.world.map().elevation(), 0);
        assert_same(&game, &replayed(&game), "a crash");
    }

    /// What: a car says that it needs a propeller. Why: BN tells this to
    /// everybody who presses the level key at the controls of one.
    #[test]
    fn refusals_have_the_words_of_bn() {
        use crt_core::vehicles::{Blocker, ClimbRefusal};
        let game = pilot();
        let said = |why: &ClimbRefusal| {
            let message = super::refusal(&game.mission.world, why);
            [Language::En, Language::Ko].map(|l| message.text(l).to_owned())
        };
        assert_eq!(
            said(&ClimbRefusal::NoLift),
            [
                "You need a propeller to take off!",
                "이륙하려면 프로펠러가 필요합니다!"
            ]
        );
        let roof = ClimbRefusal::Blocked {
            by: Blocker::Ceiling,
            side: None,
        };
        assert_eq!(
            said(&roof),
            [
                "Your ascent is blocked by ceiling directly above you.",
                "머리 위 천장에 가로막혀 상승할 수 없습니다."
            ]
        );
        let tree = ClimbRefusal::Blocked {
            by: Blocker::Place("t_tree".into()),
            side: Some(Direction::East),
        };
        let [en, ko] = said(&tree);
        assert_eq!(en, "Your ascent is blocked by oak tree to your east.");
        assert!(ko.starts_with("동쪽의 "), "{ko}");
    }
}

//! What the player's desk adds to a picture: the previewed route, the choice
//! of a save slot and the last refusal. It belongs to one front end and is
//! never saved. It holds no file path, no error text and no time.

use crt_core::Point;
use serde::Serialize;

use super::{
    slots::{Action, Slots},
    walk::Walk,
    Refused, Reply,
};
use crate::messages::Message;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Status {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route: Option<Route>,
    /// A route to a neighboring area already uses the web scene's coordinates.
    #[serde(skip)]
    pub window_route: bool,
    /// An overmap walk may have been selected from a private map search.
    #[serde(skip)]
    pub private_route: bool,
    pub slots: SlotState,
    /// Why the last command did nothing. The next accepted one removes it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused: Option<Refused>,
}

/// A walk that the player previews or has started.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Route {
    pub target: Point,
    /// The squares of the actions that are left. A closed door is in it
    /// twice, first to open it. Every square was seen before.
    pub steps: Vec<Point>,
    /// Started: the front end sends Stride until the route ends.
    pub moving: bool,
    /// Owner-only revision of a paused overmap walk's stop question.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirm_stop: Option<u32>,
    /// The words of that question, which can name an enemy in sight.
    #[serde(skip)]
    pub stop_text: Option<Message>,
    /// The same words in the language of the snapshot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_question: Option<String>,
}

/// The save slots by their number from zero.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct SlotState {
    /// Save writes this slot while no other one is selected.
    pub active: usize,
    /// The slot screen is open and covers the game.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<usize>,
    /// Save or Load has to be sent again before the slot is overwritten or
    /// read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending: Option<Action>,
    /// Which slots have a file. Only known while the slot screen is open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used: Option<[bool; 4]>,
}

/// `last` is the reply to the last command that was not ignored.
pub(crate) fn status(slots: &Slots, walk: Option<&Walk>, last: Option<&Reply>) -> Status {
    let walk = Walk::shown(walk);
    Status {
        window_route: walk.is_some_and(|walk| walk.window.is_some()),
        private_route: walk.is_some_and(Walk::is_chart_walk),
        route: walk.map(|walk| Route {
            target: walk.target,
            steps: walk.steps.iter().map(|&(_, at)| at).collect(),
            moving: walk.due.is_some(),
            confirm_stop: walk.stop_question().map(|asked| asked.serial),
            stop_text: walk.stop_question().map(|asked| asked.text.clone()),
            stop_question: None,
        }),
        slots: SlotState {
            active: slots.active,
            selected: slots.selected,
            pending: slots.pending,
            // Looking at the disk for every picture would be a waste.
            used: slots
                .selected
                .map(|_| std::array::from_fn(|i| slots.paths[i].exists())),
        },
        refused: match last {
            Some(Reply::Refused(refusal)) => Some(refusal.kind),
            _ => None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{assert_same, campaign, encode, Table};
    use super::*;
    use crate::{
        controls::Session,
        mission::CampaignRules,
        tests::traps::imported_hazards,
        view::{snapshot::Snapshot, Language, View},
    };
    use serde_json::{from_value, json, Value};
    use unicode_width::UnicodeWidthStr;

    /// A front end in another process. It sends commands as JSON and knows
    /// nothing about the game except the JSON of the last snapshot.
    struct Remote {
        table: Table,
        game: Session<'static>,
        last: Option<Reply>,
    }

    impl Remote {
        fn new(game: Session<'static>) -> Self {
            Self {
                table: Table::new(&game),
                game,
                last: None,
            }
        }

        fn send(&mut self, cmd: Value) -> Value {
            let reply = self.table.send(from_value(cmd).unwrap(), &mut self.game);
            if !matches!(reply, Reply::Ignored) {
                self.last = Some(reply);
            }
            self.look()
        }

        fn click(&mut self, at: &Value) -> Value {
            self.send(json!({"cmd": "click", "x": at["x"], "y": at["y"], "button": "primary"}))
        }

        /// The status is the same in both languages, and no snapshot tells
        /// where the files are.
        fn look(&self) -> Value {
            let status = || {
                let walk = self.table.walk.as_ref();
                status(&self.table.slots, walk, self.last.as_ref())
            };
            let [ko, en] = [Language::Ko, Language::En].map(|language| {
                serde_json::to_value(Snapshot::new(&self.game, status(), language)).unwrap()
            });
            assert_eq!(ko["status"], en["status"]);
            let text = ko.to_string();
            for path in &self.table.slots.paths {
                let folder = path.parent().unwrap().to_str().unwrap();
                let name = path.file_name().unwrap().to_str().unwrap();
                assert!(!text.contains(folder) && !text.contains(name), "{name}");
            }
            ko
        }

        /// The terminal draws no route and no slots. Its text has to fit and
        /// must not depend on them.
        fn frames(&self) -> Vec<String> {
            let mut frames = Vec::new();
            for language in [Language::Ko, Language::En] {
                for (cols, rows) in [(56, 21), (80, 24)] {
                    let view = View {
                        language,
                        color: false,
                    };
                    let frame = view.frame(&self.game, cols, rows);
                    assert!(frame.lines().count() <= usize::from(rows), "{frame}");
                    let fits = |line: &str| line.width() <= usize::from(cols);
                    assert!(frame.lines().all(fits), "{frame}");
                    frames.push(frame);
                }
            }
            frames
        }

        /// Click squares around the survivor until one shows a long route.
        fn preview(&mut self, steps: usize) -> Value {
            let here = self.look()["scene"]["player"]["at"].clone();
            let near = |from: &Value, by: i64| from.as_i64().unwrap() + by;
            for (dx, dy) in (-3..=3).flat_map(|dx| [-3, 3].map(|dy| (dx, dy))) {
                let at = json!({"x": near(&here["x"], dx), "y": near(&here["y"], dy)});
                let shown = self.click(&at);
                let route = &shown["status"]["route"];
                if route["steps"].as_array().is_some_and(|s| s.len() == steps) {
                    assert_eq!(route["target"], at);
                    assert_eq!(route["steps"][steps - 1], at);
                    return shown;
                }
            }
            panic!("no open floor {steps} steps away");
        }
    }

    /// Preview a route, start it, walk, stop halfway, save, load and walk
    /// again, reading only the JSON. A save on the way has the bytes of a
    /// replay of the same keys, so the route leaves nothing in it. The second
    /// round has the rules of an old campaign, which must not change either.
    #[test]
    fn a_route_is_followed_with_commands_and_json_alone() {
        for rules in [CampaignRules::default(), CampaignRules::CombatEffects] {
            let mut remote = Remote::new(campaign(rules, None));
            let (fresh, frames) = (encode(&remote.game), remote.frames());
            assert_eq!(remote.look()["status"], json!({"slots": {"active": 0}}));
            let shown = remote.preview(3);
            let mut route = shown["status"]["route"].clone();
            let target = route["target"].clone();
            assert_eq!(route["moving"], json!(false));
            assert_eq!(remote.frames(), frames);

            route["moving"] = json!(true);
            let shown = remote.send(json!({"cmd": "walk"}));
            assert_eq!(shown["status"]["route"], route);
            assert!(encode(&remote.game) == fresh);
            let shown = remote.send(json!({"cmd": "stride"}));
            assert_eq!(shown["scene"]["player"]["at"], route["steps"][0]);
            route["steps"].as_array_mut().unwrap().remove(0);
            assert_eq!(shown["status"]["route"], route);

            // Saving ends the route. Loading asks once and brings no route.
            let shown = remote.send(json!({"cmd": "save"}));
            assert_eq!(shown["status"], json!({"slots": {"active": 0}}));
            let mut typed = campaign(rules, None);
            typed.replay(remote.game.commands()).unwrap();
            assert_same(&remote.game, &typed, rules);
            let slot = std::fs::read(&remote.table.slots.paths[0]).unwrap();
            assert!(slot == encode(&typed));
            remote.send(json!({"cmd": "slot", "index": 0}));
            remote.send(json!({"cmd": "load"}));
            let shown = remote.send(json!({"cmd": "load"}));
            assert_eq!(shown["status"], json!({"slots": {"active": 0}}));

            for end in ["stop", "back", "walk"] {
                let shown = remote.click(&target);
                assert_eq!(shown["status"]["route"]["moving"], json!(false));
                remote.send(json!({"cmd": "walk"}));
                let shown = remote.send(json!({ "cmd": end }));
                assert_eq!(shown["status"].get("route"), None, "{end}");
            }
            remote.click(&target);
            let mut shown = remote.send(json!({"cmd": "walk"}));
            while shown["status"]["route"]["moving"] == json!(true) {
                shown = remote.send(json!({"cmd": "stride"}));
            }
            assert_eq!(shown["scene"]["player"]["at"], target);
            assert_eq!(shown["status"].get("refused"), None);
            let mut typed = campaign(rules, None);
            typed.replay(remote.game.commands()).unwrap();
            assert_eq!(typed.commands().len(), 3);
            assert_same(&remote.game, &typed, rules);
        }
    }

    /// The planner uses squares that nobody has seen. A client may only get
    /// a route over squares that the map in the same JSON contains, and a
    /// click on an unseen square is refused like one on a wall.
    #[test]
    fn a_route_never_leaves_the_known_map() {
        let mut remote = Remote::new(campaign(CampaignRules::default(), None));
        let shown = remote.look();
        let known: Vec<_> = shown["scene"]["cells"]
            .as_array()
            .unwrap()
            .iter()
            .map(|cell| cell["at"].clone())
            .collect();
        let (mut routes, mut refused) = (0, 0);
        let world = remote.game.mission.world.clone();
        let near = |n: u16| n.saturating_sub(9)..n + 9;
        let Point { x, y } = world.player();
        for at in near(y).flat_map(|y| near(x).map(move |x| Point { x, y })) {
            let walk = Walk::plan(&remote.game, at);
            let at = json!({"x": at.x, "y": at.y});
            if let Some(walk) = &walk {
                let route = status(&remote.table.slots, Some(walk), None).route;
                let steps = serde_json::to_value(route.unwrap().steps).unwrap();
                let steps = steps.as_array().unwrap();
                assert!(steps.iter().all(|step| known.contains(step)), "{at}");
                routes += 1;
            } else if !known.contains(&at)
                && world
                    .walking_route(from_value(at.clone()).unwrap())
                    .is_some()
            {
                if refused == 0 {
                    let shown = remote.click(&at);
                    assert_eq!(shown["status"]["refused"], json!("unreachable"));
                    assert_eq!(shown["status"].get("route"), None);
                }
                refused += 1;
            }
        }
        assert!(routes > 0 && refused > 0, "{routes} {refused}");
    }

    /// Choose a slot, read that it is in use and that Save has to be sent
    /// twice, and do the same for Load. The files are looked at only while
    /// the slot screen is open. An unreadable file gives the code alone.
    #[test]
    fn slots_are_used_with_commands_and_json_alone() {
        let mut remote = Remote::new(campaign(CampaignRules::default(), None));
        let start = encode(&remote.game);
        let slots = |shown: &Value| shown["status"]["slots"].clone();
        let choose = |index: u8| json!({"cmd": "slot", "index": index});
        let empty = [false; 4];
        let shown = remote.send(choose(1));
        assert_eq!(
            slots(&shown),
            json!({"active": 0, "selected": 1, "used": empty})
        );
        let shown = remote.send(json!({"cmd": "save"}));
        assert_eq!(slots(&shown), json!({"active": 1}));

        remote.send(json!({"cmd": "key", "key": "5"}));
        let later = encode(&remote.game);
        let open = json!({
            "active": 1, "selected": 1, "used": [false, true, false, false],
        });
        assert_eq!(slots(&remote.send(choose(1))), open);
        for (cmd, pending, file) in [("save", "write", &start), ("load", "read", &later)] {
            assert_eq!(slots(&remote.send(choose(1))), open);
            let frames = remote.frames();
            let mut asked = open.clone();
            asked["pending"] = json!(pending);
            let shown = remote.send(json!({ "cmd": cmd }));
            assert_eq!(slots(&shown), asked);
            assert_eq!(remote.frames(), frames);
            // Another choice takes the question back.
            assert_eq!(slots(&remote.send(choose(1))), open);
            let slot = std::fs::read(&remote.table.slots.paths[1]).unwrap();
            assert!(slot == *file);
            remote.send(json!({ "cmd": cmd }));
            let shown = remote.send(json!({ "cmd": cmd }));
            assert_eq!(slots(&shown), json!({"active": 1}));
            assert!(encode(&remote.game) == later);
            // Something to lose for the load.
            remote.send(json!({"cmd": "key", "key": "5"}));
            assert!(cmd == "load" || encode(&remote.game) != later);
        }

        std::fs::write(&remote.table.slots.paths[2], "unrelated").unwrap();
        let shown = remote.send(choose(2));
        assert_eq!(slots(&shown)["used"], json!([false, true, true, false]));
        remote.send(json!({"cmd": "load"}));
        let shown = remote.send(json!({"cmd": "load"}));
        assert_eq!(shown["status"]["refused"], json!("slot"));
        let shown = remote.send(json!({"cmd": "slot", "index": null}));
        assert_eq!(shown["status"], json!({"slots": {"active": 1}}));
    }

    /// The code of a refusal stays until the next accepted command. An input
    /// without a meaning is no command, so it does not remove the code.
    #[test]
    fn a_refusal_is_a_code_until_the_next_success() {
        let mut remote = Remote::new(imported_hazards(None, 230, 42));
        let refused = |shown: &Value| shown["status"].get("refused").cloned();
        assert_eq!(refused(&remote.look()), None);
        let before = encode(&remote.game);
        let shown = remote.send(json!({"cmd": "key", "key": "r"}));
        assert_eq!(refused(&shown), Some(json!("not_now")));
        let shown = remote.send(json!({"cmd": "press", "key": "enter"}));
        assert_eq!(refused(&shown), Some(json!("not_now")));
        let shown = remote.send(json!({"cmd": "choose", "panel": "x", "row": 1, "action": "e"}));
        assert_eq!(refused(&shown), Some(json!("gone")));

        // The next square is radioactive, so a started walk stops at once.
        let world = &remote.game.mission.world;
        let east = world.player().neighbor(crt_core::Direction::East).unwrap();
        remote.table.walk = Walk::plan(&remote.game, east);
        assert_eq!(refused(&remote.send(json!({"cmd": "walk"}))), None);
        let shown = remote.send(json!({"cmd": "stride"}));
        assert_eq!(refused(&shown), Some(json!("walk_stopped")));
        assert_eq!(shown["status"].get("route"), None);
        assert!(encode(&remote.game) == before);
        let shown = remote.send(json!({"cmd": "key", "key": "5"}));
        assert_eq!(shown["status"], json!({"slots": {"active": 0}}));
    }
}

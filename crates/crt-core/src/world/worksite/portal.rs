//! The portal at the bottom of the Central Lab and the end of the invasion
//! (BN `iexamine::dimensional_portal`, `game::win`).

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::world::{
    features::subsystem::Subsystem,
    gates,
    work::{Choice, Finish, Job, Plan, Target, Words, Worker},
    World,
};
use crate::Point;

const ACTION: &str = "dimensional_portal";
const PORTAL: &str = "t_dimensional_portal";
const CLOSED: &str = "t_thconc_floor";
/// How far from the examined square the portal closes.
const REACH: u32 = 5;

/// How the survivor ended the invasion.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Victory {
    /// The clock of the world when the portal closed.
    at: u64,
    /// The survivor went into the portal instead of a bomb.
    pub sacrificed: bool,
}

impl Subsystem for Victory {
    fn wave() -> u16 {
        gates::W_PORTAL
    }

    /// A mod can bring a dead survivor back, so a sacrifice does not prove
    /// that the survivor is dead now.
    fn validate(&self, world: &World<'_>, _initial: &World<'_>) -> Result<()> {
        ensure!(self.at <= world.elapsed_moves, "victory in the future");
        Ok(())
    }
}

fn site(world: &World<'_>, worker: Worker, target: &Target) -> Option<Point> {
    let (Worker::Survivor, &Target::Square(at)) = (worker, target) else {
        return None;
    };
    let here = world.player;
    let near = here.x.abs_diff(at.x) <= 1 && here.y.abs_diff(at.y) <= 1;
    (near && world.examine_action(at) == Some(ACTION)).then_some(at)
}

fn gone() -> Words {
    Words::new("이제 할 수 없는 일입니다.", "This cannot be done now.")
}

/// Every kind of bomb that the survivor has can be chosen. Without one the
/// line stays and says what is missing.
pub(in crate::world) const CLOSE: Job = Job {
    id: "portal_close",
    wave: gates::W_PORTAL,
    name: ("이곳에서 닫는다", "Close from here"),
    choices: |world, worker, target| {
        if site(world, worker, target).is_none() {
            return Vec::new();
        }
        let mut choices: Vec<Choice> = Vec::new();
        for (_, id, name) in world.portal_bombs() {
            if choices.iter().all(|c| c.pick != id) {
                choices.push(Choice {
                    pick: id.to_owned(),
                    label: Some(bomb_choice_label(id, name)),
                    ..Choice::default()
                });
            }
        }
        if choices.is_empty() {
            choices.push(Choice::default());
        }
        choices
    },
    plan: |world, order| {
        site(world, order.worker, &order.target).ok_or_else(gone)?;
        let mut matching = world.portal_bombs_of(&order.pick);
        let (used, _) = matching
            .next()
            .ok_or_else(|| Words::new("소형핵을 필요로 합니다", "Requires a nuclear explosive"))?;
        Ok(Plan {
            moves: 0,
            note: world.portal_fuses(used, matching.map(|(id, _)| id)),
        })
    },
    finish: |world, work| {
        let at = site(world, work.order.worker, &work.order.target).context("no portal")?;
        let (id, name) = world
            .portal_bombs_of(&work.order.pick)
            .next()
            .context("no bomb for the portal")?;
        let said = bomb_throw_words(&work.order.pick, name);
        world.dismiss_item(id);
        if world.in_wave(gates::W_PORTAL_SPENT_FUSE) {
            world.tend_fuses();
        }
        world.close_portal(at, false)?;
        Ok(Finish {
            said: vec![said],
            ..Finish::default()
        })
    },
    ..Job::PLAIN
};

fn bomb_choice_label(id: &str, name: &str) -> Words {
    if id == "mininuke_act" {
        return Words::new("소형 핵폭탄 (작동 중)", name);
    }
    match name.strip_suffix(" (armed)") {
        Some(base) => Words::new(format!("{base} (작동 중)"), name),
        None => Words::new(name, name),
    }
}

fn bomb_throw_words(id: &str, name: &str) -> Words {
    if id == "mininuke_act" {
        return Words::new(
            "작동 중인 소형 핵폭탄(을)를 포탈에 던져넣습니다!",
            "You throw the armed mininuke into the portal!",
        );
    }
    let base = name.strip_suffix(" (armed)").unwrap_or(name);
    Words::new(
        format!("작동 중인 {base}(을)를 포탈에 던져넣습니다!"),
        format!("You throw the armed {base} into the portal!"),
    )
}

pub(super) const SACRIFICE: Job = Job {
    id: "portal_sacrifice",
    wave: gates::W_PORTAL,
    name: ("스스로를 희생한다", "Sacrifice yourself"),
    choices: |world, worker, target| {
        site(world, worker, target)
            .map(|_| Choice::default())
            .into_iter()
            .collect()
    },
    plan: |world, order| {
        site(world, order.worker, &order.target).ok_or_else(gone)?;
        Ok(Plan {
            moves: 0,
            note: Some(Words::new(
                "이 선택은 당신을 죽게 하지만, 포탈을 닫을 것입니다.",
                "This will kill you, but close the portal",
            )),
        })
    },
    finish: |world, work| {
        let at = site(world, work.order.worker, &work.order.target).context("no portal")?;
        world.give_up_life();
        world.close_portal(at, true)?;
        Ok(Finish::default())
    },
    ..Job::PLAIN
};

impl World<'_> {
    /// How the survivor closed the portal, once it is closed.
    pub fn victory(&self) -> Option<Victory> {
        self.features.victory.as_deref().copied()
    }

    /// The seconds from the start of the game to the victory, those that were
    /// played in BN included. Derived directly from `Victory.at` so partial
    /// seconds elapsed after closing the portal never shift the result (#336).
    pub fn seconds_to_victory(&self) -> Option<u64> {
        Some(self.seconds_played_at(self.victory()?.at))
    }

    /// The carried items with the flag `CLOSES_PORTAL`, also those inside of
    /// others: id, kind and English name.
    fn portal_bombs(&self) -> Vec<(u64, &str, &str)> {
        let mut open: Vec<u64> = self
            .items
            .carried_batch_entries()
            .map(|(id, _)| id)
            .collect();
        let mut found = Vec::new();
        while let Some(id) = open.pop() {
            open.extend(self.items.nested_children(id));
            let def = self
                .kind_anywhere(id)
                .and_then(|kind| self.item_definition(kind));
            if let Some(def) = def.filter(|def| def.flags.contains("CLOSES_PORTAL")) {
                found.push((id, def.id.as_str(), def.name.as_str()));
            }
        }
        found.sort_unstable();
        found
    }

    /// The saved choice names a kind. Its first physical copy in id order
    /// is the one both the menu and the throw must use.
    pub(in crate::world) fn portal_bombs_of<'a>(
        &'a self,
        kind: &'a str,
    ) -> impl Iterator<Item = (u64, &'a str)> + 'a {
        self.portal_bombs()
            .into_iter()
            .filter_map(move |(id, item, name)| (item == kind).then_some((id, name)))
    }

    fn portal_fuses(&self, used: u64, spares: impl Iterator<Item = u64>) -> Option<Words> {
        if !self.fuse_burning(used) {
            return None;
        }
        // Compare deadlines before rounding to the inventory's whole seconds.
        let (_, next) = spares
            .filter_map(|id| {
                let live = self
                    .active_explosives()
                    .iter()
                    .find(|b| b.item == Some(id))?;
                Some((live.detonate_at, id))
            })
            .min()?;
        let taken = self.charge_stats(used)?.fuse;
        let left = self.charge_stats(next)?.fuse;
        Some(Words::new(
            format!("사용 #{used} ({taken}s)   다음 폭발 #{next} ({left}s)"),
            format!("Use #{used} ({taken}s)   Next blast #{next} ({left}s)"),
        ))
    }

    fn close_portal(&mut self, at: Point, sacrificed: bool) -> Result<()> {
        self.turn_around(at, PORTAL, CLOSED, REACH)?;
        self.features.victory = Some(Box::new(Victory {
            at: self.elapsed_moves,
            sacrificed,
        }));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: armed portal bombs localize `mininuke_act` and strip duplicate
    /// `(armed)` suffixes from the choice label and throw message. Why: #372
    /// showed `소형핵 (armed)` and `armed mininuke (armed)`. How: assert
    /// `bomb_choice_label` and `bomb_throw_words` for `mininuke_act`, a custom
    /// armed bomb, and an unarmed item.
    #[test]
    fn portal_bomb_text_localizes_and_mentions_armed_once() {
        let choice = bomb_choice_label("mininuke_act", "mininuke (armed)");
        assert_eq!(choice.ko, "소형 핵폭탄 (작동 중)");
        assert_eq!(choice.en, "mininuke (armed)");

        let throw = bomb_throw_words("mininuke_act", "mininuke (armed)");
        assert_eq!(throw.ko, "작동 중인 소형 핵폭탄(을)를 포탈에 던져넣습니다!");
        assert_eq!(throw.en, "You throw the armed mininuke into the portal!");

        let custom = bomb_throw_words("custom_nuke_act", "plasma nuke (armed)");
        assert_eq!(
            custom.ko,
            "작동 중인 plasma nuke(을)를 포탈에 던져넣습니다!"
        );
        assert_eq!(
            custom.en,
            "You throw the armed plasma nuke into the portal!"
        );

        let plain = bomb_choice_label("custom_device", "portal key");
        assert_eq!(plain.ko, "portal key");
        assert_eq!(plain.en, "portal key");
    }

    /// What: closing a dimensional portal with an armed `mininuke_act` drops
    /// its fuse from `active_explosives()` immediately while preserving other
    /// live explosives (#367). Why: `dismiss_item` left the stale fuse burning
    /// until a wait or reload, blocking stairs with a ghost blast warning.
    /// How: carry an armed mininuke beside a burning dynamite stick, run
    /// `CLOSE.finish`, and assert only the dynamite fuse remains.
    #[test]
    fn closing_portal_drops_spent_mininuke_fuse_and_keeps_other_bombs() {
        use crate::character::{NativeItemState, StartingItem};
        use crate::world::work::{Answer, Order, Work};

        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = crate::Catalog::load(&root).unwrap();
        let spec: crate::MapSpec = serde_json::from_value(serde_json::json!({
            "rows": [".P.", "...", "..."],
            "terrain": { "P": "t_dimensional_portal" },
            "fill_ter": "t_metal_floor_no_roof",
        }))
        .unwrap();
        let here = Point { x: 0, y: 0 };
        let portal = Point { x: 1, y: 0 };
        let mut w = World::new(spec.build(&data).unwrap(), here).unwrap();
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.set_survivor(crate::Survivor::new(&data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_settlement(crate::Calendar::default()).unwrap();

        let nuke = StartingItem {
            id: "mininuke_act".into(),
            count: 1,
            native: Some(NativeItemState {
                fuse: Some(11),
                ..Default::default()
            }),
            ..Default::default()
        };
        let stick = StartingItem {
            id: "dynamite_act".into(),
            count: 1,
            native: Some(NativeItemState {
                fuse: Some(20),
                ..Default::default()
            }),
            ..Default::default()
        };
        let nuke_id = w.place_bn_stack(here, &[nuke]).unwrap()[0];
        let stick_id = w.place_bn_stack(Point { x: 2, y: 0 }, &[stick]).unwrap()[0];
        w.take_ground_item_to_inventory(nuke_id).unwrap();
        w.advance_time(100).unwrap();
        assert_eq!(w.active_explosives().len(), 2);

        let order = Order {
            worker: Worker::Survivor,
            target: Target::Square(portal),
            pick: "mininuke_act".into(),
            tool: None,
            answer: Answer::default(),
        };
        let mut work = Work::new(&w, &CLOSE, order, &Plan::default());
        (CLOSE.finish)(&mut w, &mut work).unwrap();
        assert!(w.victory().is_some());
        let left: Vec<_> = w
            .active_explosives()
            .iter()
            .filter_map(|b| b.item)
            .collect();
        assert_eq!(left, vec![stick_id]);
    }

    /// What: `seconds_to_victory` stays constant when walking partial seconds
    /// after closing the portal and preserves pre-import `played_before` (#336).
    /// Why: subtracting two separately floored durations caused the recorded
    /// victory time to oscillate by +1s depending on `elapsed_moves % 100`.
    /// How: close the portal at move 141 (`played_before = 82_800`), then check
    /// `seconds_to_victory` across further fractional-second advances.
    #[test]
    fn seconds_to_victory_stays_fixed_across_partial_second_steps() {
        let data = crate::Catalog::from_json(
            &serde_json::json!([
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","color":"white","move_cost":2},
                {"type":"terrain","id":"t_thconc_floor","name":"concrete floor","symbol":".","color":"light_gray","move_cost":2},
                {"type":"terrain","id":"t_dimensional_portal","name":"portal","symbol":"O","color":"magenta","move_cost":2}
            ])
            .to_string(),
        )
        .unwrap();
        let spec: crate::MapSpec = serde_json::from_value(serde_json::json!({
            "rows": [".O"],
            "fill_ter": "t_floor",
            "terrain": {"O": "t_dimensional_portal"}
        }))
        .unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        let stats: crate::Statistics = serde_json::from_value(serde_json::json!({
            "played_before": 82_800,
            "survived_before": 82_800
        }))
        .unwrap();
        w.features.statistics = Some(Box::new(stats));
        w.elapsed_moves = 141;
        w.features.victory = Some(Box::new(Victory {
            at: 141,
            sacrificed: false,
        }));
        assert_eq!(w.seconds_to_victory(), Some(82_801));

        // Crossing partial-second boundaries keeps the recorded second fixed.
        w.elapsed_moves = 200;
        assert_eq!(w.seconds_to_victory(), Some(82_801));
        w.elapsed_moves = 282;
        assert_eq!(w.seconds_to_victory(), Some(82_801));
        w.elapsed_moves = 1_500;
        assert_eq!(w.seconds_to_victory(), Some(82_801));
    }
}

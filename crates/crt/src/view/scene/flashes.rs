//! What BN draws for a moment after an action: the line of a shot, the mark on
//! whoever is struck and the scrolling combat text.
use super::{Point, Seen};
use crate::view::{effects, View};
use crt_core::{AttackReport, AttackSource, Combatant, HitResult, World};
use serde::Serialize;

/// A burst of a machine gun at a crowd must not bury the map.
const MOST: usize = 24;

/// Every square here is in sight. The browser plays them once per action.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Flashes {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shots: Vec<Shot>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hits: Vec<Point>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<Text>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Shot {
    /// The item that flies. Nothing for a bullet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// The jet of a flamethrower.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub flame: bool,
    pub path: Vec<Flight>,
}

/// A square on the way, and the direction of the flight there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Flight {
    pub at: Point,
    pub to: [i8; 2],
}

/// BN `scrollingcombattext`: a bar for the damage and a word beside it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Text {
    pub at: Point,
    /// The way from the attacker, in which the text moves.
    pub to: [i8; 2],
    /// In tenths, like all health of other creatures in the browser.
    pub bar: u8,
    pub kind: TextKind,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub word: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TextKind {
    /// The survivor hit a creature.
    Dealt,
    Critical,
    Grazing,
    /// What the creature has left. It stays beside the creature.
    Left,
    /// The survivor was hit.
    Taken,
}

fn tenths(value: u16, max: u16) -> u8 {
    (u32::from(value) * 10)
        .div_ceil(u32::from(max.max(1)))
        .min(10) as u8
}

fn way(from: Point, to: Point) -> [i8; 2] {
    let sign = |from: u16, to: u16| (i32::from(to) - i32::from(from)).signum() as i8;
    [sign(from.x, to.x), sign(from.y, to.y)]
}

fn hurt(attack: &AttackReport) -> u16 {
    attack
        .damage
        .iter()
        .fold(0, |sum, row| sum.saturating_add(row.dealt))
}

/// The nearest creature in sight that can have made this attack.
fn attacker(world: &World, attack: &AttackReport) -> Option<Point> {
    let here = world.player();
    let distance = |p: Point| p.x.abs_diff(here.x).max(p.y.abs_diff(here.y));
    if attack.unseen_attacker {
        return None;
    }
    match &attack.attacker {
        Combatant::Monster(id) => world
            .monsters()
            .iter()
            .filter(|monster| monster.kind.id() == id && world.can_see_monster(monster))
            .map(|monster| monster.position)
            .min_by_key(|&p| (distance(p), p.y, p.x)),
        Combatant::Resident(id) => world
            .npc(*id)
            .map(|npc| npc.position)
            .filter(|&p| world.can_see(p)),
        _ => None,
    }
}

impl Flashes {
    pub(in crate::view) fn new(seen: &Seen, view: &View) -> Option<Self> {
        let world = seen.world();
        let attacks = world
            .combat_report()
            .map_or(&[][..], |report| &report.attacks);
        let sees = |p: &Point| world.can_see(*p);
        let here = world.player();
        let mut flashes = Self::default();

        let shot = world.ranged_report();
        let item = shot
            .filter(|shot| shot.thrown.is_some())
            .map(|shot| shot.projectile.clone());
        let sprays = |id: &str| world.map().catalog().sprays(id);
        let mut fly = |path: &[Point], item: Option<String>, flame: bool| {
            // The first square belongs to whoever shoots.
            let path: Vec<_> = path
                .windows(2)
                .filter(|pair| world.can_see(pair[1]))
                .map(|pair| Flight {
                    at: pair[1],
                    to: way(pair[0], pair[1]),
                })
                .collect();
            if !path.is_empty() {
                flashes.shots.push(Shot { item, flame, path });
            }
        };
        let paths = attacks
            .iter()
            .filter(|attack| attack.source == AttackSource::Projectile)
            .filter_map(|attack| Some((attack, attack.trajectory.as_ref()?)));
        let mut own = false;
        for (attack, trail) in paths {
            let mine = attack.attacker == Combatant::Player;
            // A shot over the edge of the map names squares of the next map.
            if mine && trail.origin != here
                || attack.defender == Combatant::Player && trail.aim != Some(here)
            {
                continue;
            }
            own |= mine;
            let way: Vec<_> = std::iter::once(trail.origin)
                .chain(trail.path.iter().copied())
                .collect();
            let flame = (trail.gun.iter()).any(|gun| sprays(&gun.weapon) || sprays(&gun.ammo));
            fly(
                &way,
                item.clone().filter(|_| mine && trail.gun.is_none()),
                flame,
            );
        }
        if let Some(shot) = shot.filter(|_| !own) {
            let way: Vec<_> = std::iter::once(here)
                .chain(shot.path.iter().copied())
                .collect();
            let flame = item.is_none()
                && (sprays(&shot.projectile)
                    || world
                        .wielded_ranged()
                        .is_some_and(|gun| sprays(world.item_id(gun.weapon))));
            fly(&way, item, flame);
        }

        let mut criticals = attacks
            .iter()
            .filter(|attack| {
                attack.attacker == Combatant::Player
                    && matches!(attack.defender, Combatant::Monster(_))
                    && hurt(attack) > 0
            })
            .map(|attack| attack.result == HitResult::Critical);
        let grazed = shot.is_some_and(|shot| shot.grazed);
        for strike in world.strikes().iter().filter(|strike| sees(&strike.at)) {
            let critical = criticals.next().unwrap_or(false);
            flashes.hits.push(strike.at);
            if strike.damage == 0 {
                continue;
            }
            let (kind, word) = if critical {
                (
                    TextKind::Critical,
                    view.language.text("치명타!", "Critical!"),
                )
            } else if grazed {
                (
                    TextKind::Grazing,
                    view.language.text("스침.", "Grazing hit."),
                )
            } else {
                (TextKind::Dealt, "")
            };
            let text = |bar, kind, word: &str| Text {
                at: strike.at,
                to: way(here, strike.at),
                bar: tenths(bar, strike.max),
                kind,
                word: word.into(),
            };
            flashes.texts.push(text(strike.damage, kind, word));
            if strike.left > 0 {
                let word = view.language.text("체력", "hp");
                flashes.texts.push(text(strike.left, TextKind::Left, word));
            }
        }
        for attack in attacks {
            let damage = hurt(attack);
            if damage == 0 {
                continue;
            }
            match &attack.defender {
                Combatant::Player => {
                    flashes.hits.push(here);
                    let part = attack
                        .part
                        .and_then(|part| Some((part, world.injuries()?.part(part))));
                    let (Some((part, health)), false) =
                        (part, matches!(attack.source, AttackSource::Trap))
                    else {
                        continue;
                    };
                    flashes.texts.push(Text {
                        at: here,
                        to: attacker(world, attack).map_or([0, -1], |from| way(from, here)),
                        bar: tenths(damage, health.max_hp),
                        kind: TextKind::Taken,
                        word: effects::part(view.language, part.id()).into(),
                    });
                }
                Combatant::Resident(id) => {
                    let at = world.npc(*id).map(|npc| npc.position);
                    flashes.hits.extend(at.filter(sees));
                }
                _ => {}
            }
        }
        flashes.hits.sort_unstable_by_key(|p| (p.y, p.x));
        flashes.hits.dedup();
        flashes.shots.truncate(MOST);
        flashes.texts.truncate(MOST);
        (flashes != Self::default()).then_some(flashes)
    }

    pub(super) fn shift(&mut self, shift: impl Fn(&mut Point)) {
        let shots = self.shots.iter_mut().flat_map(|shot| &mut shot.path);
        shots.for_each(|step| shift(&mut step.at));
        self.hits.iter_mut().for_each(&shift);
        self.texts.iter_mut().for_each(|text| shift(&mut text.at));
    }
}

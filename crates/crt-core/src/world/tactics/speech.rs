//! Social robot attacks (`gates::ROBOT_SOCIAL`, BN `src/monattack.cpp`:
//! `parrot`, `parrot_at_danger` and `photograph`).
//!
//! - `PARROT` / `PARROT_AT_DANGER`: one chance in twenty at each action to say
//!   a line of the `speech` data, as loud as the data says;
//!   `PARROT_AT_DANGER` only while the monster sees its enemy.
//! - `PHOTOGRAPH`: a police eyebot checks the badge of an officer and
//!   otherwise photographs the survivor, calls a police robot and is done for
//!   good.

use super::{
    distance,
    named::{always, declared, AttackText, Handles, NamedAttack, Performed, Plan, Turn},
    World,
};
use crate::world::{
    combat::Target, gates, timed_events::TimedEventKind, WorldNews, MOVES_PER_TURN,
};
use crate::MonsterAttitude;
use std::borrow::Cow;

/// Visual range of an eyebot (BN `within_visual_range( z, 6 )`).
const EYEBOT_RANGE: u16 = 6;
/// Volume of the robotic voice of an eyebot.
const PHOTO_VOLUME: u8 = 80;
/// Volume and moves of the wail of a shrieking parrot.
const WAIL_VOLUME: u8 = 120;
const WAIL_COST: u64 = 40;
/// Moves that the photograph takes.
const PHOTO_COST: u32 = 150;
/// How far a friendly eyebot marks targets.
const MARK_RANGE: u16 = 25;

/// An officer: the trait, the badge, how often the eyebot leaves (one in this
/// many) and what it says when it leaves or stays.
struct Officer {
    profession: &'static str,
    badge: &'static str,
    leave: u64,
    gone: (&'static str, &'static str),
    stays: (&'static str, &'static str),
}

const AS_OFFICER: (&str, &str) = (
    "드론이 당신을 대응 중인 경찰로 인정하고 지켜봅니다.",
    "It acknowledges you as an officer responding, but hangs around to watch.",
);
const OFFICER_GONE: (&str, &str) = (
    "드론이 LED를 깜빡이고 떠납니다. 현장에 경찰이 있습니다.",
    "It flashes a LED and departs.  Human officer on scene.",
);

/// BN `src/monattack.cpp`, in the order of `photograph`.
const OFFICERS: [Officer; 5] = [
    Officer {
        profession: "PROF_POLICE",
        badge: "badge_deputy",
        leave: 3,
        gone: OFFICER_GONE,
        stays: AS_OFFICER,
    },
    Officer {
        profession: "PROF_PD_DET",
        badge: "badge_detective",
        leave: 4,
        gone: OFFICER_GONE,
        stays: AS_OFFICER,
    },
    Officer {
        profession: "PROF_SWAT",
        badge: "badge_swat",
        leave: 3,
        gone: (
            "드론이 LED를 깜빡이고 떠납니다. SWAT이 맡았습니다.",
            "It flashes a LED and departs.  SWAT's working the area.",
        ),
        stays: (
            "드론이 당신을 현장의 SWAT으로 인정하고 지켜봅니다.",
            "It acknowledges you as SWAT onsite, but hangs around to watch.",
        ),
    },
    Officer {
        profession: "PROF_CYBERCO",
        badge: "badge_cybercop",
        leave: 3,
        gone: (
            "드론이 LED를 깜빡이고 떠납니다. 기계끼리의 인사일까요?",
            "It winks a LED and departs.  One machine to another?",
        ),
        stays: AS_OFFICER,
    },
    Officer {
        profession: "PROF_FED",
        badge: "badge_marshal",
        leave: 1,
        gone: (
            "드론이 LED를 깜빡이고 떠납니다. 연방요원이 맡았습니다.",
            "It flashes a LED and departs.  The Feds got this.",
        ),
        stays: AS_OFFICER,
    },
];

pub(in crate::world) const PARROT: NamedAttack = NamedAttack {
    handles: Handles::Id("PARROT"),
    wave: gates::ROBOT_SOCIAL,
    name: AttackText::new("흉내 내기", "Parrot"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    memory: None,
    prepare: |world, turn| world.monster_index(turn.slot).map(|_| Plan::default()),
    perform: |world, turn, _| world.parrot(turn),
};

pub(in crate::world) const PARROT_AT_DANGER: NamedAttack = NamedAttack {
    handles: Handles::Id("PARROT_AT_DANGER"),
    wave: gates::ROBOT_SOCIAL,
    name: AttackText::new("흉내 내기", "Parrot"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    memory: None,
    prepare: |world, turn| world.monster_index(turn.slot).map(|_| Plan::default()),
    perform: |world, turn, _| world.parrot(turn),
};

pub(in crate::world) const PHOTOGRAPH: NamedAttack = NamedAttack {
    handles: Handles::Id("PHOTOGRAPH"),
    wave: gates::ROBOT_SOCIAL,
    name: AttackText::new("사진 촬영", "Photograph"),
    accepts: always,
    cooldown: declared,
    switches_off: true,
    memory: None,
    prepare: |world, turn| world.photo_plan(turn),
    perform: |world, turn, _| world.photograph(turn),
};

/// `PARROT_AT_DANGER` needs an enemy. Without one it is not asked at all, so
/// that it takes no dice for the order of the attacks.
pub(super) fn may_talk(rule: &NamedAttack, foe: Option<Target>) -> bool {
    foe.is_some() || rule.handles != Handles::Id("PARROT_AT_DANGER")
}

fn both((ko, en): (&'static str, &'static str)) -> AttackText {
    AttackText::new(ko, en)
}

fn is_friendly(actor: &crate::Monster<'_>) -> bool {
    actor.on_survivors_side() || actor.mood().friendly
}

impl World<'_> {
    /// BN `parrot_common`: one line of the species, as loud as the data says.
    fn parrot(&mut self, turn: &Turn<'_>) -> Performed {
        let Some(index) = self.monster_index(turn.slot) else {
            return Performed::No;
        };
        // BN wails while it shrieks, and the cooldown does not restart.
        let turn_moves = u64::from(MOVES_PER_TURN);
        let next = turn.now.div_ceil(turn_moves) * turn_moves + 1;
        if self.shrieking(index, turn.now) {
            let actor = &mut self.zombies[index];
            actor.credit = actor.credit.saturating_sub(WAIL_COST * turn_moves);
            let at = actor.position;
            self.noise(at, WAIL_VOLUME, turn.now);
            if distance(at, self.player) <= u16::from(WAIL_VOLUME) {
                self.tell_news(WorldNews::Wail);
            }
            return Performed::Rest(next);
        }
        // One try in a turn, however many parts its moves are paid in: after a
        // failed one the attack rests until the next turn begins.
        if self.combat_state().rolls.below(20) != 0 {
            return Performed::Rest(next);
        }
        let (at, kind) = {
            let actor = &self.zombies[index];
            (actor.position, actor.kind.id().to_owned())
        };
        let lines = self.map.catalog().speech_for(&kind);
        if lines.is_empty() {
            return Performed::No;
        }
        let count = lines.len() as u64;
        let pick = self.combat_state().rolls.below(count) as usize;
        let (text, volume) = self.map.catalog().speech_for(&kind)[pick].clone();
        if volume > 0 {
            self.noise(at, volume, turn.now);
        }
        if distance(at, self.player) > u16::from(volume) {
            return Performed::Yes;
        }
        Performed::Saying(AttackText {
            ko: Cow::Owned(text.clone()),
            en: Cow::Owned(text),
        })
    }

    /// The officer profile that the survivor wears the badge of.
    fn verified_officer(&self) -> Option<&'static Officer> {
        OFFICERS.iter().find(|officer| {
            self.has_mutation(officer.profession)
                && self
                    .worn_armor_ids()
                    .filter_map(|id| self.instance(id))
                    .any(|it| self.item_id(it.kind) == officer.badge)
        })
    }

    fn weapon_id(&self) -> Option<&str> {
        let item = self.instance(self.weapon_instance()?)?;
        Some(self.item_id(item.kind))
    }

    /// A police eyebot that sees the survivor nearby, or any friendly one,
    /// which marks targets instead.
    fn photo_plan(&self, turn: &Turn<'_>) -> Option<Plan> {
        let actor = &self.zombies[self.monster_index(turn.slot)?];
        if is_friendly(actor) {
            return Some(Plan::default());
        }
        let police = actor
            .definition
            .or_else(|| self.monster_definition(actor.kind))
            .is_some_and(|d| d.flags.contains("POLICE_EYEBOT"));
        let sees = distance(actor.position, self.player) <= EYEBOT_RANGE
            && self.sees(actor.position, self.player);
        if !police || !sees {
            return None;
        }
        let officer = self.verified_officer().is_some();
        // A suspect in police handcuffs is left alone.
        if !officer && self.weapon_id() == Some("e_handcuffs") {
            return None;
        }
        Some(Plan {
            cost: if officer { 0 } else { PHOTO_COST },
            ..Plan::default()
        })
    }

    /// BN `photograph` of a friendly eyebot: mark every foe that it sees
    /// within 25 squares for 15 to 30 turns.
    fn mark_targets(&mut self, index: usize, now: u64) -> Performed {
        let at = self.zombies[index].position;
        let foes: Vec<usize> = (0..self.zombies.len())
            .filter(|&i| {
                let m = &self.zombies[i];
                i != index
                    && !is_friendly(m)
                    && m.attitude(self.player) == MonsterAttitude::Attack
                    && distance(at, m.position) <= MARK_RANGE
                    && self.sees(at, m.position)
            })
            .collect();
        for i in foes {
            let turns = 15 + self.combat_state().rolls.below(16);
            let end = now + turns * u64::from(MOVES_PER_TURN);
            let timers = &mut self.zombies[i].timers;
            timers.marked_until = timers.marked_until.max(end);
        }
        Performed::Saying(both((
            "드론이 주변을 훑어봅니다.",
            "It scans the surrounding area.",
        )))
    }

    fn photograph(&mut self, turn: &Turn<'_>) -> Performed {
        let Some(index) = self.monster_index(turn.slot) else {
            return Performed::No;
        };
        if is_friendly(&self.zombies[index]) {
            return self.mark_targets(index, turn.now);
        }
        if let Some(officer) = self.verified_officer() {
            if self.lifecycle.is_none()
                || officer.leave > 1 && self.combat_state().rolls.below(officer.leave) != 0
            {
                return Performed::Saying(both(officer.stays));
            }
            // It leaves without a wreck and without loot.
            self.record_deactivation(index);
            let mut actor = self.zombies.remove(index);
            actor.clear_pursuit();
            return Performed::Saying(both(officer.gone));
        }
        let at = self.zombies[index].position;
        let kind = self.zombies[index].kind.id().to_owned();
        self.noise(at, PHOTO_VOLUME, turn.now);
        let weapon = self.weapon_instance().and_then(|id| self.instance(id));
        let order = match weapon {
            Some(item) if self.map.catalog().gun_stats(item.kind).is_some() => {
                Some(("\"당장 총을 버려라!\"", "\"Drop your gun! Now!\""))
            }
            Some(_) => Some(("\"당장 무기를 버려라!\"", "\"Drop your weapon! Now!\"")),
            None => None,
        };
        let mut ko = "사진을 찍습니다! \"…데이터베이스 연결 끊김!\"".to_owned();
        let mut en = "It takes your picture! \"…database connection lost!\"".to_owned();
        if let Some((k, e)) = order {
            ko = format!("{ko} {k}");
            en = format!("{en} {e}");
        }
        let lines = self.map.catalog().speech_for(&kind);
        if let Some((text, volume)) = lines.first().cloned() {
            if volume > 0 {
                self.noise(at, volume, turn.now);
            }
            ko = format!("{ko} {text}");
            en = format!("{en} {text}");
        }
        if self.lifecycle.is_some() {
            let wait = 15 + self.combat_state().rolls.below(16) as u32;
            // A world with too many events gets no robot, as nothing else can.
            let _ = self.schedule_event(TimedEventKind::RobotAttack, wait);
        }
        self.switch_off_attack(turn.slot, "PHOTOGRAPH");
        Performed::Saying(AttackText {
            ko: Cow::Owned(ko),
            en: Cow::Owned(en),
        })
    }
}

//! The strange traps of `trapfunc.cpp`: goo, portal, glow, hum, shadow,
//! drain and snake, and the mines that a blast sets off. Each trap reads the
//! creature that stepped on it as the survivor or as a monster.
use super::{index, Point, Trap, World};
use crate::{
    world::{
        death::seeps_through,
        gates,
        lifecycle::{BirthCause, Newborn, Side},
        ranged::BlastQueue,
        Monster,
    },
    BodyPart, Catalog, DamageType, Dose, ExplosionStats, Flash, MonsterDefinition,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

/// What the goo pit turns a monster into.
const BLOB: &str = "mon_blob";
/// BN's `set_speed_base( get_speed_base() ± 15 )` of the goo pit.
const GOO_SPEED: i32 = 15;
/// The foot protection that the slime has to get through, in BN's dice.
const GOO_STRENGTH: u16 = 6;
/// Two minutes.
const GOO_SECONDS: u32 = 120;

/// A shadow that a trap called up. It is an ordinary wild monster.
pub(in crate::world) static SHADOW: BirthCause = BirthCause {
    name: "trap_shadow",
    wave: gates::COMBAT_STRANGE_TRAPS,
    body_only: false,
    allows: |_, birth| {
        birth.maker.is_none() && birth.side == Side::Wild && birth.kind == "mon_shadow"
    },
    shape: |_, _| {},
};

/// A shadow snake that a trap called up.
pub(in crate::world) static SHADOW_SNAKE: BirthCause = BirthCause {
    name: "trap_shadow_snake",
    wave: gates::COMBAT_STRANGE_TRAPS,
    body_only: false,
    allows: |_, birth| {
        birth.maker.is_none() && birth.side == Side::Wild && birth.kind == "mon_shadow_snake"
    },
    shape: |_, _| {},
};

/// The blast of a land mine and of a booby trap.
pub(super) fn mine_blast() -> ExplosionStats {
    ExplosionStats {
        damage: 40,
        radius: 3,
        fuse: 0,
        fragment_damage: 80,
        fragment_range: 6,
        fragment_type: DamageType::Bullet,
        fragment_armor_percent: 300,
    }
}

/// What goo and glow left on a monster. The save keeps the result, and the
/// load builds the monster from its source again before it applies them.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Reshaped {
    /// The goo made a blob of it.
    pub(in crate::world) blob: bool,
    /// Its base speed, in place of the one of its species.
    pub(in crate::world) speed: u16,
}

impl<'a> Monster<'a> {
    fn is_robot(&self) -> bool {
        self.definition
            .is_some_and(|def| def.species.contains("ROBOT"))
    }

    fn set_speed(&mut self, speed: i32) {
        self.stats.speed = speed.clamp(1, i32::from(u16::MAX)) as u16;
        let blob = self.timers.goo.is_some_and(|goo| goo.blob);
        self.timers.goo = Some(Reshaped {
            blob,
            speed: self.stats.speed,
        });
    }

    /// `trapfunc::goo` on a monster. Blobs grow, robots only slow down, and
    /// everything else turns into a blob that has as many hit points as it
    /// has speed.
    pub(in crate::world) fn slime(&mut self, blob: Option<&'a MonsterDefinition>) {
        let was_blob = self.kind.id() == BLOB;
        let robot = self.is_robot();
        let mut speed = i32::from(self.stats.speed) + if was_blob { GOO_SPEED } else { -GOO_SPEED };
        if let Some(def) = blob.filter(|_| !was_blob && !robot) {
            self.transform(def);
            speed = i32::from(self.stats.speed);
            // Changing the species starts the monster over, so mark it again.
            self.timers.goo = Some(Reshaped {
                blob: true,
                speed: self.stats.speed,
            });
        }
        self.set_speed(speed);
        if !robot {
            let hp = u16::try_from(speed.max(1)).unwrap_or(u16::MAX);
            self.hp = hp.min(self.max_hp()).max(1);
        }
    }

    /// The goo of `iuse::can_goo` on a monster of any species: a blob that
    /// has lost some of its speed and as many hit points as it has speed.
    pub(in crate::world) fn engulf(&mut self, blob: &'a MonsterDefinition, loss: u16) {
        if self.kind.id() != BLOB {
            self.transform(blob);
            self.timers.goo = Some(Reshaped {
                blob: true,
                speed: self.stats.speed,
            });
        }
        self.set_speed(i32::from(self.stats.speed) - i32::from(loss));
        self.hp = self.stats.speed.min(self.max_hp()).max(1);
    }

    /// `trapfunc::glow` slows a monster to nine tenths of its speed.
    pub(in crate::world) fn dim(&mut self) {
        let speed = (f64::from(self.stats.speed) * 0.9) as i32;
        self.set_speed(speed);
    }

    /// Give a monster that was rebuilt from its source the saved change.
    pub(in crate::world) fn reshape(&mut self, data: &'a Catalog, change: Reshaped) -> Result<()> {
        if change.blob {
            let def = data.monster_definition(BLOB).context("no blob")?;
            // The goo pit spares robots, the goo of a canister does not.
            ensure!(
                self.kind.id() != BLOB,
                "a blob cannot come from this monster"
            );
            self.transform(def);
        }
        ensure!(change.speed > 0, "a monster without speed");
        self.stats.speed = change.speed;
        self.timers.goo = Some(change);
        Ok(())
    }
}

/// The result of a trap, for the shared part of `trigger_trap`.
#[derive(Default)]
pub(super) struct Strange {
    pub(super) hits: Vec<(BodyPart, DamageType, u16)>,
    pub(super) noise: u8,
}

fn handles(action: &str) -> bool {
    matches!(
        action,
        "goo" | "portal" | "glow" | "hum" | "shadow" | "drain" | "snake"
    )
}

impl World<'_> {
    /// Whether these traps are set off in this game. A portal needs the
    /// pads of the telepad.
    pub(super) fn strange_active(&self, t: &Trap) -> bool {
        self.in_wave(gates::COMBAT_STRANGE_TRAPS)
            && handles(&t.action)
            && (t.action != "portal" || self.trap_effects_enabled())
    }

    fn trap_one_in(&mut self, n: u32) -> bool {
        self.roll_trap(1, n) == 1
    }

    /// `trapfunc::goo`, `glow`, `hum`, `shadow`, `drain` and `snake`.
    pub(super) fn strange_trap(
        &mut self,
        p: Point,
        t: &Trap,
        actor: Option<usize>,
        now: u64,
    ) -> Strange {
        let mut out = Strange::default();
        match t.action.as_str() {
            "goo" => match actor {
                None => self.goo_survivor(&mut out),
                Some(i) => self.goo_monster(i),
            },
            "glow" => {
                if let Some(i) = actor {
                    if self.trap_one_in(3) {
                        let damage = self.roll_trap(5, 10) as u16;
                        out.hits.push((BodyPart::Torso, DamageType::Acid, damage));
                        self.zombies[i].dim();
                    }
                }
                // The rider of a monster is bathed in it, too.
                let survivor = actor.map_or(true, |i| {
                    self.ridden_slot() == Some(self.zombies[i].spawn_index)
                });
                if survivor {
                    self.glow_survivor(p, now);
                }
            }
            "hum" => out.noise = self.roll_trap(35, 120) as u8,
            "shadow" => {
                if actor.is_none() && self.call_up(p, &SHADOW, "mon_shadow") {
                    let key = index(&self.map, p);
                    self.trap_area_mut().remove(key);
                }
            }
            "drain" => match actor {
                None => self.drain_survivor(&mut out),
                Some(_) => out.hits.push((BodyPart::Torso, DamageType::True, 1)),
            },
            "snake" => {
                out.noise = 40;
                let key = index(&self.map, p);
                if self.trap_one_in(6) {
                    self.trap_area_mut().remove(key);
                }
                if self.trap_one_in(3) && self.call_up(p, &SHADOW_SNAKE, "mon_shadow_snake") {
                    self.trap_area_mut().remove(key);
                }
            }
            _ => {}
        }
        out
    }

    /// Two feet in the goo, each against its own protection, and a third of
    /// the time the acid eats at both.
    fn goo_survivor(&mut self, out: &mut Strange) {
        for part in [BodyPart::LegL, BodyPart::LegR] {
            let sealing = self.sealing(part);
            let rolls = &mut self.traps.as_mut().expect("enabled").rolls;
            if seeps_through(GOO_STRENGTH, sealing, rolls) {
                // Gear can make the survivor immune. Nothing sticks then.
                let _ = self.take_dose(Dose {
                    id: "slimed",
                    seconds: GOO_SECONDS,
                    ..Dose::default()
                });
            }
        }
        if self.trap_one_in(3) {
            out.hits.push((BodyPart::LegL, DamageType::Cut, 5));
            out.hits.push((BodyPart::LegR, DamageType::Cut, 5));
        }
    }

    fn goo_monster(&mut self, i: usize) {
        if self.ridden_slot() == Some(self.zombies[i].spawn_index) {
            self.release_mount();
        }
        let blob = self.map.catalog().monster_definition(BLOB);
        self.zombies[i].slime(blob);
    }

    /// A third of the time a dose of radiation, then a quarter of the rest a
    /// flash. The rest sees only small flashes.
    fn glow_survivor(&mut self, p: Point, now: u64) {
        if self.trap_one_in(3) {
            let rads = u64::from(self.roll_trap(10, 30));
            self.expose_to_strike(rads * 100, false);
        } else if self.trap_one_in(4) {
            let flash = Flash {
                spares_survivor: false,
            };
            self.flashbang(p, flash, 0, now);
        }
    }

    /// `hurtall( 1 )`: every part loses a hit point, whatever the armor.
    fn drain_survivor(&mut self, out: &mut Strange) {
        if self.hp == 0 {
            return;
        }
        if self.injuries.is_some() {
            self.hurt_all(1);
        } else {
            out.hits
                .extend(BodyPart::MAIN.map(|part| (part, DamageType::True, 1)));
        }
    }

    /// Up to ten tries for a free square five squares away from the trap and
    /// in its view.
    fn call_up(&mut self, p: Point, cause: &BirthCause, kind: &str) -> bool {
        let Some(def) = self.map.catalog().monster_definition(kind) else {
            return false;
        };
        for _ in 0..10 {
            let side = |w: &mut Self| if w.trap_one_in(2) { -5 } else { 5 };
            let (dx, dy) = if self.trap_one_in(2) {
                (self.roll_trap(0, 10) as i16 - 5, side(self))
            } else {
                (side(self), self.roll_trap(0, 10) as i16 - 5)
            };
            let (Some(x), Some(y)) = (p.x.checked_add_signed(dx), p.y.checked_add_signed(dy))
            else {
                continue;
            };
            let at = Point { x, y };
            if self.map.at(at).is_none() || !self.sees(at, p) || !self.has_room_for(def, at) {
                continue;
            }
            let young = Newborn {
                kind,
                maker: None,
                side: Side::Wild,
                position: at,
            };
            if self.give_birth(cause, young).is_ok() {
                return true;
            }
        }
        false
    }

    /// `map::smash_trap`: a blast of enough force sets off a mine or a booby
    /// trap on its square, once for the whole chain of blasts.
    pub(in crate::world) fn smash_trap(
        &mut self,
        p: Point,
        forceful: bool,
        queue: &mut BlastQueue,
    ) {
        if !forceful || !self.in_wave(gates::COMBAT_STRANGE_TRAPS) {
            return;
        }
        let Some(trap) = self.active_trap(p) else {
            return;
        };
        let explosive = trap.vehicle_data.as_ref().is_some_and(|v| v.do_explosion);
        if trap.benign || !explosive || !matches!(trap.action.as_str(), "landmine" | "boobytrap") {
            return;
        }
        if !queue.smash(p) {
            return;
        }
        queue.push_trap(p, mine_blast());
        if trap.remove_on_trigger {
            let key = index(&self.map, p);
            self.trap_area_mut().remove(key);
        }
        // Spent components differ from a successful disarm.
        let _ = self.trap_drops(p, &trap.trigger_items);
    }
}

//! The guns that are part of the body: those in implants (`BIONIC_GUN`), which
//! `fake_item` names, and the quills of `ranged_mutation`. The survivor aims
//! and fires them as BN does, and power or food takes the place of a round.
//! Only games with the ranged rules.

use anyhow::{anyhow, ensure, Context, Result};

use super::{
    flight::{Muzzle, Strikes, Volley},
    Shot, MAX_RECOIL,
};
use crate::{world::World, Item, Point, RangedPreview};

/// BN `BOUNCE` (`src/ballistics.cpp`): how far the next creature can stand.
const BOUNCE_RANGE: u16 = 4;

impl World<'_> {
    /// The gun item that the implant names.
    fn implant_gun_item(&self, id: &str) -> Result<Item> {
        let data = self.map.catalog();
        data.bionic(id)
            .and_then(|b| data.item_kind(b.fake_item.as_deref()?))
            .filter(|&item| data.mounted_gun(item).is_some())
            .context("unknown bionic gun")
    }

    /// One shot of the built-in gun at `target` with the present recoil.
    fn body_shot(&self, item: Item, target: Point) -> Result<Shot> {
        ensure!(self.ranged_enabled(), "ranged rules are not active");
        ensure!(
            !self.mutation_powered("SHELL2"),
            "cannot shoot from a shell"
        );
        let data = self.map.catalog();
        let (_, gun) = data.mounted_gun(item).context("unknown bionic gun")?;
        let stats = gun.powered_shot();
        ensure!(
            target != self.player && self.distance_to(self.player, target) <= stats.range,
            "target is out of range"
        );
        ensure!(
            self.sees(self.player, target),
            "target is not in line of sight"
        );
        let profile = self.spell_survivor().context("no survivor")?;
        let skill = self.skill(&gun.skill);
        let mut move_cost = stats.fire_time;
        if self.burst_fire_enabled() {
            let (minimum, reduction) = gun.attack_time;
            move_cost = move_cost
                .saturating_sub(reduction.saturating_mul(u32::from(skill.min(10))))
                .max(minimum);
        }
        let start_recoil = self.recoil_at(target);
        let (aim_cost, aimed_recoil) = self.aim_steps(target, start_recoil, gun, item);
        let dispersion = self.hand_dispersion(gun, &stats, profile, start_recoil);
        let preview = RangedPreview {
            range: stats.range,
            distance: self.distance_to(self.player, target),
            aim_cost,
            shots: 1,
            burst_penalty: 0,
            move_cost,
            blocked_at: self.blocked_at(target),
            cover_at: self.cover_at(target),
            dispersion: dispersion.maximum(),
        };
        Ok(Shot {
            ammo: item,
            burst: None,
            stats,
            preview,
            start_recoil,
            aimed_recoil,
            reload_and_shoot: false,
            draw_stamina: 0,
            dispersion,
            skill,
        })
    }

    /// Whether the gun could be fired at this square now.
    pub(in crate::world) fn body_gun_reaches(&self, item: Item, target: Point) -> bool {
        self.body_shot(item, target).is_ok()
    }

    /// Steady the built-in gun on `target` for up to ten moves.
    pub(in crate::world) fn aim_implant_gun(&mut self, id: &str, target: Point) -> Result<()> {
        let shot = self.body_shot(self.implant_gun_item(id)?, target)?;
        ensure!(shot.preview.aim_cost > 0, "the aim cannot get any steadier");
        let state = self.ranged_state();
        state.aim = Some(target);
        state.recoil = shot.aimed_recoil;
        self.advance_activity(shot.preview.aim_cost)
    }

    pub(in crate::world) fn fire_implant_gun(
        &mut self,
        id: &str,
        target: Point,
    ) -> Result<(usize, u32)> {
        self.fire_body_gun(self.implant_gun_item(id)?, target)
    }

    /// Fire the built-in gun at `target`: hit roll, cover, the effects of the
    /// gun, noise and recoil. The caller pays the power. Returns the hits and
    /// the moves that the shot takes, which the caller spends.
    pub(in crate::world) fn fire_body_gun(
        &mut self,
        item: Item,
        target: Point,
    ) -> Result<(usize, u32)> {
        let shot = self.body_shot(item, target)?;
        let (_, gun) = self
            .map
            .catalog()
            .mounted_gun(shot.ammo)
            .context("unknown bionic gun")?;
        let aimed = self
            .aimed_resident(target)
            .map_err(|_| anyhow!("that survivor cannot leave the seat"))?;
        if let Some(state) = &mut self.ranged {
            state.report = None;
            state.toll = None;
            state.gun_event = None;
        }
        let state = self.ranged_state();
        state.aim = Some(target);
        state.recoil = (shot.start_recoil + f64::from(shot.stats.recoil)).min(MAX_RECOIL);
        self.anger_aimed(aimed);
        let by = self.grades_shots().then(|| {
            let rested = self
                .survivor
                .is_some_and(|s| s.stamina >= self.stamina_max());
            self.marksman(shot.skill, rested, true)
        });
        let effects = gun.reliability.effects;
        let load = if by.is_some() {
            self.load_of(Some(effects.grading()), shot.ammo, false)
        } else {
            Default::default()
        };
        let mut volley = Volley {
            muzzle: self.hand_muzzle(),
            by,
            load,
        };
        let mut strikes = Strikes::default();
        let mut hits = usize::from(self.fire_shell(&volley, target, &shot, true, &mut strikes));
        if effects.bounces {
            hits += self.bounce(&mut volley, &shot, &mut strikes);
        }
        self.mark_grazed(strikes);
        self.set_down_angry(aimed);
        self.practice(&gun.skill, 10, 10);
        self.practice("gun", 6, 10);
        self.noise(self.player, gun.volume(None), self.elapsed_moves);
        let name = self.item_id(shot.ammo).to_owned();
        self.lua_on_shoot(target, 1, &name, None);
        Ok((hits, shot.preview.move_cost))
    }

    /// BN `BOUNCE`: from where the charge came down it goes on to a creature
    /// within four squares that it has not reached yet, never the shooter,
    /// until none is left. BN leaves the order open; the nearest goes first.
    fn bounce(&mut self, volley: &mut Volley, shot: &Shot, strikes: &mut Strikes) -> usize {
        let mut hits = 0;
        let Some(mut from) = self.ranged_report().map(|r| r.impact) else {
            return 0;
        };
        let mut reached = vec![from];
        loop {
            let next = self
                .zombies
                .iter()
                .filter(|m| m.hp > 0)
                .map(|m| m.position)
                .chain(
                    self.npcs()
                        .filter(|n| n.hp > 0 && n.zone == self.active_zone())
                        .map(|n| n.position),
                )
                .filter(|&p| p != self.player && !reached.contains(&p))
                .filter(|&p| self.distance_to(from, p) <= BOUNCE_RANGE && self.sees(from, p))
                .min_by_key(|&p| (self.distance_to(from, p), p.y, p.x));
            let Some(next) = next else {
                break;
            };
            volley.muzzle = Muzzle { from, own: None };
            hits += usize::from(self.fire_shell(volley, next, shot, false, strikes));
            reached.push(next);
            from = next;
        }
        hits
    }
}

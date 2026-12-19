//! A kill runs the approved hook once with the real killer. Stage every
//! affected NPC and the avatar before publishing any of the XP changes.
use super::{bindings, checked, dispatch, RpgProgress, Session, World};
use crate::community::{Npc, NpcProgress};
use anyhow::{ensure, Context, Result};
use mlua::AnyUserData;

impl RpgProgress {
    fn from_npc(n: &Npc) -> Self {
        let mut out = Self {
            slots: 1,
            shared_kills: Some(0),
            ..Default::default()
        };
        if let Some(r) = n.rpg {
            out.kills = r.kills;
            out.shared_kills = Some(r.shared_kills);
            out.xp = r.xp;
            out.half_xp = r.half_xp;
            out.level = r.level;
            out.slots = r.slots;
            out.points = r.points;
        }
        out
    }
    fn npc(&self, interface: Option<u64>) -> NpcProgress {
        NpcProgress {
            interface,
            kills: self.kills,
            shared_kills: self.shared_kills.unwrap_or(0),
            xp: self.xp,
            half_xp: self.half_xp,
            level: self.level,
            points: self.points,
            slots: self.slots,
        }
    }
    pub(super) fn validate_party(&self, world: &World) -> Result<()> {
        let Some(shared) = self.shared_kills else {
            return Ok(());
        };
        let mut npc_kills = 0u64;
        let mut credited = 0u64;
        for n in world.npcs() {
            npc_kills += u64::from(n.kills);
            if let Some(p) = n.rpg {
                ensure!(
                    p.kills <= n.kills
                        && (p.interface.is_none()
                            || n.alive() && p.interface != Some(self.interface)),
                    "invalid NPC RPG record"
                );
                Self::from_npc(n).validate_growth(world.kills())?;
                credited += u64::from(p.kills);
            }
        }
        ensure!(
            npc_kills + u64::from(self.kills) <= u64::from(world.kills())
                && u64::from(shared) <= credited,
            "invalid RPG kill attribution"
        );
        Ok(())
    }
    fn earn(&mut self, hp: u16, shared: bool) -> Result<()> {
        let count = if shared {
            self.shared_kills.as_mut().context("sharing disabled")?
        } else {
            &mut self.kills
        };
        *count = count.checked_add(1).context("RPG kill overflow")?;
        let reward = u64::from((hp / 10).max(1));
        let halves = reward * if shared { 1 } else { 2 } + u64::from(self.half_xp);
        self.xp += halves / 2;
        self.half_xp = halves % 2 != 0;
        let level = self.level_for();
        self.points += level / 2 - self.level / 2;
        self.level = level;
        self.slots = 1 + level / 5;
        Ok(())
    }
}

pub(crate) struct KillReward {
    pub(crate) party: Vec<(u32, NpcProgress)>,
    pub(crate) heal: u16,
}
impl Session {
    pub(crate) fn rpg_grant(&self, n: &Npc, has: bool) -> Result<Option<NpcProgress>> {
        let Some(r) = self.rpg.as_ref().filter(|r| r.shared_kills.is_some()) else {
            return Ok(None);
        };
        let lua = self.rpg_vm(r, None, false, true)?;
        let npc = RpgProgress::from_npc(n);
        let handle = checked(bindings::project_npc(&lua, n.id, n.rpg_ally(), has, &npc))?;
        let p = checked(lua.create_table())?;
        checked(p.raw_set("npc", handle.clone()))?;
        checked(dispatch(&lua, "on_dialogue_end", p))?;
        let who = checked(handle.borrow::<bindings::Player>())?;
        npc.check_projection(&who)?;
        ensure!(
            who.grant == (!has && n.rpg_ally()),
            "unexpected NPC interface grant"
        );
        Ok(who.grant.then(|| npc.npc(None)))
    }
    pub(crate) fn rpg_kill(
        &mut self,
        world: &World,
        hp: u16,
        killer: Option<u32>,
    ) -> Result<KillReward> {
        let mut r = self.rpg.clone().context("RPG disabled")?;
        let lua = self.rpg_vm(&r, None, false, true)?;
        let avatar: AnyUserData = checked(lua.named_registry_value("crt.avatar"))?;
        let sharing = killer.map_or(true, |id| world.npc(id).is_some_and(Npc::rpg_ally));
        let mut pending = vec![];
        if r.shared_kills.is_some() {
            for n in world.npcs().filter(|n| {
                n.alive()
                    && n.zone == world.active_zone()
                    && (Some(n.id) == killer || sharing && n.rpg_ally())
            }) {
                let mut progress = RpgProgress::from_npc(n);
                let interface = n.rpg.and_then(|r| r.interface);
                checked(bindings::project_npc(
                    &lua,
                    n.id,
                    n.rpg_ally(),
                    interface.is_some(),
                    &progress,
                ))?;
                progress.earn(hp, Some(n.id) != killer)?;
                pending.push((n.id, progress.npc(interface)));
            }
        }
        let actor = if let Some(id) = killer {
            checked(bindings::npc(&lua, id))?
        } else {
            avatar.clone()
        };
        let p = checked(lua.create_table())?;
        checked(p.raw_set("killer", actor))?;
        checked(p.raw_set("mon", bindings::Victim(hp)))?;
        checked(dispatch(&lua, "on_mon_death", p))?;
        if sharing {
            r.earn(hp, killer.is_some())?;
        }
        r.refresh(&lua, &avatar)?;
        for &(id, next) in &pending {
            let handle = checked(bindings::npc(&lua, id))?;
            let who = checked(handle.borrow::<bindings::Player>())?;
            let mut expected =
                RpgProgress::from_npc(world.npc(id).context("missing RPG recipient")?);
            expected.earn(hp, Some(id) != killer)?;
            expected.check_projection(&who)?;
            ensure!(
                !who.grant && expected.npc(next.interface) == next,
                "invalid NPC XP changes"
            );
        }
        let heal = checked(avatar.borrow::<bindings::Player>())?.heal;
        let expected = if killer.is_none() && r.has_rpg_trait("RPG_TRAIT_VAMPIRIC") {
            ((f64::from(hp) * (0.5 * f64::from(r.level) * r.scale() / 100.)).floor() as u16).max(1)
        } else {
            0
        };
        ensure!(heal == expected, "invalid RPG healing");
        self.finish_rpg(&lua, r)?;
        Ok(KillReward {
            party: pending,
            heal,
        })
    }
}

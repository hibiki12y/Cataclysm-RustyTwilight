//! Only player progress crosses the sandbox. Each operation reconstructs
//! the original hooks and checks their proposed changes before committing.
mod bindings;
mod menu;
use super::{checked, devices::messages, dispatch, LuaMenu, Program, Session};
use crate::World;
use anyhow::{ensure, Context, Result};
use mlua::{AnyUserData, Function, Lua, Table};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
pub(in crate::catalog::mods::lua) const ID: &str = "rpg_system";
pub(super) const ACTION: &str = "RPG_SYSTEM_MENU";
const ITEM: &str = "system_interface";
// Stable menu order and attribute indices, independent of Lua table hashes.
const CLASSES: [(&str, &str, usize); 4] = [
    ("RPG_WARRIOR", "[Warrior]", 0),
    ("RPG_MAGE", "[Mage]", 2),
    ("RPG_ROGUE", "[Rogue]", 1),
    ("RPG_SCOUT", "[Scout]", 3),
];
const STATS: [&str; 4] = ["str", "dex", "int", "per"];
const HOOKS: [&str; 5] = [
    "on_game_started",
    "on_game_load",
    "on_dialogue_end",
    "on_character_reset_stats",
    "on_mon_death",
];

impl Program {
    pub(in crate::catalog::mods::lua) fn rpg(&self) -> bool {
        self.id == ID
    }
    pub(super) fn check_rpg(&self) -> Result<()> {
        ensure!(
            self.rpg()
                && self.iuse.len() == 1
                && self.iuse.contains(ACTION)
                && self.ai.is_empty()
                && self.hooks.len() == HOOKS.len()
                && HOOKS.iter().all(|id| self.hooks.contains(*id)),
            "invalid RPG callbacks"
        );
        Ok(())
    }
}

pub(in crate::catalog::mods::lua) fn start(lua: &Lua, p: &Program) -> Result<()> {
    ensure!(p.scripts.len() == 3, "unexpected RPG scripts");
    checked(bindings::install(lua, p))?;
    for name in HOOKS {
        let t: Table = checked(lua.named_registry_value(name))?;
        ensure!(t.raw_len() == 1, "missing or repeated RPG hook");
    }
    let _: Function = checked(lua.named_registry_value("crt.rpg.timer"))?;
    Ok(())
}

/// The actual player has immutable starting attributes. Keep allocated points
/// and experience independent from temporary effects and recompute bonuses.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RpgProgress {
    pub interface: u64,
    pub kills: u32,
    pub xp: u64,
    pub level: u8,
    pub points: u8,
    pub assigned: [u8; 4],
    pub class: Option<String>,
    pub slots: u8,
    #[serde(skip)]
    pub(crate) bonus: [u8; 5],
    #[serde(skip)]
    base: [u8; 4],
}
impl RpgProgress {
    fn level_for(xp: u64) -> u8 {
        ((xp as f64 / 2.2387).powf(1. / 3.65).floor() as u8).min(40)
    }
    fn next(&self) -> f64 {
        2.2387 * f64::from((self.level + 1).min(40)).powf(3.65) - self.xp as f64
    }
    fn validate(&self, kills: u32) -> Result<()> {
        ensure!(
            self.interface > 0
                && self.kills <= kills
                && (u64::from(self.kills)..=u64::from(self.kills) * 6553).contains(&self.xp)
                && self.level == Self::level_for(self.xp)
                && self.slots == 1 + self.level / 5
                && u16::from(self.points)
                    + self.assigned.iter().copied().map(u16::from).sum::<u16>()
                    == u16::from(self.level / 2),
            "invalid RPG progression"
        );
        if let Some(class) = &self.class {
            ensure!(
                CLASSES
                    .iter()
                    .any(|&(id, _, i)| class == id && self.base[i] + self.assigned[i] >= 8),
                "invalid RPG class"
            );
        }
        Ok(())
    }
    fn fields(&self) -> BTreeMap<String, String> {
        let mut values = BTreeMap::from([
            ("rpg_level".into(), self.level.to_string()),
            ("rpg_exp".into(), self.xp.to_string()),
            ("rpg_stat_points".into(), self.points.to_string()),
            ("rpg_max_traits".into(), self.slots.to_string()),
            ("rpg_level_scaling".into(), "100".into()),
            ("rpg_num_traits".into(), "0".into()),
            ("rpg_xp_to_next_level".into(), self.next().to_string()),
        ]);
        for (id, n) in STATS.into_iter().zip(self.assigned) {
            values.insert(format!("rpg_assigned_{id}"), n.to_string());
        }
        values
    }
    fn check_projection(&self, user: &bindings::Player) -> Result<()> {
        ensure!(
            user.class == self.class && user.values.len() == 11,
            "unexpected RPG player changes"
        );
        for (name, expected) in self.fields() {
            let got = user.values.get(&name).context("missing RPG attribute")?;
            if name == "rpg_xp_to_next_level" {
                ensure!(
                    (got.parse::<f64>()? - self.next()).abs() <= 1e-9 * (1. + self.next().abs()),
                    "invalid XP target"
                );
            } else {
                ensure!(got == &expected, "invalid RPG attribute {name}");
            }
        }
        Ok(())
    }
    fn refresh(&mut self, lua: &Lua, player: &AnyUserData) -> Result<()> {
        checked(player.borrow_mut::<bindings::Player>())?.bonus = [0; 5];
        let params = checked(lua.create_table())?;
        checked(params.raw_set("character", player.clone()))?;
        checked(dispatch(lua, "on_character_reset_stats", params))?;
        let user = checked(player.borrow::<bindings::Player>())?;
        self.check_projection(&user)?;
        let mut expected = [0; 5];
        expected[..4].copy_from_slice(&self.assigned);
        if let Some(class) = &self.class {
            let defs: Table = checked(lua.named_registry_value("crt.rpg.defs"))?;
            let row: Table = checked(defs.raw_get(class.as_str()))?;
            let bonuses: Table = checked(row.raw_get("stat_bonuses"))?;
            for (i, key) in ["str", "dex", "int", "per", "speed"].iter().enumerate() {
                let n = checked(bonuses.raw_get::<_, Option<f64>>(*key))?.unwrap_or(0.);
                ensure!((0.0..=1.0).contains(&n), "invalid class bonus");
                expected[i] += (n * f64::from(self.level)).floor() as u8;
            }
        }
        ensure!(expected == user.bonus, "invalid RPG bonus");
        self.bonus = expected;
        Ok(())
    }
}
impl Session {
    pub(crate) fn has_rpg(&self) -> bool {
        self.programs.iter().any(Program::rpg)
    }
    fn rpg_vm(&self, r: &RpgProgress, world: Option<&World>, new: bool, has: bool) -> Result<Lua> {
        let lua = self
            .programs
            .iter()
            .find(|p| p.rpg())
            .context("RPG disabled")?
            .start()?;
        checked(bindings::avatar(&lua, r, world, new, has))?;
        Ok(lua)
    }
    fn finish_rpg(&mut self, lua: &Lua, r: RpgProgress) -> Result<()> {
        let lines = messages(lua, ID)?;
        self.rpg = Some(r);
        for line in lines {
            self.message(line);
        }
        Ok(())
    }
    pub(crate) fn init_rpg(
        &mut self,
        world: &World,
        interface: Option<u64>,
        next: u64,
    ) -> Result<bool> {
        let new = self.rpg.is_none() && interface.is_some();
        let mut r = if let Some(id) = interface {
            RpgProgress {
                interface: id,
                slots: 1,
                ..Default::default()
            }
        } else {
            self.storage.read_progress()?
        };
        let s = world.survivor().context("RPG requires a survivor")?;
        let t = world.training();
        r.base = [
            s.strength,
            s.dexterity,
            t.map_or(8, |t| t.stats.intelligence),
            t.map_or(8, |t| t.stats.perception),
        ];
        r.validate(world.kills())?;
        let grant = new && r.interface == next;
        let lua = self.rpg_vm(&r, None, new, !grant)?;
        checked(dispatch(
            &lua,
            if new {
                "on_game_started"
            } else {
                "on_game_load"
            },
            checked(lua.create_table())?,
        ))?;
        let avatar: AnyUserData = checked(lua.named_registry_value("crt.avatar"))?;
        r.refresh(&lua, &avatar)?;
        ensure!(
            checked(avatar.borrow::<bindings::Player>())?.grant == grant,
            "invalid system interface grant"
        );
        self.finish_rpg(&lua, r)?;
        Ok(grant)
    }
    pub(crate) fn rpg_kill(&mut self, hp: u16) {
        if let Some(r) = self.rpg.clone() {
            if let Err(e) = self.award(r, hp) {
                self.report_error(e);
            }
        }
    }
    fn award(&mut self, mut r: RpgProgress, hp: u16) -> Result<()> {
        let lua = self.rpg_vm(&r, None, false, true)?;
        let avatar: AnyUserData = checked(lua.named_registry_value("crt.avatar"))?;
        let p = checked(lua.create_table())?;
        checked(p.raw_set("killer", avatar.clone()))?;
        checked(p.raw_set("mon", bindings::Victim(hp)))?;
        checked(dispatch(&lua, "on_mon_death", p))?;
        r.kills = r.kills.checked_add(1).context("RPG kill overflow")?;
        r.xp += u64::from((hp / 10).max(1));
        let level = RpgProgress::level_for(r.xp);
        r.points += level / 2 - r.level / 2;
        r.level = level;
        r.slots = 1 + level / 5;
        r.refresh(&lua, &avatar)?;
        self.finish_rpg(&lua, r)
    }
    pub(crate) fn rpg_stamina(&self) -> Result<u32> {
        let Some(r) = self
            .rpg
            .as_ref()
            .filter(|r| r.level > 0 && r.class.as_deref() == Some("RPG_WARRIOR"))
        else {
            return Ok(0);
        };
        let lua = self.rpg_vm(r, None, false, true)?;
        let timer: Function = checked(lua.named_registry_value("crt.rpg.timer"))?;
        checked(timer.call::<_, ()>(()))?;
        let avatar: AnyUserData = checked(lua.named_registry_value("crt.avatar"))?;
        let who = checked(avatar.borrow::<bindings::Player>())?;
        r.check_projection(&who)?;
        ensure!(
            who.stamina == 150 * u32::from(r.level),
            "unexpected periodic stamina"
        );
        Ok(who.stamina)
    }
}

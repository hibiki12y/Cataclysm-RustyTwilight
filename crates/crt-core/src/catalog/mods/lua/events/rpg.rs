//! Only validated character progress crosses the sandbox. Each operation reconstructs
//! the original hooks and checks their proposed changes before committing.
mod bindings;
mod classes;
mod menu;
mod party;
use super::{checked, devices::messages, dispatch, LuaMenu, Program, Session};
use crate::World;
use anyhow::{ensure, Context, Result};
use mlua::{AnyUserData, Function, Lua, Table};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
pub(in crate::catalog::mods::lua) const ID: &str = "rpg_system";
pub(super) const ACTION: &str = "RPG_SYSTEM_MENU";
const ITEM: &str = "system_interface";
const SOUL_SECONDS: u32 = 72 * 3600;
const SOUL_MOVES: u64 = SOUL_SECONDS as u64 * crate::MOVES_PER_TURN as u64;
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
    /// Half an XP is exact in BN and must survive two independent saves.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub half_xp: bool,
    /// Absence selects the original avatar-only hooks and menu.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_kills: Option<u32>,
    /// Older saves never applied the additional class mutation properties.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trait_rules: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damaged_soul_until: Option<u64>,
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
    fn experience(&self) -> f64 {
        self.xp as f64 + if self.half_xp { 0.5 } else { 0. }
    }
    fn level_for(&self) -> u8 {
        ((self.experience() / 2.2387).powf(1. / 3.65).floor() as u8).min(40)
    }
    fn next(&self) -> f64 {
        2.2387 * f64::from((self.level + 1).min(40)).powf(3.65) - self.experience()
    }
    fn validate_growth(&self, kills: u32) -> Result<()> {
        let shared = self.shared_kills.unwrap_or(0);
        let weight = 2 * u64::from(self.kills) + u64::from(shared);
        ensure!(
            self.kills <= kills
                && shared <= kills - self.kills
                && (!self.half_xp || shared > 0)
                && self
                    .xp
                    .checked_mul(2)
                    .and_then(|v| v.checked_add(u64::from(self.half_xp)))
                    .is_some_and(|xp| (weight..=weight * 6553).contains(&xp))
                && self.level == self.level_for()
                && self.slots == 1 + self.level / 5
                && u16::from(self.points)
                    + self.assigned.iter().copied().map(u16::from).sum::<u16>()
                    == u16::from(self.level / 2),
            "invalid RPG progression"
        );
        Ok(())
    }
    fn validate(&self, lua: &Lua, world: &World) -> Result<()> {
        self.validate_growth(world.kills())?;
        if let Some(end) = self.damaged_soul_until {
            ensure!(
                self.shared_kills.is_some()
                    && world.map().catalog().damaged_soul
                    && end
                        .checked_sub(world.elapsed_moves())
                        .is_some_and(|left| (1..=SOUL_MOVES).contains(&left)),
                "invalid damaged soul duration"
            );
        }
        ensure!(self.interface > 0, "missing RPG interface");
        if let Some(id) = self.class.as_deref() {
            ensure!(self.eligible(lua, world, id)?, "invalid RPG class");
        }
        self.validate_party(world)
    }
    fn fields(&self) -> BTreeMap<String, String> {
        let mut values = BTreeMap::from([
            ("rpg_level".into(), self.level.to_string()),
            ("rpg_exp".into(), self.experience().to_string()),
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
            if name == "rpg_exp" {
                ensure!(got.parse::<f64>()? == self.experience(), "invalid XP");
            } else if name == "rpg_xp_to_next_level" {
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
        let expected = self.bonuses(lua, self.class.as_deref())?;
        ensure!(expected == user.bonus, "invalid RPG bonus");
        self.bonus = expected;
        Ok(())
    }
}
impl Session {
    pub(crate) fn finish_soul(&mut self, now: u64) {
        if let Some(r) = self
            .rpg
            .as_mut()
            .filter(|r| r.damaged_soul_until.is_some_and(|until| now >= until))
        {
            r.damaged_soul_until = None;
            self.message(format!("{ID}: The spiritual damage heals."));
        }
    }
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
                shared_kills: Some(0),
                trait_rules: Some(world.map().catalog().rpg_trait_rules()?),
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
        if let Some(old) = self.rpg.as_ref() {
            ensure!(
                old.shared_kills.is_some() == r.shared_kills.is_some()
                    && old.trait_rules == r.trait_rules,
                "RPG rules changed"
            );
        }
        let grant = new && r.interface == next;
        let lua = self.rpg_vm(&r, None, new, !grant)?;
        r.validate(&lua, world)?;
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
    /// Supply one deterministic sample to the approved ranger timer only.
    /// The normal Lua sandbox still has neither random nor randomseed.
    pub(crate) fn rpg_thirst(&self, thirst: i32, seed: u64, tick: u64) -> Result<Option<i32>> {
        let Some(r) = self
            .rpg
            .as_ref()
            .filter(|r| r.class.as_deref() == Some("RPG_RANGER"))
        else {
            return Ok(None);
        };
        let lua = self.rpg_vm(r, None, false, true)?;
        let avatar: AnyUserData = checked(lua.named_registry_value("crt.avatar"))?;
        checked(avatar.borrow_mut::<bindings::Player>())?.thirst = thirst;
        let random = crate::random::Random(seed ^ 0x7270_675f_7469_636b ^ tick).uniform();
        let math: Table = checked(lua.globals().raw_get("math"))?;
        let sample = checked(lua.create_function(move |_, (): ()| Ok(random)))?;
        checked(math.raw_set("random", sample))?;
        let timer: Function = checked(lua.named_registry_value("crt.rpg.timer"))?;
        checked(timer.call::<_, ()>(()))?;
        let who = checked(avatar.borrow::<bindings::Player>())?;
        r.check_projection(&who)?;
        let expected = if thirst >= 40 && random > 0.75 {
            (-0.05 * f64::from(r.level) * 4.).floor() as i32
        } else {
            0
        };
        ensure!(
            who.relief == expected && who.stamina == 0,
            "unexpected ranger timer change"
        );
        Ok(Some(who.relief))
    }
    pub(crate) fn rpg_stamina(&self) -> Result<u32> {
        let Some(r) = self.rpg.as_ref().filter(|r| {
            r.level > 0
                && matches!(
                    r.class.as_deref(),
                    Some("RPG_WARRIOR" | "RPG_BERSERKER" | "RPG_GUARDIAN")
                )
        }) else {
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

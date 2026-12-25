//! Only validated character progress crosses the sandbox. Each operation reconstructs
//! the original hooks and checks their proposed changes before committing.
mod bindings;
mod classes;
mod menu;
mod party;
mod traits;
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
        let t = checked(super::registry::run_list(lua, name))?
            .context("missing or repeated RPG hook")?;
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
    /// Twice the experience that a BN import brought along. No kill of this
    /// world has earned it, so the growth check starts from it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub(crate) base_xp2: u64,
    /// Absence selects the original avatar-only hooks and menu.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_kills: Option<u32>,
    /// Older saves never applied the additional class mutation properties.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trait_rules: Option<u64>,
    /// None belongs to campaigns that predate the trait menu.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) traits: Option<Vec<traits::Selection>>,
    #[serde(default, skip_serializing_if = "traits::no_fraction")]
    pub(crate) health_fraction: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damaged_soul_until: Option<u64>,
    pub level: u8,
    pub points: u8,
    pub assigned: [u8; 4],
    pub class: Option<String>,
    /// Only campaigns with the information menu store a percentage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_scaling: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    class_origin: Option<classes::ClassOrigin>,
    pub slots: u8,
    #[serde(skip)]
    pub(crate) bonus: [u8; 5],
    #[serde(skip)]
    base: [u8; 4],
}
fn is_zero(n: &u64) -> bool {
    *n == 0
}
fn variable(vars: &BTreeMap<String, String>, key: &str) -> Result<Option<f64>> {
    let Some(text) = vars.get(key) else {
        return Ok(None);
    };
    let n: f64 = text
        .trim()
        .parse()
        .with_context(|| format!("invalid BN variable {key}"))?;
    ensure!(n.is_finite(), "invalid BN variable {key}");
    Ok(Some(n))
}
fn whole(n: f64, max: f64, key: &str) -> Result<u8> {
    ensure!(
        n.fract() == 0. && (0. ..=max).contains(&n),
        "invalid BN variable {key}"
    );
    Ok(n as u8)
}
impl RpgProgress {
    /// The progress that BN keeps as character variables. None when the
    /// character never started the system. The class and its traits are
    /// mutations of the character and not part of this record.
    pub(crate) fn imported(
        vars: &BTreeMap<String, String>,
        mut start: Self,
    ) -> Result<Option<Self>> {
        let Some(level) = variable(vars, "rpg_level")? else {
            return Ok(None);
        };
        start.level = whole(level, 40., "rpg_level")?;
        let exp = variable(vars, "rpg_exp")?.unwrap_or(0.);
        let twice = exp * 2.;
        ensure!(
            twice.fract() == 0. && (0. ..9e15).contains(&twice),
            "invalid BN variable rpg_exp"
        );
        start.base_xp2 = twice as u64;
        start.xp = start.base_xp2 / 2;
        start.half_xp = start.base_xp2 % 2 == 1;
        start.points = variable(vars, "rpg_stat_points")?
            .map_or(Ok(0), |n| whole(n, 255., "rpg_stat_points"))?;
        for (slot, id) in start.assigned.iter_mut().zip(STATS) {
            let key = format!("rpg_assigned_{id}");
            *slot = variable(vars, &key)?.map_or(Ok(0), |n| whole(n, 255., &key))?;
        }
        start.slots = 1 + start.level / 5;
        start.level_scaling = Some(
            variable(vars, "rpg_level_scaling")?
                .map_or(Ok(100), |n| whole(n, 255., "rpg_level_scaling"))?,
        );
        Ok(Some(start))
    }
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
                && (!self.half_xp || shared > 0 || self.base_xp2 > 0)
                && self
                    .xp
                    .checked_mul(2)
                    .and_then(|v| v.checked_add(u64::from(self.half_xp)))
                    .is_some_and(|xp| {
                        weight
                            .checked_mul(6553)
                            .and_then(|hi| {
                                let low = self.base_xp2.checked_add(weight)?;
                                let high = self.base_xp2.checked_add(hi)?;
                                Some((low..=high).contains(&xp))
                            })
                            .unwrap_or(false)
                    })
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
        self.validate_class(lua, world)?;
        self.validate_traits(lua, world)?;
        self.validate_party(world)
    }
    fn fields(&self) -> BTreeMap<String, String> {
        let mut values = BTreeMap::from([
            ("rpg_level".into(), self.level.to_string()),
            ("rpg_exp".into(), self.experience().to_string()),
            ("rpg_stat_points".into(), self.points.to_string()),
            ("rpg_max_traits".into(), self.slots.to_string()),
            (
                "rpg_level_scaling".into(),
                self.level_scaling.unwrap_or(100).to_string(),
            ),
            (
                "rpg_num_traits".into(),
                self.selected_traits().count().to_string(),
            ),
            ("rpg_xp_to_next_level".into(), self.next().to_string()),
        ]);
        for (id, n) in STATS.into_iter().zip(self.assigned) {
            values.insert(format!("rpg_assigned_{id}"), n.to_string());
        }
        values
    }
    fn check_projection(&self, user: &bindings::Player) -> Result<()> {
        ensure!(
            user.class == self.class
                && user.values.len() == 11
                && user.traits.len() == self.selected_traits().count()
                && self.selected_traits().all(|id| user.traits.contains(id)),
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
    pub(crate) fn notice(&mut self, line: String) {
        self.message(line);
    }
    /// Whether the approved program of the mod `id` runs in this session.
    pub(crate) fn runs(&self, id: &str) -> bool {
        self.programs.iter().any(|p| p.id == id)
    }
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
        imported: Option<&BTreeMap<String, String>>,
    ) -> Result<bool> {
        let new = self.rpg.is_none() && interface.is_some();
        let mut resumed = false;
        let mut r = if let Some(id) = interface {
            let start = RpgProgress {
                interface: id,
                slots: 1,
                shared_kills: Some(0),
                trait_rules: Some(world.map().catalog().rpg_selection_rules()?),
                traits: Some(Vec::new()),
                level_scaling: Some(100),
                ..Default::default()
            };
            match imported.filter(|_| new) {
                Some(vars) => match RpgProgress::imported(vars, start.clone())
                    .context("invalid RPG state in the BN save")?
                {
                    Some(r) => {
                        resumed = true;
                        r
                    }
                    None => start,
                },
                None => start,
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
                    && old.trait_rules == r.trait_rules
                    && old.traits.is_some() == r.traits.is_some()
                    && old.level_scaling.is_some() == r.level_scaling.is_some(),
                "RPG rules changed"
            );
        }
        let grant = new && r.interface == next;
        // A BN character that has the progress variables loads; it never starts.
        let started = new && !resumed;
        let lua = self.rpg_vm(&r, None, started, !grant)?;
        r.validate(&lua, world)?;
        checked(dispatch(
            &lua,
            if started {
                "on_game_started"
            } else {
                "on_game_load"
            },
            checked(lua.create_table())?,
        ))?;
        let avatar: AnyUserData = checked(lua.named_registry_value("crt.avatar"))?;
        r.refresh(&lua, &avatar)?;
        ensure!(
            checked(avatar.borrow::<bindings::Player>())?.grant == (grant && started),
            "invalid system interface grant"
        );
        self.finish_rpg(&lua, r)?;
        Ok(grant)
    }
    /// Execute the original timer once per boundary, including when a
    /// ranger has selected several periodic traits at the same time.
    pub(crate) fn rpg_tick(&self, thirst: i32, seed: u64, tick: u64) -> Result<Option<Periodic>> {
        let Some(r) = self.rpg.as_ref().filter(|r| r.level > 0) else {
            return Ok(None);
        };
        let warrior = matches!(
            r.class.as_deref(),
            Some("RPG_WARRIOR" | "RPG_BERSERKER" | "RPG_GUARDIAN")
        );
        let ranger = thirst >= 40 && r.class.as_deref() == Some("RPG_RANGER");
        let power = r.has_rpg_trait("RPG_TRAIT_BIONIC_SYMBIOTE");
        let health = r.has_rpg_trait("RPG_TRAIT_VITAL_ESSENCE");
        let blood = r.has_rpg_trait("RPG_TRAIT_RADIOACTIVE_BLOOD");
        if !(warrior || ranger || power || health || blood) {
            return Ok(None);
        }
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
        let scaled = u16::from(r.level) * u16::from(r.level_scaling.unwrap_or(100));
        let relief = if ranger && random > 0.75 {
            (-0.05 * f64::from(r.level) * r.scale() * 4.).floor() as i32
        } else {
            0
        };
        ensure!(
            who.relief == relief
                && who.stamina == u32::from(warrior) * 150 * u32::from(scaled) / 100
                && who.power_j == u32::from(power) * 2000 * u32::from(scaled) / 100
                && who.radiation == u16::from(blood) * scaled.div_ceil(200)
                && who.health == u8::from(health) * (scaled / 50) as u8
                && who.heal == 0,
            "unexpected periodic RPG changes"
        );
        Ok(Some(Periodic {
            relief: who.relief,
            stamina: who.stamina,
            power_j: who.power_j,
            radiation: who.radiation,
            health: who.health,
        }))
    }
}
pub(crate) struct Periodic {
    pub(crate) relief: i32,
    pub(crate) stamina: u32,
    pub(crate) power_j: u32,
    pub(crate) radiation: u16,
    pub(crate) health: u8,
}

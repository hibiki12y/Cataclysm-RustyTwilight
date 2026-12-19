//! Keep UI row order stable. The approved Lua module supplies the actual
//! requirements and per-level bonuses for both selection and save checks.
use super::{checked, RpgProgress, World, CLASSES, STATS};
use anyhow::{ensure, Context, Result};
use mlua::{Lua, Table};

pub(super) const PRESTIGE: [(&str, &str, usize); 8] = [
    ("RPG_BERSERKER", "[Berserker]", 0),
    ("RPG_GUARDIAN", "[Guardian]", 0),
    ("RPG_MYSTIC", "[Mystic]", 1),
    ("RPG_SCHOLAR", "[Scholar]", 1),
    ("RPG_ACROBAT", "[Acrobat]", 2),
    ("RPG_ASSASSIN", "[Assassin]", 2),
    ("RPG_RANGER", "[Ranger]", 3),
    ("RPG_CRAFTSMAN", "[Craftsman]", 3),
];

pub(super) fn rows(
    class: Option<&str>,
    extended: bool,
) -> &'static [(&'static str, &'static str, usize)] {
    match class {
        None => &CLASSES,
        Some(id) if extended => CLASSES
            .iter()
            .position(|r| r.0 == id)
            .map_or(&[], |base| &PRESTIGE[base * 2..base * 2 + 2]),
        _ => &[],
    }
}

fn definition<'a>(lua: &'a Lua, id: &str) -> Result<Table<'a>> {
    let defs: Table = checked(lua.named_registry_value("crt.rpg.defs"))?;
    checked(defs.raw_get(id))
}

impl RpgProgress {
    pub(super) fn bonuses(&self, lua: &Lua, class: Option<&str>) -> Result<[u8; 5]> {
        let mut expected = [0; 5];
        expected[..4].copy_from_slice(&self.assigned);
        if let Some(class) = class {
            let row = definition(lua, class)?;
            let bonuses: Table = checked(row.raw_get("stat_bonuses"))?;
            for (i, key) in STATS.into_iter().chain(["speed"]).enumerate() {
                let n = checked(bonuses.raw_get::<_, Option<f64>>(key))?.unwrap_or(0.);
                ensure!(
                    (0.0..=if i == 4 { 1.5 } else { 1.0 }).contains(&n),
                    "invalid class bonus"
                );
                expected[i] += (n * f64::from(self.level)).floor() as u8;
            }
        }
        Ok(expected)
    }

    /// A prestige class is selected with the old class's bonuses still
    /// active. Recreate that exact view when validating a saved promotion.
    pub(super) fn eligible(&self, lua: &Lua, world: &World, id: &str) -> Result<bool> {
        let base = if CLASSES.iter().any(|r| r.0 == id) {
            None
        } else {
            ensure!(self.shared_kills.is_some(), "unsupported RPG class");
            let &(_, _, i) = PRESTIGE
                .iter()
                .find(|r| r.0 == id)
                .context("unknown RPG class")?;
            let (base, _, stat) = CLASSES[i];
            if self.base[stat] + self.assigned[stat] < 8 {
                return Ok(false);
            }
            Some(base)
        };
        self.requirements_met(lua, world, id, base)
    }

    pub(super) fn requirements_met(
        &self,
        lua: &Lua,
        world: &World,
        id: &str,
        base: Option<&str>,
    ) -> Result<bool> {
        let row = definition(lua, id)?;
        let req: Table = checked(row.raw_get("requirements"))?;
        if self.level < checked(req.raw_get::<_, Option<u8>>("level"))?.unwrap_or(0) {
            return Ok(false);
        }
        let bonus = self.bonuses(lua, base)?;
        if let Some(stats) = checked(req.raw_get::<_, Option<Table>>("stats"))? {
            for pair in stats.pairs::<String, u8>() {
                let (key, threshold) = checked(pair)?;
                let i = STATS
                    .iter()
                    .position(|s| s.eq_ignore_ascii_case(&key))
                    .context("unknown RPG attribute")?;
                if self.base[i] + bonus[i] < threshold {
                    return Ok(false);
                }
            }
        }
        if let Some(skills) = checked(req.raw_get::<_, Option<Table>>("skills"))? {
            for pair in skills.pairs::<String, u8>() {
                let (key, threshold) = checked(pair)?;
                if world.skill(&key) < threshold {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

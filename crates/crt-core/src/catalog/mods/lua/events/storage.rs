use super::devices::{Network, Rates, TELEPORT};
use super::{checked, ensure, BTreeMap, Context, Lua, Result, Table};
use mlua::{MetaMethod, UserData, UserDataFields, UserDataMethods, Value};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct Tripoint(pub(crate) i32, pub(crate) i32, pub(crate) i32);

impl UserData for Tripoint {
    fn add_fields<'lua, F: UserDataFields<'lua, Self>>(fields: &mut F) {
        fields.add_field_method_get("x", |_, p| Ok(p.0));
        fields.add_field_method_get("y", |_, p| Ok(p.1));
        fields.add_field_method_get("z", |_, p| Ok(p.2));
    }
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(methods: &mut M) {
        methods.add_method("raw", |_, p, ()| Ok(*p));
        methods.add_method("to_ms", |_, p, ()| {
            Ok(Self(
                p.0.checked_mul(24)
                    .ok_or_else(|| mlua::Error::runtime("coordinate overflow"))?,
                p.1.checked_mul(24)
                    .ok_or_else(|| mlua::Error::runtime("coordinate overflow"))?,
                p.2,
            ))
        });
        methods.add_meta_method(MetaMethod::Add, |_, a, b: mlua::AnyUserData| {
            let b = b.borrow::<Self>()?;
            let add = |x: i32, y| {
                x.checked_add(y)
                    .ok_or_else(|| mlua::Error::runtime("coordinate overflow"))
            };
            Ok(Self(add(a.0, b.0)?, add(a.1, b.1)?, add(a.2, b.2)?))
        });
        methods.add_method("project_combine", |_, p, b: mlua::AnyUserData| {
            let b = b.borrow::<Self>()?;
            let axis = |v: i32, d: i32| {
                v.checked_mul(24)
                    .and_then(|v| v.checked_add(d))
                    .ok_or_else(|| mlua::Error::runtime("coordinate overflow"))
            };
            if !(0..24).contains(&b.0) || !(0..24).contains(&b.1) || b.2 != 0 {
                return Err(mlua::Error::runtime("invalid tile offset"));
            }
            Ok(Self(axis(p.0, b.0)?, axis(p.1, b.1)?, p.2))
        });
        methods.add_method("to_omt", |_, p, ()| Ok(p.omt()));
        methods.add_method("rl_dist", |_, p, q: mlua::AnyUserData| {
            Ok(p.distance(*q.borrow::<Tripoint>()?))
        });
        methods.add_meta_method(MetaMethod::Eq, |_, p, q: mlua::AnyUserData| {
            Ok(p == &*q.borrow::<Tripoint>()?)
        });
        methods.add_meta_method(MetaMethod::ToString, |_, p, ()| {
            Ok(format!("({},{},{})", p.0, p.1, p.2))
        });
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stored {
    Integer(i64),
    Number(f64),
    Text(String),
    Boolean(bool),
    Tripoint(Tripoint),
    Networks(BTreeMap<String, Network>),
    Rates(Rates),
}
type Fields = BTreeMap<String, Stored>;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Storage(BTreeMap<String, Fields>);

fn check(fields: &Fields) -> Result<()> {
    ensure!(fields.len() <= 128, "too many Lua storage keys");
    for (key, value) in fields {
        ensure!(
            !key.is_empty() && key.len() <= 128 && !key.chars().any(char::is_control),
            "invalid Lua storage key"
        );
        match value {
            Stored::Text(s) => ensure!(s.len() <= 2048, "oversize Lua storage value"),
            Stored::Number(n) => ensure!(n.is_finite(), "invalid Lua storage number"),
            _ => {}
        }
    }
    Ok(())
}
impl Storage {
    pub(super) fn civilian_setting(&self) -> Option<bool> {
        let fields = self.0.get("civilians")?;
        match fields.get("PULPING_ENABLED") {
            Some(Stored::Boolean(b)) if fields.len() == 1 => Some(*b),
            _ => None,
        }
    }
    pub(super) fn save_books(&mut self, id: u64, books: &str) -> Result<()> {
        let fields = self
            .0
            .get_mut(super::ebook::ID)
            .context("missing tablet storage")?;
        fields.insert(id.to_string(), Stored::Text(books.to_owned()));
        check(fields)?;
        self.size_limit()
    }
    pub(super) fn libraries(&self) -> Result<BTreeMap<u64, &str>> {
        let mut result = BTreeMap::new();
        if let Some(fields) = self.0.get(super::ebook::ID) {
            for (key, value) in fields {
                let id = key.parse::<u64>()?;
                let Stored::Text(books) = value else {
                    anyhow::bail!("invalid tablet library")
                };
                ensure!(
                    id > 0 && key == &id.to_string() && !books.is_empty(),
                    "invalid tablet key"
                );
                result.insert(id, books.as_str());
            }
        }
        Ok(result)
    }
    pub(super) fn bind_remote(&mut self, id: u64, zone: &str, base: Tripoint) -> Result<()> {
        let fields = self
            .0
            .get_mut(super::remote::ID)
            .context("missing smart remote storage")?;
        ensure!(
            fields
                .insert(
                    id.to_string(),
                    Stored::Text(serde_json::to_string(&(zone, base))?)
                )
                .is_none(),
            "duplicate remote"
        );
        check(fields)?;
        self.size_limit()
    }
    pub(super) fn remotes(&self) -> Result<BTreeMap<u64, (String, Tripoint)>> {
        let mut result = BTreeMap::new();
        if let Some(fields) = self.0.get(super::remote::ID) {
            for (key, value) in fields {
                let id = key.parse::<u64>()?;
                let Stored::Text(text) = value else {
                    anyhow::bail!("invalid remote data")
                };
                let (zone, base): (String, Tripoint) = serde_json::from_str(text)?;
                ensure!(
                    id > 0 && key == &id.to_string() && !zone.is_empty() && zone.len() <= 256,
                    "invalid remote binding"
                );
                result.insert(id, (zone, base));
            }
        }
        Ok(result)
    }
    pub(super) fn rates(&self) -> Option<Rates> {
        match self.0.get(TELEPORT)?.get("@rates")? {
            Stored::Rates(r) => Some(*r),
            _ => None,
        }
    }
    pub(super) fn set_rates(&mut self, rates: Rates) -> Result<()> {
        rates.validate()?;
        self.0
            .get_mut(TELEPORT)
            .context("unauthorized teleporter")?
            .insert("@rates".into(), Stored::Rates(rates));
        self.size_limit()
    }
    pub(super) fn remove_network(&mut self, zone: &str) -> Result<()> {
        let Some(Stored::Networks(zones)) = self
            .0
            .get_mut(TELEPORT)
            .and_then(|fields| fields.get_mut("@devices"))
        else {
            anyhow::bail!("unauthorized teleporter")
        };
        ensure!(zones.remove(zone).is_some(), "missing deployed device");
        Ok(())
    }
    pub(super) fn init_network(&mut self, id: &str) {
        self.0.insert(
            id.into(),
            BTreeMap::from([("@devices".into(), Stored::Networks(BTreeMap::new()))]),
        );
    }
    pub(super) fn networks(&self, id: &str) -> Option<&BTreeMap<String, Network>> {
        match self.0.get(id)?.get("@devices")? {
            Stored::Networks(n) => Some(n),
            _ => None,
        }
    }
    pub(super) fn set_network(&mut self, id: &str, zone: &str, net: Network) -> Result<()> {
        net.validate(id, id == TELEPORT && self.rates().is_some())?;
        let Some(Stored::Networks(zones)) = self
            .0
            .get_mut(id)
            .and_then(|fields| fields.get_mut("@devices"))
        else {
            anyhow::bail!("unauthorized device storage")
        };
        zones.insert(zone.into(), net);
        self.size_limit()
    }
    pub(super) fn set_choice(&mut self, choice: Option<i32>) -> Result<()> {
        let mut fields = Fields::new();
        if let Some(n) = choice {
            fields.insert("choice".into(), Stored::Integer(n.into()));
        }
        self.0.insert("@menu".into(), fields);
        self.size_limit()
    }
    pub(super) fn choice(&self) -> Result<Option<i32>> {
        let fields = self.0.get("@menu").context("missing Lua menu")?;
        if fields.is_empty() {
            return Ok(None);
        }
        ensure!(fields.len() == 1, "invalid Lua menu");
        match fields.get("choice") {
            Some(Stored::Integer(n)) => Ok(Some(i32::try_from(*n)?)),
            _ => anyhow::bail!("invalid Lua menu selection"),
        }
    }
    pub(super) fn check(&self, expected: &Self) -> Result<()> {
        ensure!(
            self.0.keys().eq(expected.0.keys()),
            "unexpected Lua storage modules"
        );
        ensure!(
            self.civilian_setting().is_some() == expected.civilian_setting().is_some(),
            "invalid civilian options"
        );
        if let Some(fields) = self.0.get(super::drones::ID) {
            let Some(Stored::Text(mode)) = fields.get("mode") else {
                anyhow::bail!("missing drone mode")
            };
            self.debug_mode(mode)?;
            for id in self.drone_zones() {
                self.drone_births(id)?;
            }
        }
        if let Some(values) = self.0.get("@avatar") {
            ensure!(
                values.values().all(|v| matches!(v, Stored::Text(_))),
                "non-text avatar value"
            );
        }
        for (id, fields) in &self.0 {
            ensure!(
                id != super::callbacks::ID || fields.is_empty(),
                "unexpected test callback storage"
            );
            let typed = expected.networks(id).is_some();
            let configurable = id == TELEPORT && expected.rates().is_some();
            if configurable {
                self.rates()
                    .context("missing controller settings")?
                    .validate()?;
            }
            ensure!(
                typed == self.networks(id).is_some()
                    && (typed
                        || fields
                            .values()
                            .all(|v| !matches!(v, Stored::Networks(_) | Stored::Rates(_)))),
                "unexpected Lua device data"
            );
            if typed {
                ensure!(
                    fields.len() == 1 + usize::from(configurable),
                    "invalid Lua device storage"
                );
                for (zone, net) in self.networks(id).expect("typed network") {
                    ensure!(!zone.is_empty() && zone.len() <= 256, "invalid device zone");
                    net.validate(id, configurable)?;
                }
            }
            check(fields)?;
        }
        self.size_limit()
    }
    fn size_limit(&self) -> Result<()> {
        const MAX_STORAGE_BYTES: usize = 256 * 1024;
        struct ByteCounter(usize);
        impl std::io::Write for ByteCounter {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0 = self.0.saturating_add(buf.len());
                if self.0 > MAX_STORAGE_BYTES {
                    return Err(std::io::Error::other("Lua storage limit exceeded"));
                }
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut counter = ByteCounter(0);
        serde_json::to_writer(&mut counter, self).map_err(|e| {
            if counter.0 > MAX_STORAGE_BYTES {
                anyhow::anyhow!("Lua storage limit exceeded")
            } else {
                anyhow::Error::from(e)
            }
        })?;
        Ok(())
    }
    // '@' is not legal in a mod id. Creature values are shared by character
    // callbacks, independently of each script's private game.mod_storage.
    pub(super) fn init_character(&mut self) {
        self.0.insert("@avatar".into(), Fields::new());
    }
    pub(super) fn has_character(&self) -> bool {
        self.0.contains_key("@avatar")
    }
    pub(super) fn apply_character(&self, lua: &Lua) -> Result<()> {
        let values = checked(lua.create_table())?;
        checked(lua.set_named_registry_value("crt.values", values))?;
        self.apply_table("@avatar", lua, "crt.values")
    }
    pub(super) fn capture_character(&mut self, lua: &Lua) -> Result<()> {
        self.capture_table("@avatar", lua, "crt.values")
    }
    pub(super) fn capture(&mut self, id: &str, lua: &Lua) -> Result<()> {
        self.capture_table(id, lua, "crt.storage")
    }
    fn capture_table(&mut self, id: &str, lua: &Lua, key: &str) -> Result<()> {
        let table: Table = checked(lua.named_registry_value(key))?;
        let mut fields = Fields::new();
        for pair in table.pairs::<Value, Value>() {
            ensure!(fields.len() < 128, "too many Lua storage keys");
            let (key, value) = checked(pair)?;
            let Value::String(key) = key else {
                anyhow::bail!("Lua storage requires string keys")
            };
            let name = checked(key.to_str())?.to_owned();
            let val = match value {
                Value::Integer(n) => Stored::Integer(n),
                Value::Number(n) => Stored::Number(n),
                Value::Boolean(b) => Stored::Boolean(b),
                Value::String(s) => Stored::Text(checked(s.to_str())?.to_owned()),
                Value::UserData(obj) => Stored::Tripoint(*checked(obj.borrow::<Tripoint>())?),
                _ => anyhow::bail!("unsupported Lua storage value at {name}"),
            };
            fields.insert(name, val);
        }
        check(&fields)?;
        self.0.insert(id.to_owned(), fields);
        self.size_limit()
    }
    pub(super) fn apply(&self, id: &str, lua: &Lua) -> Result<()> {
        self.apply_table(id, lua, "crt.storage")
    }
    fn apply_table(&self, id: &str, lua: &Lua, key: &str) -> Result<()> {
        let table: Table = checked(lua.named_registry_value(key))?;
        // Mutate the table in place so module-local references stay valid.
        checked(super::clear_table(&table))?;
        for (key, value) in self.0.get(id).context("missing Lua storage")? {
            checked(match value {
                Stored::Networks(_) | Stored::Rates(_) => {
                    anyhow::bail!("device data requires typed access")
                }
                Stored::Boolean(b) => table.raw_set(key.as_str(), *b),
                Stored::Integer(n) => table.raw_set(key.as_str(), *n),
                Stored::Number(n) => table.raw_set(key.as_str(), *n),
                Stored::Text(s) => table.raw_set(key.as_str(), s.as_str()),
                Stored::Tripoint(p) => table.raw_set(key.as_str(), *p),
            })?;
        }
        Ok(())
    }
}

impl Storage {
    pub(super) fn init_drones(&mut self) {
        self.0.insert("@drones".into(), Fields::new());
    }
    pub(super) fn debug_mode(&self, mode: &str) -> Result<()> {
        let fields = self
            .0
            .get(super::drones::ID)
            .context("missing drone settings")?;
        ensure!(
            matches!(mode, "attack" | "follow" | "ignore")
                && fields.contains_key("mode")
                && fields.contains_key("mine_center"),
            "invalid drone settings"
        );
        for (k, v) in fields {
            let Stored::Text(s) = v else {
                anyhow::bail!("invalid drone value")
            };
            ensure!(
                match k.as_str() {
                    "mode" => s == mode,
                    "fetch_item" | "fetch_target" | "drop_target" | "mine_center"
                    | "attack_target" => s.is_empty(),
                    _ => false,
                },
                "invalid drone field"
            );
        }
        Ok(())
    }
    pub(crate) fn drone_births(&self, id: &str) -> Result<Vec<super::DroneBirth>> {
        let Some(value) = self.0.get("@drones").and_then(|m| m.get(id)) else {
            return Ok(vec![]);
        };
        let Stored::Text(text) = value else {
            anyhow::bail!("invalid drone roster")
        };
        ensure!(text.len() <= 2048, "oversize drone roster");
        let rows: Vec<super::DroneBirth> = serde_json::from_str(text)?;
        ensure!(
            (1..=16).contains(&rows.len())
                && rows
                    .windows(2)
                    .all(|p| p[0].slot.checked_add(1) == Some(p[1].slot) && p[0].time < p[1].time),
            "invalid drone origin"
        );
        Ok(rows)
    }
    pub(crate) fn drone_zones(&self) -> impl Iterator<Item = &str> {
        self.0
            .get("@drones")
            .into_iter()
            .flat_map(|r| r.keys().map(String::as_str))
    }
}
impl super::Session {
    pub(crate) fn record_drone(&mut self, id: &str, birth: super::DroneBirth) -> Result<()> {
        let mut births = self.storage.drone_births(id)?;
        births.push(birth);
        let entries = self
            .storage
            .0
            .get_mut("@drones")
            .context("unauthorized drone spawn")?;
        entries.insert(id.into(), Stored::Text(serde_json::to_string(&births)?));
        check(entries)?;
        self.storage.drone_births(id)?;
        self.storage.size_limit()
    }
}

impl Storage {
    pub(super) fn write_progress(&mut self, r: &super::RpgProgress) -> Result<()> {
        let fields = self
            .0
            .get_mut(super::rpg::ID)
            .context("RPG system not approved")?;
        fields.insert("avatar".into(), Stored::Text(serde_json::to_string(r)?));
        check(fields)?;
        self.size_limit()
    }
    pub(super) fn read_progress(&self) -> Result<super::RpgProgress> {
        let fields = self.0.get(super::rpg::ID).context("missing RPG storage")?;
        ensure!(fields.len() == 1, "invalid RPG storage");
        let Some(Stored::Text(saved)) = fields.get("avatar") else {
            anyhow::bail!("missing RPG progress")
        };
        Ok(serde_json::from_str(saved)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: verifies `Storage::size_limit` accepts JSON encodings up to
    /// `256 * 1024` bytes and rejects `256 * 1024 + 1` bytes using the
    /// zero-allocation `ByteCounter` writer.
    /// Why: guarantees exact parity with the previous `serde_json::to_vec`
    /// length check without allocating the full JSON buffer per hook.
    /// How: pads a single stored text field to hit the exact byte boundary and
    /// one byte past it.
    #[test]
    fn storage_size_limit_matches_json_byte_count() {
        let mut storage = Storage::default();
        let mut fields = Fields::new();
        fields.insert("a".into(), Stored::Text(String::new()));
        storage.0.insert("m".into(), fields);
        let base_len = serde_json::to_vec(&storage).unwrap().len();
        let pad = 256 * 1024 - base_len;
        storage
            .0
            .get_mut("m")
            .unwrap()
            .insert("a".into(), Stored::Text("x".repeat(pad)));
        assert_eq!(serde_json::to_vec(&storage).unwrap().len(), 256 * 1024);
        assert!(storage.size_limit().is_ok());

        storage
            .0
            .get_mut("m")
            .unwrap()
            .insert("a".into(), Stored::Text("x".repeat(pad + 1)));
        let err = storage.size_limit().unwrap_err();
        assert!(err.to_string().contains("Lua storage limit exceeded"));
    }
}

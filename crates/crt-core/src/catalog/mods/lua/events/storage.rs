use super::{checked, ensure, BTreeMap, Context, Lua, Result, Table};
use mlua::{MetaMethod, UserData, UserDataFields, UserDataMethods, Value};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(super) struct Tripoint(pub(super) i32, pub(super) i32, pub(super) i32);

impl UserData for Tripoint {
    fn add_fields<'lua, F: UserDataFields<'lua, Self>>(fields: &mut F) {
        fields.add_field_method_get("x", |_, p| Ok(p.0));
        fields.add_field_method_get("y", |_, p| Ok(p.1));
        fields.add_field_method_get("z", |_, p| Ok(p.2));
    }
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(methods: &mut M) {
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
    pub(super) fn check(&self, expected: &Self) -> Result<()> {
        ensure!(
            self.0.keys().eq(expected.0.keys()),
            "unexpected Lua storage modules"
        );
        for fields in self.0.values() {
            check(fields)?;
        }
        self.size_limit()
    }
    fn size_limit(&self) -> Result<()> {
        ensure!(
            serde_json::to_vec(&self)?.len() <= 256 * 1024,
            "Lua storage limit exceeded"
        );
        Ok(())
    }
    pub(super) fn capture(&mut self, id: &str, lua: &Lua) -> Result<()> {
        let table: Table = checked(lua.named_registry_value("crt.storage"))?;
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
        let table: Table = checked(lua.named_registry_value("crt.storage"))?;
        // Mutate the table in place so module-local references stay valid.
        checked(table.clear())?;
        for (key, value) in self.0.get(id).context("missing Lua storage")? {
            checked(match value {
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

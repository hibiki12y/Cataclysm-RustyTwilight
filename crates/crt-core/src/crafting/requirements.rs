mod text;
pub(super) use text::Needs;

use super::{capabilities::Tools, RecipeCatalog};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{borrow::Cow, collections::BTreeMap};

/// Positive tools consume charges. Negative tools must be present and
/// components always have positive quantities. Each group offers alternatives.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Component {
    pub id: String,
    pub count: i32,
    pub recoverable: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Quality {
    pub id: String,
    #[serde(default = "one")]
    pub level: i16,
    #[serde(default = "one")]
    pub amount: u16,
}

fn one<T: From<u8>>() -> T {
    1.into()
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Requirements {
    pub components: Vec<Vec<Component>>,
    pub tools: Vec<Vec<Component>>,
    pub qualities: Vec<Vec<Quality>>,
}

fn group(value: &Value) -> &[Value] {
    value
        .as_array()
        .map_or(std::slice::from_ref(value), Vec::as_slice)
}

fn array<'a>(row: &'a Value, key: &str) -> Result<&'a [Value]> {
    match row.get(key) {
        None => Ok(&[]),
        Some(v) => v
            .as_array()
            .map(Vec::as_slice)
            .with_context(|| format!("invalid {key} array")),
    }
}

/// One alternative in a list of components or tools.
#[derive(Clone, Debug, PartialEq)]
struct Choice<'a> {
    id: Cow<'a, str>,
    count: i32,
    /// The id names a requirement that has the actual alternatives.
    list: bool,
    recoverable: bool,
}

impl<'a> Choice<'a> {
    fn read(value: &'a Value, tool: bool) -> Result<Self> {
        let (id, count, flags) = if let (true, Some(id)) = (tool, value.as_str()) {
            (id, -1, &[][..])
        } else {
            let args = value
                .as_array()
                .filter(|a| a.len() >= 2)
                .context("expected id and count")?;
            let count = i32::deserialize(&args[1])?;
            let id = args[0].as_str().context("invalid component id")?;
            (id, count, &args[2..])
        };
        Ok(Self {
            id: id.into(),
            count,
            list: flags.iter().any(|s| s == "LIST"),
            recoverable: !flags.iter().any(|s| s == "NO_RECOVER"),
        })
    }
}

struct Expansion<'a> {
    raw: &'a BTreeMap<String, Value>,
    tools: &'a Tools,
    remaining: usize,
    path: Vec<String>,
}

impl Expansion<'_> {
    fn entry(
        &mut self,
        key: &str,
        choice: Result<Choice<'_>>,
        factor: i32,
        out: &mut Vec<Component>,
    ) -> Result<()> {
        self.remaining = self
            .remaining
            .checked_sub(1)
            .context("requirement expansion too large")?;
        let tool = key == "tools";
        let choice = choice?;
        let (id, count) = (choice.id, choice.count);
        ensure!(
            !id.is_empty() && (count > 0 || tool && count < 0),
            "invalid {key} count for {id}"
        );
        let count = if factor == 1 {
            count
        } else {
            multiply(count, factor)?
        };
        if choice.list {
            ensure!(
                count > 0 && self.path.len() < 64 && !self.path.iter().any(|k| *k == id),
                "invalid or recursive LIST {id}"
            );
            let target = self
                .raw
                .get(&*id)
                .with_context(|| format!("unknown LIST {id}"))?;
            let choices = array(target, key)?
                .first()
                .with_context(|| format!("missing {key} for LIST {id}"))?;
            self.path.push(id.into_owned());
            for entry in group(choices) {
                self.entry(key, Choice::read(entry, tool), count, out)?;
            }
            self.path.pop();
            return Ok(());
        }
        let id = match self.tools.migrations.get(&*id) {
            Some(new) => new.into(),
            None => id,
        };
        if let Some(old) = out.iter_mut().find(|c| c.id == id) {
            old.count = old.count.min(count);
        } else {
            out.push(Component {
                id: id.into_owned(),
                count,
                recoverable: choice.recoverable,
            });
        }
        Ok(())
    }

    fn alternatives<'c, G: Iterator<Item = Result<Choice<'c>>>>(
        &mut self,
        key: &str,
        lists: impl Iterator<Item = G>,
    ) -> Result<Vec<Vec<Component>>> {
        let mut groups = Vec::new();
        for list in lists {
            let mut choices = Vec::new();
            for choice in list {
                self.entry(key, choice, 1, &mut choices)?;
            }
            if choices.is_empty() {
                continue;
            }
            if key == "tools" {
                let mut expanded = Vec::<Component>::with_capacity(choices.len());
                let known = |list: &[Component], id: &str| list.iter().any(|e| e.id == id);
                for choice in choices {
                    let subtypes = self.tools.substitutes.get(&choice.id);
                    let count = choice.count;
                    if !known(&expanded, &choice.id) {
                        expanded.push(Component {
                            recoverable: true,
                            ..choice
                        });
                    }
                    for (id, &factor) in subtypes.into_iter().flatten() {
                        if known(&expanded, id) {
                            continue;
                        }
                        let count = count.checked_mul(factor).context("tool charge overflow")?;
                        expanded.push(Component {
                            id: id.clone(),
                            count,
                            recoverable: true,
                        });
                    }
                }
                choices = expanded;
            }
            groups.push(choices);
        }
        Ok(groups)
    }
}

fn multiply(count: i32, factor: i32) -> Result<i32> {
    Ok(count
        .checked_mul(factor)
        .context("requirement count overflow")?
        .max(-1))
}

impl Requirements {
    /// The usual form was already decoded into `needs`. The members of `row`
    /// are in any other form, or absent.
    pub(super) fn read(
        row: &Value,
        needs: Option<Needs>,
        raw: &BTreeMap<String, Value>,
        tools: &Tools,
    ) -> Result<Self> {
        let mut exp = Expansion {
            raw,
            tools,
            remaining: 65536,
            path: Vec::new(),
        };
        if let Some(needs) = needs {
            return needs.expand(exp);
        }
        let mut qualities = Vec::new();
        for entry in array(row, "qualities")? {
            let mut choices = Vec::new();
            for value in group(entry) {
                let q = Quality::deserialize(value)?;
                ensure!(q.amount > 0 && !q.id.is_empty(), "invalid quality");
                choices.push(q);
            }
            if !choices.is_empty() {
                qualities.push(choices);
            }
        }
        let mut read = |key| {
            let lists = array(row, key)?.iter().map(|list| {
                let choices = group(list).iter();
                choices.map(move |value| Choice::read(value, key == "tools"))
            });
            exp.alternatives(key, lists)
        };
        Ok(Self {
            components: read("components")?,
            tools: read("tools")?,
            qualities,
        })
    }

    fn append(&mut self, mut needs: Self, factor: i32) -> Result<()> {
        ensure!(factor != 0, "zero using multiplier");
        for c in needs
            .components
            .iter_mut()
            .chain(&mut needs.tools)
            .flatten()
        {
            c.count = multiply(c.count, factor)?;
        }
        ensure!(
            needs.components.iter().flatten().all(|c| c.count > 0),
            "negative component requirement"
        );
        self.components.extend(needs.components);
        self.tools.extend(needs.tools);
        self.qualities.extend(needs.qualities);
        Ok(())
    }
}

impl RecipeCatalog {
    /// Resolve the same requirement object for a recipe or a construction.
    /// External sets contribute all their groups. A LIST contributes only the
    /// first choice group of the matching kind.
    pub fn resolve(&self, row: &Value) -> Result<Requirements> {
        self.resolve_needs(row, None)
    }

    pub(super) fn resolve_needs(&self, row: &Value, own: Option<Needs>) -> Result<Requirements> {
        ensure!(row.is_object(), "expected requirement object");
        let mut needs = Requirements::default();
        if let Some(value) = row.get("using") {
            let entries = if value.is_string() {
                std::slice::from_ref(value)
            } else {
                array(row, "using")?
            };
            for pair in entries {
                let (id, factor) = if let Some(id) = pair.as_str() {
                    (id, 1)
                } else {
                    (
                        pair[0].as_str().context("expected requirement id")?,
                        i32::deserialize(&pair[1])?,
                    )
                };
                let requirements = self
                    .requirements
                    .get(id)
                    .with_context(|| format!("unknown requirement {id}"))?;
                needs.append(requirements.clone(), factor)?;
            }
        }
        needs.append(Requirements::read(row, own, &self.raw, &self.tools)?, 1)?;
        Ok(needs)
    }
}

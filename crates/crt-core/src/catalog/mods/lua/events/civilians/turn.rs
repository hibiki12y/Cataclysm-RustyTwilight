//! Only eligible corpses and civilians are projected. Rust checks adjacency,
//! cost, faction, visibility and the selected body's slot before committing.
use super::{checked, ensure, prepare, BTreeMap, Id, Result, Session, Tripoint, World};
use crate::{fingerprint::Fingerprint, Point};
use mlua::{AnyUserData, Error, Function, Lua, Table, UserData, UserDataMethods};
#[derive(Clone, Copy)]
pub(crate) enum CivilianTurn {
    Pulp(usize),
    Approach(Point),
}
struct Civilian {
    position: Tripoint,
    name: String,
    kind: String,
    order: Option<CivilianTurn>,
}
impl UserData for Civilian {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("is_dead", |_, _, ()| Ok(false));
        m.add_method("get_name", |_, v, ()| Ok(v.name.clone()));
        m.add_method("get_type", |_, v, ()| Ok(Id(v.kind.clone())));
        m.add_method("get_pos_ms", |_, v, ()| Ok(v.position));
        m.add_method_mut("mod_moves", |lua, v, n: i32| {
            let body: AnyUserData = lua.named_registry_value("crt.pulped")?;
            let body = body.borrow::<Body>()?;
            if n != -100
                || !body.pulped
                || !body.damaged
                || v.order.is_some()
                || v.position.distance(body.position) > 1
            {
                return Err(Error::runtime("invalid pulping action"));
            }
            v.order = Some(CivilianTurn::Pulp(body.slot));
            lua.unset_named_registry_value("crt.pulped")
        });
        m.add_method_mut("wander_to", |_, v, (p, n): (AnyUserData, i32)| {
            let p = p.borrow::<Tripoint>()?;
            if n != 100 || v.order.is_some() || !(2..=4).contains(&v.position.distance(*p)) {
                return Err(Error::runtime("invalid civilian walk"));
            }
            v.order = Some(CivilianTurn::Approach(Point {
                x: u16::try_from(p.0).map_err(Error::external)?,
                y: u16::try_from(p.1).map_err(Error::external)?,
            }));
            Ok(())
        });
    }
}
#[derive(Clone)]
struct Body {
    position: Tripoint,
    slot: usize,
    damaged: bool,
    pulped: bool,
}
impl UserData for Body {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("is_null", |_, _, ()| Ok(false));
        m.add_method("is_corpse", |_, _, ()| Ok(true));
        m.add_method("has_flag", |_, v, f: AnyUserData| {
            Ok(v.pulped && f.borrow::<Id>()?.0 == "PULPED")
        });
        m.add_method("get_damage", |_, v, ()| {
            Ok(if v.damaged { 4000 } else { 0 })
        });
        m.add_method("get_max_damage", |_, _, ()| Ok(4000));
        m.add_method_mut("set_damage", |_, v, n: i32| {
            if n != 4000 || v.damaged {
                return Err(Error::runtime("invalid corpse damage"));
            }
            v.damaged = true;
            Ok(())
        });
        m.add_method_mut("set_flag", |lua, v, f: AnyUserData| {
            if !v.damaged
                || v.pulped
                || f.borrow::<Id>()?.0 != "PULPED"
                || lua
                    .named_registry_value::<Option<AnyUserData>>("crt.pulped")?
                    .is_some()
            {
                return Err(Error::runtime("invalid corpse flag"));
            }
            v.pulped = true;
            lua.set_named_registry_value("crt.pulped", v.clone())
        });
    }
}
struct Stack(Body);
impl UserData for Stack {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("items", |lua, s, ()| {
            lua.create_sequence_from([s.0.clone()])
        });
    }
}
struct Corpses(Vec<Body>);
impl UserData for Corpses {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method(
            "points_in_radius",
            |lua, map, (p, r, z): (AnyUserData, u32, i32)| {
                let p = p.borrow::<Tripoint>()?;
                if r > 4 || z != 0 {
                    return Err(Error::runtime("invalid corpse radius"));
                }
                let mut points = map
                    .0
                    .iter()
                    .map(|b| b.position)
                    .filter(|q| p.distance(*q) <= r)
                    .collect::<Vec<_>>();
                points.sort_by_key(|q| (p.distance(*q), q.1, q.0));
                lua.create_sequence_from(points)
            },
        );
        m.add_method("has_items_at", |_, map, p: AnyUserData| {
            let p = *p.borrow::<Tripoint>()?;
            Ok(map.0.iter().any(|b| b.position == p))
        });
        m.add_method("get_items_at", |_, map, p: AnyUserData| {
            let p = *p.borrow::<Tripoint>()?;
            Ok(Stack(
                map.0
                    .iter()
                    .find(|b| b.position == p)
                    .ok_or_else(|| Error::runtime("unknown corpse"))?
                    .clone(),
            ))
        });
    }
}
struct Observer(Vec<Tripoint>);
impl UserData for Observer {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(m: &mut M) {
        m.add_method("sees", |_, viewer, p: AnyUserData| {
            Ok(viewer.0.contains(&*p.borrow::<Tripoint>()?))
        });
    }
}
fn actors(lua: &Lua, hostile: bool) -> mlua::Result<()> {
    let coords = lua.create_table()?;
    coords.raw_set(
        "rl_dist",
        lua.create_function(|_, (a, b): (AnyUserData, AnyUserData)| {
            Ok(a.borrow::<Tripoint>()?.distance(*b.borrow::<Tripoint>()?))
        })?,
    )?;
    lua.globals().raw_set("coords", coords)?;
    let api: Table = lua.globals().raw_get("gapi")?;
    for (name, key) in [("get_map", "crt.corpses"), ("get_avatar", "crt.viewer")] {
        api.raw_set(
            name,
            lua.create_function(move |lua, ()| lua.named_registry_value::<AnyUserData>(key))?,
        )?;
    }
    api.raw_set(
        "get_monsters_if",
        lua.create_function(move |lua, t: Table| {
            let faction: Table = t.raw_get("faction_ids")?;
            match faction.raw_get::<_, String>(1)?.as_str() {
                "civilians" if t.raw_get::<_, u32>("limit")? == 25 => {
                    lua.named_registry_value::<Table>("crt.civilians")
                }
                "zombie" if t.raw_get::<_, u32>("limit")? == 1 => {
                    let out = lua.create_table()?;
                    if hostile {
                        out.raw_push(Id("zombie".into()))?;
                    }
                    Ok(out)
                }
                _ => Err(Error::runtime("unsupported civilian search")),
            }
        })?,
    )
}
impl Session {
    pub(crate) fn civilian_orders(
        &mut self,
        w: &World,
        now: u64,
        seed: u64,
    ) -> Result<BTreeMap<usize, CivilianTurn>> {
        let Some(p) = self.programs.iter().find(|p| p.civilians()) else {
            return Ok(BTreeMap::new());
        };
        let z = w.map().elevation();
        let mut corpses = vec![];
        for b in w.corpses().filter(|b| !b.spent()) {
            corpses.push(Body {
                position: Tripoint::new(b.position, z),
                slot: b.slot,
                damaged: false,
                pulped: false,
            });
            ensure!(corpses.len() <= 4096, "too many civilian corpse targets");
        }
        if corpses.is_empty() {
            return Ok(BTreeMap::new());
        }
        let mut hash = Fingerprint::new();
        hash.record(&(seed, w.active_zone(), now / 1000, "pulp"))?;
        let lua = p.start()?;
        checked(prepare(&lua, hash.finish(), now))?;
        self.storage.apply(&p.id, &lua)?;
        let mut examined = vec![];
        let mut visible = vec![];
        let mut hostile = false;
        let list = checked(lua.create_table())?;
        for (idx, m) in w.monsters().iter().enumerate() {
            let Some(def) = w
                .monster_definition(m.kind)
                .filter(|d| d.default_faction == "civilians")
            else {
                continue;
            };
            let position = Tripoint::new(m.position, z);
            if w.can_see(m.position) {
                visible.push(position);
            }
            hostile |= w.monsters().iter().any(|other| {
                w.monster_definition(other.kind)
                    .is_some_and(|d| d.default_faction == "zombie")
                    && position.distance(Tripoint::new(other.position, z)) <= 10
                    && w.map().sees(m.position, other.position)
            });
            let actor = checked(lua.create_userdata(Civilian {
                position,
                name: def.name.clone(),
                kind: def.id.clone(),
                order: None,
            }))?;
            checked(list.raw_push(actor.clone()))?;
            examined.push((idx, actor));
            if examined.len() == 25 {
                break;
            }
        }
        if examined.is_empty() {
            return Ok(BTreeMap::new());
        }
        checked(lua.set_named_registry_value("crt.civilians", list))?;
        checked(lua.set_named_registry_value("crt.corpses", Corpses(corpses)))?;
        checked(lua.set_named_registry_value("crt.viewer", Observer(visible)))?;
        checked(actors(&lua, hostile))?;
        let callback: Function = checked(lua.named_registry_value("crt.civilian_timer"))?;
        checked(callback.call::<_, ()>(checked(lua.create_table())?))?;
        let mut orders = BTreeMap::new();
        for (index, actor) in examined {
            if let Some(order) = checked(actor.borrow::<Civilian>())?.order {
                orders.insert(index, order);
            }
        }
        ensure!(
            checked(lua.named_registry_value::<Option<AnyUserData>>("crt.pulped"))?.is_none(),
            "incomplete pulping request"
        );
        for msg in super::super::devices::messages(&lua, "civilians")? {
            self.message(msg);
        }
        Ok(orders)
    }
}

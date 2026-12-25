//! BN `Item`: one physical item, by its id. The type answers most questions;
//! the variables, the damage, the charges and the load belong to the item.

use super::creature::id_of;
use super::{read, write, Args, Cx, Method, Ret};
use crate::mods::Id;
use crate::{ItemDefinition, ItemInstance};
use mlua::{AnyUserData, Value};

pub(super) const METHODS: &[Method] = &[
    read("is_null", is_null),
    read("get_type", get_type),
    read("tname", tname),
    read("display_name", tname),
    read("has_flag", has_flag),
    read("is_made_of", is_made_of),
    read("made_of", made_of),
    read("has_var", has_var),
    read("get_var_str", get_var_str),
    read("get_var_num", get_var_num),
    read("get_var_tri", get_var_tri),
    write("set_var_str", set_var_str),
    write("set_var_num", set_var_num),
    write("set_var_tri", set_var_tri),
    write("erase_var", erase_var),
    write("clear_vars", clear_vars),
    read("vars_table", vars_table),
    read("is_armor", is_armor),
    read("is_power_armor", is_power_armor),
    read("is_book", is_book),
    read("is_comestible", is_comestible),
    read("is_food", is_comestible),
    read("is_gun", is_gun),
    read("is_firearm", is_firearm),
    read("is_gunmod", is_gunmod),
    read("is_ammo", is_ammo),
    read("is_magazine", is_magazine),
    read("is_tool", is_tool),
    read("is_bionic", is_bionic),
    read("is_engine", is_engine),
    read("is_wheel", is_wheel),
    read("is_toolmod", is_toolmod),
    read("is_container", is_container),
    read("is_melee", is_melee),
    read("is_soft", is_soft),
    read("is_stackable", is_stackable),
    read("is_seed", is_seed),
    read("is_corpse", is_corpse),
    read("is_active", is_active),
    read("conductive", conductive),
    read("has_technique", has_technique),
    read("has_use", has_use),
    read("price", price),
    read("get_category_id", get_category),
    read("get_damage", get_damage),
    read("get_max_damage", get_max_damage),
    write("set_damage", set_damage),
    write("mod_damage", mod_damage),
    read("ammo_remaining", ammo_remaining),
    read("ammo_capacity", ammo_capacity),
    read("ammo_current", ammo_current),
    read("ammo_required", ammo_required),
    read("ammo_sufficient", ammo_sufficient),
    read("get_kcal", get_kcal),
    read("get_quench", get_quench),
    read("get_mtype", get_mtype),
    write("convert", convert),
    write("set_charges", set_charges),
    write("mod_charges", mod_charges),
    read("has_item_with_id", has_item_with_id),
    read("is_artifact", is_artifact),
];

fn instance(c: &Cx<'_, '_, '_>) -> mlua::Result<ItemInstance> {
    let id = c.item()?;
    c.world.instance(id).ok_or_else(|| c.error("gone"))
}
fn definition<'c>(c: &'c Cx<'_, '_, '_>) -> mlua::Result<&'c ItemDefinition> {
    let kind = instance(c)?.kind;
    c.world.item_definition(kind).ok_or_else(|| c.unsupported())
}

fn is_null<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.ret(c.item().is_err())
}
fn get_type<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let kind = match instance(c) {
        Ok(item) => c.world.item_id(item.kind).to_owned(),
        Err(_) => c.handle.kind.clone(),
    };
    c.ret(c.lua.create_userdata(Id::new(kind))?)
}
fn tname<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let name = match definition(c) {
        Ok(def) => def.name.clone(),
        Err(_) => c.handle.name.clone(),
    };
    c.ret(name)
}
fn has_flag<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let flag = id_of(&c.args(a)?)?;
    let has = definition(c)?.flags.contains(&flag);
    c.ret(has)
}
fn is_made_of<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let material = id_of(&c.args(a)?)?;
    let has = definition(c)?.materials.contains(&material);
    c.ret(has)
}
fn made_of<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let list = c.lua.create_table()?;
    for material in &definition(c)?.materials {
        list.raw_push(c.lua.create_userdata(Id::new(material.clone()))?)?;
    }
    c.ret(list)
}

/// A variable of the item, or the one that every item of its type has.
fn var(c: &Cx<'_, '_, '_>, key: &str) -> mlua::Result<Option<String>> {
    let id = c.item()?;
    let own = c.world.item_state(id).and_then(|s| s.vars.get(key));
    Ok(match own {
        Some(value) => Some(value.clone()),
        None => definition(c)?.item_vars.get(key).cloned(),
    })
}
fn has_var<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let key: String = c.args(a)?;
    c.ret(var(c, &key)?.is_some())
}
fn get_var_str<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let (key, or): (String, Option<String>) = c.args(a)?;
    let value = var(c, &key)?.or(or).unwrap_or_default();
    c.ret(value)
}
fn get_var_num<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let (key, or): (String, Option<f64>) = c.args(a)?;
    let value = var(c, &key)?.and_then(|text| text.parse().ok());
    c.ret(value.or(or).unwrap_or(0.0))
}
fn get_var_tri<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let (key, or): (String, Option<Value>) = c.args(a)?;
    let found = var(c, &key)?.and_then(|text| {
        let mut parts = text.split(',').map(|p| p.parse::<i32>());
        Some(crate::mods::Tripoint(
            parts.next()?.ok()?,
            parts.next()?.ok()?,
            parts.next()?.ok()?,
        ))
    });
    match found {
        Some(t) => c.ret(t),
        None => Ok(or.unwrap_or(Value::Nil)),
    }
}
fn store(c: &mut Cx<'_, '_, '_>, key: String, value: Option<String>) -> mlua::Result<()> {
    let id = c.item()?;
    let long = value.as_ref().is_some_and(|v| v.len() > 2048);
    if key.is_empty() || key.len() > 128 || long {
        return Err(c.error("invalid item variable"));
    }
    if value.is_none() && definition(c)?.item_vars.contains_key(&key) {
        return Err(c.error("CRT cannot erase a variable of the item type"));
    }
    c.world
        .update_item_state(id, |state| match value {
            Some(value) => {
                state.vars.insert(key, value);
            }
            None => {
                state.vars.remove(&key);
            }
        })
        .map_err(|e| c.error(format!("{e:#}")))
}
fn set_var_str<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let (key, value): (String, String) = c.args(a)?;
    store(c, key, Some(value))?;
    c.nil()
}
fn set_var_num<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let (key, value): (String, f64) = c.args(a)?;
    store(c, key, Some(value.to_string()))?;
    c.nil()
}
fn set_var_tri<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let (key, value): (String, AnyUserData) = c.args(a)?;
    let t = *value.borrow::<crate::mods::Tripoint>()?;
    store(c, key, Some(format!("{},{},{}", t.0, t.1, t.2)))?;
    c.nil()
}
fn erase_var<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let key: String = c.args(a)?;
    store(c, key, None)?;
    c.nil()
}
fn own_vars(c: &Cx<'_, '_, '_>) -> mlua::Result<Vec<(String, String)>> {
    let id = c.item()?;
    Ok(c.world
        .item_state(id)
        .map(|s| s.vars.clone().into_iter().collect())
        .unwrap_or_default())
}
fn clear_vars<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    for (key, _) in own_vars(c)? {
        store(c, key, None)?;
    }
    c.nil()
}
fn vars_table<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let table = c.lua.create_table()?;
    for (key, value) in &definition(c)?.item_vars {
        table.raw_set(key.as_str(), value.as_str())?;
    }
    for (key, value) in own_vars(c)? {
        table.raw_set(key, value)?;
    }
    c.ret(table)
}

/// Whether BN's type of the definition is one of these.
fn of_type<'lua>(c: &Cx<'_, '_, 'lua>, types: &[&str]) -> Ret<'lua> {
    let found = types.contains(&definition(c)?.kind.as_str());
    c.ret(found)
}
macro_rules! type_questions {
    ($($name:ident: $($kind:literal)|+;)+) => {$(
        fn $name<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
            of_type(c, &[$($kind),+])
        }
    )+};
}
type_questions! {
    is_book: "BOOK";
    is_gunmod: "GUNMOD";
    is_tool: "TOOL" | "TOOL_ARMOR";
    is_bionic: "BIONIC_ITEM";
    is_engine: "ENGINE";
    is_wheel: "WHEEL";
    is_toolmod: "TOOLMOD";
}

fn is_armor<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let kind = instance(c)?.kind;
    c.ret(c.world.armor_stats(kind).is_some())
}
fn is_power_armor<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let flags = &definition(c)?.flags;
    // Matches BN `item::is_power_armor` (`src/item.cpp:6601-6606`).
    let found = [
        "POWERARMOR_EXO",
        "POWERARMOR_EXTERNAL",
        "POWERARMOR_PLATING",
        "POWERARMOR_MOD",
    ]
    .iter()
    .any(|flag| flags.contains(*flag));
    c.ret(found)
}
fn is_comestible<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let kind = instance(c)?.kind;
    c.ret(c.world.map.catalog().food_stats(kind).is_some())
}
fn is_gun<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    of_type(c, &["GUN"])
}
fn is_firearm<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let def = definition(c)?;
    let found = def.kind == "GUN" && !def.flags.contains("PRIMITIVE_RANGED_WEAPON");
    c.ret(found)
}
fn is_ammo<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let kind = instance(c)?.kind;
    c.ret(c.world.map.catalog().ammo_stats(kind).is_some())
}
fn is_magazine<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let kind = instance(c)?.kind;
    c.ret(c.world.map.catalog().magazine_stats(kind).is_some())
}
fn is_container<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let found = definition(c)?.container.is_some();
    c.ret(found)
}
/// BN `is_melee()`: whether bashing or cutting exceeds `MELEE_STAT` (5).
fn is_melee<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let def = definition(c)?;
    let found = def.bashing > 5 || def.cutting > 5;
    c.ret(found)
}
fn is_soft<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let found = definition(c)?.soft;
    c.ret(found)
}
fn is_stackable<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let found = definition(c)?.count_by_charges;
    c.ret(found)
}
fn is_seed<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let found = definition(c)?.seed.is_some();
    c.ret(found)
}
fn is_corpse<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let id = c.item()?;
    let found = c.world.item_state(id).is_some_and(|s| s.corpse.is_some());
    c.ret(found)
}
fn is_active<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let id = c.item()?;
    let found = c.world.item_state(id).is_some_and(|s| s.running.is_some());
    c.ret(found)
}
fn conductive<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let found = definition(c)?.conductive;
    c.ret(found)
}
fn has_technique<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let technique = id_of(&c.args(a)?)?;
    let found = definition(c)?.techniques.contains(&technique);
    c.ret(found)
}
fn has_use<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let use_id: String = c.args(a)?;
    let found = definition(c)?.use_actions.contains(&use_id);
    c.ret(found)
}
/// BN `price(practical)`, in cents.
fn price<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let practical: Option<bool> = c.args(a)?;
    let def = definition(c)?;
    let price = match (practical, def.price_postapoc) {
        (Some(true), Some(price)) => price,
        _ => def.price,
    };
    c.ret(price)
}
fn get_category<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let category = definition(c)?.category.clone();
    let category = category.ok_or_else(|| c.unsupported())?;
    c.ret(category)
}

/// BN damage levels: CRT counts them in the same units as BN's `damage`.
fn get_damage<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let id = c.item()?;
    c.ret(c.world.item_damage(id))
}
fn get_max_damage<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let kind = instance(c)?.kind;
    c.ret(c.world.damage_limit(kind))
}
fn damage_to(c: &mut Cx<'_, '_, '_>, damage: i64) -> mlua::Result<()> {
    let id = c.item()?;
    let max = c.world.damage_limit(instance(c)?.kind);
    if max == 0 {
        return Err(c.unsupported());
    }
    let damage = u32::try_from(damage.max(0)).unwrap_or(u32::MAX).min(max);
    if c.world.worn_armor_ids().any(|worn| worn == id) {
        c.world.set_armor_damage(id, damage);
    } else {
        c.world.set_wear_units(id, damage);
    }
    Ok(())
}
fn set_damage<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let damage: i64 = c.args(a)?;
    damage_to(c, damage)?;
    c.nil()
}
/// BN `mod_damage`: true when the change destroys the item. CRT keeps the
/// item at its limit.
fn mod_damage<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let (change, _): (i64, Option<Value>) = c.args(a)?;
    let id = c.item()?;
    let now = i64::from(c.world.item_damage(id));
    damage_to(c, now.saturating_add(change))?;
    c.ret(false)
}

/// The rounds or charges in the item, and how many it holds.
fn load(c: &Cx<'_, '_, '_>) -> mlua::Result<(u32, u32)> {
    let id = c.item()?;
    let kind = instance(c)?.kind;
    let data = c.world.map.catalog();
    Ok(if let Some(gun) = c.world.ranged_weapon(id) {
        (u32::from(gun.rounds), u32::from(gun.capacity))
    } else if let Some(magazine) = data.magazine_stats(kind) {
        let rounds = c.world.magazine_load(id).map_or(0, |(_, n)| n);
        (u32::from(rounds), u32::from(magazine.capacity))
    } else {
        let charges = c.world.tool_charges(id).unwrap_or(0);
        (charges, c.world.tool_capacity(id))
    })
}
fn ammo_remaining<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.ret(load(c)?.0)
}
fn ammo_capacity<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.ret(load(c)?.1)
}
fn ammo_required<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let def = definition(c)?;
    let needed = if def.kind == "GUN" {
        1
    } else {
        def.charges_per_use
    };
    c.ret(needed)
}
fn ammo_sufficient<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let uses: Option<u32> = c.args(a)?;
    let def = definition(c)?;
    let each = if def.kind == "GUN" {
        1
    } else {
        def.charges_per_use
    };
    let needed = each.saturating_mul(uses.unwrap_or(1));
    c.ret(load(c)?.0 >= needed)
}
fn ammo_current<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let id = c.item()?;
    let ammo = match c.world.ranged_weapon(id) {
        Some(gun) => gun.ammo,
        None => c.world.magazine_load(id).map(|(ammo, _)| ammo),
    };
    let ammo = ammo.map_or("null", |a| c.world.item_id(a)).to_owned();
    c.ret(c.lua.create_userdata(Id::new(ammo))?)
}

/// The food data of an item that is a food or a medicine.
fn food<'c>(c: &'c Cx<'_, '_, '_>) -> mlua::Result<Option<&'c crate::FoodStats>> {
    let kind = instance(c)?.kind;
    Ok(c.world.map.catalog().food_stats(kind))
}
fn get_kcal<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let kcal = food(c)?.map_or(0, |f| f.kcal);
    c.ret(kcal)
}
fn get_quench<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let quench = food(c)?.map_or(0, |f| f.quench);
    c.ret(quench)
}
fn get_mtype<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let id = c.item()?;
    let state = c.world.item_state(id);
    let monster = state
        .and_then(|s| s.corpse.as_ref())
        .map(|b| b.monster.clone());
    match monster {
        Some(monster) => c.ret(c.lua.create_userdata(Id::new(monster))?),
        None => c.nil(),
    }
}

/// BN `convert`: the same item becomes another type.
fn convert<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let to = id_of(&c.args(a)?)?;
    let id = c.item()?;
    let item = instance(c)?;
    let kind = c
        .world
        .map
        .catalog()
        .item_kind(&to)
        .ok_or_else(|| c.error(format!("unknown item '{to}'")))?;
    let from_stackable = c
        .world
        .item_definition(item.kind)
        .ok_or_else(|| c.unsupported())?
        .count_by_charges;
    let to_stackable = c
        .world
        .item_definition(kind)
        .ok_or_else(|| c.unsupported())?
        .count_by_charges;
    if from_stackable != to_stackable {
        return Err(c.error("cannot convert between stackable and non-stackable items"));
    }
    if c.world.holds_items(id) {
        return Err(c.error("cannot convert an item that holds liquids or other items"));
    }
    if c.world.fuse_burning(id)
        || c.world
            .item_state(id)
            .is_some_and(|state| state.fuse.is_some())
    {
        return Err(c.error("cannot convert an item with a fuse"));
    }
    if c.world.at_quantity_limit(kind) {
        return Err(c.error(format!("too many copies of '{to}'")));
    }
    c.world.retype(id, kind);
    c.nil()
}
/// BN charges of a pile are its copies; other charges are a tool's.
fn charges_to(c: &mut Cx<'_, '_, '_>, value: i64) -> mlua::Result<()> {
    let id = c.item()?;
    let now = i64::from(c.world.tool_charges(id).ok_or_else(|| c.unsupported())?);
    let capacity = i64::from(c.world.tool_capacity(id));
    let value = value.clamp(0, capacity);
    if value > now {
        return Err(c.error("CRT has no rule that adds charges from nothing"));
    }
    let used = u32::try_from(now - value).expect("within the capacity");
    c.world.spend_tool_charges(id, used);
    Ok(())
}
fn set_charges<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let value: i64 = c.args(a)?;
    charges_to(c, value)?;
    c.nil()
}
fn mod_charges<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let change: i64 = c.args(a)?;
    let id = c.item()?;
    let now = i64::from(c.world.tool_charges(id).ok_or_else(|| c.unsupported())?);
    charges_to(c, now.saturating_add(change))?;
    c.nil()
}
fn has_item_with_id<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let wanted = id_of(&c.args(a)?)?;
    let item = instance(c)?;
    let own = c.world.item_id(item.kind) == wanted;
    let inside = c.world.contents(item.id);
    let found = own || inside.is_some_and(|b| c.world.item_id(b.kind) == wanted);
    c.ret(found)
}
fn is_artifact<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let found = definition(c)?.flags.contains("ARTIFACT");
    c.ret(found)
}

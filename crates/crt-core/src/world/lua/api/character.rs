//! BN `Character`. CRT keeps one full character, the survivor: a method that
//! reads or changes the rest of a resident raises the unsupported error.

use super::creature::{change_health, id_of, item_handle, square};
use super::{read, write, Args, Cx, Method, Ret};
use crate::character::{MoraleGain, MoraleSubject};
use crate::mods::{Energy, Id};
use crate::world::{mutations::MarlossOp, World};
use mlua::{AnyUserData, Value};

/// The most objects that one call makes.
const MAX_MADE: i64 = 1000;

pub(super) const METHODS: &[Method] = &[
    read("get_str", get_str),
    read("get_dex", get_dex),
    read("get_int", get_int),
    read("get_per", get_per),
    read("get_str_base", get_str_base),
    read("get_dex_base", get_dex_base),
    read("get_int_base", get_int_base),
    read("get_per_base", get_per_base),
    read("get_skill_level", get_skill_level),
    write("set_skill_level", set_skill_level),
    write("mod_skill_level", mod_skill_level),
    read("get_mutations", get_mutations),
    write("set_mutation", set_mutation),
    write("unset_mutation", unset_mutation),
    write("remove_mutation", unset_mutation),
    read("has_bionic", has_bionic),
    read("has_bionics", has_bionics),
    read("has_active_bionic", has_active_bionic),
    write("activate_bionic", activate_bionic),
    read("get_power_level", get_power_level),
    read("get_max_power_level", get_max_power_level),
    write("mod_power_level", mod_power_level),
    write("add_morale", add_morale),
    write("rem_morale", rem_morale),
    read("has_morale", has_morale),
    read("get_morale", get_morale),
    read("get_thirst", get_thirst),
    write("set_thirst", set_thirst),
    write("mod_thirst", mod_thirst),
    read("get_fatigue", get_fatigue),
    write("set_fatigue", set_fatigue),
    write("mod_fatigue", mod_fatigue),
    read("get_stored_kcal", get_stored_kcal),
    write("set_stored_kcal", set_stored_kcal),
    write("mod_stored_kcal", mod_stored_kcal),
    read("get_sleep_deprivation", get_sleep_deprivation),
    read("get_healthy", get_healthy),
    read("vitamin_get", vitamin_get),
    write("vomit", vomit),
    read("get_stamina", get_stamina),
    read("get_stamina_max", get_stamina_max),
    write("set_stamina", set_stamina),
    write("mod_stamina", mod_stamina),
    read("get_rad", get_rad),
    write("mod_rad", mod_rad),
    write("healall", healall),
    write("hurtall", hurtall),
    read("knows_trap", knows_trap),
    read("is_blind", is_blind),
    read("is_deaf", is_deaf),
    read("is_mounted", is_mounted),
    read("is_armed", is_armed),
    read("is_wielding", is_wielding),
    read("is_wearing", is_wearing),
    read("wielded_items", wielded_items),
    read("all_items", all_items),
    read("all_items_with_flag", all_items_with_flag),
    read("has_item_with_id", has_item_with_id),
    write("add_item_with_id", add_item_with_id),
    write("create_item", add_item_with_id),
    write("remove_item", remove_item),
];

/// A stat of the survivor, or the one stat that a resident has.
fn resident_strength(c: &Cx<'_, '_, '_>) -> mlua::Result<i64> {
    let id = c.npc()?;
    let n = c.world.npc(id).ok_or_else(|| c.error("gone"))?;
    Ok(i64::from(n.strength))
}
fn get_str<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    if c.avatar().is_err() {
        return c.ret(resident_strength(c)?);
    }
    let s = c.world.spell_survivor().ok_or_else(|| c.unsupported())?;
    c.ret(s.strength)
}
fn get_dex<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    let s = c.world.spell_survivor().ok_or_else(|| c.unsupported())?;
    c.ret(s.dexterity)
}
/// The stats that character creation set: strength, dexterity,
/// intelligence, perception.
fn base(c: &Cx<'_, '_, '_>, which: usize) -> mlua::Result<u8> {
    c.avatar()?;
    let stats = &c.world.training().ok_or_else(|| c.unsupported())?.stats;
    Ok([
        stats.strength,
        stats.dexterity,
        stats.intelligence,
        stats.perception,
    ][which])
}
fn get_int<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let base = base(c, 2)?;
    c.ret(c.world.effective_intelligence(base))
}
fn get_per<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    c.ret(c.world.perception())
}
fn get_str_base<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    if c.avatar().is_err() {
        return c.ret(resident_strength(c)?);
    }
    c.ret(base(c, 0)?)
}
fn get_dex_base<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.ret(base(c, 1)?)
}
fn get_int_base<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.ret(base(c, 2)?)
}
fn get_per_base<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.ret(base(c, 3)?)
}

fn get_skill_level<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    let id = id_of(&c.args(a)?)?;
    c.ret(c.world.skill(&id))
}
fn store_skill(c: &mut Cx<'_, '_, '_>, id: &str, level: i64) -> mlua::Result<()> {
    let level = level.clamp(0, 10) as u8;
    c.world
        .set_skill_level(id, level)
        .map_err(|e| c.error(format!("{e:#}")))
}
fn set_skill_level<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    let (id, level): (Value, i64) = c.args(a)?;
    store_skill(c, &id_of(&id)?, level)?;
    c.nil()
}
fn mod_skill_level<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    let (id, change): (Value, i64) = c.args(a)?;
    let id = id_of(&id)?;
    let level = i64::from(c.world.skill(&id)).saturating_add(change);
    store_skill(c, &id, level)?;
    c.nil()
}

fn get_mutations<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    let list = c.lua.create_table()?;
    for m in c.world.mutations() {
        list.raw_push(c.lua.create_userdata(Id::new(m.id.clone()))?)?;
    }
    c.ret(list)
}
/// The mutation that an argument names, in a campaign that keeps mutations.
fn mutation<'lua>(c: &Cx<'_, '_, 'lua>, a: Args<'lua>) -> mlua::Result<String> {
    c.avatar()?;
    let (id, _): (Value, Option<bool>) = c.args(a)?;
    let id = id_of(&id)?;
    if c.world.mutations.is_none() {
        return Err(c.unsupported());
    }
    if c.world.map.catalog().mutation(&id).is_none() {
        return Err(c.error(format!("unknown mutation '{id}'")));
    }
    Ok(id)
}
fn set_mutation<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let id = mutation(c, a)?;
    c.world.marloss_mutation(MarlossOp::Grant(id));
    c.nil()
}
fn unset_mutation<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let id = mutation(c, a)?;
    c.world.marloss_mutation(MarlossOp::Revoke(id));
    c.nil()
}

fn has_bionic<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    let id = id_of(&c.args(a)?)?;
    c.ret(c.world.has_bionic(&id))
}
fn has_bionics<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    c.ret(c.world.installed_bionics().next().is_some() || c.world.bionic_capacity_j() > 0)
}
fn has_active_bionic<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    let id = id_of(&c.args(a)?)?;
    c.ret(c.world.bionic_active(&id))
}
/// BN `activate_bionic`: false when it cannot be switched on.
fn activate_bionic<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    let (id, _): (Value, Option<bool>) = c.args(a)?;
    let id = id_of(&id)?;
    let on = c.world.set_bionic(&id, true).is_ok();
    c.ret(on)
}
fn energy<'lua>(c: &Cx<'_, '_, 'lua>, joules: u64) -> Ret<'lua> {
    let joules = i64::try_from(joules).unwrap_or(i64::MAX);
    c.ret(c.lua.create_userdata(Energy(joules))?)
}
fn get_power_level<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    energy(c, c.world.bionic_power_j())
}
fn get_max_power_level<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    energy(c, c.world.bionic_capacity_j())
}
fn mod_power_level<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    let change: AnyUserData = c.args(a)?;
    let change = change.borrow::<Energy>()?.0;
    if change < 0 {
        c.world.drain_bionic_power_j(change.unsigned_abs());
    } else {
        c.world.add_bionic_power_j(change.unsigned_abs());
    }
    c.nil()
}

fn morale_kind<'lua>(c: &Cx<'_, '_, 'lua>, a: Args<'lua>) -> mlua::Result<String> {
    c.avatar()?;
    id_of(&c.args(a)?)
}
/// BN `add_morale(type, bonus, max, duration, decay_start, capped)`.
fn add_morale<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    type Arguments<'lua> = (
        Value<'lua>,
        i32,
        Option<i32>,
        Option<AnyUserData<'lua>>,
        Option<AnyUserData<'lua>>,
        Option<bool>,
    );
    c.avatar()?;
    let (kind, bonus, max, lasts, fades, capped): Arguments = c.args(a)?;
    let kind = id_of(&kind)?;
    let seconds = |t: Option<AnyUserData>, or: i64| -> mlua::Result<i32> {
        let turns = match t {
            Some(t) => t.borrow::<crate::mods::Turns>()?.0,
            None => or,
        };
        Ok(i32::try_from(turns).unwrap_or(i32::MAX))
    };
    let gain = MoraleGain {
        kind: &kind,
        subject: MoraleSubject::None,
        bonus,
        max: max.unwrap_or(0),
        lasts: seconds(lasts, 3600)?,
        fades: seconds(fades, 1800)?,
        capped: capped.unwrap_or(false),
    };
    c.world
        .add_morale(&gain)
        .map_err(|e| c.error(format!("{e:#}")))?;
    c.nil()
}
fn rem_morale<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let kind = morale_kind(c, a)?;
    c.world.remove_morale(&kind);
    c.nil()
}
fn morale_points(c: &Cx<'_, '_, '_>, kind: &str) -> i64 {
    c.world.training().map_or(0, |t| {
        t.morale_sources()
            .iter()
            .filter(|s| s.kind == kind)
            .map(|s| i64::from(s.points))
            .sum()
    })
}
fn has_morale<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let kind = morale_kind(c, a)?;
    c.ret(morale_points(c, &kind) != 0)
}
fn get_morale<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let kind = morale_kind(c, a)?;
    c.ret(morale_points(c, &kind))
}

/// One of the needs of the survivor.
fn need<'n>(c: &'n mut Cx<'_, '_, '_>) -> mlua::Result<&'n mut crate::Needs> {
    c.avatar()?;
    let unsupported = c.unsupported();
    c.world.needs.as_mut().ok_or(unsupported)
}
fn get_thirst<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let value = need(c)?.thirst;
    c.ret(value)
}
fn set_thirst<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let value: i32 = c.args(a)?;
    let now = need(c)?.thirst;
    need(c)?.charge_needs(0, value.saturating_sub(now), 0);
    c.nil()
}
fn mod_thirst<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let change: i32 = c.args(a)?;
    need(c)?.charge_needs(0, change, 0);
    c.nil()
}
fn get_fatigue<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let value = need(c)?.fatigue;
    c.ret(value)
}
fn set_fatigue<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let value: i32 = c.args(a)?;
    let now = need(c)?.fatigue;
    need(c)?.charge_needs(0, 0, value.saturating_sub(now));
    c.nil()
}
fn mod_fatigue<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let change: i32 = c.args(a)?;
    need(c)?.charge_needs(0, 0, change);
    c.nil()
}
fn get_stored_kcal<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let value = need(c)?.stored_kcal;
    c.ret(value)
}
/// Change the stored energy, up to a healthy reserve.
fn store_kcal(c: &mut Cx<'_, '_, '_>, value: i32) -> mlua::Result<()> {
    let n = need(c)?;
    let value = value.clamp(0, n.healthy_kcal);
    let change = n.stored_kcal.saturating_sub(value);
    n.charge_needs(change, 0, 0);
    Ok(())
}
fn set_stored_kcal<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let value: i32 = c.args(a)?;
    store_kcal(c, value)?;
    c.nil()
}
fn mod_stored_kcal<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let change: i32 = c.args(a)?;
    let value = need(c)?.stored_kcal.saturating_add(change);
    store_kcal(c, value)?;
    c.nil()
}
fn get_sleep_deprivation<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let value = need(c)?.sleep_deprivation;
    c.ret(value)
}
fn get_healthy<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    let value = need(c)?.health;
    c.ret(value)
}
fn vitamin_get<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    let id = id_of(&c.args(a)?)?;
    c.ret(c.world.vitamin_level(&id))
}
fn vomit<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    need(c)?.vomit();
    c.world.vomit_drugs();
    c.nil()
}

fn stamina(c: &Cx<'_, '_, '_>) -> mlua::Result<u32> {
    c.avatar()?;
    Ok(c.world.survivor().ok_or_else(|| c.unsupported())?.stamina)
}
fn get_stamina<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.ret(stamina(c)?)
}
fn get_stamina_max<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    stamina(c)?;
    c.ret(c.world.stamina_max())
}
fn change_stamina(c: &mut Cx<'_, '_, '_>, change: i64) {
    let change = change.clamp(i64::from(i32::MIN), i64::from(i32::MAX));
    c.world.change_stamina(change as i32);
}
fn set_stamina<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let value: i64 = c.args(a)?;
    let change = value.saturating_sub(i64::from(stamina(c)?));
    change_stamina(c, change);
    c.nil()
}
fn mod_stamina<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let change: i64 = c.args(a)?;
    stamina(c)?;
    change_stamina(c, change);
    c.nil()
}

fn get_rad<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    let dose = c.world.environment.as_ref().map(|e| e.exposure.radiation);
    c.ret(dose.ok_or_else(|| c.unsupported())?)
}
/// Only a dose that rises: CRT has no rule that takes one away.
fn mod_rad<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    let change: i64 = c.args(a)?;
    let dose = u16::try_from(change).map_err(|_| c.error("CRT cannot lower a dose"))?;
    if !c.world.radiation_enabled() {
        return Err(c.unsupported());
    }
    c.world.expose_to_radiation(dose);
    c.nil()
}

/// BN `healall` and `hurtall`: the amount on every part.
fn healall<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let amount: i64 = c.args(a)?;
    change_health(c, None, amount.max(0))?;
    c.nil()
}
fn hurtall<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let (amount, _, _): (i64, Option<Value>, Option<bool>) = c.args(a)?;
    let amount = amount.max(0);
    if c.who == crate::mods::Who::Avatar {
        c.world.injuries().ok_or_else(|| c.unsupported())?;
        c.world.hurt_all(amount.min(i64::from(i32::MAX)) as i32);
        c.world.lua_death();
    } else {
        change_health(c, None, -amount)?;
    }
    c.nil()
}

fn knows_trap<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    let at: AnyUserData = c.args(a)?;
    let known = square(c, &at)?.is_some_and(|p| c.world.known_trap(p).is_some());
    c.ret(known)
}
fn is_blind<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    c.ret(c.world.bile_blinded() || c.world.eyes_fail() || c.world.bionic_active("bio_blindfold"))
}
fn is_deaf<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    c.ret(c.world.is_deaf())
}
fn is_mounted<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    c.ret(c.world.is_riding())
}

fn is_armed<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    c.ret(c.world.weapon().is_some())
}
/// The physical item that an argument is.
fn item_argument<'lua>(c: &Cx<'_, '_, 'lua>, a: Args<'lua>) -> mlua::Result<Option<u64>> {
    c.avatar()?;
    let item: AnyUserData = c.args(a)?;
    let handle = item.borrow::<crate::mods::Handle>()?;
    Ok(match handle.who {
        crate::mods::Who::Item(id) => id,
        _ => None,
    })
}
fn is_wielding<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let id = item_argument(c, a)?;
    c.ret(id.is_some() && c.world.weapon_instance() == id)
}
fn is_wearing<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let id = item_argument(c, a)?;
    let worn = id.is_some_and(|id| c.world.worn_armor_ids().any(|worn| worn == id));
    c.ret(worn)
}
/// The handles of the items with these ids, as a Lua list.
fn items<'lua>(c: &Cx<'_, '_, 'lua>, ids: impl IntoIterator<Item = u64>) -> Ret<'lua> {
    let list = c.lua.create_table()?;
    for id in ids {
        list.raw_push(c.lua.create_userdata(item_handle(c.world, id))?)?;
    }
    c.ret(list)
}
fn wielded_items<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    items(c, c.world.weapon_instance())
}
fn all_items<'lua>(c: &mut Cx<'_, '_, 'lua>, _: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    items(c, c.world.lua_carried())
}
fn all_items_with_flag<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    let (flag, _): (Value, Option<bool>) = c.args(a)?;
    let flag = id_of(&flag)?;
    let world = &*c.world;
    let found = world.lua_carried().into_iter().filter(|&id| {
        world
            .instance(id)
            .and_then(|i| world.item_definition(i.kind))
            .is_some_and(|d| d.flags.contains(&flag))
    });
    items(c, found)
}
fn has_item_with_id<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    let (id, _): (Value, Option<bool>) = c.args(a)?;
    let id = id_of(&id)?;
    let has = c
        .world
        .lua_carried()
        .into_iter()
        .filter_map(|i| c.world.instance(i))
        .any(|i| c.world.item_id(i.kind) == id);
    c.ret(has)
}
/// BN `add_item_with_id` and `create_item`: a new item of the survivor. The
/// count of a pile is its charges.
fn add_item_with_id<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    c.avatar()?;
    let (id, count): (Value, Option<i64>) = c.args(a)?;
    let id = id_of(&id)?;
    let kind = c
        .world
        .map
        .catalog()
        .item_kind(&id)
        .ok_or_else(|| c.error(format!("unknown item '{id}'")))?;
    let count = count.unwrap_or(1);
    if !(1..=MAX_MADE).contains(&count) {
        return Err(c.error("the count must be from 1 to 1000"));
    }
    let made = c
        .world
        .insert_items(kind, count as u16, None)
        .map_err(|e| c.error(format!("{e:#}")))?;
    c.object(item_handle(c.world, made))
}
/// Take a carried item out of the game. CRT has no item outside the world,
/// so unlike BN the call returns nothing to place elsewhere.
fn remove_item<'lua>(c: &mut Cx<'_, '_, 'lua>, a: Args<'lua>) -> Ret<'lua> {
    let id = item_argument(c, a)?.filter(|&id| c.world.lua_carried().contains(&id));
    let id = id.ok_or_else(|| c.error("the survivor does not carry that item"))?;
    c.world.dismiss_item(id);
    c.nil()
}

impl World<'_> {
    /// The ids of what the survivor has on them, without what is inside.
    pub(super) fn lua_carried(&self) -> Vec<u64> {
        let of_residents: std::collections::BTreeSet<u64> = self
            .npcs()
            .filter_map(|n| n.gear.as_ref())
            .flat_map(|gear| gear.ids())
            .collect();
        self.instances()
            .filter(|i| i.position.is_none() && !of_residents.contains(&i.id))
            .map(|i| i.id)
            .collect()
    }
}

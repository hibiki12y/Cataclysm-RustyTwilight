//! Trade several goods at once, with the prices and limits of BN
//! (npctrade.cpp, npc::value and skill.cpp). The first half needs no world.
use super::{events::tuition::Instructor, Npc, NpcAction, NpcReport, World, MAX_STOCK};
use crate::{gates, random::Random, FoodDetails, Item, ItemDefinition};
use anyhow::{bail, ensure, Context, Result};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// The room of a shopkeeper (trade_win.cpp).
const SHOP_ROOM_ML: i64 = 5_000_000;
const SHOP_ROOM_MG: i64 = 5_000_000_000;
/// A resident that was born in CRT has no recorded clothing. The clothing
/// groups of BN residents hold about 15.3 L on average.
const BORN_STORAGE_ML: i64 = 15_000;

/// One exchange. A unit of `take` is one pack of the stock, an id of `give`
/// is one carried item.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Deal {
    pub take: BTreeMap<String, u16>,
    pub give: BTreeSet<u64>,
    /// Items kept separately that the resident hands back whole.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub back: BTreeSet<u64>,
    /// The packs that leave a pile in the hands, whose id is in `give`. One
    /// without an entry.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub packs: BTreeMap<u64, u16>,
    /// Accept that the resident never pays all that it would owe.
    pub forgive: bool,
}

impl Deal {
    fn packs_of(&self, id: u64) -> u16 {
        self.packs.get(&id).copied().unwrap_or(1)
    }
}

/// Why a resident does not take a deal, in the order of BN.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// Not enough is offered and the resident gives no credit.
    Offer,
    /// More is asked than the credit limit, which is named.
    Credit(i64),
    /// The resident cannot carry it.
    Load,
    /// The resident owes at most this much. The rest is lost on `forgive`.
    Surplus(i64),
}

/// What a deal is worth, in cents, and what it leaves behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Quote {
    /// The goods of the resident.
    pub taken: i64,
    /// The goods of the player.
    pub given: i64,
    /// The fee of a service that is paid in the same deal.
    pub cost: i64,
    /// Positive when the resident owes the player.
    pub balance: i64,
    /// The balance that the resident remembers.
    pub settled: i64,
    pub credit_limit: i64,
    pub willing: i64,
    /// An ally exchanges freely.
    pub free: bool,
    pub shopkeeper: bool,
    pub room_ml: i64,
    pub room_mg: i64,
    /// The first reason against the deal, apart from `forgive`.
    pub refusal: Option<Refusal>,
}

/// skill.cpp price_adjustment for a difference of barter levels.
fn price_adjustment(difference: i32) -> f64 {
    match difference {
        ..=0 => 1.0,
        1 => 1.05,
        2 => 1.15,
        3 => 1.30,
        4 => 1.65,
        _ => 2.0,
    }
}

/// npc_trading::net_price_adjustment. Each side is (intelligence, barter).
/// Nothing is ever sold below its value.
fn net_adjustment(seller: (i32, i32), buyer: (i32, i32)) -> f64 {
    (0.05 * f64::from(seller.0 - buyer.0) + price_adjustment(seller.1 - buyer.1)).max(1.0)
}

/// The price of `amount` units of a stack that is worth `value` and holds
/// `units`. BN keeps the price of one unit in a float and cuts the product
/// toward zero.
fn line_price(value: i32, units: u32, adjust: f64, amount: u32) -> i64 {
    let mut unit = value as f32;
    if units > 1 {
        unit /= units as f32;
    }
    let unit = (f64::from(unit) * adjust) as f32;
    (unit * amount as f32) as i64
}

/// item::price of charges that are priced per `stack` of them.
fn charge_price(cents: i64, charges: u32, stack: u32) -> f64 {
    cents as f64 * f64::from(charges) / f64::from(stack.max(1))
}

/// The inputs of npc::value besides the market price.
#[derive(Clone, Copy, Debug, Default)]
struct Wants {
    /// Nutrition and quench of one portion of food.
    food: Option<(i32, i32)>,
    missing_kcal: i32,
    thirst: i32,
    /// +14 for the wielded gun and +14 for any gun that takes the ammunition.
    ammo: i32,
    /// The fun and level of a book, the level only if it teaches something.
    book: i32,
    fresh_tool: bool,
}

/// npc::value without the part for weapons.
fn resident_value(market: i32, wants: &Wants) -> i32 {
    let mut ret = 0_i64;
    if let Some((nutrition, quench)) = wants.food {
        let (nutrition, quench) = (i64::from(nutrition), i64::from(quench));
        let mut value = i64::from(nutrition > 0 || quench > 0);
        let missing = i64::from(wants.missing_kcal);
        if missing > 500 {
            value += (nutrition + (missing - 500) / 10) / 6;
        }
        if wants.thirst > 120 {
            value += (quench + i64::from(wants.thirst) - 120) / 4;
        }
        ret += value.max(0);
    }
    ret += i64::from(wants.ammo) + i64::from(wants.book);
    ret *= 50;
    if wants.fresh_tool {
        ret = (ret as f64 + f64::from(market) * 0.2) as i64;
    }
    (ret + i64::from(market)).clamp(i32::MIN.into(), i32::MAX.into()) as i32
}

/// max_credit_extended and max_willing_to_owe (npc.cpp).
fn limits(trust: i64, fear: i64, value: i64, anger: i64, altruism: i64) -> (i64, i64) {
    let clamp = |n: i64| n.clamp(0, i32::MAX.into());
    let base = trust + value + fear;
    (
        clamp(50 * base + 100 * altruism - 200 * anger),
        clamp(10_000 * (base - anger)),
    )
}

/// calc_npc_owes_you: the debt of a resident does not grow past what it is
/// willing to owe, and an older larger one stays.
fn settle(owed: i64, willing: i64, balance: i64) -> i64 {
    if balance > owed && balance > willing {
        owed.max(willing)
    } else {
        balance
    }
}

impl World<'_> {
    pub(super) fn barters(&self) -> bool {
        self.in_wave(gates::NPC_TRADE_BARTER)
    }

    /// Whether people trade only if their dialogue offers it, as in BN. The
    /// valley of CRT has a trade menu for everybody.
    pub(super) fn trades_by_talk(&self) -> bool {
        self.in_wave(gates::NPC_TRADE_OFFER) && self.map.native.is_some()
    }

    /// Whether this resident trades with the survivor. An ally does, and one
    /// who owes for a mission pays with goods.
    pub fn can_trade(&self, id: u32) -> bool {
        self.npc(id).is_some_and(|npc| {
            !self.trades_by_talk()
                || self.is_ally(npc)
                || npc.credit > 0
                || self.negotiation(id).is_some()
                || self.talk_trades(npc)
        })
    }

    /// What a stock may hold.
    pub(in crate::world) fn stocks(&self, name: &str) -> bool {
        if self.trade_base(name).is_some() {
            return true;
        }
        let def = self.map.catalog().item_definition(name);
        self.bottle(name).is_some()
            || self.barters() && def.is_some_and(|d| !d.liquid && !d.flags.contains("NO_DROP"))
    }

    /// item::price. Goods counted by charges are priced for the `units`
    /// of their stack, all others per piece.
    pub(super) fn market_price(&self, name: &str, units: u32) -> i32 {
        self.cents(name, units).clamp(0.0, f64::from(i32::MAX)) as i32
    }

    /// The price of a container with one pack of each type in it. BN cuts
    /// only the sum.
    fn lot_price(&self, name: &str, units: u32, inside: &[&str]) -> i32 {
        let inside = inside
            .iter()
            .map(|name| self.cents(name, self.pack_units(name).into()));
        let sum = self.cents(name, units) + inside.sum::<f64>();
        sum.clamp(0.0, f64::from(i32::MAX)) as i32
    }

    fn cents(&self, name: &str, units: u32) -> f64 {
        if let Some(b) = self.bottle(name) {
            let price = b.liquid.price_postapoc.unwrap_or(b.liquid.price);
            return self.cents(&b.vessel.id, 1)
                + charge_price(price, b.charges.into(), b.liquid.stack_size);
        }
        let catalog = self.map.catalog();
        let Some(def) = catalog.item_definition(name) else {
            return 0.0;
        };
        let cents = def.price_postapoc.unwrap_or(def.price);
        let mut price = if def.count_by_charges {
            charge_price(cents, units, def.stack_size)
        } else {
            cents as f64
        };
        let cell = def.battery.map_or(0, |b| b.initial);
        let held = if def.battery_powered {
            def.tool_initial
        } else {
            0
        };
        if let Some(battery) = catalog
            .item_definition("battery")
            .filter(|_| cell + held > 0)
        {
            let cents = battery.price_postapoc.unwrap_or(battery.price);
            price += charge_price(cents, cell + held, battery.stack_size);
        }
        price
    }

    /// The units of one pack that are priced one by one.
    pub(super) fn pack_units(&self, name: &str) -> u16 {
        self.merged(name).map_or(1, |d| d.default_charges.max(1))
    }

    /// Goods whose charges BN merges into one item. A full container is a
    /// piece of its own.
    fn merged(&self, name: &str) -> Option<&ItemDefinition> {
        let def = self.map.catalog().item_definition(name)?;
        (def.count_by_charges && self.bottle(name).is_none()).then_some(def)
    }

    /// The units of one stack of BN: all the charges of equal goods that are
    /// counted by charges, which BN merges into one item, or one piece.
    fn stack_units(&self, name: &str, packs: u32) -> u32 {
        if self.merged(name).is_some() {
            u32::from(self.pack_units(name)).saturating_mul(packs)
        } else {
            1
        }
    }

    /// The stack of a carried item. The weapon in hand is a stack of its own.
    fn carried_units(&self, id: u64) -> u32 {
        let Some(item) = self.instance(id) else {
            return 1;
        };
        let def = self.item_definition(item.kind);
        if !def.is_some_and(|d| d.count_by_charges) {
            return 1;
        }
        let hand = self.weapon_instance();
        let units = |item| u32::from(self.pack_charges_for(item).unwrap_or(1));
        if hand == Some(id) {
            return units(item);
        }
        self.instances()
            .filter(|it| {
                it.kind == item.kind
                    && it.position.is_none()
                    && !it.equipped
                    && hand != Some(it.id)
                    && self.item_state(it.id).is_none()
            })
            .map(units)
            .sum()
    }

    fn kind_named(&self, name: &str) -> Option<Item> {
        self.map.catalog().item_kind(name)
    }

    /// The names of all that the resident has on it, apart from its stock.
    fn gear_names<'a>(&'a self, npc: &'a Npc) -> impl Iterator<Item = &'a str> {
        let gear = npc.gear.iter().flat_map(super::NpcGear::ids);
        gear.filter_map(|id| Some(self.item_id(self.cargo_item(id)?.kind)))
    }

    /// Character::will_eat without a question, for a resident without traits.
    /// Nothing in a trade is rotten.
    fn would_eat(&self, npc: &Npc, name: &str, food: &FoodDetails) -> bool {
        let Some(def) = self.map.catalog().item_definition(name) else {
            return false;
        };
        let (kcal, quench) = (food.serving.effective_kcal(), food.serving.quench);
        let needs = &npc.needs;
        let held =
            |tool: &String| npc.stock.contains_key(tool) || self.gear_names(npc).any(|n| n == tool);
        let eaten = i64::from(needs.stored_kcal) + i64::from(needs.stomach_kcal) + i64::from(kcal);
        !def.flags.contains("INEDIBLE")
            && food.edible
            && food.tool.as_ref().map_or(true, held)
            && !food.vitamins.contains_key("human_flesh_vitamin")
            && !(needs.bloated_seconds > 0
                && (kcal > 0 || quench > 0)
                && !def.flags.contains("NO_BLOAT"))
            && !(kcal > 0 && eaten > i64::from(needs.healthy_kcal))
            && !(quench > 0 && needs.thirst < quench)
    }

    /// npc::value of a stack of `units`.
    fn value_for(&self, npc: &Npc, name: &str, units: u32) -> i32 {
        self.value_at(npc, name, self.market_price(name, units))
    }

    /// npc::value of goods with this market price.
    fn value_at(&self, npc: &Npc, name: &str, market: i32) -> i32 {
        // BN asks for the outer item only.
        let bottle = self.bottle(name);
        let name = bottle.map_or(name, |b| &b.vessel.id);
        let catalog = self.map.catalog();
        let (Some(def), Some(kind)) = (catalog.item_definition(name), self.kind_named(name)) else {
            return 0;
        };
        if def.flags.contains("DANGEROUS") || def.liquid {
            return -1000;
        }
        if self.is_currency(npc, name) {
            return market;
        }
        let community = self.community.as_ref().expect("enabled");
        let mut wants = Wants {
            missing_kcal: npc.needs.healthy_kcal.saturating_sub(npc.needs.stored_kcal),
            thirst: npc.needs.thirst,
            ..Wants::default()
        };
        wants.food = catalog
            .food_details(kind)
            .filter(|f| matches!(f.category.as_str(), "FOOD" | "DRINK"))
            .filter(|f| self.would_eat(npc, name, f))
            .map(|f| {
                let kcal = f64::from(f.serving.effective_kcal());
                ((kcal / (2500.0 / 288.0)) as i32, f.serving.quench)
            });
        if let Some(ammo) = catalog.ammo_stats(kind) {
            let takes = |name: &str| {
                self.kind_named(name)
                    .and_then(|kind| catalog.gun_stats(kind))
                    .is_some_and(|gun| gun.ammo_types.contains(&ammo.ammo_type))
            };
            let wielded = npc.gear.as_ref().and_then(|g| g.weapon);
            let wielded = wielded
                .and_then(|id| self.cargo_item(id))
                .is_some_and(|it| takes(self.item_id(it.kind)));
            let any = self.gear_names(npc).any(takes) || npc.stock.keys().any(|n| takes(n));
            wants.ammo = 14 * (i32::from(wielded) + i32::from(any));
        }
        if let Some(book) = &def.book {
            let level = community
                .teacher_levels(npc)
                .and_then(|mut rows| rows.find(|row| row.0 == book.skill))
                .map_or(0, |row| i32::from(row.2));
            wants.book = book.fun;
            if !book.skill.is_empty() && level < book.level && level >= book.required {
                wants.book += 3 * book.level;
            }
        }
        wants.fresh_tool = matches!(def.kind.as_str(), "TOOL" | "TOOL_ARMOR")
            && !npc.stock.contains_key(name)
            && !self.gear_names(npc).any(|n| n == name);
        resident_value(market, &wants)
    }

    fn is_currency(&self, npc: &Npc, name: &str) -> bool {
        let community = self.community.as_ref().expect("enabled");
        let faction = community.data.factions().get(&npc.faction);
        faction.is_some_and(|f| f.currency.as_deref() == Some(name))
    }

    fn template_of(&self, npc: &Npc) -> Option<&super::NpcTemplate> {
        let community = self.community.as_ref()?;
        community.data.templates().get(&npc.template)
    }

    /// Intelligence and barter of a resident.
    fn resident_trader(&self, npc: &Npc) -> (i32, i32) {
        let community = self.community.as_ref().expect("enabled");
        let instructor = self
            .template_of(npc)
            .and_then(|t| community.data.classes().get(&t.class))
            .map(|c| &c.instructor);
        let intelligence = match (instructor, community.teacher_seed) {
            (Some(i @ Instructor::Saved(_)), _) => i.stats(0, npc.id).0,
            (Some(i), Some(seed)) => i.stats(seed, npc.id).0,
            _ => 8,
        };
        let barter = community
            .teacher_levels(npc)
            .and_then(|mut rows| rows.find(|row| row.0 == "barter"))
            .map_or(0, |row| i32::from(row.2));
        (intelligence.into(), barter)
    }

    fn player_trader(&self) -> (i32, i32) {
        let base = self.training().map_or(8, |t| t.stats.intelligence);
        (
            self.effective_intelligence(base).into(),
            self.skill("barter").into(),
        )
    }

    /// BN draws the altruism of a new resident from -10 to 10. It has a stream
    /// of its own, so that stats and skills stay as they were.
    fn altruism(&self, npc: &Npc) -> i64 {
        let community = self.community.as_ref().expect("enabled");
        let instructor = self
            .template_of(npc)
            .and_then(|t| community.data.classes().get(&t.class))
            .map(|c| &c.instructor);
        match (instructor, community.teacher_seed) {
            (Some(Instructor::Saved(record)), _) => record.altruism.into(),
            (_, Some(seed)) => {
                let mut rolls = Random(seed ^ 0x616c_7472_7569_736d ^ u64::from(npc.id));
                rolls.below(21) as i64 - 10
            }
            _ => 0,
        }
    }

    /// The credit limit and what the resident is willing to owe.
    pub(super) fn trade_limits(&self, npc: &Npc) -> (i64, i64) {
        let [mut trust, mut fear, mut value, mut anger] = [0_i64; 4];
        let mut add = |t: i32, f: i32, v: i32, a: i32| {
            trust += i64::from(t);
            fear += i64::from(f);
            value += i64::from(v);
            anger += i64::from(a);
        };
        let talk = npc.talk_opinion();
        add(talk.trust, talk.fear, talk.value, talk.anger);
        if let Some(o) = &npc.native_contact {
            add(o.trust, o.fear, o.value, o.anger);
        }
        if let Some(o) = self.mission_opinions().and_then(|all| all.get(&npc.id)) {
            add(o.trust, o.fear, o.value, o.anger);
        }
        if let Some(o) = self.volunteer_opinions().and_then(|all| all.get(&npc.id)) {
            add(o.trust, o.fear, o.value, o.anger);
        }
        let (credit, willing) = limits(trust, fear, value, anger, self.altruism(npc));
        // Without the accounts nobody could check a debt at a restore.
        (if self.keeps_accounts() { credit } else { 0 }, willing)
    }

    /// The stack of a name in the stock of a resident, and what it is worth.
    fn stocked(&self, npc: &Npc, name: &str) -> (u32, i32) {
        let packs = npc.stock.get(name).copied().unwrap_or(0);
        let units = self.stack_units(name, packs.into());
        (units, self.value_for(npc, name, units))
    }

    /// wants_to_sell for the goods of the resident.
    fn offers_up(&self, npc: &Npc, name: &str, units: u32, value: i32) -> bool {
        self.template_of(npc).is_some_and(|t| t.shopkeeper)
            || self.is_ally(npc)
            || i64::from(value) - i64::from(self.market_price(name, units)) <= 50
    }

    /// The price of `packs` from the stock. None if the resident keeps them.
    fn taken_price(&self, npc: &Npc, name: &str, packs: u16) -> Option<i64> {
        if !self.stocks(name) {
            return None;
        }
        let (units, value) = self.stocked(npc, name);
        // wants_to_sell or wants_to_buy
        if !self.offers_up(npc, name, units, value) && value < 80 {
            return None;
        }
        let adjust = if self.is_currency(npc, name) {
            1.0
        } else {
            net_adjustment(self.resident_trader(npc), self.player_trader())
        };
        let amount = u32::from(self.pack_units(name)) * u32::from(packs);
        Some(line_price(value, units, adjust, amount).max(0))
    }

    /// The price to buy back one particular item, including any contents in barter mode.
    pub(super) fn buy_stocked_item_price(&self, npc: &Npc, id: u64) -> Option<i64> {
        let item = self.cargo_item(id)?;
        let name = self.item_id(item.kind);
        let market = self.container_tree_price(id)?;
        let value = self.value_at(npc, name, market);
        if !self.offers_up(npc, name, 1, value) && value < 80 {
            return None;
        }
        let adjust = if self.is_currency(npc, name) {
            1.0
        } else {
            net_adjustment(self.resident_trader(npc), self.player_trader())
        };
        Some(line_price(value, 1, adjust, 1).max(0))
    }

    /// The price of `packs` of the stack that holds a carried item. None if
    /// the resident does not buy it.
    fn given_price(&self, npc: &Npc, id: u64, packs: u16) -> Option<i64> {
        if self.occupied_carrier(id) {
            return None;
        }
        if self.stocked_separately(id) {
            let item = self.instance(id)?;
            let name = self.item_id(item.kind);
            let value = self.value_at(npc, name, self.container_tree_price(id)?);
            if value < 80 && !self.is_ally(npc) {
                return None;
            }
            let adjust = if self.is_currency(npc, name) {
                1.0
            } else {
                net_adjustment(self.player_trader(), self.resident_trader(npc))
            };
            return Some(line_price(value, 1, adjust, u32::from(packs)));
        }
        let lot = self.sale_lot(id)?;
        let (name, inside) = lot.split_first()?;
        let units = self.carried_units(id);
        let value = self.value_at(npc, name, self.lot_price(name, units, inside));
        if value < 80 && !self.is_ally(npc) {
            return None;
        }
        let adjust = if self.is_currency(npc, name) {
            1.0
        } else {
            net_adjustment(self.player_trader(), self.resident_trader(npc))
        };
        let amount = u32::from(self.pack_units(name)) * u32::from(packs);
        Some(line_price(value, units, adjust, amount))
    }

    pub(super) fn stock_price(&self, id: u32, name: &str) -> Option<i64> {
        self.taken_price(self.npc(id)?, name, 1)
    }

    pub(super) fn offer_price(&self, id: u32, item: u64) -> Option<i64> {
        self.given_price(self.npc(id)?, item, 1)
    }

    /// The volume (ml) and mass (mg) of one pack on the trade screen,
    /// including a drink's default container and all the charges in a stack.
    pub fn trade_pack_size(&self, name: &str) -> Option<(i64, i64)> {
        if let Some(bottle) = self.bottle(name) {
            return Some(bottle.size());
        }
        let def = self.map.catalog().item_definition(name)?;
        let units = self.pack_units(name);
        Some((
            i64::try_from(def.volume_for(units)).unwrap_or(i64::MAX),
            i64::try_from(def.weight_for(units)).unwrap_or(i64::MAX),
        ))
    }

    /// The room that is left after the deal, in ml and mg.
    fn room_after(&self, npc: &Npc, deal: &Deal) -> (bool, i64, i64) {
        let pack = |name: &str, packs: i64| {
            let (ml, mg) = self.trade_pack_size(name).unwrap_or_default();
            (ml.saturating_mul(packs), mg.saturating_mul(packs))
        };
        let size = |id: u64| {
            let item = self.instance(id).or_else(|| self.cargo_item(id));
            item.map_or((0, 0), |it| {
                let (mg, ml) = self.dimensions(it);
                (ml as i64, mg as i64)
            })
        };
        let template = self.template_of(npc);
        let shopkeeper = template.is_some_and(|t| {
            let community = self.community.as_ref().expect("enabled");
            let class = community.data.classes().get(&t.class);
            t.shopkeeper || t.shop_class || class.is_some_and(|c| c.shop.is_some())
        });
        let (mut ml, mut mg) = if shopkeeper {
            (SHOP_ROOM_ML, SHOP_ROOM_MG)
        } else {
            let gear = npc.gear.as_ref();
            let born = gear.is_none() && npc.native_contact.is_none();
            let mut ml = if born { BORN_STORAGE_ML } else { 0 };
            let mut mg = (13 + 4 * i64::from(npc.strength)) * 1_000_000;
            for &id in gear.iter().flat_map(|g| &g.worn) {
                let item = self.cargo_item(id);
                let def = item.and_then(|it| self.item_definition(it.kind));
                ml += def.map_or(0, |d| d.storage_ml as i64);
            }
            for &id in gear.iter().flat_map(|g| &g.carried) {
                ml -= size(id).0;
            }
            for id in gear.iter().flat_map(|g| g.ids()) {
                mg -= size(id).1;
            }
            for (name, &count) in &npc.stock {
                let (v, w) = pack(name, count.into());
                ml = ml.saturating_sub(v);
                mg = mg.saturating_sub(w);
            }
            for &id in &npc.stocked_items {
                let (v, w) = size(id);
                ml = ml.saturating_sub(v);
                mg = mg.saturating_sub(w);
            }
            (ml, mg)
        };
        for &id in &deal.give {
            let name = self.instance(id).map(|it| self.item_id(it.kind));
            let pile = name.filter(|_| self.held_packs(id).is_some());
            let (v, w) = match pile {
                Some(name) => pack(name, deal.packs_of(id).into()),
                None => size(id),
            };
            ml = ml.saturating_sub(v);
            mg = mg.saturating_sub(w);
        }
        for &id in &deal.back {
            let (v, w) = size(id);
            ml = ml.saturating_add(v);
            mg = mg.saturating_add(w);
        }
        for (name, &count) in &deal.take {
            let (v, w) = pack(name, count.into());
            ml = ml.saturating_add(v);
            mg = mg.saturating_add(w);
        }
        (shopkeeper, ml, mg)
    }

    /// What a deal with this resident would do. `cost` is the fee of a
    /// service. It fails for goods that cannot be traded at all.
    pub fn trade_quote(&self, id: u32, deal: &Deal, cost: u32) -> Result<Quote> {
        ensure!(self.barters(), "trading several goods needs newer rules");
        let npc = self.npc(id).context("unknown NPC")?;
        ensure!(
            deal.packs
                .iter()
                .all(|(id, &n)| n > 0 && deal.give.contains(id)),
            "packs of nothing"
        );
        let mut taken = 0_i64;
        for (name, &count) in &deal.take {
            ensure!(
                count > 0 && npc.stock.get(name).is_some_and(|&n| n >= count),
                "not in stock"
            );
            let price = self.taken_price(npc, name, count);
            taken = taken.saturating_add(price.context("not for sale")?);
        }
        for &item in &deal.back {
            ensure!(npc.stocked_items.contains(&item), "not in stock");
            let price = self.buy_stocked_item_price(npc, item);
            taken = taken.saturating_add(price.context("not for sale")?);
        }
        // BN cuts the price of a whole line, so equal goods count together.
        // An individually stocked item has a line of its own.
        let mut lines: BTreeMap<(&str, bool, Option<u64>), (u64, u16)> = BTreeMap::new();
        for &item in &deal.give {
            if self.stocked_separately(item) && self.item_state(item).is_none() {
                ensure!(deal.packs_of(item) == 1, "not so many packs");
                let name = self.item_id(self.instance(item).context("missing item")?.kind);
                let hand = self.weapon_instance() == Some(item);
                let line = lines.entry((name, hand, Some(item))).or_insert((item, 0));
                line.1 = line.1.checked_add(1).context("too many items")?;
                continue;
            }
            // A stock is a count without room for a label.
            let lot = self
                .sale_lot(item)
                .filter(|_| self.item_state(item).is_none())
                .context("cannot trade item")?;
            let hand = self.weapon_instance() == Some(item);
            let filled = (lot.len() > 1).then_some(item);
            let packs = deal.packs_of(item);
            ensure!(
                packs == 1 || self.held_packs(item).is_some_and(|most| packs <= most),
                "not so many packs"
            );
            let line = lines.entry((lot[0], hand, filled)).or_insert((item, 0));
            line.1 = line.1.checked_add(packs).context("too many items")?;
        }
        let mut given = 0_i64;
        for (item, packs) in lines.into_values() {
            let price = self.given_price(npc, item, packs);
            given = given.saturating_add(price.context("cannot trade item")?);
        }
        let free = self.is_ally(npc);
        let (credit_limit, willing) = self.trade_limits(npc);
        let owed = npc.balance();
        let cost = i64::from(cost);
        let balance = if free {
            owed
        } else {
            (owed - cost).saturating_add(given).saturating_sub(taken)
        };
        let settled = if free {
            owed
        } else {
            settle(owed, willing, balance)
        };
        let (shopkeeper, room_ml, room_mg) = self.room_after(npc, deal);
        // Equal goods need no loan. Keep BN's strict boundary when using credit
        // or settling a previous balance or a service fee.
        let even_exchange =
            credit_limit == 0 && owed == 0 && cost == 0 && given > 0 && given == taken;
        let refusal = if !free && !even_exchange && balance.saturating_add(credit_limit) <= 0 {
            Some(if credit_limit == 0 {
                Refusal::Offer
            } else {
                Refusal::Credit(credit_limit)
            })
        } else if room_ml < 0 || room_mg < 0 {
            Some(Refusal::Load)
        } else if settled < balance {
            Some(Refusal::Surplus(willing))
        } else {
            None
        };
        Ok(Quote {
            taken,
            given,
            cost,
            balance,
            settled,
            credit_limit,
            willing,
            free,
            shopkeeper,
            room_ml,
            room_mg,
            refusal,
        })
    }

    /// Carry out a deal, and buy a private lesson in the same action. The
    /// caller works on a copy of the world, so an error changes nothing.
    pub(super) fn barter(
        &mut self,
        id: u32,
        deal: &Deal,
        lesson: Option<NpcAction>,
        report: &mut NpcReport,
    ) -> Result<()> {
        // BN lets a service be bought on credit, without any goods.
        ensure!(
            lesson.is_some()
                || !deal.take.is_empty()
                || !deal.give.is_empty()
                || !deal.back.is_empty(),
            "choose something to trade"
        );
        let lesson = match lesson {
            None => None,
            Some(action) => {
                let subject = match action {
                    NpcAction::PrivateLesson { skill } => self.skill_subject(id, &skill)?,
                    NpcAction::PrivateSpell { spell } => self.spell_subject(id, &spell)?,
                    NpcAction::PrivateStyle { style } => self.style_subject(id, &style)?,
                    _ => bail!("only a private lesson can be paid with goods"),
                };
                let price = self.tuition_for(id, &subject)?;
                Some((subject, price))
            }
        };
        let cost = lesson.as_ref().map_or(0, |l| l.1);
        let quote = self.trade_quote(id, deal, cost)?;
        match quote.refusal {
            Some(Refusal::Offer) => bail!("you need to offer more than that"),
            Some(Refusal::Credit(limit)) => bail!("credit is limited to {limit} cents"),
            Some(Refusal::Load) => bail!("they cannot carry all that"),
            Some(Refusal::Surplus(willing)) => {
                ensure!(deal.forgive, "they will owe you at most {willing} cents");
            }
            None => {}
        }
        for &item in &deal.give {
            if self.stocked_separately(item) {
                self.store_trade_item(item)?;
                let stocked = &mut self.npc_mut(id).stocked_items;
                ensure!(stocked.len() < MAX_STOCK, "shop full");
                stocked.push(item);
                continue;
            }
            let lot = self.sale_lot(item).context("cannot trade item")?;
            let lot: Vec<_> = lot.into_iter().map(str::to_owned).collect();
            let packs = deal.packs_of(item);
            if self.held_packs(item).is_some() {
                self.remove_packs(item, packs)?;
            } else {
                self.remove_lot(item)?;
            }
            let stock = &mut self.npc_mut(id).stock;
            for name in lot {
                ensure!(
                    stock.len() < MAX_STOCK || stock.contains_key(&name),
                    "shop full"
                );
                let count = stock.entry(name).or_default();
                *count = count.checked_add(packs).context("shop stack full")?;
            }
        }
        for &item in &deal.back {
            let stocked = &mut self.npc_mut(id).stocked_items;
            let at = stocked
                .iter()
                .position(|&x| x == item)
                .context("not in stock")?;
            stocked.remove(at);
            self.release_trade_item(item)?;
            // What was bought is the buyer's.
            self.items.set_owner(item, None, None);
            report.received.push(item);
        }
        let supply = deal.take.contains_key("microcentrifuge") && self.negotiation(id).is_some();
        // Returned copies already have a destination. Only stow new stock.
        let first = report.received.len();
        // The record of a supply drop names the first thing received.
        let mut names: Vec<_> = deal.take.iter().collect();
        names.sort_by_key(|(name, _)| name.as_str() != "microcentrifuge");
        for (name, &count) in names {
            let stock = &mut self.npc_mut(id).stock;
            let held = stock.get_mut(name).context("not in stock")?;
            *held = held.checked_sub(count).context("not in stock")?;
            if *held == 0 {
                stock.remove(name);
            }
            for _ in 0..count {
                self.hand_pack(name, report)?;
            }
        }
        if self.in_wave(gates::ITEMS_UNWEIGHED) {
            self.receive_goods(&report.received);
        } else {
            self.stow_products(&report.received[first..]);
        }
        match lesson {
            Some((subject, price)) => {
                // An ally keeps the balance, so only the fee can change it.
                let goods = (!quote.free && price > 0)
                    .then(|| quote.settled - self.npc(id).expect("registered").balance())
                    .map(|change| change + i64::from(price));
                self.buy_lesson(id, subject, goods)?;
            }
            None => self.remember_balance(id, quote.settled)?,
        }
        if supply {
            self.purchase_supply(report)?;
        }
        Ok(())
    }

    /// One step of the history for the change of a balance.
    fn remember_balance(&mut self, id: u32, settled: i64) -> Result<()> {
        let change = settled - self.npc(id).context("unknown NPC")?.balance();
        if change == 0 {
            return Ok(());
        }
        let amount = u32::try_from(change.unsigned_abs()).context("too large a trade")?;
        let n = self.npc_mut(id);
        if change > 0 {
            n.earn(amount)?;
        } else if settled < 0 {
            n.borrow(amount)?;
            self.record_loan(id, amount);
            return Ok(());
        } else {
            n.credit = n.credit.checked_sub(amount).context("invalid balance")?;
        }
        self.record_trade(id, change);
        Ok(())
    }

    /// give_equipment of BN: any one stack that the resident would sell. All
    /// of it is handed over, on account at the value of one of its units.
    pub(super) fn hand_out_equipment(
        &mut self,
        id: u32,
        change: &mut i64,
        report: &mut NpcReport,
    ) -> Result<()> {
        let npc = self.npc(id).context("unknown NPC")?;
        let offered: Vec<_> = npc
            .stock
            .keys()
            .filter(|name| {
                let (units, value) = self.stocked(npc, name);
                self.offers_up(npc, name, units, value)
            })
            .cloned()
            .collect();
        ensure!(!offered.is_empty(), "nothing to give");
        let pick = self.talk_rolls().below(offered.len() as u64) as usize;
        let name = offered[pick].clone();
        let npc = self.npc(id).expect("registered");
        let (units, value) = self.stocked(npc, &name);
        let price = value as f32 / units.max(1) as f32;
        // BN subtracts the float from the integer balance, which cuts the sum.
        let before = npc.balance() + *change;
        *change += (before as f64 - f64::from(price)) as i64 - before;
        // A piece leaves alone, merged charges leave together.
        let merged = self.merged(&name).is_some();
        let stock = &mut self.npc_mut(id).stock;
        let held = stock.get_mut(&name).context("not in stock")?;
        let packs = if merged { *held } else { 1 };
        *held -= packs;
        if *held == 0 {
            stock.remove(&name);
        }
        for _ in 0..packs {
            self.hand_pack(&name, report)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table of skill.cpp, so that every level difference is the BN one.
    #[test]
    fn barter_difference_follows_the_table() {
        let got = [-3, 0, 1, 2, 3, 4, 5, 9].map(price_adjustment);
        assert_eq!(got, [1.0, 1.0, 1.05, 1.15, 1.30, 1.65, 2.0, 2.0]);
    }

    /// The limit of 1.0 applies to the sum of intelligence and barter, not to
    /// each of them: (13, 0) buying from (8, 3) pays -0.25 + 1.30.
    #[test]
    fn intelligence_and_barter_are_limited_together() {
        let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
        let rows = [
            ((8, 0), (8, 3), 1.30, 1.0),
            ((12, 5), (8, 3), 1.0, 1.35),
            ((13, 0), (8, 3), 1.05, 1.25),
            ((8, 0), (10, 0), 1.10, 1.0),
        ];
        for (player, resident, sold, bought) in rows {
            assert!(close(net_adjustment(resident, player), sold));
            assert!(close(net_adjustment(player, resident), bought));
        }
    }

    /// BN keeps the unit price in a float. 80 cents for 3 charges at 1.30
    /// costs 103 cents, where a double would give 104.
    #[test]
    fn prices_are_cut_as_floats() {
        let rows = [
            (100, 1, 1.30, 2, 260),
            (1250, 1, 1.30, 1, 1625),
            (4500, 1, 1.35, 1, 6075),
            (750, 1, 1.05, 1, 787),
            (66, 3, 1.30, 1, 85),
            (3000, 15, 1.30, 1, 3900),
            (80, 3, 1.30, 1, 103),
        ];
        for (value, units, adjust, packs, cents) in rows {
            let amount = units * packs;
            assert_eq!(line_price(value, units, adjust, amount), cents, "{value}");
        }
    }

    /// npc::value for food, a tool that the resident lacks and a book: the
    /// bonus points count 50 cents each on top of the market price.
    #[test]
    fn needs_add_to_the_market_price() {
        let jerky = Wants {
            food: Some((40, -5)),
            missing_kcal: 5500,
            ..Wants::default()
        };
        assert_eq!(resident_value(250, &jerky), 4800);
        let full = Wants {
            missing_kcal: 400,
            ..jerky
        };
        assert_eq!(resident_value(250, &full), 300);
        let tool = Wants {
            fresh_tool: true,
            ..Wants::default()
        };
        assert_eq!(resident_value(100, &tool), 120);
        let book = Wants {
            book: -1 + 9,
            ..Wants::default()
        };
        assert_eq!(resident_value(250, &book), 650);
    }

    /// The credit and debt limits of npc.cpp, and the cap of a new debt which
    /// never lowers an older one. Huge imported opinions must not overflow.
    #[test]
    fn limits_and_settlement() {
        assert_eq!(limits(0, 0, 0, 0, 10), (1000, 0));
        assert_eq!(limits(0, 0, 0, 6, 10), (0, 0));
        assert_eq!(limits(0, 0, 1, 0, 0), (50, 10_000));
        let huge = i64::from(i32::MAX);
        assert_eq!(limits(huge, huge, huge, 0, 10).1, huge);
        assert_eq!(settle(5000, 0, 6000), 5000);
        assert_eq!(settle(5000, 0, 4000), 4000);
        assert_eq!(settle(-500, 0, 300), 0);
    }
}

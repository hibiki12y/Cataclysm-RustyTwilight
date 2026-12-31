//! Several goods traded at once, at the prices of BN.
//!
//! The resident has intelligence 0 and at least barter 5 and the survivor 8
//! and 0, so by npc_trading::net_price_adjustment the resident sells at
//! 0.05 * (0 - 8) + 2.0 = 1.6 and buys at 0.05 * (8 - 0) + 1.0 = 1.4.
use crt_core::{
    character::CharacterProfile,
    community::{CommunityCatalog, Deal, NpcAction, Refusal},
    Action, Calendar, Catalog, Direction, MapSpec, Outcome, PickupGear, Point, Survivor, Wave,
    World, WorldNews,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const ID: u32 = 1;
const TUTOR: &str = "refugee_UyenTran";
const BARKEEP: &str = "ranch_bartender";

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_maps(&root).unwrap().0
    })
}

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

/// A shopkeeper has the BN mission number 3.
fn rules() -> &'static CommunityCatalog {
    static RULES: OnceLock<CommunityCatalog> = OnceLock::new();
    RULES.get_or_init(|| {
        let person = |id: &str, mission: u8, chat: &str| {
            json!({"type":"npc","id":id,"name_suffix":id,"class":"helper","faction":"camp",
                   "gender":"female","mission_offered":"job","mission":mission,"chat":chat})
        };
        let gift = json!({"text":"gift","topic":"TALK_GUIDE","effect":"give_equipment"});
        let like = json!({"text":"like","topic":"TALK_GUIDE","opinion":{"trust":1}});
        let lesson = json!({"text":"Teach me?","topic":"TALK_TRAIN","condition":{"and":[
            "mission_has_generic_rewards",{"or":["npc_train_skills","npc_train_styles"]}]}});
        let rows = vec![
            json!({"type":"skill","id":"speech","name":"Speech"}),
            json!({"type":"skill","id":"barter","name":"Barter"}),
            json!({"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1,"power":5}),
            json!({"type":"npc_class","id":"helper","name":"helper","job_description":"I help.",
                   "bonus_int":{"constant":-20},"skills":[
                       {"skill":"barter","level":{"constant":3}},
                       {"skill":"speech","level":{"constant":6}}]}),
            person("guide", 0, "TALK_GUIDE"),
            person("keeper", 3, "TALK_GUIDE"),
            json!({"type":"faction","id":"your_followers","name":"yours","likes_u":100,
                   "respects_u":100,"power":1}),
            json!({"type":"npc","id":"friend","name_suffix":"friend","class":"helper",
                   "faction":"your_followers","gender":"female","mission_offered":"job",
                   "chat":"TALK_GUIDE"}),
            json!({"type":"mission_definition","id":"job","name":"Rocks","value":14400,
                   "difficulty":2,"goal":"MGOAL_FIND_ITEM","item":"rock","dialogue":{
                   "describe":"I need help.","offer":"Bring me a rock.","accepted":"Thanks.",
                   "rejected":"Pity.","advice":"Look around.","inquire":"Any luck?",
                   "success":"A fine rock.","success_lie":"No rock.","failure":"Oh."}}),
            json!({"type":"talk_topic","id":"TALK_MISSION_SUCCESS","responses":[lesson]}),
            json!({"type":"talk_topic","id":"TALK_GUIDE","dynamic_line":"Hello.",
                   "responses":[gift, like]}),
        ];
        CommunityCatalog::from_json(&Value::Array(rows).to_string()).unwrap()
    })
}

fn yard() -> World<'static> {
    let rows = vec![".........."; 2];
    let spec: MapSpec = serde_json::from_value(json!({"rows":rows,"fill_ter":"t_floor"})).unwrap();
    World::new(spec.build(data()).unwrap(), p(0)).unwrap()
}

#[derive(Clone, Copy)]
struct Setup {
    npc: &'static str,
    seed: u64,
    wave: Wave,
}

impl Setup {
    fn new(npc: &'static str) -> Self {
        Self {
            npc,
            seed: 5,
            wave: Wave::CURRENT,
        }
    }

    fn start(self) -> World<'static> {
        let mut w = yard();
        w.enable_wave(self.wave).unwrap();
        let profile = CharacterProfile::valley(Survivor::new(data()), 0);
        w.set_survivor(profile.survivor(data())).unwrap();
        w.enable_training(&profile).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_martial_arts(0, &[]).unwrap();
        w.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();
        // These two and their goods come from the data of BN.
        let catalog = if [TUTOR, BARKEEP].contains(&self.npc) {
            data().community_catalog().unwrap()
        } else {
            rules()
        };
        w.enable_community(catalog).unwrap();
        assert_eq!(w.spawn_npc(self.npc, p(1)).unwrap(), ID);
        w.enable_mission_events(None).unwrap();
        w.enable_mission_rewards().unwrap();
        w.enable_mission_payments(5).unwrap();
        w.enable_mission_standing(5).unwrap();
        w.enable_teacher_skills(self.seed).unwrap();
        w.enable_mission_training().unwrap();
        w.enable_style_training().unwrap();
        w.enable_private_training().unwrap();
        w
    }

    /// Save, load and check that nothing was lost.
    fn resume(self, w: &World<'_>) -> World<'static> {
        let state = state(w);
        let mut loaded = self.start();
        loaded
            .restore_snapshot(&serde_json::from_value(state.clone()).unwrap(), |_| {
                Ok(yard())
            })
            .unwrap();
        assert_eq!(state, self::state(&loaded));
        loaded
    }
}

fn state(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Carried items. They appear while the survivor steps aside.
fn carry(w: &mut World<'_>, item: &str, count: usize) -> Vec<u64> {
    assert_eq!(w.apply(Action::Step(Direction::South)), Outcome::Moved);
    let ids: Vec<_> = (0..count)
        .map(|_| w.place_single_by_id(p(0), item).unwrap())
        .collect();
    w.apply(Action::Step(Direction::North));
    ids
}

/// Give the buyer storage by wearing a real garment.
fn wear(w: &mut World<'_>, item: &str) {
    let id = carry(w, item, 1)[0];
    assert!(matches!(
        w.apply(Action::ToggleInstance(id)),
        Outcome::Worn(_)
    ));
}

fn deal(give: &[u64], take: &[(&str, u16)]) -> Deal {
    Deal {
        give: give.iter().copied().collect(),
        take: take.iter().map(|&(n, c)| (n.to_owned(), c)).collect(),
        forgive: false,
        ..Deal::default()
    }
}

fn barter(w: &mut World<'_>, deal: Deal) -> anyhow::Result<crt_core::community::NpcReport> {
    w.interact_npc(ID, NpcAction::Barter { deal, lesson: None })
}

/// The first campaign seed with a resident that lends at least this much.
/// BN draws altruism, which alone gives a stranger credit, from -10 to 10.
fn lender(cents: i64) -> (Setup, World<'static>) {
    (0..200)
        .map(|seed| Setup {
            seed,
            ..Setup::new("guide")
        })
        .map(|s| (s, s.start()))
        .find(|(_, w)| w.trade_quote(ID, &Deal::default(), 0).unwrap().credit_limit >= cents)
        .expect("a generous resident")
}

/// Acceptance: the skill and intelligence differences price both sides as BN
/// does. A charged cell counts its 300 charges (200 + 300 * 2 / 100 = 206) and
/// a pack of 3 bandages is a third of 200. The old per-item prices agree.
#[test]
fn skill_and_intelligence_price_both_sides() {
    let mut w = Setup::new("guide").start();
    let knife = carry(&mut w, "knife_combat", 1)[0];
    assert_eq!(w.npc_buy_price(ID, "light_disposable_cell"), Some(329));
    assert_eq!(w.npc_buy_price(ID, "bandages"), Some(105));
    assert_eq!(w.npc_sell_price(ID, knife), Some(1750));
    let quote = w
        .trade_quote(
            ID,
            &deal(&[knife], &[("light_disposable_cell", 1), ("bandages", 1)]),
            0,
        )
        .unwrap();
    assert_eq!((quote.given, quote.taken, quote.balance), (1750, 434, 1316));
}

/// Acceptance: several goods move both ways in one action, what the player
/// owes stays as a debt within the credit limit, and a save keeps it. One cent
/// more than the limit allows is refused without any change.
#[test]
fn several_goods_leave_a_debt_within_the_credit_limit() {
    let (setup, mut w) = lender(500);
    let hammer = carry(&mut w, "hammer", 1)[0];
    let taken = [("light_disposable_cell", 1), ("bandages", 1)];
    let before = state(&w);
    let quote = w.trade_quote(ID, &deal(&[hammer], &taken), 0).unwrap();
    assert_eq!((quote.given, quote.taken, quote.balance), (140, 434, -294));
    assert!(quote.credit_limit >= 500);
    let report = barter(&mut w, deal(&[hammer], &taken)).unwrap();
    assert_eq!(report.received.len(), 2);
    let npc = w.npc(ID).unwrap();
    assert_eq!((npc.credit, npc.debt), (0, 294));
    assert_eq!(npc.stock["hammer"], 1);
    assert!(!npc.stock.contains_key("bandages") && w.instance(hammer).is_none());
    assert_eq!(state(&setup.resume(&w)), state(&w));
    assert_ne!(state(&w), before);

    // A debt that no step of the history lent is forged.
    let mut bad = state(&w);
    let npcs = bad.pointer_mut("/community/npcs/0/debt").unwrap();
    *npcs = json!(295);
    let parsed = serde_json::from_value(bad).unwrap();
    assert!(setup
        .start()
        .restore_snapshot(&parsed, |_| Ok(yard()))
        .is_err());
}

/// Choose the guide's stock while keeping the ordinary zero-credit terms.
fn guide_with_stock(stock: Value) -> World<'static> {
    let mut w = Setup::new("guide").start();
    let mut saved = state(&w);
    saved["community"]["npcs"][0]["stock"] = stock;
    w.restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| Ok(yard()))
        .unwrap();
    w
}

/// What: bought anvils stay with the buyer although he cannot carry them well, and
/// only a pack that is too full lets random things fall. Why: BN hands goods over
/// without a limit and drops what does not fit in the next turn. How: with rocks
/// in the pack take an anvil and then more rocks from a friend, who asks for no
/// price. A game of release 0.211.0 puts what is too heavy on the floor.
#[test]
fn bought_goods_stay_until_the_pack_is_too_full() {
    for (wave, stays) in [
        (Wave::CURRENT, true),
        (Wave::of_release("0.211.0").unwrap(), false),
    ] {
        let setup = Setup {
            wave,
            ..Setup::new("friend")
        };
        let mut w = setup.start();
        let mut saved = state(&w);
        saved["community"]["npcs"][0]["stock"] = json!({"anvil": 1, "rock": 10});
        w.restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| Ok(yard()))
            .unwrap();
        wear(&mut w, "backpack");
        carry(&mut w, "rock", 40);
        w.set_manual_pickup(true);
        w.take_news();
        let anvil = barter(&mut w, deal(&[], &[("anvil", 1)])).unwrap().received[0];
        assert_eq!(w.instance(anvil).unwrap().position.is_none(), stays);
        assert_eq!(w.load().weight_mg > w.load().capacity_mg, stays);
        assert!(w.take_news().is_empty());

        let rocks = barter(&mut w, deal(&[], &[("rock", 10)])).unwrap().received;
        assert_eq!(rocks.len(), 10);
        let load = w.load();
        assert!(load.volume_ml <= load.storage_ml);
        // No more fell than needed; the largest thing is the anvil of 4 L.
        assert!(load.volume_ml + 4_000 > load.storage_ml || !stays);
        assert!(w.ground_instances_at(p(0)).count() > 0);
        assert_eq!(w.take_news().contains(&WorldNews::Tumbled), stays);
        let mut again = setup.start();
        again.set_manual_pickup(true);
        again
            .restore_snapshot(&w.snapshot().unwrap(), |_| Ok(yard()))
            .unwrap();
        assert_eq!(state(&again), state(&w));
    }
}

/// A zero balance alone cannot buy a free rock or cover a fee. Even an
/// exchange at equal prices still has to fit in the resident's pack.
#[test]
fn only_paid_goods_pass_the_zero_credit_check() {
    let mut w = guide_with_stock(json!({"rock": 40, "pockknife": 7, "bandages": 1}));
    let hammers = carry(&mut w, "hammer", 8);
    let before = state(&w);
    for (offer, fee) in [
        (Deal::default(), 0),
        (deal(&[], &[("rock", 1)]), 0),
        (deal(&hammers[..1], &[("bandages", 1)]), 35),
    ] {
        let quote = w.trade_quote(ID, &offer, fee).unwrap();
        assert_eq!((quote.credit_limit, quote.balance), (0, 0));
        assert_eq!(quote.refusal, Some(Refusal::Offer));
    }
    let offer = deal(&hammers, &[("pockknife", 7)]);
    let quote = w.trade_quote(ID, &offer, 0).unwrap();
    assert_eq!((quote.given, quote.taken), (1120, 1120));
    assert_eq!(quote.refusal, Some(Refusal::Load));
    assert!(barter(&mut w, offer).is_err());
    assert_eq!(state(&w), before);
}

/// Eight hammers at 140 cents buy seven knives at 160 each. Check that
/// the same goods cannot bypass a fee or a debt from borrowing one knife.
#[test]
fn even_goods_do_not_clear_an_existing_debt_or_fee() {
    let mut w = guide_with_stock(json!({"pockknife": 8}));
    let hammers = carry(&mut w, "hammer", 8);
    let offer = deal(&hammers, &[("pockknife", 7)]);
    let quote = w.trade_quote(ID, &offer, 0).unwrap();
    assert_eq!(
        (quote.credit_limit, quote.balance, quote.refusal),
        (0, 0, None)
    );
    let extra = w.trade_quote(ID, &offer, 1).unwrap();
    assert_eq!((extra.balance, extra.refusal), (-1, Some(Refusal::Offer)));

    w.interact_npc(ID, NpcAction::Open).unwrap();
    let view = w.conversation(ID).unwrap();
    let gift = view.replies.iter().position(|r| r.text == "gift").unwrap();
    w.interact_npc(ID, NpcAction::Reply(gift)).unwrap();
    assert_eq!(w.npc(ID).unwrap().debt, 100);
    let before = state(&w);
    for (deal, balance) in [(offer, -100), (deal(&hammers[..3], &[("pockknife", 2)]), 0)] {
        let quote = w.trade_quote(ID, &deal, 0).unwrap();
        assert_eq!(
            (quote.balance, quote.refusal),
            (balance, Some(Refusal::Offer))
        );
        assert!(barter(&mut w, deal).is_err());
        assert_eq!(state(&w), before);
    }
}

/// Borrowing still needs room below the limit. A pack of jerky costs 400
/// cents, so a resident that lends 400 refuses it for nothing and one that
/// lends 500 sells it.
#[test]
fn the_credit_limit_itself_is_refused() {
    let offer = deal(&[], &[("jerky", 1)]);
    let lends = |cents| {
        (0..200)
            .map(|seed| Setup {
                seed,
                ..Setup::new("guide")
            })
            .map(Setup::start)
            .find(|w| w.trade_quote(ID, &Deal::default(), 0).unwrap().credit_limit == cents)
            .expect("such a resident")
    };
    let mut w = lends(400);
    let quote = w.trade_quote(ID, &offer, 0).unwrap();
    assert_eq!(
        (quote.balance, quote.refusal),
        (-400, Some(Refusal::Credit(400)))
    );
    let none = state(&w);
    assert!(barter(&mut w, offer.clone()).is_err());
    assert_eq!(state(&w), none);
    let mut w = lends(500);
    barter(&mut w, offer).unwrap();
    assert_eq!(w.npc(ID).unwrap().debt, 400);
}

/// A stranger keeps no credit after `forgive`. Only the purchased pack goes
/// into the jacket, without a second action to pick it up.
#[test]
fn a_stranger_keeps_no_credit() {
    let setup = Setup::new("guide");
    let mut w = setup.start();
    wear(&mut w, "jacket_leather");
    let knife = carry(&mut w, "knife_combat", 1)[0];
    let ground = carry(&mut w, "bandages", 1)[0];
    w.apply(Action::Drop {
        id: ground,
        count: 1,
        position: p(0),
    });
    let offer = deal(&[knife], &[("bandages", 1)]);
    let quote = w.trade_quote(ID, &offer, 0).unwrap();
    assert_eq!(quote.refusal, Some(Refusal::Surplus(0)));
    assert_eq!(quote.settled, 0);
    let before = state(&w);
    assert!(barter(&mut w, offer.clone()).is_err());
    assert_eq!(state(&w), before);
    let report = barter(
        &mut w,
        Deal {
            forgive: true,
            ..offer
        },
    )
    .unwrap();
    assert_eq!(report.elapsed, 100);
    assert_eq!(report.received.len(), 1);
    let pack = w.instance(report.received[0]).unwrap();
    assert_eq!(
        (w.item_id(pack.kind), pack.count, pack.position),
        ("bandages", 3, None)
    );
    assert_eq!(w.item_owner(pack.id), None);
    assert_eq!(w.instance(ground).unwrap().position, Some(p(0)));
    assert!(w.instance(knife).is_none());
    assert_eq!(w.npc(ID).unwrap().balance(), 0);
    assert_eq!(w.npc(ID).unwrap().stock["knife_combat"], 1);
    setup.resume(&w);
}

/// Selling and buying back an ordinary tool uses counted stock. The reported
/// phone should be charged and carried after a reload, with no copy left behind.
#[test]
fn a_bought_back_phone_goes_into_the_pack() {
    let setup = Setup::new("friend");
    let mut w = setup.start();
    wear(&mut w, "jacket_leather");
    let phone = carry(&mut w, "smart_phone", 1)[0];
    w.interact_npc(ID, NpcAction::Sell(phone)).unwrap();
    assert!(w.instance(phone).is_none());
    let report = w
        .interact_npc(ID, NpcAction::Buy("smart_phone".into()))
        .unwrap();
    assert_eq!(report.received.len(), 1);
    let bought = report.received[0];
    let w = setup.resume(&w);
    assert_eq!(w.instance(bought).unwrap().position, None);
    assert_eq!(w.tool_charges(bought), Some(160));
    assert!(!w.npc(ID).unwrap().stock.contains_key("smart_phone"));
}

/// Only one 250 ml pack fits beside three rocks. Even with volume to spare,
/// a survivor carrying an anvil cannot take the weight of another purchase.
/// These are the rules of games of release 0.211.0 and older.
#[test]
fn only_purchases_that_fit_are_stowed() {
    let setup = Setup {
        wave: Wave::of_release("0.211.0").unwrap(),
        ..Setup::new("friend")
    };
    let mut w = setup.start();
    wear(&mut w, "jacket_leather");
    carry(&mut w, "rock", 3);
    w.set_manual_pickup(true);
    assert_eq!(w.load().storage_ml - w.load().volume_ml, 250);
    let report = barter(&mut w, deal(&[], &[("jerky", 2)])).unwrap();
    assert_eq!(report.received.len(), 2);
    assert_eq!(w.instance(report.received[0]).unwrap().position, None);
    assert_eq!(w.instance(report.received[1]).unwrap().position, Some(p(0)));
    assert_eq!(w.load().volume_ml, w.load().storage_ml);

    let mut w = setup.start();
    wear(&mut w, "backpack");
    carry(&mut w, "anvil", 1);
    w.set_manual_pickup(true);
    assert!(w.load().weight_mg > w.load().capacity_mg);
    assert!(w.load().storage_ml - w.load().volume_ml > 84);
    let report = barter(&mut w, deal(&[], &[("bandages", 1)])).unwrap();
    assert_eq!(w.instance(report.received[0]).unwrap().position, Some(p(0)));
}

/// Acceptance: a trade with a companion keeps no balance. Goods move both ways
/// for nothing, and the save holds no credit or debt.
#[test]
fn a_companion_trades_without_a_balance() {
    let setup = Setup::new("friend");
    let mut w = setup.start();
    let knife = carry(&mut w, "knife_combat", 1)[0];
    let offer = deal(&[knife], &[("light_disposable_cell", 1), ("jerky", 2)]);
    let quote = w.trade_quote(ID, &offer, 0).unwrap();
    assert!(quote.free);
    assert_eq!((quote.settled, quote.refusal), (0, None));
    let report = barter(&mut w, offer).unwrap();
    assert_eq!(report.received.len(), 3);
    let npc = w.npc(ID).unwrap();
    assert_eq!((npc.credit, npc.debt), (0, 0));
    assert_eq!(npc.stock["knife_combat"], 1);
    setup.resume(&w);
}

/// Acceptance: a resident that is no shopkeeper cannot carry more than the
/// room in its clothes, less what it carries and its stock. The rolled jacket
/// and bag hold 7 L, so with a lighter and some goods 4 bats of 1.75 L are
/// refused and nothing moves, and 3 fit. A shopkeeper has 5000 L and takes them.
#[test]
fn a_load_that_does_not_fit_is_refused() {
    let bats = |npc| {
        let mut w = Setup::new(npc).start();
        let ids = carry(&mut w, "bat", 4);
        let offer = Deal {
            forgive: true,
            ..deal(&ids, &[])
        };
        (w, offer)
    };
    let (mut w, offer) = bats("guide");
    let worn = &w.npc(ID).unwrap().gear.as_ref().unwrap().worn;
    let room: u64 = worn
        .iter()
        .map(|&id| w.cargo_item(id).unwrap().kind)
        .map(|kind| w.item_definition(kind).unwrap().storage_ml)
        .sum();
    assert_eq!(room, 7_000);
    let before = state(&w);
    let quote = w.trade_quote(ID, &offer, 0).unwrap();
    assert_eq!(quote.refusal, Some(Refusal::Load));
    assert!(barter(&mut w, offer.clone()).is_err());
    assert_eq!(state(&w), before);
    let mut fewer = offer;
    fewer.give.pop_last();
    barter(&mut w, fewer).unwrap();

    let (mut w, offer) = bats("keeper");
    let quote = w.trade_quote(ID, &offer, 0).unwrap();
    assert!(quote.shopkeeper);
    assert_eq!(quote.given, 4 * 1050);
    barter(&mut w, offer).unwrap();
}

/// Acceptance: the tuition of a private lesson is paid with goods in the same
/// action. The history holds the value of the goods, and a save replays it.
#[test]
fn goods_pay_for_a_private_lesson() {
    let setup = Setup::new(TUTOR);
    let mut w = setup.start();
    let knives = carry(&mut w, "knife_combat", 3);
    let offer = w.private_training(ID).expect("a teacher");
    assert!(offer.chance.is_none() && offer.blocked.is_none());
    let skill = w
        .teachable_skills(ID)
        .unwrap()
        .into_iter()
        .find(|s| s.teacher > s.student)
        .expect("a skill to learn")
        .id
        .to_owned();
    let lesson = Box::new(NpcAction::PrivateLesson { skill });
    let goods = Deal {
        forgive: true,
        ..deal(&knives, &[])
    };
    w.interact_npc(
        ID,
        NpcAction::Barter {
            deal: goods,
            lesson: Some(lesson),
        },
    )
    .unwrap();
    // A stranger keeps no credit for what the knives were worth beyond it.
    assert_eq!(w.npc(ID).unwrap().balance(), 0);
    assert!(w.training_accounts().unwrap()[&ID].spent > 0);
    assert!(w.instance(knives[0]).is_none());
    let text = state(&w).to_string();
    assert!(text.contains("\"goods\":"), "{text}");
    setup.resume(&w);
}

/// Acceptance: a resident that lends equipment gives one thing that it would
/// sell, at the value of one unit of the pack, as a debt, and not again for
/// three hours.
#[test]
fn lent_equipment_is_a_debt_at_its_value() {
    let setup = Setup::new("guide");
    let mut w = setup.start();
    wear(&mut w, "backpack");
    let stock = w.npc(ID).unwrap().stock.clone();
    w.interact_npc(ID, NpcAction::Open).unwrap();
    let gift = |w: &World<'_>| {
        let view = w.conversation(ID).unwrap();
        let index = view.replies.iter().position(|r| r.text == "gift").unwrap();
        (index, view.replies[index].locked.clone())
    };
    let report = w.interact_npc(ID, NpcAction::Reply(gift(&w).0)).unwrap();
    let gift = w.instance(report.received[0]).unwrap();
    assert_eq!(gift.position, Some(p(0)));
    let name = w.item_id(gift.kind);
    assert!(stock.contains_key(name));
    let debt = w.npc(ID).unwrap().debt;
    // The market values of one bandage, one jerky and the charged cell.
    assert!((22..=4800).contains(&debt), "{name} {debt}");
    if name == "bandages" {
        assert_eq!(debt, 22);
    } else if name == "light_disposable_cell" {
        assert_eq!(debt, 206);
    }
    let text = state(&w).to_string();
    assert!(text.contains("asked_for_item"), "{text}");
    setup.resume(&w);
}

/// An earlier campaign keeps its trade: the flat prices of a stranger (120%
/// and 60% of the market price), no refusal of weight, and no deals.
#[test]
fn an_earlier_campaign_trades_as_before() {
    let setup = Setup {
        wave: Wave::of_release("0.209.0").unwrap(),
        ..Setup::new("guide")
    };
    let mut w = setup.start();
    wear(&mut w, "jacket_leather");
    let knife = carry(&mut w, "knife_combat", 1)[0];
    let likes = w.reputation("camp").unwrap().likes;
    let flat = |base: u32, percent: u32| (base * percent).div_ceil(100);
    assert_eq!(likes, 2);
    assert_eq!(
        w.npc_buy_price(ID, "light_disposable_cell"),
        Some(flat(200, 119))
    );
    assert_eq!(w.npc_sell_price(ID, knife), Some(1250 * 61 / 100));
    assert!(barter(&mut w, deal(&[knife], &[])).is_err());
    w.interact_npc(ID, NpcAction::Sell(knife)).unwrap();
    assert_eq!(w.npc(ID).unwrap().credit, 762);
    let report = w
        .interact_npc(ID, NpcAction::Buy("bandages".into()))
        .unwrap();
    assert_eq!(w.instance(report.received[0]).unwrap().position, Some(p(0)));
    setup.resume(&w);
}

/// A save of a resident that has this much stored energy, loaded again.
fn hungry(setup: Setup, w: &World<'_>, stored: i64) -> World<'static> {
    let mut state = state(w);
    let needs = state.pointer_mut("/community/npcs/0/needs").unwrap();
    needs["stored_kcal"] = json!(stored);
    needs["hunger"] = json!(17_500 - stored);
    let mut loaded = setup.start();
    loaded
        .restore_snapshot(&serde_json::from_value(state).unwrap(), |_| Ok(yard()))
        .unwrap();
    loaded
}

/// npc::value adds food only if Character::will_eat succeeds. A resident born
/// in CRT has room for 100 kcal, so jerky (250 cents, 348 kcal) is worth its
/// price and a protein bar of 50 cents is not bought at all. With 12000 kcal
/// stored the bar is worth 50 + 50 * (1 + (46 + 500) / 6) = 4650.
#[test]
fn food_counts_only_if_the_resident_would_eat_it() {
    let setup = Setup::new("guide");
    let mut w = setup.start();
    let bar = carry(&mut w, "protein_bar_evac", 1)[0];
    assert_eq!(w.npc_buy_price(ID, "jerky"), Some(400));
    assert_eq!(w.npc_sell_price(ID, bar), None);
    assert!(hungry(setup, &w, 12_000).npc_sell_price(ID, bar).is_some());
}

/// BN merges the packs of goods counted by charges into one item and takes
/// npc::value once for all of them, so the food bonus of 91 points (4550
/// cents) is shared by the two packs of the stock: both cost
/// (500 + 4550) * 1.6 = 8080 and one costs half of that. The two packs that
/// the survivor gives are one stack too: (500 + 4550) * 1.4 = 7070.
#[test]
fn a_stack_of_charges_is_valued_once() {
    let setup = Setup::new("guide");
    let mut w = setup.start();
    let jerky = carry(&mut w, "jerky", 2);
    let w = hungry(setup, &w, 12_000);
    let price = |d: Deal| w.trade_quote(ID, &d, 0).unwrap();
    assert_eq!(price(deal(&[], &[("jerky", 2)])).taken, 8080);
    assert_eq!(price(deal(&[], &[("jerky", 1)])).taken, 4040);
    assert_eq!(w.npc_buy_price(ID, "jerky"), Some(4040));
    assert_eq!(price(deal(&jerky, &[])).given, 7070);
    assert_eq!(w.npc_sell_price(ID, jerky[0]), Some(3535));
}

/// A box of nails holds 100 of them for 250 cents. The survivor sells two
/// boxes as one stack for 500 * 1.4 and one of them for half of that, and the
/// stock gains whole boxes.
#[test]
fn boxes_of_many_charges_are_sold_whole() {
    let setup = Setup::new("guide");
    let mut w = setup.start();
    let nails = carry(&mut w, "nail", 2);
    assert_eq!(w.npc_sell_price(ID, nails[0]), Some(350));
    let mut deal = deal(&nails, &[]);
    assert_eq!(w.trade_quote(ID, &deal, 0).unwrap().given, 700);
    deal.forgive = true;
    barter(&mut w, deal).unwrap();
    assert_eq!(w.npc(ID).unwrap().stock["nail"], 2);
    assert!(nails.iter().all(|&id| w.instance(id).is_none()));
    setup.resume(&w);
}

/// give_equipment of BN hands over a whole stack of merged charges and owes
/// only the value of one of its units. The guide has two packs of jerky.
#[test]
fn lent_charges_leave_as_one_stack() {
    let gift = |seed| {
        let setup = Setup {
            seed,
            ..Setup::new("guide")
        };
        let mut w = setup.start();
        w.interact_npc(ID, NpcAction::Open).unwrap();
        let view = w.conversation(ID).unwrap();
        let index = view.replies.iter().position(|r| r.text == "gift").unwrap();
        let report = w.interact_npc(ID, NpcAction::Reply(index)).unwrap();
        (setup, w, report)
    };
    let (setup, w, report) = (0..200)
        .map(gift)
        .find(|(_, w, _)| !w.npc(ID).unwrap().stock.contains_key("jerky"))
        .expect("jerky is drawn");
    assert_eq!(report.received.len(), 2);
    let units: u32 = report
        .received
        .iter()
        .map(|&id| u32::from(w.instance(id).unwrap().count))
        .sum();
    assert_eq!(w.npc(ID).unwrap().debt, 500_u32.div_ceil(units));
    setup.resume(&w);
}

/// pay_npc of BN opens the trade with the fee, and the player may confirm it
/// without any goods if the resident gives that much credit. Then the whole
/// fee is a debt, and a save keeps it.
#[test]
fn a_lesson_on_credit_needs_no_goods() {
    // Altruism 10 lends 1000 cents, and one point of trust adds 50.
    let setup = (0..400)
        .map(|seed| Setup {
            seed,
            ..Setup::new(TUTOR)
        })
        .find(|s| {
            s.start()
                .trade_quote(ID, &Deal::default(), 0)
                .unwrap()
                .credit_limit
                == 1000
        })
        .expect("a generous teacher");
    let mut trusting = state(&setup.start());
    trusting["community"]["npcs"][0]["features"] =
        json!({"talk":{"opinion":{"trust":1,"fear":0,"value":0,"anger":0}}});
    let mut w = setup.start();
    w.restore_snapshot(&serde_json::from_value(trusting).unwrap(), |_| Ok(yard()))
        .unwrap();
    assert_eq!(
        w.trade_quote(ID, &Deal::default(), 0).unwrap().credit_limit,
        1050
    );
    let offer = w.private_training(ID).expect("a teacher");
    assert!(offer.chance.is_none() && offer.blocked.is_none());
    let (skill, fee) = w
        .teachable_skills(ID)
        .unwrap()
        .into_iter()
        .find(|s| s.teacher > s.student && s.student == 0)
        .map(|s| (s.id.to_owned(), i64::from(offer.price(Some(s.student)))))
        .expect("a skill to learn");
    assert_eq!(fee, 1000);
    let lesson = Some(Box::new(NpcAction::PrivateLesson { skill }));
    let deal = Deal::default();
    w.interact_npc(ID, NpcAction::Barter { deal, lesson })
        .unwrap();
    assert_eq!(i64::from(w.npc(ID).unwrap().debt), fee);
    setup.resume(&w);
}

/// An earlier campaign never wrote goods into a lesson, so a save of one that
/// has them is forged, whatever their value.
#[test]
fn an_earlier_campaign_holds_no_goods_for_tuition() {
    let setup = Setup {
        wave: Wave::of_release("0.209.0").unwrap(),
        ..Setup::new(TUTOR)
    };
    let mut w = setup.start();
    for knife in carry(&mut w, "knife_combat", 2) {
        w.interact_npc(ID, NpcAction::Sell(knife)).unwrap();
    }
    let skill = w
        .teachable_skills(ID)
        .unwrap()
        .into_iter()
        .find(|s| s.teacher > s.student)
        .expect("a skill to learn")
        .id
        .to_owned();
    w.interact_npc(ID, NpcAction::PrivateLesson { skill })
        .unwrap();
    let mut forged = state(&setup.resume(&w));
    let history = forged["community"]["events"]["history"]
        .as_array_mut()
        .unwrap();
    let start = history
        .iter_mut()
        .find_map(|step| step.pointer_mut("/phase/private/start"))
        .expect("the lesson");
    start["goods"] = json!(0);
    let parsed = serde_json::from_value(forged).unwrap();
    assert!(setup
        .start()
        .restore_snapshot(&parsed, |_| Ok(yard()))
        .is_err());
}

/// What: the thing in the hands is sold out of them, at the price that it has in the
/// bag, and its weight leaves the survivor. Why: BN `npc_trading` lists
/// `primary_weapon` with the goods, and running totals must follow. How: sell a
/// held hammer with an equal one in the bag beside it, then save and load.
#[test]
fn the_held_thing_is_sold_out_of_the_hands() {
    let (setup, mut w) = lender(0);
    let hammers = carry(&mut w, "hammer", 2);
    let price = w.npc_sell_price(ID, hammers[0]).unwrap();
    assert!(matches!(
        w.apply(Action::Wield(hammers[0])),
        Outcome::Wielded(_)
    ));
    let weight = w.load().weight_mg;
    assert_eq!(w.npc_sell_price(ID, hammers[0]), Some(price));
    let quote = w.trade_quote(ID, &deal(&hammers[..1], &[]), 0).unwrap();
    assert_eq!(quote.given, i64::from(price));
    let mut offer = deal(&hammers[..1], &[]);
    offer.forgive = true;
    barter(&mut w, offer).unwrap();
    assert_eq!(w.weapon_instance(), None);
    assert!(w.instance(hammers[0]).is_none());
    assert!(w.instance(hammers[1]).is_some());
    assert_eq!(w.npc(ID).unwrap().stock["hammer"], 1);
    let gone = data().item_definition("hammer").unwrap().weight_for(1);
    assert_eq!(w.load().weight_mg, weight - gone);
    setup.resume(&w);
}

/// What: a chosen number of packs is sold out of a pile in the hands, and the
/// rest stays there. Why: BN prices the held stack by its charges and asks how
/// many go, but no held pile could be sold here. How: hold three packs of
/// nails and a half, sell two and then the last full one, look at price,
/// weight and stock, save and load, and confirm release 0.223.0 keeps
/// `held_packs` disabled.
#[test]
fn a_part_of_a_held_pile_is_sold() {
    let setup = Setup::new("guide");
    let mut w = setup.start();
    let price = {
        let mut other = setup.start();
        let nails = carry(&mut other, "nail", 1);
        other.npc_sell_price(ID, nails[0]).unwrap()
    };
    let at = w.player().neighbor(Direction::South).unwrap();
    let nails = [0; 4].map(|_| w.place_single_by_id(at, "nail").unwrap());
    let full = w.item_units(nails[0]);
    let id = nails[0];
    w.wield_materials(id, 3 * full + full / 2, PickupGear::Wield)
        .unwrap();
    let id = w.weapon_instance().unwrap_or(id);
    assert_eq!(w.item_units(id), 3 * full + full / 2);
    assert_eq!(w.held_packs(id), Some(3));
    assert_eq!(w.npc_sell_price(ID, id), Some(price));
    let sell = |packs: u16| Deal {
        packs: [(id, packs)].into(),
        forgive: true,
        ..deal(&[id], &[])
    };
    for packs in [0, 4] {
        assert!(w.trade_quote(ID, &sell(packs), 0).is_err(), "{packs}");
    }
    let mut w = {
        let quote = w.trade_quote(ID, &sell(2), 0).unwrap();
        assert_eq!(quote.given, 2 * i64::from(price));
        let weight = w.load().weight_mg;
        barter(&mut w, sell(2)).unwrap();
        let def = data().item_definition("nail").unwrap();
        let gone = def.weight_for(2 * full as u16);
        assert_eq!(w.load().weight_mg, weight - gone);
        setup.resume(&w)
    };
    assert_eq!(w.held_packs(id), Some(1));
    barter(&mut w, sell(1)).unwrap();
    assert_eq!(w.weapon_instance(), Some(id));
    assert_eq!(w.item_units(id), full / 2);
    assert_eq!((w.held_packs(id), w.npc_sell_price(ID, id)), (None, None));
    assert_eq!(w.npc(ID).unwrap().stock["nail"], 3);
    setup.resume(&w);

    let old_setup = Setup {
        wave: Wave::of_release("0.223.0").unwrap(),
        ..Setup::new("guide")
    };
    let mut old = old_setup.start();
    let at = old.player().neighbor(Direction::South).unwrap();
    let nails = [0; 2].map(|_| old.place_single_by_id(at, "nail").unwrap());
    let full = old.item_units(nails[0]);
    old.wield_materials(nails[0], 2 * full, PickupGear::Wield)
        .unwrap();
    let id = old.weapon_instance().unwrap_or(nails[0]);
    assert_eq!(old.held_packs(id), None);
}

/// What: the barkeeper of the Tacoma ranch sells drinks in full containers.
/// Why: all goods of this shop are liquids, and without containers it had
/// only money. How: pay for one of each drink with knives, look into what
/// was handed over, and save and load. Release 0.215.0 keeps the empty shop.
#[test]
fn a_bar_sells_full_bottles() {
    let setup = Setup::new(BARKEEP);
    let mut w = setup.start();
    let drinks: Vec<String> = (w.npc(ID).unwrap().stock.keys())
        .filter(|name| w.bottle(name).is_some())
        .cloned()
        .collect();
    assert!(drinks.len() >= 5, "{drinks:?}");
    let price: u32 = (drinks.iter())
        .map(|name| w.npc_buy_price(ID, name).unwrap())
        .sum();
    assert!(price > 0);
    let knives = carry(&mut w, "knife_combat", price as usize / 1000 + 1);
    let stock = |w: &World<'_>, name: &str| w.npc(ID).unwrap().stock.get(name).copied();
    let before: Vec<_> = drinks.iter().map(|name| stock(&w, name)).collect();
    let take: Vec<_> = drinks.iter().map(|name| (name.as_str(), 1)).collect();
    let mut all = deal(&knives, &take);
    all.forgive = true;
    let report = barter(&mut w, all).unwrap();
    assert_eq!(report.received.len(), drinks.len());
    for (id, name) in report.received.iter().zip(&drinks) {
        let bottle = w.bottle(name).unwrap();
        let inside = w.contents(*id).unwrap();
        let item = w.instance(*id).unwrap();
        assert_eq!(w.item_id(item.kind), bottle.vessel.id);
        assert_eq!(
            (w.item_id(inside.kind), inside.charges),
            (name.as_str(), bottle.charges)
        );
    }
    for (name, held) in drinks.iter().zip(before) {
        assert_eq!(stock(&w, name).unwrap_or(0) + 1, held.unwrap(), "{name}");
    }
    setup.resume(&w);

    let wave = Wave::of_release("0.215.0").unwrap();
    let old = Setup { wave, ..setup }.start();
    let goods = &old.npc(ID).unwrap().stock;
    assert!(drinks.iter().all(|name| !goods.contains_key(name)));
}

/// What: every liquid of the game that a shop can hold leaves it in a full
/// container. Why: some containers are sealed, open or soft, and each kind is
/// filled by another rule. How: give all of them to a friend, who asks for no
/// price, and take one after the other.
#[test]
fn every_liquid_of_a_shop_can_be_handed_over() {
    let setup = Setup::new("friend");
    let plain = setup.start();
    let names: Vec<&str> = (data().item_definitions())
        .map(|def| def.id.as_str())
        .filter(|id| plain.bottle(id).is_some())
        .collect();
    assert!(names.len() > 100, "{}", names.len());
    for name in names {
        let mut saved = state(&plain);
        saved["community"]["npcs"][0]["stock"] = json!({ name: 1 });
        let mut w = setup.start();
        w.restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| Ok(yard()))
            .unwrap();
        let bottle = w.bottle(name).unwrap();
        let report = barter(&mut w, deal(&[], &[(name, 1)])).expect(name);
        let inside = w.contents(report.received[0]).map(|c| c.charges);
        assert_eq!(
            (report.received.len(), inside),
            (1, Some(bottle.charges)),
            "{name}"
        );
    }
}

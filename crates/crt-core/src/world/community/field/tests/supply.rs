//! Direct starts and trade use the BN supply field, NPC class and actual
//! physical stock. Only walking between the two regions is shortened.
use super::*;
use crate::community::Approach;
const JOB: &str = "MISSION_SCIENCE_REP_1";
const TOOL: &str = "microcentrifuge";
const KEY: &str = "npctalk_var_mission_docmission_1_micro_got";

fn supply(seed: u64) -> (World<'static>, World<'static>, Building<'static>, u32) {
    let d = data();
    let (rules, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .with_supply_drop(JOB, None, &d.data, &d.maps, seed)
        .unwrap();
    assert_eq!(owner.as_deref(), Some("science_rep"));
    let mut route = Building::mission_route(&d.data, &d.maps, &rules, JOB, seed).unwrap();
    assert_eq!(
        route
            .iter()
            .take(3)
            .map(|b| b.id.as_str())
            .collect::<Vec<_>>(),
        ["field", "lab", "ice_lab"]
    );
    let b = route.remove(0);
    let mut initial = base(&rules, "science_rep");
    initial.enable_mission_events(None).unwrap();
    initial.enable_mission_rewards().unwrap();
    let mut w = initial.clone();
    assert!(!b.available(&w));
    w.interact_npc(1, NpcAction::Accept).unwrap();
    assert!(b.available(&w));
    w.enter_zone_at(
        &Building::REGION.zone_id(),
        Some(b.fresh(0).unwrap()),
        b.gate(Direction::West).unwrap(),
    )
    .unwrap();
    w.populate_residents(b.sections(0), seed).unwrap();
    let id = w.supply_drop().unwrap().scavenger;
    let scavenger = w.npc(id).unwrap();
    assert_eq!(scavenger.position, Point { x: 15, y: 7 });
    assert_eq!(scavenger.stock[TOOL], 1);
    let crates = (0..24)
        .flat_map(|y| (0..24).map(move |x| Point { x, y }))
        .filter(|&p| {
            w.map()
                .at(p)
                .unwrap()
                .furniture
                .is_some_and(|f| f.id == "f_crate_o")
        })
        .count();
    assert_eq!(crates, 5);
    let at = scavenger.position;
    assert!(w.interact_npc(id, NpcAction::Persuade).is_err());
    approach(&mut w, at);
    (w, initial, b, id)
}

fn check_handoff(w: World<'static>, initial: &World<'static>, b: &Building<'static>, id: u32) {
    let tool = w.supply_drop().unwrap().issued.unwrap();
    assert!(w.negotiation(id).is_none());
    assert!(!w.npc(id).unwrap().stock.contains_key(TOOL));
    let it = w.instance(tool).unwrap();
    assert_eq!(it.position, Some(w.player()));
    assert_eq!(w.item_id(it.kind), TOOL);
    let mut w = restore(&w, b, initial);
    let before = w.elapsed_moves();
    for action in [
        NpcAction::Persuade,
        NpcAction::Intimidate,
        NpcAction::Buy(TOOL.into()),
    ] {
        assert!(w.interact_npc(id, action).is_err());
    }
    assert_eq!(w.elapsed_moves(), before);
    assert!(matches!(
        w.apply(Action::Pickup(tool)),
        Outcome::PickedUp(_)
    ));
    w.enter_zone("valley", None).unwrap();
    let receipt = w.interact_npc(1, report()).unwrap();
    assert_eq!(receipt.received.len(), 1);
    assert_eq!(
        w.item_id(w.instance(receipt.received[0]).unwrap().kind),
        "1st_aid_deluxe"
    );
    assert!(w.instance(tool).is_none());
    let mut w = restore(&w, b, initial);
    assert_eq!(w.npc_quest(1).unwrap().id, "MISSION_SCIENCE_REP_2");
    assert!(w.interact_npc(1, report()).is_err());
}

/// A successful request records the scavenger's conversation variable
/// and leaves one transferable instrument. Both choices share that stock.
#[test]
fn supply_drop_persuasion_and_intimidation_pay_the_doctor_once() {
    let (w, initial, b, id) = supply(42);
    let terms = w.negotiation(id).unwrap();
    assert_eq!((terms.persuade, terms.intimidate), (97, 100));
    for choice in [NpcAction::Persuade, NpcAction::Intimidate] {
        let mut w = w.clone();
        let receipt = w.interact_npc(id, choice).unwrap();
        assert_eq!(receipt.received.len(), 1);
        assert_eq!(w.mission_variables().unwrap().residents[&id][KEY], "yes");
        check_handoff(w, &initial, &b, id);
    }
}

/// Unsuccessful persuasion has a persistent opinion penalty and no reward.
/// After a reload the next roll is independent of the failed one.
#[test]
fn supply_drop_refusal_preserves_stock_and_changes_the_next_chance() {
    let (mut w, initial, b, id) = supply(1);
    let before = w.negotiation(id).unwrap().persuade;
    let receipt = w.interact_npc(id, NpcAction::Persuade).unwrap();
    assert!(receipt.received.is_empty());
    let mut w = restore(&w, &b, &initial);
    assert_eq!(w.npc(id).unwrap().stock[TOOL], 1);
    assert_eq!(w.negotiation(id).unwrap().persuade, before - 10);
    let mut bad = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    bad["community"]["supply_drop"]["opinion"]["trust"] = json!(9);
    assert!(initial
        .clone()
        .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| b.fresh(0))
        .is_err());
    w.interact_npc(id, NpcAction::Intimidate).unwrap();
    assert_eq!(
        w.supply_drop().unwrap().last().unwrap().0,
        Approach::Intimidate
    );
    check_handoff(w, &initial, &b, id);
}

/// An underfunded purchase preserves stock and time. Selling real goods
/// then buying the tool debits its actual price without claiming a favor.
#[test]
fn supply_drop_purchase_uses_finite_trade_credit() {
    let (mut w, initial, b, id) = supply(42);
    let price = w.npc_buy_price(id, TOOL).unwrap();
    let before = w.elapsed_moves();
    assert!(w.interact_npc(id, NpcAction::Buy(TOOL.into())).is_err());
    assert_eq!(w.elapsed_moves(), before);
    let pos = w.npc(id).unwrap().position;
    let sale = w.place_single_by_id(pos, "katana").unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(sale)),
        Outcome::PickedUp(_)
    ));
    let sold = w.interact_npc(id, NpcAction::Sell(sale)).unwrap();
    assert!(sold.credit >= price);
    let receipt = w.interact_npc(id, NpcAction::Buy(TOOL.into())).unwrap();
    assert_eq!(receipt.credit, sold.credit - price);
    assert!(!w
        .mission_variables()
        .unwrap()
        .residents
        .get(&id)
        .is_some_and(|v| v.contains_key(KEY)));
    check_handoff(w, &initial, &b, id);
}

/// Old revisions and unrelated residents must not gain a supply field.
#[test]
fn supply_drop_preserves_the_original_issuer() {
    let d = data();
    let rules = d.data.community_catalog().unwrap();
    assert!(rules
        .with_ranch_prospectus(JOB, None, &d.data, &d.maps, 42)
        .is_err());
    assert!(rules
        .with_supply_drop(JOB, Some("evac_merchant"), &d.data, &d.maps, 42)
        .is_err());
}

//! The marks of BN `item_drop_token`, which say what was put down together.
use crate::{character::DropToken, world::bn_save::Inventory};
use serde_json::Value;
use std::collections::BTreeSet;

/// One field as BN `item_drop_token::deserialize` reads it. A mark that BN
/// never set has the number 0.
fn number(token: &Value, field: &str) -> Option<u64> {
    token[field].as_u64().filter(|&n| n > 0 || field == "turn")
}

fn token(raw: &Value) -> Option<DropToken> {
    let token = &raw["drop_token"];
    Some(DropToken {
        turn: number(token, "turn")?,
        number: number(token, "drop_number")?,
        bag: number(token, "parent_number")?,
    })
}

/// The marks of the items of one square, in their order. BN marks everything
/// that was ever put down. Here only a bag with something around it, and
/// these things, have a mark.
pub(super) fn tokens(items: &[Value], inventory: &Inventory<'_>) -> Vec<Option<DropToken>> {
    if !inventory.bags_enabled {
        return vec![None; items.len()];
    }
    let liquid = |raw: &Value| {
        let def = raw["typeid"]
            .as_str()
            .and_then(|id| inventory.data.item_definition(id));
        def.map_or(true, |def| def.liquid)
    };
    let tokens: Vec<_> = items
        .iter()
        .map(|raw| token(raw).filter(|_| !liquid(raw)))
        .collect();
    let names = |thing: bool| -> BTreeSet<_> {
        let marks = tokens.iter().flatten();
        marks
            .filter(|token| (token.number != token.bag) == thing)
            .map(|token| (token.turn, token.bag))
            .collect()
    };
    let (bags, things) = (names(false), names(true));
    let grouped = |token: &DropToken| {
        let name = (token.turn, token.bag);
        bags.contains(&name) && things.contains(&name)
    };
    tokens.into_iter().map(|it| it.filter(grouped)).collect()
}

//! Helpers for editing auto-pickup rules, item letters and favourites.
use crt_core::{PickupRule, World};

/// Build a rule line prefix: `[+]` include, `[-]` exclude, `[ ]` disabled.
pub(crate) fn rule_badge(rule: &PickupRule) -> &'static str {
    if !rule.enabled {
        "[ ]"
    } else if rule.exclude {
        "[-]"
    } else {
        "[+]"
    }
}

/// Toggle the enabled state of the rule at `index` if present.
#[allow(dead_code)]
pub(crate) fn toggle_rule(world: &mut World<'_>, index: usize) -> anyhow::Result<()> {
    world.toggle_pickup_rule(index)
}

/// Toggle the favourite mark on physical item `id`.
#[allow(dead_code)]
pub(crate) fn toggle_favorite(world: &mut World<'_>, id: u64) -> anyhow::Result<()> {
    let next = !world.item_favorite(id);
    world.set_item_favorite(id, next)
}

//! What an item without a container slot holds: a sheath, a bag or a tool.
use crt_core::World;

use super::Language;

/// The number of items directly inside something.
pub(super) fn count_text(language: Language, count: usize) -> String {
    let plural = if count == 1 { "item" } else { "items" };
    language
        .text(&format!("내용물 {count}개"), &format!("{count} {plural}"))
        .to_owned()
}

/// The line of the item list for such an item. A tool names the charge of the
/// cell inside it.
pub(super) fn label(language: Language, world: &World, id: u64) -> Option<String> {
    let kind = world.instance(id)?.kind;
    let tool = world
        .item_definition(kind)
        .is_some_and(|def| matches!(def.kind.as_str(), "TOOL" | "TOOL_ARMOR"));
    let inside: Vec<_> = world.nested(id).filter(|n| n.depth == 1).collect();
    let cell = inside.iter().find_map(|n| world.battery(n.id));
    match cell.filter(|_| tool) {
        Some(cell) => Some(format!(
            "{} {}/{}",
            language.text("배터리", "Cell"),
            cell.charges,
            cell.capacity
        )),
        None => (!inside.is_empty()).then(|| count_text(language, inside.len())),
    }
}

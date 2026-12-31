//! BN's random names for a world, Name::get( nameIsWorldName ).

use std::sync::OnceLock;

use serde::Deserialize;

#[derive(Deserialize)]
struct Row {
    usage: String,
    name: String,
}

fn worlds(source: &str) -> Vec<String> {
    let rows: Vec<Row> = serde_json::from_str(source).expect("BN name records");
    let worlds = rows.into_iter().filter(|row| row.usage == "world");
    worlds.map(|row| row.name).collect()
}

/// A name for a world by a roll of the caller. Korean has its own list.
pub fn random_world_name(korean: bool, roll: u64) -> &'static str {
    static KOREAN: OnceLock<Vec<String>> = OnceLock::new();
    static ENGLISH: OnceLock<Vec<String>> = OnceLock::new();
    let names = if korean {
        KOREAN.get_or_init(|| {
            worlds(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../data/names/ko.json"
            )))
        })
    } else {
        ENGLISH.get_or_init(|| {
            worlds(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../data/names/en.json"
            )))
        })
    };
    &names[(roll % names.len() as u64) as usize]
}

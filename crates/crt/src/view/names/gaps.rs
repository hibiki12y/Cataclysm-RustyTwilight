//! Names of the game data that stay English on a Korean screen.
//!
//! Bright Nights keeps its translations outside of the repository. With
//! `CRT_KO_MO`, the path of its Korean MO file, the test compares every name
//! with it. `crates/scripts/korean_names.py` runs it and fills the table.
use std::collections::{BTreeMap, BTreeSet};

use crt_core::{Described, Named};

use super::korean;
use crate::{
    client::tests::{checkout, shelter},
    translate::{Text, Tongue},
    view::{achievements, effects, Language},
};

/// The group of the table, the English text, and what a player reads.
type Row<'a> = (
    &'static str,
    String,
    Option<String>,
    Box<dyn Fn(Language) -> String + 'a>,
);

/// Every name that a lookup of [`Language`] can show, from the stock data.
fn rows() -> Vec<Row<'static>> {
    let data = &checkout().0;
    let mut all: Vec<Row> = Vec::new();
    for def in data.item_definitions() {
        let context = def.name_context.clone();
        let show = move |lang: Language| lang.item_name(def).to_owned();
        all.push(("item", def.name.clone(), context, Box::new(show)));
    }
    for def in data.monster_definitions() {
        let context = def.name_context.clone();
        let show = move |lang: Language| lang.monster_name(def).to_owned();
        all.push(("monster", def.name.clone(), context, Box::new(show)));
    }
    for tile in data.terrains().chain(data.furnishings()) {
        let show = move |lang: Language| lang.terrain_or_furniture_name(tile).to_owned();
        all.push(("tile", tile.name.clone(), None, Box::new(show)));
    }
    for trap in data.traps() {
        let show = move |lang: Language| lang.trap_name(trap).to_owned();
        all.push(("trap", trap.name.clone(), None, Box::new(show)));
    }
    for (group, kind) in [
        ("quality", Named::Quality),
        ("material", Named::Material),
        ("skill", Named::Skill),
        ("location", Named::StartLocation),
        ("overmap", Named::OvermapTerrain),
        ("construction", Named::Construction),
        ("npc_class", Named::NpcClass),
        ("faction", Named::Faction),
        ("ammunition_type", Named::Ammunition),
        ("weapon_category", Named::WeaponCategory),
        ("profession", Named::Profession),
        ("scenario", Named::Scenario),
    ] {
        for id in data.display_name_ids(kind) {
            if let Some((text, context)) = data.display_name_entry(kind, id) {
                let show = move |lang: Language| lang.named(data, kind, id).to_owned();
                let context = context.map(str::to_owned);
                all.push((group, text.to_owned(), context, Box::new(show)));
            }
        }
    }
    for (group, kind) in [
        ("tile_description", Described::Terrain),
        ("tile_description", Described::Furniture),
        ("monster_description", Described::Monster),
        ("item_description", Described::Item),
    ] {
        for id in data.description_ids(kind) {
            if let Some((text, context)) = data.description_entry(kind, id) {
                let show = move |lang: Language| lang.catalog_description(data, kind, id).unwrap();
                let context = context.map(str::to_owned);
                all.push((group, text.to_owned(), context, Box::new(show)));
            }
        }
    }
    for it in data.mutations() {
        let show = move |lang: Language| lang.mutation_name(data, &it.id).to_owned();
        let context = it.name_context.clone();
        all.push(("trait", it.name.clone(), context, Box::new(show)));
        let show = move |lang: Language| lang.mutation_desc(data, &it.id).unwrap_or_default();
        let context = it.description_context.clone();
        all.push(("trait", it.description.clone(), context, Box::new(show)));
    }
    for it in data.mutation_categories() {
        let show = move |lang: Language| lang.mutation_category_name(data, &it.id).to_owned();
        let context = it.name_context.clone();
        all.push((
            "mutation_category",
            it.name.clone(),
            context,
            Box::new(show),
        ));
    }
    for it in data.bionics() {
        let show = move |lang: Language| lang.bionic_name(data, &it.id).to_owned();
        let context = it.name_context.clone();
        all.push(("bionic", it.name.clone(), context, Box::new(show)));
        let show = move |lang: Language| lang.bionic_desc(data, &it.id).unwrap_or_default();
        let context = it.description_context.clone();
        all.push(("bionic", it.description.clone(), context, Box::new(show)));
    }
    for it in data.spells() {
        let (text, context) = it.display_name();
        let show = move |lang: Language| lang.spell_name(data, &it.id).to_owned();
        let context = context.map(str::to_owned);
        all.push(("spell", text.to_owned(), context, Box::new(show)));
        if let Some((text, context)) = it.description() {
            let show = move |lang: Language| lang.spell_desc(data, &it.id).unwrap_or_default();
            let context = context.map(str::to_owned);
            all.push(("spell", text.to_owned(), context, Box::new(show)));
        }
    }
    for it in data.martial_styles() {
        let show = move |lang: Language| lang.style_name(data, &it.id).to_owned();
        let context = it.name_context.clone();
        all.push(("style", it.name.clone(), context, Box::new(show)));
    }
    for id in data.martial_buff_ids() {
        if let Some((text, context)) = data.martial_buff_name(id) {
            let show = move |lang: Language| lang.buff_name(data, id).to_owned();
            let context = context.map(str::to_owned);
            all.push(("buff", text.to_owned(), context, Box::new(show)));
        }
    }
    for it in data.techniques() {
        let show = move |lang: Language| lang.technique_name(data, &it.id).to_owned();
        let context = it.name_context.clone();
        all.push(("technique", it.name.clone(), context, Box::new(show)));
    }
    let world = &Box::leak(Box::new(shelter())).mission.world;
    let fleet = data.vehicle_catalog().unwrap();
    for id in fleet.parts().keys() {
        if let Some((text, context)) = world.vehicle_part_name(id) {
            let show = move |lang: Language| lang.vehicle_part_name(world, id).to_owned();
            let context = context.map(str::to_owned);
            all.push(("vehicle_part", text.to_owned(), context, Box::new(show)));
        }
    }
    for id in fleet.prototypes().keys() {
        if let Some(text) = world.vehicle_prototype_name(id) {
            let show = move |lang: Language| lang.vehicle_prototype_name(world, id).to_owned();
            all.push(("vehicle", text.to_owned(), None, Box::new(show)));
        }
    }
    for kind in data.loot_catalog().unwrap().types() {
        let show = move |lang: Language| lang.zone_kind(kind).to_owned();
        all.push(("zone", kind.name.clone(), None, Box::new(show)));
        let show = move |lang: Language| lang.zone_purpose(kind);
        all.push(("zone", kind.description.clone(), None, Box::new(show)));
    }
    let recipes = data.recipe_catalog().unwrap();
    for tab in &recipes.categories {
        for id in tab.subcategories.iter().chain([&tab.id]) {
            let show = move |lang: Language| lang.recipe_tab(&tab.id, id).to_owned();
            all.push(("recipe_category", show(Language::En), None, Box::new(show)));
        }
    }
    let mut long = |group, text: &'static str| {
        let show = move |lang: Language| lang.creation_description(group, text, None, false);
        all.push((group, text.to_owned(), None, Box::new(show)));
    };
    for fault in recipes.faults() {
        for method in fault.methods.values() {
            long("fault", &method.description);
            long("fault", &method.success);
        }
    }
    for faction in data.community_catalog().unwrap().factions().values() {
        long("faction", &faction.description);
    }
    for text in data.community_catalog().unwrap().speech_texts() {
        for woman in [false, true] {
            let show = move |lang: Language| lang.spoken(text, woman);
            all.push(("dialogue", text.to_owned(), None, Box::new(show)));
        }
    }
    let mut short = |group, text: &'static str| {
        let show = move |lang: Language| lang.data_text(group, text);
        all.push((group, text.to_owned(), None, Box::new(show)));
    };
    for fault in recipes.faults() {
        short("fault", &fault.name);
        for method in fault.methods.values() {
            short("fault", &method.name);
        }
    }
    for goal in data.achievements_catalog().unwrap().iter() {
        short("achievement", &goal.name);
        if let Some(text) = &goal.description {
            short("achievement", text);
        }
    }
    let scores = data.scores_catalog().unwrap();
    for id in scores.statistics() {
        for text in [true, false].map(|one| scores.statistic_name(id, one).unwrap()) {
            let show = move |lang: Language| achievements::statistic_name(lang, id, text);
            all.push(("statistic", text.to_owned(), None, Box::new(show)));
        }
    }
    for text in data.effect_names() {
        let show = move |lang: Language| effects::data_name(lang, text);
        let context = effects::context(text).map(str::to_owned);
        all.push(("effect", text.to_owned(), context, Box::new(show)));
    }
    all.retain(|(_, text, ..)| !text.is_empty());
    all
}

/// A name that Bright Nights translates must not be English in a browser
/// without language files. The names go through the lookups of the screens, so
/// a lookup that forgets the table fails too. `CRT_KO_GAPS` names a file for
/// the missing rows: group, context, English and Korean.
#[test]
fn no_name_with_a_korean_translation_stays_english() {
    let Some(path) = std::env::var_os("CRT_KO_MO") else {
        return;
    };
    let official = Tongue::from_mo("ko_KR", &std::fs::read(path).unwrap());
    let bundled = Tongue::bundled_korean();
    let mut missing = BTreeSet::new();
    let mut counts = BTreeMap::<_, [BTreeSet<String>; 4]>::new();
    for (group, text, context, show) in rows() {
        let english = show(Language::En);
        let (ours, theirs) = (show(bundled), show(official));
        let find = |context| {
            official.find(
                &Text {
                    context,
                    one: &text,
                },
                None,
            )
        };
        let known = find(context.as_deref());
        let place = match () {
            () if ours != english => 0,
            () if theirs != english => 1,
            () if known.is_some() => 2,
            () => 3,
        };
        counts.entry(group).or_default()[place].insert(text.clone());
        if place == 1 {
            // The whole text with its colours, where the screen shows this one.
            let korean = known.unwrap_or(&theirs).trim_end();
            let context = context.as_deref().unwrap_or("");
            missing.insert([group, context, &text, korean].map(|field| {
                assert!(!field.contains('\t') && !field.contains("\\n"), "{field}");
                field.replace('\r', "").replace('\n', "\\n")
            }));
        }
    }
    for (group, [.., without]) in &counts {
        for text in without {
            println!("no translation of {group}: {text:?}");
        }
    }
    println!("group: Korean, missing, same as English, without a translation");
    for (group, sets) in &counts {
        println!("{group}: {:?}", sets.each_ref().map(BTreeSet::len));
    }
    if let Some(path) = std::env::var_os("CRT_KO_GAPS") {
        let lines: Vec<_> = missing.iter().map(|row| row.join("\t") + "\n").collect();
        std::fs::write(path, lines.concat()).unwrap();
    }
    assert!(missing.is_empty(), "{} names: {missing:#?}", missing.len());
}

/// Without the MO file the table itself is checked. A row whose Korean is the
/// English text translates nothing, and would hide a name that is missing.
#[test]
fn the_korean_table_translates_every_row() {
    let same: Vec<_> = korean::rows()
        .filter(|line| {
            let mut fields = line.split('\t').skip(1);
            fields.next() == fields.next()
        })
        .collect();
    assert!(same.is_empty(), "{same:#?}");
}

//! The columns of BN's Sort Armor window (`src/armor_layers.cpp`).
use crt_core::{BodySite, FigureKind, World};

use crate::view::{
    look::sheet::SheetLine,
    panels::ListPanel,
    sheet_notes::{site_name, sites, Site},
    Language,
};

const GREEN: u8 = 2;
const GRAY: u8 = 7;
const LIGHT_BLUE: u8 = 12;
const WHITE: u8 = 15;

/// `clothing_layer`, by the first flag that an item has.
const LAYERS: [(&str, &str, &str); 6] = [
    (
        "PERSONAL",
        "당신의 개인 오라다.",
        "This is in your personal aura.",
    ),
    (
        "SKINTIGHT",
        "피부에 밀착된다.",
        "This is worn next to the skin.",
    ),
    (
        "WAIST",
        "허리에 매고 있다.",
        "This is worn on or around your waist.",
    ),
    (
        "OUTER",
        "다른 옷 위에 입는다.",
        "This is worn over your other clothes.",
    ),
    ("BELTED", "몸에 메고 있다.", "This is strapped onto you."),
    ("AURA", "주변의 오라다.", "This is an aura around you."),
];

/// `clothing_flags_description`, in BN's order.
const TRAITS: [(&str, &str, &str); 11] = [
    ("HOOD", "후드가 달려있습니다.", "It has a hood."),
    ("POCKETS", "주머니가 달려있습니다.", "It has pockets."),
    ("WATERPROOF", "방수 기능이 있습니다.", "It is waterproof."),
    (
        "WATER_FRIENDLY",
        "물에 젖어도 괜찮습니다.",
        "It is water friendly.",
    ),
    ("FANCY", "멋져보입니다.", "It looks fancy."),
    (
        "SUPER_FANCY",
        "굉장히 멋져보입니다.",
        "It looks really fancy.",
    ),
    (
        "FLOTATION",
        "착용 중에 익사하지 않습니다.",
        "You will not drown today.",
    ),
    ("OVERSIZE", "부피가 아주 큽니다.", "It is very bulky."),
    (
        "SWIM_GOGGLES",
        "수중 시야 확보에 도움이 됩니다.",
        "It helps you to see clearly underwater.",
    ),
    (
        "SEMITANGIBLE",
        "다른 것들과 같은 곳에 착용될 수 있습니다.",
        "It can occupy the same space as other things.",
    ),
    (
        "COMPACT",
        "다른 물품과 함께 착용해도 거추장스럽지 않습니다.",
        "It won't encumber you when worn with other things.",
    ),
];

fn pair(text: impl Into<String>, right: impl Into<String>) -> SheetLine {
    let mut line = SheetLine::new(text, GRAY);
    line.right = Some((right.into(), GRAY));
    line
}

/// The name with its storage, then the middle column.
fn garment(
    world: &World,
    item: u64,
    label: &str,
    site: Option<BodySite>,
    lang: Language,
) -> Vec<SheetLine> {
    let tr = |ko, en| lang.text(ko, en);
    let Some(kind) = world.instance(item).map(|it| it.kind) else {
        return Vec::new();
    };
    let figures = world.figures(item);
    let value = |kind| {
        figures
            .iter()
            .find(|figure| figure.kind == kind)
            .map_or(0., |figure| figure.value)
    };
    let whole = |kind| value(kind).trunc().to_string();
    let burden = match site {
        Some(site) => world.site_cover(item, site).unwrap_or(0).to_string(),
        None => whole(FigureKind::Encumbrance),
    };
    let storage = format!("{:.2}", value(FigureKind::Storage));
    let mut item_name = lang.item_name_of(world, kind).to_owned();
    if let Some(side) = super::super::names::worn_side(world, item, lang) {
        item_name.push_str(side);
    }
    let mut lines = vec![
        pair(label, storage.clone()),
        SheetLine::new(item_name, WHITE),
        SheetLine::new(format!("  [{}]", tr("성능", "Properties")), GREEN),
        pair(
            tr("    범위:", "    Coverage:"),
            whole(FigureKind::Coverage),
        ),
        pair(tr("    방해도:", "    Encumbrance:"), burden),
        pair(tr("    보온:", "    Warmth:"), whole(FigureKind::Warmth)),
        pair(tr("    수납 (L):", "    Storage (L):"), storage),
        SheetLine::new(format!("  [{}]", tr("방어", "Protection")), GREEN),
    ];
    for (ko, en, kind) in [
        ("    타격:", "    Bash:", FigureKind::GuardBash),
        ("    절단:", "    Cut:", FigureKind::GuardCut),
        ("    총탄:", "    Ballistic:", FigureKind::GuardBullet),
        ("    산성:", "    Acid:", FigureKind::GuardAcid),
        ("    화염:", "    Fire:", FigureKind::GuardFire),
        (
            "    환경:",
            "    Environmental:",
            FigureKind::GuardEnvironment,
        ),
    ] {
        lines.push(pair(tr(ko, en), whole(kind)));
    }
    lines.push(SheetLine::new("", GRAY));
    let has = |flag: &str| {
        world
            .item_definition(kind)
            .is_some_and(|def| def.flags.contains(flag))
    };
    let mut note = |ko, en| lines.push(SheetLine::new(tr(ko, en), LIGHT_BLUE));
    if let Some((_, ko, en)) = LAYERS.into_iter().find(|(flag, ..)| has(flag)) {
        note(ko, en);
    }
    if has("FIT") || world.garment_adjustments(item).is_some_and(|a| a.fitted) {
        note("몸에 잘 맞습니다.", "It fits you well.");
    } else if has("VARSIZE") {
        note("치수를 고칠 수 있습니다.", "It could be refitted.");
    }
    for (_, ko, en) in TRAITS.into_iter().filter(|(flag, ..)| has(flag)) {
        note(ko, en);
    }
    lines
}

/// The garments on each body part, with both halves of a pair in one entry
/// when they carry the same.
fn by_part(world: &World, lang: Language) -> Vec<SheetLine> {
    use BodySite::*;
    let order = world.armor_order();
    let worn = |site| {
        order
            .iter()
            .filter_map(|&item| Some((item, world.site_cover(item, site)?)))
            .collect::<Vec<_>>()
    };
    let one = |site, pair| Site {
        site,
        pair,
        burden: 0,
        layers: 0,
        warmth: None,
    };
    let mut parts: Vec<_> = [Torso, Head, Eyes, Mouth]
        .map(|site| (one(site, false), worn(site)))
        .into();
    for (left, right) in [(ArmL, ArmR), (HandL, HandR), (LegL, LegR), (FootL, FootR)] {
        let (a, b) = (worn(left), worn(right));
        if a == b {
            parts.push((one(left, true), a));
        } else {
            parts.extend([(one(left, false), a), (one(right, false), b)]);
        }
    }
    let mut lines = Vec::new();
    for (site, items) in parts {
        lines.push(SheetLine::new(format!("{}:", site_name(lang, site)), WHITE));
        for (item, burden) in items {
            if let Some(it) = world.instance(item) {
                let name = lang.item_name_of(world, it.kind);
                lines.push(pair(format!("  {name}"), burden.to_string()));
            }
        }
    }
    lines
}

/// `encumb_color`.
fn burden_colour(burden: u32) -> u8 {
    match burden {
        0..=9 => GRAY,
        10..=39 => 11,
        40..=69 => 9,
        _ => 1,
    }
}

/// `warmth::bodytemp_color` over the printed scale.
fn warmth_colour(n: i16) -> u8 {
    match n {
        91.. => 1,
        61..=90 => 9,
        31..=60 => 11,
        -29..=30 => GREEN,
        -59..=-30 => LIGHT_BLUE,
        -89..=-60 => 6,
        _ => 4,
    }
}

/// Fill the list of the player's own clothes. A companion's list keeps its
/// short form, because their garments have no such figures.
pub(super) fn fill(
    list: &mut ListPanel,
    world: &World,
    site: Option<BodySite>,
    selected: Option<u64>,
    lang: Language,
) {
    for row in &mut list.rows {
        // BN has no word for the layer here. The middle column describes it.
        let layer = world
            .armor_instance_profile(row.id)
            .map(|profile| super::layer_name(lang, profile.layer));
        let words = row.cells.iter().map(String::as_str);
        let label = words
            .filter(|&word| Some(word) != layer)
            .collect::<Vec<_>>()
            .join(" ");
        row.lines = garment(world, row.id, &label, site, lang);
    }
    list.side = by_part(world, lang);
    let covers =
        |part: BodySite| selected.is_some_and(|item| world.site_cover(item, part).is_some());
    list.foot = vec![SheetLine::new(
        lang.text("방해도와 보온력", "Encumbrance and Warmth"),
        WHITE,
    )];
    for row in sites(world) {
        let mut line = SheetLine::new(
            site_name(lang, row),
            if covers(row.site) { GREEN } else { GRAY },
        );
        line.mid = Some((
            format!("{}+{}", row.burden.saturating_sub(row.layers), row.layers),
            burden_colour(row.burden),
        ));
        line.right = row.warmth.map(|n| (format!("({n:>3})"), warmth_colour(n)));
        list.foot.push(line);
    }
}

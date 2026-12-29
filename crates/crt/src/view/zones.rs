//! What the zone manager shows: the zones of the player, the kinds that a new
//! zone can have, and the choices for a typed option. The game rules are in
//! `controls/zones.rs`.
use crt_core::{
    overmap::LevelCoord,
    work::{Target, Worker},
    BlueprintLayout, Direction, LootCatalog, LootZone, Point, ZoneOptions, ZoneSquare, ZoneType,
};

use super::{
    marks::{Mark, Shape, Tone},
    panels::{ListPanel, PanelRow},
    valley::arrow,
    Language,
};
use crate::controls::{panels::Edit, PanelMenu, Session};
mod manager;

pub(crate) const ID: &str = "zones";
/// The action of the list that sorts loot.
pub(crate) const SORT: char = 'g';
/// A larger zone shows only its outline. The map stays readable and the data
/// for a client stays small.
const FILLED: usize = 1024;

/// Text fields whose answer is one of [`choices`].
pub(crate) const KIND: &str = "kind";
pub(crate) const SEED: &str = "seed";
pub(crate) const PLAN: &str = "plan";
pub(crate) const CATEGORY: &str = "category";

/// Something that the player can choose by typing a part of its name.
pub(crate) struct Choice {
    /// A stored id. Only this goes into the history of the game.
    pub id: String,
    ko: String,
    en: String,
    /// Already chosen in a zone for several categories.
    set: bool,
}

pub(crate) fn data<'g>(game: &'g Session) -> Option<&'g LootCatalog> {
    game.mission.world.map().catalog().loot_catalog().ok()
}

impl Language {
    /// Installed translations take priority over the shared Korean loot names.
    pub(super) fn inventory_category_label<'a>(self, id: &str, source: &'a str) -> &'a str {
        if let Some(name) = self.lookup_inline(source, None, None) {
            return name;
        }
        if self.korean() {
            return korean_inventory_category(id, source).map_or(source, |[name, _]| name);
        }
        source
    }

    pub(crate) fn zone_kind(self, kind: &ZoneType) -> &str {
        if let Some(found) = self.lookup_inline(&kind.name, None, None) {
            return found;
        }
        let table = self.creation_fallback("zone", &kind.name, false);
        self.text(korean(&kind.id).unwrap_or(table), &kind.name)
    }

    /// What the zone is for, or a short line where that has no Korean.
    pub(super) fn zone_purpose(self, kind: &ZoneType) -> String {
        let table = self.creation_fallback("zone", &kind.description, false);
        let known = table != kind.description;
        let ko = if known {
            table
        } else {
            "이 영역 종류를 선택합니다."
        };
        self.translate_inline_owned(&kind.description, None, None, Some(ko))
    }

    /// The name that the player gave, or else what the zone is for.
    pub(crate) fn zone_title(self, game: &Session, zone: &LootZone) -> String {
        if !zone.name().is_empty() {
            return zone.name().to_owned();
        }
        let data = game.mission.world.map().catalog();
        let own = match zone.options() {
            ZoneOptions::Filter(text) => text.clone(),
            ZoneOptions::Plot { seed, .. } => self.item_name_by_id(data, seed).to_owned(),
            ZoneOptions::Blueprint { group, .. } => {
                let raw = plan_name(game, group);
                self.lookup_inline(&raw, None, None)
                    .map_or(raw, str::to_owned)
            }
            _ => String::new(),
        };
        if own.is_empty() {
            self.kind_name(game, zone.kind())
        } else {
            own
        }
    }

    fn kind_name(self, game: &Session, id: &str) -> String {
        let kind = data(game).and_then(|data| data.zone_type(id));
        kind.map_or(id, |kind| self.zone_kind(kind)).to_owned()
    }

    fn zone_options(self, game: &Session, zone: &LootZone) -> Option<String> {
        let tr = |ko, en| self.text(ko, en);
        let known = |name: &str| {
            let none = tr("정하지 않음", "not set");
            if name.is_empty() { none } else { name }.to_owned()
        };
        Some(match zone.options() {
            ZoneOptions::None => return None,
            ZoneOptions::Filter(text) if text.is_empty() => {
                tr("모든 물품", "every item").to_owned()
            }
            ZoneOptions::Filter(text) => format!("{}: {text}", tr("거르개", "filter")),
            ZoneOptions::Plot { seed, .. } => {
                let label = if seed.is_empty() {
                    tr("정하지 않음", "not set")
                } else {
                    self.item_name_by_id(game.mission.world.map().catalog(), seed)
                };
                format!("{}: {label}", tr("씨앗", "seed"))
            }
            ZoneOptions::Blueprint { group, layout, .. } => {
                let raw = plan_name(game, group);
                let plan = self
                    .lookup_inline(&raw, None, None)
                    .map_or(raw, str::to_owned);
                format!(
                    "{}: {} · {}",
                    tr("시공", "build"),
                    known(&plan),
                    self.layout(*layout)
                )
            }
            ZoneOptions::Categories(kinds) => {
                let names: Vec<_> = kinds.iter().map(|id| self.kind_name(game, id)).collect();
                format!("{}: {}", tr("종류", "kinds"), known(&names.join(", ")))
            }
        })
    }

    pub(crate) fn layout(self, layout: BlueprintLayout) -> &'static str {
        match layout {
            BlueprintLayout::RectangleFill => self.text("네모 전체", "filled rectangle"),
            BlueprintLayout::RectangleBorder => self.text("네모 테두리", "rectangle border"),
            BlueprintLayout::CircleFill => self.text("원 전체", "filled circle"),
            BlueprintLayout::CircleBorder => self.text("원 테두리", "circle border"),
        }
    }

    /// The way and the distance to the middle of the zone.
    fn zone_place(self, from: Option<&ZoneSquare>, zone: &LootZone) -> String {
        let tr = |ko: &str, en: &str| self.text(ko, en).to_owned();
        let [low, high] = zone.corners();
        // Each floor of a building is a map of its own.
        let Some(from) = from.filter(|from| {
            let here = from.map.as_deref();
            let other_floor = !(low[2]..=high[2]).contains(&from.at[2]);
            let both = here.zip(zone.map());
            here == zone.map()
                || other_floor && both.is_some_and(|(a, b)| LevelCoord::same_column(a, b))
        }) else {
            return tr("다른 지역", "other area");
        };
        if from.at[2] < low[2] {
            return tr("위층", "above");
        }
        if from.at[2] > high[2] {
            return tr("아래층", "below");
        }
        let [x, y] = [0, 1].map(|i| {
            let middle = (i64::from(low[i]) + i64::from(high[i])).div_euclid(2);
            middle - i64::from(from.at[i])
        });
        match way(x, y) {
            Some(way) => format!("{} {}", arrow(way), x.abs().max(y.abs())),
            None => tr("여기", "here"),
        }
    }
}

/// One of eight ways. A side that is less than half of the other is left out.
fn way(x: i64, y: i64) -> Option<Direction> {
    use Direction::*;
    let side = |n: i64, other: i64| {
        if 2 * n.abs() < other.abs() {
            0
        } else {
            n.signum()
        }
    };
    Some(match (side(x, y), side(y, x)) {
        (0, 0) => return None,
        (0, -1) => North,
        (1, -1) => NorthEast,
        (1, 0) => East,
        (1, 1) => SouthEast,
        (0, 1) => South,
        (-1, 1) => SouthWest,
        (-1, 0) => West,
        _ => NorthWest,
    })
}

fn plan_name(game: &Session, group: &str) -> String {
    let plan = data(game).and_then(|data| data.blueprint(group));
    plan.map_or(group, |plan| &plan.name).to_owned()
}

/// The kinds of a new zone in BN's order: by their name in the data.
pub(crate) fn kinds(data: &LootCatalog) -> Vec<&ZoneType> {
    let mut kinds: Vec<_> = data.types().collect();
    kinds.sort_by_key(|kind| (&kind.name, &kind.id));
    kinds
}

/// Everything that the text field can name, in the order of the list.
pub(crate) fn choices(game: &Session, zone: &LootZone, field: &str) -> Vec<Choice> {
    let Some(data) = data(game) else {
        return Vec::new();
    };
    let kind = |kind: &ZoneType, set| Choice {
        id: kind.id.clone(),
        ko: Language::Ko.zone_kind(kind).to_owned(),
        en: kind.name.clone(),
        set,
    };
    match field {
        KIND => kinds(data).into_iter().map(|k| kind(k, false)).collect(),
        SEED => {
            let catalog = game.mission.world.map().catalog();
            let seeds = game.mission.world.plot_seeds().into_iter();
            let seed = |id: &str| Choice {
                id: id.to_owned(),
                ko: Language::Ko.item_name_by_id(catalog, id).to_owned(),
                en: Language::En.item_name_by_id(catalog, id).to_owned(),
                set: false,
            };
            seeds.map(seed).collect()
        }
        PLAN => {
            let mut plans: Vec<_> = data.blueprints().collect();
            plans.sort_by_key(|plan| (&plan.name, &plan.group));
            let plan = |plan: &crt_core::Blueprint| Choice {
                id: plan.group.clone(),
                ko: plan.name.clone(),
                en: plan.name.clone(),
                set: false,
            };
            plans.into_iter().map(plan).collect()
        }
        CATEGORY => {
            let ZoneOptions::Categories(set) = zone.options() else {
                return Vec::new();
            };
            let mut all = Vec::new();
            for group in data.groups() {
                all.push(Choice {
                    id: group.id.clone(),
                    ko: korean(&group.id).unwrap_or(&group.name).to_owned(),
                    en: group.name.clone(),
                    set: group.members.iter().all(|id| set.contains(id)),
                });
                let members = group.members.iter().filter_map(|id| data.zone_type(id));
                all.extend(members.map(|member| kind(member, set.contains(&member.id))));
            }
            all
        }
        _ => Vec::new(),
    }
}

/// The choices that a text names, best first: its id, its whole name in one
/// of both languages, and then every name with the text in it. The language
/// of the screen must not decide, because the game does not know it.
pub(crate) fn matching(choices: Vec<Choice>, text: &str) -> Vec<Choice> {
    let text = text.trim().to_lowercase();
    let rank = |choice: &Choice| {
        let names = [&choice.id, &choice.ko, &choice.en].map(|name| name.to_lowercase());
        if names[0] == text {
            Some(0)
        } else if names[1..].contains(&text) {
            Some(1)
        } else {
            names.iter().any(|name| name.contains(&text)).then_some(2)
        }
    };
    let mut found: Vec<_> = choices
        .into_iter()
        .filter_map(|choice| Some((rank(&choice)?, choice)))
        .collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, choice)| choice).collect()
}

/// The zone whose squares are shown: the chosen one, or the first.
fn shown<'g>(game: &'g Session, menu: &PanelMenu) -> Option<&'g LootZone> {
    let world = &game.mission.world;
    match menu.row {
        // The row of a new zone has no squares yet.
        Some(row) => world
            .loot_zone(row)
            .filter(|zone| menu.shows_zone(game, zone)),
        None => world.loot_zones().find(|zone| menu.shows_zone(game, zone)),
    }
}

fn marks(game: &Session, zone: &LootZone) -> Vec<Mark> {
    let world = &game.mission.world;
    let mut squares = world.loot_zone_squares(zone);
    if squares.len() > FILLED {
        let [low, high] = world.loot_zone_area(zone).expect("squares on this map");
        squares.retain(|at| at.x == low.x || at.x == high.x || at.y == low.y || at.y == high.y);
    }
    let tone = if zone.enabled() {
        Tone::Good
    } else {
        Tone::Muted
    };
    let mark = |at: Point| Mark {
        at,
        shape: Shape::Fill,
        tone,
        glyph: None,
    };
    squares.into_iter().map(mark).collect()
}

/// While a choice is typed: the zone and what the text finds.
fn candidates(game: &Session, zone: &LootZone, edit: &Edit, list: &mut ListPanel, ko: bool) {
    let language = if ko { Language::Ko } else { Language::En };
    let found = matching(choices(game, zone, &edit.field), &edit.text);
    if let (Some(row), Some(first)) = (list.rows.first_mut(), found.first()) {
        row.detail = format!("Enter: {}", language.text(&first.ko, &first.en));
    }
    let rows = found.iter().enumerate().map(|(index, choice)| {
        let sign = if choice.set { "✓" } else { "" };
        let name = language.text(&choice.ko, &choice.en);
        // These rows only show what can be typed. They cannot be chosen.
        let mut row = PanelRow::new(index as u64 + 1, [sign, name, &*choice.id]);
        row.enabled = false;
        row
    });
    list.rows.extend(rows);
}

pub(crate) fn content(game: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let mut list = ListPanel::new(ID, tr("영역 관리자", "Zone manager"));
    let Some(data) = data(game) else {
        return list;
    };
    let world = &game.mission.world;
    let from = world.zone_square(world.player());
    let scenario = game.mission.scenario_world();
    let row = |zone: &LootZone| {
        let state = if zone.enabled() {
            tr("켬", "on")
        } else {
            tr("끔", "off")
        };
        let title = language.zone_title(game, zone);
        let kind = language.kind_name(game, zone.kind());
        let place = language.zone_place(from.as_ref(), zone);
        let mut row = PanelRow::new(zone.id(), [state.to_owned(), title, kind, place]);
        let [low, high] = zone.corners();
        let [width, height] = [0, 1].map(|i| i64::from(high[i]) - i64::from(low[i]) + 1);
        row.detail = format!("{width}×{height}{}", tr("칸", " squares"));
        if let Some(options) = language.zone_options(game, zone) {
            row.detail.push_str(&format!(" · {options}"));
        }
        row.terms = vec![zone.kind().to_owned()];
        if scenario && !zone.enabled() {
            row.tone = Some(Tone::Muted);
        }
        row
    };
    let own = || {
        world
            .loot_zones()
            .filter(|zone| menu.shows_zone(game, zone))
    };
    let chosen = shown(game, menu);
    if scenario {
        if let Some(id) = menu.editing_zone() {
            if let Some(zone) = own().find(|zone| zone.id() == id) {
                return manager::editor(game, menu, zone, language);
            }
        }
        manager::overlays(game, menu, chosen, &mut list);
    } else {
        list.marks = chosen.map_or(Vec::new(), |zone| marks(game, zone));
    }
    let edit = menu
        .edit
        .as_ref()
        .filter(|edit| [KIND, SEED, PLAN, CATEGORY].contains(&edit.field.as_str()));
    let edited = own().find(|zone| Some(zone.id()) == menu.row);
    if let (Some(edit), Some(zone)) = (edit, edited) {
        list.rows.push(row(zone));
        candidates(game, zone, edit, &mut list, language.korean());
        return list;
    }
    list.rows = own().map(row).collect();
    // An older checkpoint can already have a new zone's first corner
    // selected without an Add page in its saved menu.
    let drawing = menu.cursor.is_some() && menu.row.is_some_and(|id| world.loot_zone(id).is_none());
    if scenario && !menu.picking_zone_type() && !drawing {
        manager::actions(game, menu, chosen, &mut list, language);
        return list;
    }
    list.rows.extend(kinds(data).into_iter().map(|kind| {
        let name = language.zone_kind(kind);
        let id = world.next_loot_zone(&kind.id);
        let mut row = if scenario {
            PanelRow::new(id, [name])
        } else {
            PanelRow::new(id, ["+", tr("새 영역", "new zone"), name])
        };
        row.detail = if scenario {
            language.zone_purpose(kind)
        } else {
            tr("칸을 골라 새 영역을 만듭니다.", &kind.description).to_owned()
        };
        row.terms = vec![kind.id.clone()];
        row
    }));
    if scenario {
        list.title = tr("영역 종류 선택", "Select zone type").into();
        list.action('.', tr("선택", "Select"));
        return list;
    }
    // Only what works on the chosen row. A new zone has only its squares.
    if let Some(zone) = chosen {
        list.action('.', tr("칸 고르기", "Squares"));
        list.action('e', tr("이름", "Name"));
        list.action('t', tr("종류", "Kind"));
        if !matches!(zone.options(), ZoneOptions::None) {
            list.action('o', tr("설정", "Options"));
        }
        if matches!(zone.options(), ZoneOptions::Blueprint { .. }) {
            list.action('l', tr("모양", "Layout"));
        }
        list.action('a', tr("켜기/끄기", "On/off"));
        list.action('u', tr("위로", "Up"));
        list.action('d', tr("아래로", "Down"));
        list.action('x', tr("삭제", "Delete"));
    } else if menu.row != Some(0) {
        list.action('.', tr("칸 고르기", "Squares"));
    }
    sorting(game, chosen.map(LootZone::id), &mut list, language);
    list
}

/// The action that sorts loot, or why the chosen unsorted zone cannot be
/// sorted now.
fn sorting(game: &Session, chosen: Option<u64>, list: &mut ListPanel, language: Language) {
    let world = &game.mission.world;
    if world
        .current_work()
        // A job of another floor cannot go on here.
        .is_some_and(|work| work.job == "sort_loot" && work.zone == world.active_zone())
    {
        list.action(SORT, language.text("정리 계속", "Go on sorting"));
        return;
    }
    let offers = world.work_offers(Worker::Survivor, &Target::Here);
    let Some(offer) = offers.into_iter().find(|offer| offer.job.id == "sort_loot") else {
        return;
    };
    match offer.plan {
        Ok(_) => list.action(SORT, language.text("정리 시작", "Sort loot")),
        Err(why) => {
            let unsorted = chosen
                .and_then(|id| world.loot_zone(id))
                .is_some_and(|zone| zone.kind() == "LOOT_UNSORTED");
            let row = list
                .rows
                .iter_mut()
                .find(|row| unsorted && Some(row.id) == chosen);
            if let Some(row) = row {
                let why = language.text(&why.ko, &why.en);
                row.detail.push_str(&format!(" · {why}"));
            }
        }
    }
}

/// The first name is the inventory label from BN's Korean catalog
/// (5c6e836688), the second the corresponding loot zone name. Search
/// accepts both. Match each stock id and source so a mod can change either.
pub(crate) fn korean_inventory_category(id: &str, source: &str) -> Option<[&'static str; 2]> {
    let (zone, label) = match (id, source) {
        ("guns", "GUNS") => ("LOOT_GUNS", None),
        ("magazines", "MAGAZINES") => ("LOOT_MAGAZINES", None),
        ("ammo", "AMMO") => ("LOOT_AMMO", None),
        ("weapons", "WEAPONS") => ("LOOT_WEAPONS", None),
        ("tools", "OTHER TOOLS") => ("LOOT_TOOLS", None),
        ("tools_entry", "ENTRY TOOLS") => ("LOOT_ENTRY_TOOLS", Some("진입 도구")),
        ("tools_workshop", "WORKSHOP TOOLS") => ("LOOT_WORKSHOP_TOOLS", None),
        ("tools_cooking", "COOKING TOOLS") => ("LOOT_COOKING_TOOLS", None),
        ("tools_chemistry", "CHEMISTRY TOOLS") => ("LOOT_CHEMISTRY_TOOLS", None),
        ("tools_farming", "FARM TOOLS") => ("LOOT_FARM_TOOLS", Some("농장 도구")),
        ("deployables", "DEPLOYABLES") => ("LOOT_DEPLOYABLES", Some("설치형")),
        ("electronics", "ELECTRONICS") => ("LOOT_ELECTRONICS", Some("전자제품")),
        ("clothing", "CLOTHING") => ("LOOT_CLOTHING", None),
        ("food", "FOOD") => ("LOOT_FOOD", Some("식품")),
        ("cooking_ingredients", "COOKING INGREDIENTS") => ("LOOT_COOKING_INGREDIENTS", None),
        ("drugs", "DRUGS") => ("LOOT_DRUGS", Some("약물")),
        ("books", "BOOKS") => ("LOOT_BOOKS", Some("서적")),
        ("spellbooks", "SPELLBOOKS") => ("LOOT_SPELLBOOKS", Some("주문책")),
        ("mods", "MODS") => ("LOOT_MODS", Some("개조부품")),
        ("mutagen", "MUTAGENS") => ("LOOT_MUTAGENS", Some("뮤타젠")),
        ("bionics", "BIONICS") => ("LOOT_BIONICS", Some("바이오닉")),
        ("veh_parts", "VEHICLE PARTS") => ("LOOT_VEHICLE_PARTS", None),
        ("other", "OTHER") => ("LOOT_OTHER", None),
        ("fuel", "FUEL") => ("LOOT_FUEL", None),
        ("seeds", "SEEDS") => ("LOOT_SEEDS", None),
        ("chems", "CHEMICAL STUFF") => ("LOOT_CHEMICAL", Some("화학 재료")),
        ("battery", "BATTERIES") => ("LOOT_BATTERY", None),
        ("spare_parts", "SPARE PARTS") => ("LOOT_SPARE_PARTS", None),
        ("scrap_metal", "METAL SCRAP") => ("LOOT_SCRAP_METAL", None),
        ("scrap_electronics", "ELECTRONIC SCRAP") => ("LOOT_SCRAP_ELECTRONICS", Some("폐전자제품")),
        ("scrap_fabric", "FABRICS") => ("LOOT_SCRAP_FABRIC", Some("직물")),
        ("scrap_wood", "WOOD SCRAP") => ("LOOT_SCRAP_WOOD", Some("폐목재")),
        ("scrap_plastic", "PLASTIC SCRAP") => ("LOOT_SCRAP_PLASTIC", Some("폐플라스틱")),
        ("scrap_ceramics", "CERAMIC SCRAP") => ("LOOT_SCRAP_CERAMICS", Some("폐세라믹")),
        ("scrap_glass", "GLASS SCRAP") => ("LOOT_SCRAP_GLASS", Some("폐유리")),
        ("valuables", "VALUABLES") => ("LOOT_VALUABLES", None),
        ("rocks", "ROCKS") => ("LOOT_ROCKS", Some("암석")),
        ("soil", "SOIL") => ("LOOT_SOIL", None),
        ("container", "CONTAINERS") => ("LOOT_CONTAINERS", Some("저장용기")),
        ("artifacts", "ARTIFACTS") => ("LOOT_ARTIFACTS", Some("아티팩트")),
        ("maps", "MAPS") => ("LOOT_MAP", None),
        ("ITEMS_WORN", "ITEMS WORN") => return Some(["장비 물품"; 2]),
        ("WEAPON_HELD", "WEAPON HELD") => return Some(["장비 무기"; 2]),
        ("MISC_USABLES", "USABLE THINGS") => return Some(["사용 가능한 물품"; 2]),
        _ => return None,
    };
    let shared = korean(zone)?.strip_prefix("물품: ")?;
    Some([label.unwrap_or(shared), shared])
}

/// The data has English names only. A kind from a mod keeps its own name.
fn korean(id: &str) -> Option<&'static str> {
    Some(match id {
        "AUTO_DRINK" => "자동으로 마시기",
        "AUTO_EAT" => "자동으로 먹기",
        "CHOP_TREES" => "나무 베기",
        "CONSTRUCTION_BLUEPRINT" => "건설: 청사진",
        "CONSTRUCTION_IGNORE" => "건설: 제외",
        "FARM_PLOT" => "농사: 밭",
        "FISHING_SPOT" => "낚시터",
        "LOOT_AMMO" => "물품: 탄약",
        "LOOT_ARTIFACTS" => "물품: 유물",
        "LOOT_BATTERY" => "물품: 배터리",
        "LOOT_BIONICS" => "물품: 생체공학 모듈",
        "LOOT_BOOKS" => "물품: 책",
        "LOOT_CATEGORIES" => "물품: 여러 종류",
        "LOOT_CHEMICAL" => "물품: 화학 물질",
        "LOOT_CHEMISTRY_TOOLS" => "물품: 화학 도구",
        "LOOT_CLOTHING" => "물품: 의류",
        "LOOT_CONTAINERS" => "물품: 용기",
        "LOOT_COOKING_INGREDIENTS" => "물품: 요리 재료",
        "LOOT_COOKING_TOOLS" => "물품: 요리 도구",
        "LOOT_CORPSE" => "물품: 시체",
        "LOOT_CUSTOM" => "물품: 직접 거르기",
        "LOOT_DEPLOYABLES" => "물품: 설치 도구",
        "LOOT_DRINK" => "물품: 음료",
        "LOOT_DRUGS" => "물품: 의약품",
        "LOOT_DUMP" => "물품: 나머지 모두",
        "LOOT_ELECTRONICS" => "물품: 전자 기기",
        "LOOT_ENTRY_TOOLS" => "물품: 침입 도구",
        "LOOT_FARM_TOOLS" => "물품: 농기구",
        "LOOT_FOOD" => "물품: 음식",
        "LOOT_FUEL" => "물품: 연료",
        "LOOT_GUNS" => "물품: 총기",
        "LOOT_IGNORE" => "물품: 정리 제외",
        "LOOT_IGNORE_FAVORITES" => "물품: 즐겨찾기 정리 제외",
        "LOOT_MAGAZINES" => "물품: 탄창",
        "LOOT_MAP" => "물품: 지도",
        "LOOT_MODS" => "물품: 총기 부착물",
        "LOOT_MUTAGENS" => "물품: 변이원",
        "LOOT_OTHER" => "물품: 기타",
        "LOOT_PDRINK" => "물품: 상하는 음료",
        "LOOT_PFOOD" => "물품: 상하는 음식",
        "LOOT_ROCKS" => "물품: 돌과 광물",
        "LOOT_SCRAP_CERAMICS" => "물품: 도자기 조각",
        "LOOT_SCRAP_ELECTRONICS" => "물품: 전자 부품",
        "LOOT_SCRAP_FABRIC" => "물품: 천 조각",
        "LOOT_SCRAP_GLASS" => "물품: 유리 조각",
        "LOOT_SCRAP_METAL" => "물품: 고철",
        "LOOT_SCRAP_PLASTIC" => "물품: 플라스틱 조각",
        "LOOT_SCRAP_WOOD" => "물품: 목재 조각",
        "LOOT_SEEDS" => "물품: 씨앗",
        "LOOT_SOIL" => "물품: 흙",
        "LOOT_SPARE_PARTS" => "물품: 예비 부품",
        "LOOT_SPELLBOOKS" => "물품: 마법서",
        "LOOT_TOOLS" => "물품: 기타 도구",
        "LOOT_UNSORTED" => "물품: 정리 안 됨",
        "LOOT_VALUABLES" => "물품: 귀중품",
        "LOOT_VEHICLE_PARTS" => "물품: 차량 부품",
        "LOOT_WEAPONS" => "물품: 무기",
        "LOOT_WOOD" => "물품: 땔감",
        "LOOT_WORKSHOP_TOOLS" => "물품: 작업 도구",
        "MINING" => "채굴",
        "NO_AUTO_PICKUP" => "자동 줍기 금지",
        "NO_NPC_PICKUP" => "동료 줍기 금지",
        "NPC_INVESTIGATE_ONLY" => "동료 소리 확인 영역",
        "NPC_NO_INVESTIGATE" => "동료 소리 무시 영역",
        "NPC_RETREAT" => "동료 후퇴 지점",
        "SOURCE_FIREWOOD" => "땔감 공급",
        "VEHICLE_DECONSTRUCT" => "차량 해체",
        "VEHICLE_PATROL" => "차량 순찰",
        "VEHICLE_REPAIR" => "차량 수리",
        "food" => "음식과 음료",
        "weapons" => "무기와 탄약",
        "tools" => "도구",
        "materials" => "재료",
        "technology" => "기술과 예비 부품",
        "household" => "살림과 소지품",
        "medicine" => "의약품과 강화",
        "books" => "책과 지도",
        "special" => "특수 물품",
        "supplies" => "원자재와 보급품",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::panels::tests::game;

    /// Every kind and group of the data needs a Korean name. A new one in BN
    /// must fail here instead of showing English in a Korean list.
    #[test]
    fn every_kind_has_a_korean_name() {
        let game = game();
        let data = data(&game).unwrap();
        let groups = data.groups().iter().map(|group| &group.id);
        let mut names = std::collections::BTreeSet::new();
        for id in data.types().map(|kind| &kind.id).chain(groups) {
            assert!(
                names.insert(korean(id).expect(id)),
                "{id} has a shared name"
            );
        }
    }

    /// Every floor of a building is a map of its own. Look at a zone on the
    /// ground from the floors above and below it, and from another building.
    #[test]
    fn another_floor_of_one_building_is_above_or_below() {
        let mut game = game();
        let player = game.mission.world.player();
        let world = &mut game.mission.world;
        let id = world.add_loot_zone("LOOT_FOOD", player, player).unwrap();
        let zone = game.mission.world.loot_zone(id).unwrap();
        let at = zone.corners()[0];
        for (map, z, words) in [
            ("level/0/0/1", 1, "below"),
            ("level/0/0/-1", -1, "above"),
            ("scenario/lower", -1, "above"),
            ("level/1/0/1", 1, "other area"),
            ("frontier/1/0", 0, "other area"),
            ("valley", 0, "here"),
        ] {
            let from = ZoneSquare {
                map: Some(map.into()),
                at: [at[0], at[1], z],
            };
            assert_eq!(Language::En.zone_place(Some(&from), zone), words, "{map}");
        }
    }

    /// The arrow must point to the zone. Compare the eight ways and a few
    /// long, flat distances.
    #[test]
    fn the_arrow_points_at_the_zone() {
        use Direction::*;
        for ((x, y), direction) in [
            ((0, -3), North),
            ((3, -3), NorthEast),
            ((9, 2), East),
            ((4, 5), SouthEast),
            ((-1, 9), South),
            ((-5, 5), SouthWest),
            ((-9, -1), West),
            ((-2, -3), NorthWest),
        ] {
            assert_eq!(way(x, y), Some(direction), "{x},{y}");
        }
        assert_eq!(way(0, 0), None);
    }
}

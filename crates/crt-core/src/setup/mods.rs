//! The list of mods of a new world, by the rules of BN's mod_ui and
//! dependency_tree. Every function takes the list and returns a new one, or
//! says in both languages why it cannot.

use std::{collections::BTreeMap, sync::OnceLock};

use serde::Serialize;

use super::{quoted, Bilingual};
use crate::{
    mapgen::annotations::without_colors,
    mods::{ModIndex, ModInfo},
};

/// Far more than BN has.
pub const MAX_MODS: usize = 128;

/// The tab of BN's mod page on which a category stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModTab {
    Default,
    Blacklist,
    Balance,
}

/// get_mod_list_categories, in the order of the page.
const CATEGORIES: [(&str, &str, &str); 13] = [
    ("core", "핵심 게임 데이터", "CORE GAME DATA"),
    ("content", "컨텐츠 팩", "CONTENT PACKS"),
    ("items", "물품 추가 모드", "ITEM ADDITION MODS"),
    ("creatures", "생물 추가 모드", "CREATURE MODS"),
    ("misc_additions", "기타 추가 모드", "MISC ADDITIONS"),
    ("buildings", "건물 추가 모드", "BUILDINGS MODS"),
    ("vehicles", "차량 추가 모드", "VEHICLE MODS"),
    ("rebalance", "난이도 재조정 모드", "REBALANCING MODS"),
    ("magical", "마법 추가 모드", "MAGICAL MODS"),
    ("item_exclude", "물품 제거 모드", "ITEM EXCLUSION MODS"),
    (
        "monster_exclude",
        "괴물 제거 모드",
        "MONSTER EXCLUSION MODS",
    ),
    ("graphical", "그래픽 모드", "GRAPHICAL MODS"),
    ("", "카테고리 없음", "NO CATEGORY"),
];

/// One mod as the page shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ModEntry {
    pub id: String,
    /// BN's colour tags are left out.
    pub name: Bilingual,
    pub description: Bilingual,
    /// BN's id of the category, empty for none.
    pub category: &'static str,
    pub category_name: Bilingual,
    pub tab: ModTab,
    pub authors: Vec<String>,
    pub maintainers: Vec<String>,
    pub license: String,
    pub version: String,
    pub dependencies: Vec<String>,
    pub conflicts: Vec<String>,
    pub core: bool,
    /// BN hides it until the player asks for obsolete mods.
    pub obsolete: bool,
    /// BN puts it in the list of a new world.
    pub preselected: bool,
    /// It has Lua code, which CRT runs only with the consent of the player.
    pub scripts: bool,
}

fn category(info: &ModInfo) -> usize {
    let id = CATEGORIES.iter().position(|(id, ..)| *id == info.category);
    id.unwrap_or(CATEGORIES.len() - 1)
}

/// A name or a description of a mod with BN's translation, without colours.
fn translated(text: &str) -> Bilingual {
    static KOREAN: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    let korean = KOREAN.get_or_init(|| {
        let plain = |text: &str| text.replace("\\n", "\n").replace("\\\\", "\\");
        let rows = include_str!("mods_ko.tsv").lines();
        rows.filter_map(|line| line.split_once('\t'))
            .map(|(en, ko)| (plain(en), plain(ko)))
            .collect()
    });
    let ko = korean.get(text).map_or(text, String::as_str);
    Bilingual::new(without_colors(ko), without_colors(text))
}

/// Every installed mod in the order of BN's page: the core, then by category
/// and name. Obsolete mods are among them, marked.
pub fn mod_entries(index: &ModIndex) -> Vec<ModEntry> {
    let mut found: Vec<_> = index.entries().values().collect();
    found.sort_by_key(|info| (!info.core, category(info), &info.name));
    found.into_iter().map(|info| entry(index, info)).collect()
}

fn entry(index: &ModIndex, info: &ModInfo) -> ModEntry {
    let (id, ko, en) = CATEGORIES[category(info)];
    ModEntry {
        id: info.id.clone(),
        name: translated(&info.name),
        description: translated(&info.description),
        category: id,
        category_name: Bilingual::new(ko, en),
        tab: match id {
            "item_exclude" | "monster_exclude" => ModTab::Blacklist,
            "rebalance" => ModTab::Balance,
            _ => ModTab::Default,
        },
        authors: info.authors.clone(),
        maintainers: info.maintainers.clone(),
        license: info.license.clone(),
        version: info.version.clone(),
        dependencies: info.dependencies.clone(),
        conflicts: info.conflicts.clone(),
        core: info.core,
        obsolete: info.obsolete,
        preselected: index.preselected().contains(&info.id),
        scripts: info.has_scripts(),
    }
}

/// "Name [id]", as BN names a mod in its messages.
fn title(index: &ModIndex, id: &str) -> Bilingual {
    let Some(info) = index.entries().get(id) else {
        return Bilingual::new(format!("[{id}]"), format!("[{id}]"));
    };
    let name = translated(&info.name);
    Bilingual::new(format!("{} [{id}]", name.ko), format!("{} [{id}]", name.en))
}

fn unknown(id: &str) -> Bilingual {
    let id = quoted(id);
    Bilingual::new(
        format!("모드 {id}을(를) 찾을 수 없습니다"),
        format!("Unable to find mod with id {id}."),
    )
}

fn known<'i>(index: &'i ModIndex, id: &str) -> Result<&'i ModInfo, Bilingual> {
    index.entries().get(id).ok_or_else(|| unknown(id))
}

/// Everything that a mod needs, in the order in which it has to load
/// (get_dependencies_as_nodes). Missing mods and cycles were refused before.
fn dependencies<'i>(index: &'i ModIndex, id: &'i str) -> Vec<&'i str> {
    walk(id, |id| {
        let info = index.entries().get(id);
        info.map_or(vec![], |info| {
            info.dependencies.iter().map(String::as_str).collect()
        })
    })
    .into_iter()
    .rev()
    .collect()
}

/// Everything that needs a mod.
fn dependents<'i>(index: &'i ModIndex, id: &'i str) -> Vec<&'i str> {
    walk(id, |id| {
        let all = index.entries().values();
        all.filter(|info| info.dependencies.iter().any(|need| need == id))
            .map(|info| info.id.as_str())
            .collect()
    })
}

fn walk<'i>(id: &'i str, next: impl Fn(&str) -> Vec<&'i str>) -> Vec<&'i str> {
    let mut found = vec![];
    let mut stack = next(id);
    while let Some(other) = stack.pop() {
        if other == id || found.contains(&other) {
            continue;
        }
        found.push(other);
        stack.extend(next(other));
    }
    found
}

/// The conflicts of one mod with others, in either direction.
fn conflicts<'l>(info: &ModInfo, with: &'l [String], index: &ModIndex) -> Vec<&'l str> {
    with.iter()
        .filter(|other| {
            info.conflicts.contains(other)
                || index
                    .entries()
                    .get(*other)
                    .is_some_and(|other| other.conflicts.contains(&info.id))
        })
        .map(String::as_str)
        .collect()
}

/// Ids that a client may pass on: not too many, none twice.
pub(super) fn check_ids(ids: &[String]) -> Result<(), Bilingual> {
    if ids.len() > MAX_MODS {
        return Err(Bilingual::new(
            format!("모드는 {MAX_MODS}개까지 고를 수 있습니다"),
            format!("A world takes at most {MAX_MODS} mods."),
        ));
    }
    for (i, id) in ids.iter().enumerate() {
        if ids[..i].contains(id) {
            let id = quoted(id);
            return Err(Bilingual::new(
                format!("모드 {id}이(가) 목록에 두 번 있습니다"),
                format!("The mod {id} is on the list twice."),
            ));
        }
    }
    Ok(())
}

/// Check a whole list from a client: every mod is installed, the core comes
/// first, each mod comes after all that it needs, and no two of them conflict.
/// An empty list is the choice of the client, not a world without mods.
pub fn check_mods(index: &ModIndex, ids: &[String]) -> Result<(), Bilingual> {
    check_ids(ids)?;
    let mut core = 0;
    for (i, id) in ids.iter().enumerate() {
        let info = known(index, id)?;
        check_tree(index, info)?;
        core += usize::from(info.core);
        if let Some(need) = (dependencies(index, id).into_iter())
            .find(|need| !ids[..i].iter().any(|before| before == need))
        {
            let (what, need) = (title(index, id), title(index, need));
            return Err(Bilingual::new(
                format!("{}보다 앞에 {}이(가) 있어야 합니다", what.ko, need.ko),
                format!("{} has to come after {}.", what.en, need.en),
            ));
        }
        check_conflicts(index, [id.as_str()], &ids[..i])?;
    }
    if !ids.is_empty() && (core != 1 || !index.entries()[&ids[0]].core) {
        return Err(Bilingual::new(
            "핵심 게임 데이터 하나가 목록의 맨 앞에 있어야 합니다",
            "The list has to start with the core game data, and hold it once.",
        ));
    }
    Ok(())
}

/// What BN's dependency tree finds wrong with one mod by itself.
fn check_tree(index: &ModIndex, info: &ModInfo) -> Result<(), Bilingual> {
    let mut lacking = vec![];
    let needs = dependencies(index, &info.id);
    for id in needs.iter().copied().chain([info.id.as_str()]) {
        if !index.entries().contains_key(id) {
            lacking.push(format!("[{id}]"));
        } else if dependencies(index, id).iter().any(|need| {
            index
                .entries()
                .get(*need)
                .is_some_and(|need| dependencies(index, &need.id).contains(&id))
        }) {
            return Err(Bilingual::new(
                format!("모드의 의존 관계가 순환합니다: {id}"),
                format!("The mod depends on itself: {id}"),
            ));
        }
    }
    if !lacking.is_empty() {
        let lacking = lacking.join(", ");
        return Err(Bilingual::new(
            format!("필요한 모드가 없습니다: {lacking}"),
            format!("Missing dependencies: {lacking}"),
        ));
    }
    let mut together: Vec<_> = needs.iter().map(|&id| id.to_owned()).collect();
    while let Some(id) = together.pop() {
        let clash = conflicts(&index.entries()[&id], &together, index);
        if let Some(other) = clash.first() {
            let (a, b) = (title(index, &id), title(index, other));
            return Err(Bilingual::new(
                format!("필요한 모드끼리 충돌합니다: {}, {}", a.ko, b.ko),
                format!("Its dependencies conflict: {} with {}", a.en, b.en),
            ));
        }
    }
    Ok(())
}

fn check_conflicts<'a>(
    index: &ModIndex,
    ids: impl IntoIterator<Item = &'a str>,
    active: &[String],
) -> Result<(), Bilingual> {
    let mut pairs = Bilingual::default();
    for id in ids {
        for other in conflicts(known(index, id)?, active, index) {
            let (a, b) = (title(index, id), title(index, other));
            pairs.ko += &format!("\n  {}\n    ↔ {}", a.ko, b.ko);
            pairs.en += &format!("\n  {}\n    with {}", a.en, b.en);
        }
    }
    if pairs.en.is_empty() {
        return Ok(());
    }
    Err(Bilingual::new(
        format!(
            "이 모드나 필요한 모드가 목록에 있는 모드와 충돌합니다:{}",
            pairs.ko
        ),
        format!(
            "The mod or some of its dependencies conflict with active mods:{}",
            pairs.en
        ),
    ))
}

/// mod_ui::try_add: append a mod after all that it needs. A core takes the
/// place of the one before it.
pub fn add_mod(index: &ModIndex, list: &[String], id: &str) -> Result<Vec<String>, Bilingual> {
    if list.iter().any(|other| other == id) {
        return Err(Bilingual::new(
            "모드가 이미 목록에 있습니다",
            "The mod is already on the list.",
        ));
    }
    let info = known(index, id)?;
    check_tree(index, info)?;
    let needs = dependencies(index, &info.id);
    check_conflicts(index, [id].into_iter().chain(needs.iter().copied()), list)?;
    let mut list = list.to_vec();
    let is_core = |id: &str| index.entries().get(id).is_some_and(|info| info.core);
    let mut added: Vec<_> = (needs.into_iter().chain([info.id.as_str()]))
        .filter(|id| !list.iter().any(|other| other == id))
        .collect();
    if let Some(core) = added.iter().position(|id| is_core(id)) {
        if list.first().is_some_and(|first| is_core(first)) {
            list = remove_mod(index, &list, &list[0].clone())?;
        }
        list.insert(0, added.remove(core).to_owned());
    }
    list.extend(added.into_iter().map(str::to_owned));
    check_ids(&list)?;
    Ok(list)
}

/// mod_ui::try_rem: take a mod out together with all that need it.
pub fn remove_mod(index: &ModIndex, list: &[String], id: &str) -> Result<Vec<String>, Bilingual> {
    if !list.iter().any(|other| other == id) {
        let id = quoted(id);
        return Err(Bilingual::new(
            format!("모드 {id}은(는) 목록에 없습니다"),
            format!("The mod {id} is not on the list."),
        ));
    }
    let gone = dependents(index, id);
    let stays = |other: &&String| *other != id && !gone.contains(&other.as_str());
    Ok(list.iter().filter(stays).cloned().collect())
}

/// Which way to move a mod in the load order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Move {
    Up,
    Down,
}

/// mod_ui::try_shift: swap a mod with its neighbour. The core stays first, and
/// a mod stays behind all that it needs.
pub fn move_mod(
    index: &ModIndex,
    list: &[String],
    id: &str,
    to: Move,
) -> Result<Vec<String>, Bilingual> {
    let at = list.iter().position(|other| other == id);
    let at = at.ok_or_else(|| unknown(id))?;
    let upper = match to {
        Move::Up => at.checked_sub(1),
        Move::Down => Some(at).filter(|at| at + 1 < list.len()),
    };
    let Some(upper) = upper else {
        return Err(match to {
            Move::Up => Bilingual::new(
                "이미 목록의 맨 앞에 있습니다",
                "The mod is at the top already.",
            ),
            Move::Down => Bilingual::new(
                "이미 목록의 맨 뒤에 있습니다",
                "The mod is at the bottom already.",
            ),
        });
    };
    let (first, second) = (&list[upper], &list[upper + 1]);
    if known(index, first)?.core {
        return Err(Bilingual::new(
            "핵심 게임 데이터는 항상 맨 앞에 있습니다",
            "The core game data always comes first.",
        ));
    }
    if dependencies(index, second).contains(&first.as_str()) {
        let (first, second) = (title(index, first), title(index, second));
        return Err(Bilingual::new(
            format!("{}은(는) {} 뒤에 있어야 합니다", second.ko, first.ko),
            format!("{} has to come after {}.", second.en, first.en),
        ));
    }
    let mut list = list.to_vec();
    list.swap(upper, upper + 1);
    Ok(list)
}

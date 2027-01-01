//! Safe mode and monster/sound rules, matching BN `safemode_ui.cpp`
//! (`add_rule`, `create_rules`, `check_monster`, `is_sound_safe`).
//!
//! Rules are edited through the shared [`ListPanel`] (`safe_mode`) with name
//! patterns entered in the shared text field. State is persisted in
//! `checkpoint/state.rs` and omitted when empty.

use std::collections::BTreeSet;

use anyhow::{bail, ensure, Result};
use crt_core::{community::Npc, gates, EdgeSubject, Monster, MonsterAttitude};
use serde::{Deserialize, Serialize};

use crate::{
    controls::{
        look::Key,
        panels::{Deed, Step},
        PanelDef, PanelMenu, Session,
    },
    messages::Message,
    mission::Mission,
    view::{
        marks::Tone,
        panels::{ListPanel, PanelRow},
        Language,
    },
};

/// Maximum number of safe mode rules stored in a checkpoint.
const MAX_RULES: usize = 128;
/// Maximum number of ignored monster entries stored in a checkpoint.
const MAX_IGNORED: usize = 512;
/// Maximum UTF-8 byte length of a rule pattern.
const MAX_PATTERN_LEN: usize = 80;
/// Maximum UTF-8 byte length of a monster name in an ignored entry.
const MAX_NAME_LEN: usize = 128;

/// Action keys on the safe mode rules list.
pub(crate) const TOGGLE: char = 't';
pub(crate) const IGNORE_SEEN: char = 'i';
pub(crate) const ALLOW_SEEN: char = 'v';
pub(crate) const ADD: char = 'a';
pub(crate) const WHITELIST: char = 'm';
pub(crate) const DELETE: char = 'x';
pub(crate) const CLEAR_IGNORED: char = 'c';
// BN edits the column under the cursor. Each column has its own action here,
// so the replay names what changed.
pub(crate) const NAME: char = '.';
pub(crate) const ATTITUDE: char = 'b';
pub(crate) const DISTANCE: char = 'h';
pub(crate) const COPY: char = 'g';
pub(crate) const ENABLE: char = 'e';
pub(crate) const DISABLE: char = 'd';
pub(crate) const HIGHER: char = 'u';
pub(crate) const LOWER: char = 'n';
pub(crate) const DEFAULTS: char = 'f';
const RULE_FIELD: &str = "rule";
const NAME_FIELD: &str = "name";
const DISTANCE_FIELD: &str = "distance";
/// `safemode::show` accepts three digits.
const MAX_DISTANCE: u16 = 999;
/// BN uses a single species name for all residents in the creature list.
const HUMAN: &str = "human";

/// The shortcut in V is also a regular, replayable safe-mode edit.
pub(crate) enum NearbyRule {
    Add(String),
    Remove(u64),
}

impl NearbyRule {
    pub(crate) fn key(&self) -> char {
        match self {
            Self::Add(_) => 'a',
            Self::Remove(_) => 'r',
        }
    }

    pub(crate) fn label(&self, language: Language) -> &'static str {
        match self {
            Self::Add(_) => language.text("안전모드 차단 추가", "Add to safe mode blacklist"),
            Self::Remove(_) => {
                language.text("안전모드 차단 삭제", "Remove from safe mode blacklist")
            }
        }
    }

    pub(crate) fn record(self) -> (u64, Deed) {
        match self {
            Self::Add(text) => (
                0,
                Deed::Text {
                    field: RULE_FIELD.into(),
                    text,
                },
            ),
            Self::Remove(index) => (index, Deed::Act(DELETE)),
        }
    }
}

impl Session<'_> {
    /// Use only a live V row. Both local and adjacent monster rows carry the
    /// catalog id as their first private search term, independent of language.
    pub(crate) fn nearby_rule(&self, row: &PanelRow) -> Option<NearbyRule> {
        if !row.enabled || self.mission.phase.finished() || !(PANEL.available)(self) {
            return None;
        }
        let name = match Key::read(row.id)? {
            Key::Npc(_) | Key::EdgeNpc(_) => HUMAN,
            Key::Monster(_) | Key::EdgeMonster(_) => {
                let id = row.terms.first()?.as_str();
                self.mission
                    .world
                    .map()
                    .catalog()
                    .monster_definition(id)
                    .map_or(id, |def| def.name.as_str())
            }
            _ => return None,
        };
        self.safe_mode.nearby_rule_for(name)
    }
}

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "safe_mode",
    key: None,
    label: ("안전모드", "Safe mode"),
    available: |game| game.mission.world.in_wave(gates::UI_SAFE_MODE),
    open: |_| Step::Free,
    content: list,
    choose,
};

/// Attitude filter matching BN's `A_ANY` / `A_HOSTILE` / `A_NEUTRAL` / `A_FRIENDLY`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RuleAttitude {
    #[default]
    Any,
    Hostile,
    Neutral,
    Friendly,
}

impl RuleAttitude {
    pub(crate) fn matches(self, attitude: MonsterAttitude) -> bool {
        match self {
            Self::Any => true,
            Self::Hostile => attitude == MonsterAttitude::Attack,
            Self::Friendly => attitude == MonsterAttitude::Friend,
            Self::Neutral => matches!(
                attitude,
                MonsterAttitude::Follow | MonsterAttitude::Flee | MonsterAttitude::Ignore
            ),
        }
    }

    fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "any" | "*" | "전체" => Ok(Self::Any),
            "hostile" | "attack" | "h" | "적대" | "적대적" => Ok(Self::Hostile),
            "neutral" | "n" | "중립" => Ok(Self::Neutral),
            "friendly" | "friend" | "f" | "우호" | "우호적" => Ok(Self::Friendly),
            other => bail!("unknown safe mode attitude {other:?}"),
        }
    }

    /// The next one when BN's `CONFIRM` changes the attitude column.
    fn next(self) -> Self {
        match self {
            Self::Hostile => Self::Neutral,
            Self::Neutral => Self::Friendly,
            Self::Friendly => Self::Any,
            Self::Any => Self::Hostile,
        }
    }

    fn label(self, language: Language) -> &'static str {
        match self {
            Self::Any => language.text("전체", "Any"),
            Self::Hostile => language.text("적대적", "Hostile"),
            Self::Neutral => language.text("중립", "Neutral"),
            Self::Friendly => language.text("우호적", "Friendly"),
        }
    }
}

/// Outcome of matching a monster against the compiled rule set.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RuleState {
    None,
    Blacklisted,
    Whitelisted,
}

/// One safe mode rule. `distance == 0` means any visible distance.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Rule {
    pub name: String,
    #[serde(default)]
    pub attitude: RuleAttitude,
    #[serde(default)]
    pub distance: u16,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub whitelist: bool,
    /// Turned off with BN's `DISABLE_RULE`. The list keeps the rule.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
}

impl Rule {
    fn validate(&self) -> Result<()> {
        Self::validate_name(&self.name)
    }

    fn validate_name(name: &str) -> Result<()> {
        ensure!(
            !name.trim().is_empty(),
            "safe mode rule name must not be empty"
        );
        ensure!(
            name.len() <= MAX_PATTERN_LEN,
            "safe mode rule name is too long"
        );
        ensure!(
            !name.chars().any(char::is_control),
            "safe mode rule name contains control characters"
        );
        Ok(())
    }

    fn matches(&self, name: &str, attitude: MonsterAttitude, distance: u16) -> bool {
        !self.disabled
            && wildcard_match(name, &self.name)
            && self.attitude.matches(attitude)
            && (self.distance == 0 || distance <= self.distance)
    }
}

/// An enemy in sight that the rules of safe mode warn of.
pub(crate) struct Threat {
    pub key: IgnoredMonster,
    /// Its name in Korean and in English.
    pub name: [String; 2],
    /// A resident and not a monster.
    pub resident: bool,
}

/// One enemy that has already triggered safe mode and been ignored once.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct IgnoredMonster {
    pub zone: String,
    pub name: String,
    pub index: usize,
}

impl IgnoredMonster {
    fn validate(&self) -> Result<()> {
        ensure!(
            !self.zone.trim().is_empty(),
            "ignored monster zone must not be empty"
        );
        ensure!(
            !self.name.is_empty() && self.name.len() <= MAX_NAME_LEN,
            "invalid ignored monster name"
        );
        ensure!(
            !self.name.chars().any(char::is_control),
            "ignored monster name contains control characters"
        );
        Ok(())
    }
}

/// Persisted safe mode state: toggle, ignored monsters, and rule list.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SafeMode {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub ignored: BTreeSet<IgnoredMonster>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<Rule>,
}

impl SafeMode {
    /// BN only offers shortcuts with custom rules. Remove the first exact
    /// all-attitudes entry, including a whitelist or a distance limit, while
    /// leaving broader wildcard and attitude-specific rules intact.
    fn nearby_rule_for(&self, name: &str) -> Option<NearbyRule> {
        if self.rules.is_empty() || name.contains(['*', '|']) || name.trim() != name {
            return None;
        }
        if let Some(index) = self.rules.iter().position(|rule| {
            rule.attitude == RuleAttitude::Any
                && rule.name.len() == name.len()
                && rule
                    .name
                    .chars()
                    .flat_map(char::to_lowercase)
                    .eq(name.chars().flat_map(char::to_lowercase))
        }) {
            return Some(NearbyRule::Remove(index as u64 + 1));
        }
        // A plain name in the shared editor means Any and full sight range
        // (BN's default SAFEMODEPROXIMITY). Never turn a name into a pattern.
        (self.rules.len() < MAX_RULES && Rule::validate_name(name).is_ok())
            .then(|| NearbyRule::Add(name.to_owned()))
    }

    /// New scenarios use BN's default, and so does a world that BN saved.
    /// On resume the CRT checkpoint restores the player's most recent choice.
    pub(crate) fn at_start(mission: &Mission) -> Self {
        Self {
            enabled: mission.world.in_wave(gates::UI_SAFE_MODE)
                && (mission.scenario_world()
                    || mission
                        .bn_world()
                        .is_some_and(crt_core::BnSave::safe_mode_enabled)),
            ..Self::default()
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        !self.enabled && self.ignored.is_empty() && self.rules.is_empty()
    }

    pub(crate) fn restore(&self) -> Result<Self> {
        ensure!(self.rules.len() <= MAX_RULES, "too many safe mode rules");
        ensure!(
            self.ignored.len() <= MAX_IGNORED,
            "too many ignored safe mode monsters"
        );
        for rule in &self.rules {
            rule.validate()?;
        }
        for entry in &self.ignored {
            entry.validate()?;
        }
        Ok(self.clone())
    }

    /// Add a rule (`name`, `attitude`, `distance`, `whitelist`), matching BN
    /// `safemode::add_rule`.
    pub(crate) fn add_rule(
        &mut self,
        name: &str,
        attitude: RuleAttitude,
        distance: u16,
        whitelist: bool,
    ) -> Result<()> {
        ensure!(self.rules.len() < MAX_RULES, "too many safe mode rules");
        let rule = Rule {
            name: name.trim().to_owned(),
            attitude,
            distance,
            whitelist,
            disabled: false,
        };
        rule.validate()?;
        self.rules.push(rule);
        Ok(())
    }

    /// Evaluate a monster against the rules in order (matching BN
    /// `safemode::create_rules` + `safemode::check_monster`).
    /// When no rules are configured, hostile monsters at any visible distance
    /// are blocked by default.
    pub(crate) fn check_monster(
        &self,
        name: &str,
        attitude: MonsterAttitude,
        distance: u16,
    ) -> RuleState {
        self.check_creature(name, &[], attitude, distance)
    }

    fn check_creature(
        &self,
        name: &str,
        person_names: &[&str],
        attitude: MonsterAttitude,
        distance: u16,
    ) -> RuleState {
        if self.rules.is_empty() {
            return if attitude == MonsterAttitude::Attack {
                RuleState::Blacklisted
            } else {
                RuleState::None
            };
        }
        let mut state = RuleState::None;
        for rule in &self.rules {
            if rule.matches(name, attitude, distance)
                || (person_names.iter()).any(|person| rule.matches(person, attitude, distance))
            {
                state = if rule.whitelist {
                    RuleState::Whitelisted
                } else {
                    RuleState::Blacklisted
                };
            }
        }
        state
    }

    /// Match BN `safemode::is_sound_safe`: checks matching rules with
    /// `proximity >= rule.distance`; blacklist returns `false` immediately.
    #[allow(dead_code)]
    pub(crate) fn is_sound_safe(&self, sound_name: &str, proximity: u16) -> bool {
        let mut safe = false;
        for rule in &self.rules {
            if !rule.disabled
                && wildcard_match(sound_name, &rule.name)
                && proximity >= rule.distance
            {
                if rule.whitelist {
                    safe = true;
                } else {
                    return false;
                }
            }
        }
        safe
    }

    /// Earlier campaigns unblock after one warning. A new BN survivor must
    /// acknowledge the creature or switch off safe mode before walking.
    pub(crate) fn check_step(&mut self, mission: &Mission<'_>) -> Option<Message> {
        let (key, message) = self.threat(mission)?;
        if mission.world.scenario_origin().is_none() {
            self.ignored.insert(key);
        }
        Some(message)
    }

    pub(crate) fn threat(&self, mission: &Mission<'_>) -> Option<(IgnoredMonster, Message)> {
        if !self.enabled || !mission.world.in_wave(gates::UI_SAFE_MODE) {
            return None;
        }
        let Threat { key, name, .. } = self.visible_threats(mission).next()?;
        let [ko, en] = name;
        // The words of `game::check_safe_mode_allowed`. A browser puts
        // the present keys in the place of `!` and `'`.
        let warning = if mission.world.scenario_origin().is_some() {
            let ko = format!(
                "{ko}(을)를 발견하여 안전모드가 활성화되었습니다! (끄려면 입력 !, 적을 무시하려면 입력 ')"
            );
            let en = format!(
                "Spotted {en}--safe mode is on! (Press ! to turn it off, Press ' to ignore monster)"
            );
            Message::new(Tone::Warn, &ko, &en)
        } else {
            let ko = format!("안전모드: {ko} 발견!");
            let en = format!("Safe mode: spotted {en}!");
            Message::new(Tone::Danger, &ko, &en)
        };
        Some((key, warning))
    }

    /// The enemies that BN counts as `newseen`, also while safe mode is off.
    pub(crate) fn visible_threats<'a>(
        &'a self,
        mission: &'a Mission<'_>,
    ) -> impl Iterator<Item = Threat> + 'a {
        let world = &mission.world;
        let player = world.player();
        let zone = world.active_zone();
        let data = world.map().catalog();
        let scenario = world.scenario_origin().is_some();
        // The same rule and saved identity apply before crossing an edge,
        // while inside that area and after returning to it.
        let monster_threat = move |zone: &str, monster: &Monster<'_>, attitude, distance| {
            let name = monster
                .definition
                .or_else(|| data.monster_definition(monster.kind.id()))
                .map_or_else(|| monster.kind.id(), |def| def.name.as_str());
            if self.check_monster(name, attitude, distance) != RuleState::Blacklisted {
                return None;
            }
            let key = IgnoredMonster {
                zone: zone.to_owned(),
                name: name.to_owned(),
                index: monster.spawn_index(),
            };
            if self.ignored.contains(&key) {
                return None;
            }
            let display = |lang: Language| {
                world.monster_definition(monster.kind).map_or_else(
                    || lang.monster_name_by_id(data, monster.kind.id()),
                    |def| lang.monster_name(def),
                )
            };
            // Match the names enabled by Languages::enable_names_of on
            // both new and imported BN maps. Rules keep the original name.
            let korean = if scenario || mission.imported_world() {
                crate::translate::Tongue::message_korean()
            } else {
                Language::Ko
            };
            Some(Threat {
                key,
                name: [korean, Language::En].map(|lang| display(lang).to_owned()),
                resident: false,
            })
        };
        let resident_threat = move |npc: &Npc, distance| {
            let attitude = if npc.hostile {
                MonsterAttitude::Attack
            } else if world.is_player_ally(npc.id) {
                MonsterAttitude::Friend
            } else {
                MonsterAttitude::Ignore
            };
            // Keep old per-resident rules and ignored identities. A new
            // "human" rule also applies to neutral and friendly residents. A
            // player writes the name that the own screen shows.
            let names = [npc.name.as_str(), world.korean_resident_name(&npc.name)];
            if self.check_creature(HUMAN, &names, attitude, distance) != RuleState::Blacklisted {
                return None;
            }
            let key = IgnoredMonster {
                zone: npc.zone.clone(),
                name: npc.name.clone(),
                index: npc.id as usize,
            };
            (!self.ignored.contains(&key)).then(|| Threat {
                key,
                name: [Language::Ko, Language::En]
                    .map(|lang| lang.resident_name(world, &npc.name).to_owned()),
                resident: true,
            })
        };
        let distance = move |at: crt_core::Point| {
            if scenario {
                crt_core::look_distance(player, at)
            } else {
                player.x.abs_diff(at.x).max(player.y.abs_diff(at.y))
            }
        };
        let monsters = world.monsters().iter().filter_map(move |monster| {
            if monster.hp == 0 || !world.can_see_monster(monster) {
                return None;
            }
            monster_threat(
                zone,
                monster,
                world.monster_attitude(monster),
                distance(monster.position),
            )
        });
        let residents = world.npcs().filter_map(move |npc| {
            if !scenario || npc.zone != zone || npc.hp == 0 || !world.can_see(npc.position) {
                return None;
            }
            resident_threat(npc, distance(npc.position))
        });
        let neighbors = mission
            .scenario_maps()
            .into_iter()
            .flat_map(move |maps| world.visible_edge_creatures(maps))
            .filter_map(move |actor| match actor.subject {
                EdgeSubject::Monster {
                    zone,
                    monster,
                    attitude,
                } => monster_threat(zone, monster, attitude, actor.distance),
                EdgeSubject::Resident(npc) => resident_threat(npc, actor.distance),
            });
        monsters.chain(residents).chain(neighbors)
    }
}

/// Parse `"name|attitude|distance"` (trailing fields optional, defaulting to
/// `Any` and `0` = any distance).
fn parse_rule_input(input: &str) -> Result<(String, RuleAttitude, u16)> {
    let mut parts = input.splitn(3, '|');
    let name = parts.next().unwrap_or("").trim();
    ensure!(!name.is_empty(), "safe mode rule name must not be empty");
    let attitude = match parts.next() {
        Some(raw) => RuleAttitude::parse(raw)?,
        None => RuleAttitude::Any,
    };
    let distance = match parts.next().map(str::trim) {
        Some("") | None => 0,
        Some(raw) => raw
            .parse::<u16>()
            .map_err(|_| anyhow::anyhow!("invalid safe mode distance {raw:?}"))?,
    };
    Ok((name.to_owned(), attitude, distance))
}

/// Iterative case-insensitive wildcard match supporting `*`.
pub(crate) fn wildcard_match(text: &str, pattern: &str) -> bool {
    if pattern.is_empty() {
        return false;
    }
    let text: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let pat: Vec<char> = pattern.chars().flat_map(char::to_lowercase).collect();
    let (mut ti, mut pi) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut match_at = 0usize;
    while ti < text.len() {
        if pi < pat.len() && pat[pi] == text[ti] {
            ti += 1;
            pi += 1;
        } else if pi < pat.len() && pat[pi] == '*' {
            star = Some(pi);
            match_at = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            match_at += 1;
            ti = match_at;
        } else {
            return false;
        }
    }
    while pi < pat.len() && pat[pi] == '*' {
        pi += 1;
    }
    pi == pat.len()
}

/// Render the safe mode rules list panel in KO or EN (fits `56x21` and `80x24`).
pub(crate) fn list(session: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    if session.mission.scenario_world() {
        return manager(session, menu, language);
    }
    let tr = |ko, en| language.text(ko, en);
    let mode = &session.safe_mode;
    let status = if mode.enabled {
        tr("켜짐", "ON")
    } else {
        tr("꺼짐", "OFF")
    };
    let title = format!(
        "{}: {status} ({}: {})",
        tr("안전모드", "Safe mode"),
        tr("무시", "Ign"),
        mode.ignored.len()
    );
    let mut list = ListPanel::new("safe_mode", title);
    list.rows = mode
        .rules
        .iter()
        .enumerate()
        .map(|(i, rule)| {
            let kind = if rule.whitelist {
                tr("허용", "Allow")
            } else {
                tr("차단", "Block")
            };
            let dist = if rule.distance == 0 {
                tr("전체", "any").to_owned()
            } else {
                format!("<={}", rule.distance)
            };
            let att = rule.attitude.label(language);
            let mut row = PanelRow::new(
                (i + 1) as u64,
                [kind.to_owned(), att.to_owned(), dist.clone()],
            );
            row.detail = format!("{kind} {att} {dist} {}", rule.name);
            row
        })
        .collect();
    if !session.mission.phase.finished() {
        list.action(TOGGLE, tr("켜기/끄기", "Toggle"));
        list.action(ADD, tr("규칙 추가", "Add"));
        if !mode.rules.is_empty() {
            list.action(WHITELIST, tr("차단/허용", "Mode"));
            list.action(DELETE, tr("삭제", "Delete"));
        }
        if !mode.ignored.is_empty() {
            list.action(CLEAR_IGNORED, tr("무시 해제", "Clear"));
        }
    }
    list
}

/// `safemode::show`: one numbered rule per row with a column for each part.
fn manager(session: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let mode = &session.safe_mode;
    let title = if mode.enabled {
        tr("안전모드 켜짐", "Safe mode ON")
    } else {
        tr("안전모드 꺼짐", "Safe mode OFF")
    };
    let mut list = ListPanel::new(PANEL.id, title);
    list.switched = Some(mode.enabled);
    list.empty = Some(
        tr(
            "안전모드 관리자 현재 비활성 상태.\n기본 규칙이 적용됩니다. 활성화하려면 새 규칙을 추가하세요.",
            "Safe Mode manager currently inactive.\nDefault rules are used. Add a rule to activate.",
        )
        .into(),
    );
    for (rule, id) in mode.rules.iter().zip(1_u64..) {
        // BN shows no distance for an allowed creature. One that was given
        // here still counts, so it stays visible.
        let distance = if rule.whitelist && rule.distance == 0 {
            "---".to_owned()
        } else {
            rule.distance.to_string()
        };
        let list_name = if rule.whitelist {
            tr("허용", "Whitelist")
        } else {
            tr("금지", "Blacklist")
        };
        let attitude = rule.attitude.label(language).to_owned();
        let mut row = PanelRow::new(
            id,
            [
                id.to_string(),
                rule.name.clone(),
                attitude,
                distance,
                list_name.to_owned(),
            ],
        );
        row.tone = rule.disabled.then_some(Tone::Muted);
        row.detail = if rule.disabled {
            tr("비활성", "Disabled")
        } else {
            tr("활성", "Enabled")
        }
        .into();
        list.rows.push(row);
    }
    if session.mission.phase.finished() {
        return list;
    }
    list.whole_action(TOGGLE, tr("안전모드 켜기/끄기", "Switch safe mode"));
    list.whole_action(ADD, tr("규칙 추가", "Add rule"));
    list.whole_action(DEFAULTS, tr("기본 규칙 추가", "Add default rule"));
    let chosen = menu.row.unwrap_or(1).checked_sub(1);
    if chosen.is_some_and(|at| at < mode.rules.len() as u64) {
        list.action(NAME, tr("이름 변경", "Edit name"));
        list.action(ATTITUDE, tr("태도", "Attitude"));
        list.action(DISTANCE, tr("범위", "Distance"));
        list.action(WHITELIST, tr("금지/허용", "Blacklist/whitelist"));
        list.action(DELETE, tr("제거", "Remove"));
        list.action(COPY, tr("복사", "Copy"));
        list.action(ENABLE, tr("활성화", "Enable"));
        list.action(DISABLE, tr("비활성화", "Disable"));
        list.action(HIGHER, tr("우선순위 높이기", "Raise priority"));
        list.action(LOWER, tr("우선순위 낮추기", "Lower priority"));
    }
    if !mode.ignored.is_empty() {
        let label = tr("무시한 적 잊기", "Forget ignored enemies");
        list.whole_action(CLEAR_IGNORED, format!("{label} ({})", mode.ignored.len()));
    }
    list
}

/// BN keeps the changed rule under the cursor, also after it moves.
pub(crate) fn next_row(mode: &SafeMode, row: u64, deed: &Deed) -> u64 {
    let last = mode.rules.len() as u64;
    match deed {
        Deed::Text { field, .. } if field == RULE_FIELD => last + 1,
        Deed::Act(COPY | DEFAULTS) => last + 1,
        Deed::Act(DELETE) => row.min(last.saturating_sub(1)),
        // `MOVE_RULE_UP` ('+') moves the rule down the list: the last match wins.
        Deed::Act(HIGHER) => row.saturating_add(1).min(last),
        Deed::Act(LOWER) => row.saturating_sub(1).max(1),
        _ => row,
    }
}

/// The actions that BN's manager has beyond the first version of this panel.
fn manage(mode: &mut SafeMode, row: u64, deed: &Deed) -> Result<Step> {
    if *deed == Deed::Act(DEFAULTS) {
        ensure!(row == 0, "the default rule belongs to the whole list");
        mode.add_rule("*", RuleAttitude::Hostile, 0, false)?;
        return Ok(Step::Changed);
    }
    let at = row
        .checked_sub(1)
        .and_then(|at| usize::try_from(at).ok())
        .filter(|&at| at < mode.rules.len())
        .ok_or_else(|| anyhow::anyhow!("no such safe mode rule"))?;
    let next = next_row(mode, row, deed);
    let rule = &mut mode.rules[at];
    match deed {
        Deed::Act(NAME) => {
            return Ok(Step::Text {
                field: NAME_FIELD,
                label: ("안전모드 규칙", "Safe Mode Rule"),
                text: rule.name.clone(),
                limit: MAX_PATTERN_LEN,
            })
        }
        Deed::Act(DISTANCE) => {
            return Ok(Step::Text {
                field: DISTANCE_FIELD,
                label: (
                    "작동 범위 (0=최대 시야범위)",
                    "Proximity Distance (0=max view distance)",
                ),
                text: rule.distance.to_string(),
                limit: 3,
            })
        }
        Deed::Text { field, text } if field == NAME_FIELD => {
            let name = text.trim();
            if name.is_empty() || name == rule.name {
                return Ok(Step::Free);
            }
            Rule::validate_name(name)?;
            rule.name = name.to_owned();
        }
        Deed::Text { field, text } if field == DISTANCE_FIELD => {
            // BN reads an empty answer as the default of its option, 0.
            let distance = match text.trim() {
                "" => 0,
                text => text.parse::<u16>()?,
            };
            ensure!(distance <= MAX_DISTANCE, "the distance is too large");
            if distance == rule.distance {
                return Ok(Step::Free);
            }
            rule.distance = distance;
        }
        Deed::Act(ATTITUDE) => rule.attitude = rule.attitude.next(),
        Deed::Act(key @ (ENABLE | DISABLE)) => {
            let disabled = *key == DISABLE;
            if rule.disabled == disabled {
                return Ok(Step::Free);
            }
            rule.disabled = disabled;
        }
        Deed::Act(COPY) => {
            let rule = rule.clone();
            ensure!(mode.rules.len() < MAX_RULES, "too many safe mode rules");
            mode.rules.push(rule);
        }
        Deed::Act(HIGHER | LOWER) => {
            if next == row {
                return Ok(Step::Free);
            }
            mode.rules.swap(at, usize::try_from(next)? - 1);
        }
        _ => bail!("no such action in safe mode"),
    }
    Ok(Step::Changed)
}

pub(crate) fn toggle(game: &mut Session) -> Step {
    game.safe_mode.enabled = !game.safe_mode.enabled;
    let (ko, en) = if game.safe_mode.enabled {
        ("안전모드 활성화!", "Safe mode ON!")
    } else {
        ("안전모드 비활성화!", "Safe mode OFF!")
    };
    game.tell(Message::new(Tone::Info, ko, en));
    Step::Changed
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    ensure!(
        game.mission.world.in_wave(gates::UI_SAFE_MODE),
        "safe mode requires newer rules"
    );
    ensure!(!game.mission.phase.finished(), "the game has ended");
    match deed {
        Deed::Act(key @ (IGNORE_SEEN | ALLOW_SEEN)) => {
            ensure!(
                game.mission.scenario_world() && row == 0,
                "no enemy to acknowledge"
            );
            let (enemy, _) = game
                .safe_mode
                .threat(&game.mission)
                .ok_or_else(|| anyhow::anyhow!("no visible threat"))?;
            let (ko, en) = if *key == ALLOW_SEEN {
                ensure!(!game.safe_mode.rules.is_empty(), "no custom rules");
                game.safe_mode
                    .add_rule(&enemy.name, RuleAttitude::Any, 0, true)?;
                (
                    "대상을 안전모드 허용 목록에 추가했습니다.",
                    "Creature whitelisted.",
                )
            } else {
                // A single apostrophe acknowledges the whole group in sight,
                // never another unseen member of the same monster type.
                let seen: BTreeSet<_> = game
                    .safe_mode
                    .visible_threats(&game.mission)
                    .map(|threat| threat.key)
                    .take(MAX_IGNORED + 1)
                    .collect();
                ensure!(
                    game.safe_mode.ignored.len() + seen.len() <= MAX_IGNORED,
                    "too many ignored creatures"
                );
                game.safe_mode.ignored.extend(seen);
                ("적 무시!", "Ignoring enemy!")
            };
            game.tell(Message::new(Tone::Info, ko, en));
            Ok(Step::Changed)
        }
        Deed::Act(TOGGLE) => Ok(toggle(game)),
        Deed::Act(ADD) => Ok(Step::Text {
            field: RULE_FIELD,
            label: ("규칙 (이름|태도|거리)", "Rule (name|attitude|dist)"),
            text: String::new(),
            limit: MAX_PATTERN_LEN + 24,
        }),
        Deed::Text { field, text } if field == RULE_FIELD => {
            let (name, attitude, distance) = parse_rule_input(text)?;
            game.safe_mode.add_rule(&name, attitude, distance, false)?;
            Ok(Step::Changed)
        }
        Deed::Act(WHITELIST) => {
            let idx = row
                .checked_sub(1)
                .and_then(|i| usize::try_from(i).ok())
                .filter(|&i| i < game.safe_mode.rules.len())
                .ok_or_else(|| anyhow::anyhow!("no such safe mode rule"))?;
            game.safe_mode.rules[idx].whitelist = !game.safe_mode.rules[idx].whitelist;
            Ok(Step::Changed)
        }
        Deed::Act(DELETE) => {
            let idx = row
                .checked_sub(1)
                .and_then(|i| usize::try_from(i).ok())
                .filter(|&i| i < game.safe_mode.rules.len())
                .ok_or_else(|| anyhow::anyhow!("no such safe mode rule"))?;
            game.safe_mode.rules.remove(idx);
            Ok(Step::Changed)
        }
        Deed::Act(CLEAR_IGNORED) => {
            game.safe_mode.ignored.clear();
            Ok(Step::Changed)
        }
        _ if game.mission.scenario_world() => manage(&mut game.safe_mode, row, deed),
        _ => bail!("no such action in safe mode"),
    }
}

/// Only an exact Any rule can be removed, even at capacity. Catalog names
/// containing editor separators or wildcards must never create a broader rule.
#[test]
fn nearby_creature_rule_removes_the_first_exact_match_even_at_capacity() {
    let mut mode = SafeMode::default();
    assert!(mode.nearby_rule_for("zombie").is_none());
    mode.add_rule("zomb*", RuleAttitude::Any, 0, true).unwrap();
    mode.add_rule("zombie", RuleAttitude::Hostile, 0, false)
        .unwrap();
    assert!(
        matches!(mode.nearby_rule_for("zombie"), Some(NearbyRule::Add(name)) if name == "zombie")
    );
    for invalid in [
        "",
        " ",
        " zombie",
        "zombie|any|1",
        "zomb*",
        "bad\nname",
        &"z".repeat(MAX_PATTERN_LEN + 1),
    ] {
        assert!(mode.nearby_rule_for(invalid).is_none());
    }
    mode.add_rule("ZOmBiE", RuleAttitude::Any, 4, true).unwrap();
    mode.add_rule("zombie", RuleAttitude::Any, 0, false)
        .unwrap();
    while mode.rules.len() < MAX_RULES {
        mode.add_rule("other", RuleAttitude::Any, 0, false).unwrap();
    }
    assert!(mode.nearby_rule_for("wolf").is_none());
    assert_eq!(
        mode.nearby_rule_for("zombie").unwrap().record(),
        (3, Deed::Act(DELETE))
    );
}

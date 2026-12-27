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
/// Shared text field identifier for adding a rule.
const RULE_FIELD: &str = "rule";

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "safe_mode",
    key: None,
    label: ("안전 모드", "Safe mode"),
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
            "hostile" | "attack" | "h" | "적대" => Ok(Self::Hostile),
            "neutral" | "n" | "중립" => Ok(Self::Neutral),
            "friendly" | "friend" | "f" | "우호" => Ok(Self::Friendly),
            other => bail!("unknown safe mode attitude {other:?}"),
        }
    }

    fn label(self, language: Language) -> &'static str {
        match self {
            Self::Any => language.text("전체", "Any"),
            Self::Hostile => language.text("적대", "Hostile"),
            Self::Neutral => language.text("중립", "Neutral"),
            Self::Friendly => language.text("우호", "Friendly"),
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
}

impl Rule {
    fn validate(&self) -> Result<()> {
        ensure!(
            !self.name.trim().is_empty(),
            "safe mode rule name must not be empty"
        );
        ensure!(
            self.name.len() <= MAX_PATTERN_LEN,
            "safe mode rule name is too long"
        );
        ensure!(
            !self.name.chars().any(char::is_control),
            "safe mode rule name contains control characters"
        );
        Ok(())
    }

    fn matches(&self, name: &str, attitude: MonsterAttitude, distance: u16) -> bool {
        wildcard_match(name, &self.name)
            && self.attitude.matches(attitude)
            && (self.distance == 0 || distance <= self.distance)
    }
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
    /// BN's SAFEMODE option defaults to true. A resumed session restores
    /// its own value, including older saves where an absent field means off.
    pub(crate) fn at_start(mission: &Mission) -> Self {
        Self {
            enabled: mission.scenario_world() && mission.world.in_wave(gates::UI_SAFE_MODE),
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
        if self.rules.is_empty() {
            return if attitude == MonsterAttitude::Attack {
                RuleState::Blacklisted
            } else {
                RuleState::None
            };
        }
        let mut state = RuleState::None;
        for rule in &self.rules {
            if rule.matches(name, attitude, distance) {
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
            if wildcard_match(sound_name, &rule.name) && proximity >= rule.distance {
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
        self.visible_threats(mission).next()
    }

    fn visible_threats<'a>(
        &'a self,
        mission: &'a Mission<'_>,
    ) -> impl Iterator<Item = (IgnoredMonster, Message)> + 'a {
        let world = &mission.world;
        let player = world.player();
        let zone = world.active_zone();
        let data = world.map().catalog();
        let scenario = world.scenario_origin().is_some();
        let warning = move |ko: &str, en: &str| {
            let (ko, en) = if scenario {
                (
                    format!("안전 모드 · {ko} 발견!  ' 무시  ! 끄기"),
                    format!("Safe mode: spotted {en}!  ' Ignore  ! Disable"),
                )
            } else {
                (
                    format!("안전 모드: {ko} 발견!"),
                    format!("Safe mode: spotted {en}!"),
                )
            };
            Message::new(Tone::Danger, &ko, &en)
        };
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
            Some((key, warning(display(Language::Ko), display(Language::En))))
        };
        let resident_threat = move |npc: &Npc, distance| {
            if !npc.hostile {
                return None;
            }
            if self.check_monster(&npc.name, MonsterAttitude::Attack, distance)
                != RuleState::Blacklisted
            {
                return None;
            }
            let key = IgnoredMonster {
                zone: npc.zone.clone(),
                name: npc.name.clone(),
                index: npc.id as usize,
            };
            (!self.ignored.contains(&key)).then(|| {
                (
                    key,
                    warning(
                        Language::Ko.resident_name(&npc.name),
                        Language::En.resident_name(&npc.name),
                    ),
                )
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
                monster.attitude(player),
                distance(monster.position),
            )
        });
        let residents = world.npcs().filter_map(move |npc| {
            if !scenario
                || npc.zone != zone
                || npc.hp == 0
                || !npc.hostile
                || !world.can_see(npc.position)
            {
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
pub(crate) fn list(session: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let mode = &session.safe_mode;
    let status = if mode.enabled {
        tr("켜짐", "ON")
    } else {
        tr("꺼짐", "OFF")
    };
    let title = format!(
        "{}: {status} ({}: {})",
        tr("안전 모드", "Safe mode"),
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
                    "대상을 안전 모드 허용 목록에 추가했습니다.",
                    "Creature whitelisted.",
                )
            } else {
                // A single apostrophe acknowledges the whole group in sight,
                // never another unseen member of the same monster type.
                let seen: BTreeSet<_> = game
                    .safe_mode
                    .visible_threats(&game.mission)
                    .map(|(key, _)| key)
                    .take(MAX_IGNORED + 1)
                    .collect();
                ensure!(
                    game.safe_mode.ignored.len() + seen.len() <= MAX_IGNORED,
                    "too many ignored creatures"
                );
                game.safe_mode.ignored.extend(seen);
                ("적을 무시합니다.", "Ignoring enemy!")
            };
            game.tell(Message::new(Tone::Plain, ko, en));
            Ok(Step::Changed)
        }
        Deed::Act(TOGGLE) => {
            game.safe_mode.enabled = !game.safe_mode.enabled;
            Ok(Step::Changed)
        }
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
        _ => bail!("no such action in safe mode"),
    }
}

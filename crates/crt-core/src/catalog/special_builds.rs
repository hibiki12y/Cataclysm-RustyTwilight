//! Constructions that name a C++ handler of BN which CRT runs. They are kept
//! apart from [`Catalog::constructions`], so that the menu numbers and the
//! site fingerprint of older games do not change.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use serde_json::Value;

use super::{settlement::Construction, Catalog};
use crate::{fingerprint::Fingerprint, RampKind, StairKind};

/// What the `pre_special` and `post_special` of a construction ask for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BuildSpecial {
    /// `check_support`.
    Support,
    /// `check_ceiling`.
    Ceiling,
    /// `check_empty_up_OK`, the frame of wooden stairs.
    HalfStairs,
    Stairs(StairKind),
    /// The second value says that `pre_special` also asks `check_empty`.
    Ramp(RampKind, bool),
    Firewood,
    PracticeTarget,
    Curtains,
    ExtractDirt,
    TrunkPlank,
    Grave,
}

impl BuildSpecial {
    fn of(pre: Option<&str>, post: Option<&str>) -> Option<Self> {
        if let Some(kind) = StairKind::from_special(pre, post) {
            return Some(Self::Stairs(kind));
        }
        if let Some((kind, empty)) = RampKind::from_special(pre, post) {
            return Some(Self::Ramp(kind, empty));
        }
        match (pre, post) {
            (Some("check_support"), None) => Some(Self::Support),
            (Some("check_ceiling"), None) => Some(Self::Ceiling),
            (Some("check_empty_up_OK"), None) => Some(Self::HalfStairs),
            (Some("check_no_trap"), Some("done_mark_firewood")) => Some(Self::Firewood),
            (Some("check_no_trap"), Some("done_mark_practice_target")) => {
                Some(Self::PracticeTarget)
            }
            (None, Some("done_window_curtains")) => Some(Self::Curtains),
            (None, Some("done_extract_maybe_revert_to_dirt")) => Some(Self::ExtractDirt),
            (None, Some("done_trunk_plank")) => Some(Self::TrunkPlank),
            (None, Some("done_grave")) => Some(Self::Grave),
            _ => None,
        }
    }

    fn asks_empty(self) -> bool {
        matches!(self, Self::HalfStairs | Self::Ramp(_, true))
    }
}

/// Read the handled constructions of all records.
pub(super) fn resolve(rows: &[(String, Value)]) -> Result<BTreeMap<String, Construction>> {
    let dark: BTreeSet<&str> = rows
        .iter()
        .filter(|(_, r)| r.get("abstract").is_none() && r["dark_craftable"] == true)
        .filter_map(|(_, r)| r["group"].as_str())
        .collect();
    let mut builds = BTreeMap::new();
    for (id, row) in rows {
        let pre = row["pre_special"].as_str().filter(|s| !s.is_empty());
        let post = row["post_special"].as_str().filter(|s| !s.is_empty());
        let Some(special) = BuildSpecial::of(pre, post) else {
            continue;
        };
        if row.get("abstract").is_some() {
            continue;
        }
        let mut build = Construction::parse(row.clone(), special.asks_empty())?;
        build.rules.special = Some(special);
        build.rules.dark_group = dark.contains(build.rules.group.as_str());
        builds.insert(id.clone(), build);
    }
    Ok(builds)
}

impl Catalog {
    pub fn special_build(&self, id: &str) -> Option<&Construction> {
        self.special_builds.get(id)
    }

    pub fn special_builds(&self) -> impl Iterator<Item = &Construction> {
        self.special_builds.values()
    }

    /// Extend the site rules by these constructions.
    pub(crate) fn special_build_hash(&self, rules: u64) -> Result<u64> {
        if self.special_builds.is_empty() {
            return Ok(rules);
        }
        let mut hash = Fingerprint::new();
        hash.record(&("special builds", rules, &self.special_builds))?;
        for plan in self.special_builds() {
            let r = &plan.rules;
            hash.record(&(
                format!("{:?}", r.special),
                &r.group,
                r.needs_diggable,
                r.dark_craftable,
                r.dark_group,
                &r.deny_flags,
                r.keep_items,
                &r.byproducts,
                r.malformed,
            ))?;
        }
        Ok(hash.finish())
    }
}

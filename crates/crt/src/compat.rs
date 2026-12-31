//! Select BN inputs explicitly. A checkpoint can name data dependencies,
//! but never a filesystem path or permission to execute a Lua entry point.
mod notice;
mod warnings;
mod world_mods;

use std::{
    collections::BTreeSet,
    ffi::OsString,
    path::{Path, PathBuf},
};

use anyhow::{ensure, Context, Result};
use crt_core::{
    mods::{ModIndex, ModPlan},
    BnSave, Catalog,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{checkpoint::Checkpoint, mission::Mission, print_ids, view::Language};
pub(crate) use notice::{excluded_text, translate, Notice};
use notice::{silent_scripts, Origin, Searched};
pub(crate) use warnings::import_warning;
use world_mods::WorldMods;
pub(crate) use world_mods::CORE;

#[derive(Default)]
pub(crate) struct Options {
    pub mods: Option<Vec<String>>,
    pub lua: Option<Vec<String>>,
    pub root: Option<PathBuf>,
    pub obsolete: bool,
    pub lua_training: bool,
    pub import: Option<PathBuf>,
    pub world: bool,
}

/// The mods to load and what the player should know about them.
pub(crate) struct Choice {
    pub plan: Option<ModPlan>,
    pub notices: Vec<Notice>,
}

impl Choice {
    /// Standard output stays free for the replay report.
    pub fn print(&self, options: &Options, language: Language) {
        let source = if options.import.is_some() {
            language.text("BN 가져오기", "BN import")
        } else {
            language.text("모드", "Mods")
        };
        for notice in &self.notices {
            eprintln!("{source}: {}", notice.text(language));
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Compatibility {
    pub imported: Option<BnSave>,
    mods: Option<Selection>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    ids: Vec<String>,
    hash: u64,
    lua_ids: Vec<String>,
    lua_hash: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    lua_training: bool,
}

impl Compatibility {
    /// These scripts already passed explicit approval for the live session.
    /// Never use ids from the candidate slot to authorize its own scripts.
    pub fn approved_scripts(&self) -> &[String] {
        self.mods.as_ref().map_or(&[], |m| m.lua_ids.as_slice())
    }

    /// The mods of the game in their load order. A game without a plan has
    /// none, which is not the same as one that names only the core.
    pub fn mod_ids(&self) -> Option<&[String]> {
        self.mods.as_ref().map(|m| m.ids.as_slice())
    }
}

pub(crate) fn validate_ids(ids: &[String]) -> Result<(), Notice> {
    let mut seen = BTreeSet::new();
    for id in ids {
        let valid = !id.is_empty()
            && id.len() <= 256
            && !id.starts_with('-')
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'+'));
        if !valid {
            return Err(Notice {
                ko: format!("모드 ID {id:?}은(는) 쓸 수 없습니다"),
                en: format!("invalid mod id {id:?}"),
            });
        }
        if !seen.insert(id) {
            return Err(Notice {
                ko: format!("모드 ID {id}이(가) 두 번 있습니다"),
                en: format!("duplicate mod id {id}"),
            });
        }
    }
    Ok(())
}

pub fn ids(flag: &str, arg: Option<OsString>) -> Result<Vec<String>, Notice> {
    let value = arg
        .and_then(|v| v.into_string().ok())
        .filter(|v| !v.starts_with("--"))
        .ok_or_else(|| Notice {
            ko: format!("{flag} 뒤에 모드 ID가 필요합니다"),
            en: format!("{flag} requires a mod id"),
        })?;
    let ids = value.split(',').map(str::to_owned).collect::<Vec<_>>();
    validate_ids(&ids)?;
    Ok(ids)
}

fn check_approval(plan: &ModPlan, approved: &[String], language: Language) -> Result<()> {
    let outside = approved
        .iter()
        .filter(|id| !plan.ids().any(|active| active == *id))
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    if outside.is_empty() {
        return Ok(());
    }
    Err(Notice {
        ko: format!(
            "--lua-mods의 모드는 불러올 모드에 있어야 합니다. --mods로 {outside}을(를) 고르세요"
        ),
        en: format!("--lua-mods must be part of the active mod plan. Select {outside} with --mods"),
    }
    .refusal(language))
}

impl Options {
    pub fn directory(&self, data_dir: &Path) -> Result<PathBuf> {
        if let Some(root) = &self.root {
            return root
                .canonicalize()
                .with_context(|| root.display().to_string());
        }
        Ok(data_dir
            .canonicalize()?
            .parent()
            .context("missing parent of BN data")?
            .join("mods"))
    }

    pub fn index(&self, directory: &Path, language: Language) -> Result<ModIndex> {
        ModIndex::discover(directory).with_context(|| {
            let searched = self.searched(directory, Origin::Chosen);
            searched.unreadable().text(language).to_owned()
        })
    }

    /// Every mod that a new world can have.
    pub fn installed(&self, data_dir: &Path, language: Language) -> Result<ModIndex> {
        self.index(&self.directory(data_dir)?, language)
    }

    fn searched<'a>(&self, directory: &'a Path, origin: Origin) -> Searched<'a> {
        Searched {
            directory,
            named: self.root.is_some(),
            origin,
        }
    }

    pub fn describe(&self, data_dir: &Path, id: Option<&str>, language: Language) -> Result<()> {
        if self.mods.is_some() {
            return Err(Notice::new(
                "모드 조회와 --mods는 함께 쓸 수 없습니다",
                "choose a mod query or --mods",
            )
            .refusal(language));
        }
        let directory = self.directory(data_dir)?;
        let index = self.index(&directory, language)?;
        if let Some(id) = id {
            let plan = if self.obsolete {
                index.resolve_existing(&[id])
            } else {
                index.resolve(&[id])
            }
            .map_err(|e| {
                let searched = self.searched(&directory, Origin::Chosen);
                searched.explain(&e).refusal(language)
            })?;
            let info = index.entries().get(id).context("missing mod metadata")?;
            let report = json!({
                "mod": info, "order": plan.ids().collect::<Vec<_>>(), "audit": info.audit()?
            });
            println!("{report}");
        } else {
            print_ids(
                index
                    .entries()
                    .values()
                    .filter(|m| self.obsolete || !m.obsolete)
                    .map(|m| m.id.as_str()),
            )?;
        }
        Ok(())
    }

    /// Order of precedence: --mods, the mods of the save, the mods of the
    /// imported world, and last the mods that --lua-mods names.
    pub fn choose(
        &self,
        data_dir: &Path,
        saved: Option<&Checkpoint>,
        language: Language,
    ) -> Result<Choice> {
        let refuse = |ko: &str, en: &str| Notice::new(ko, en).refusal(language);
        let selection = saved
            .and_then(|s| s.compatibility.as_ref())
            .and_then(|c| c.mods.as_ref());
        let approved = self.lua.as_deref().unwrap_or_default();
        let scripted = !approved.is_empty() || selection.is_some_and(|m| !m.lua_ids.is_empty());
        if scripted && !cfg!(feature = "lua") {
            return Err(refuse(
                "--lua-mods를 쓰려면 --features lua로 빌드해야 합니다",
                "--lua-mods requires a build with --features lua",
            ));
        }
        if saved.is_some() {
            if selection.map_or(&[][..], |m| m.lua_ids.as_slice()) != approved {
                return Err(refuse(
                    "이어서 하려면 저장할 때와 같은 --lua-mods 목록이 필요합니다",
                    "restore requires the same explicit --lua-mods selection",
                ));
            }
            if selection.is_none() && self.mods.is_some() {
                return Err(refuse(
                    "저장한 게임의 모드는 바꿀 수 없습니다",
                    "cannot change saved mods",
                ));
            }
        }
        let mut notices = vec![];
        let world = match &self.import {
            Some(path) => match WorldMods::read(path, || self.directory(data_dir)) {
                // An explicit list also works beside a damaged one.
                Err(e) if self.mods.is_some() => {
                    notices.push(Notice {
                        ko: format!("--mods를 월드의 모드와 비교할 수 없습니다: {e:#}"),
                        en: format!("cannot compare --mods with the world: {e:#}"),
                    });
                    None
                }
                world => world.with_context(|| {
                    language.text(
                        "월드의 모드 목록을 읽을 수 없습니다. --mods로 모드를 고르세요",
                        "cannot read the mod list of the world. Choose the mods with --mods instead",
                    )
                })?,
            },
            None => None,
        };
        if let Some(world) = world.as_ref().filter(|_| self.mods.is_none()) {
            // Without mods the world plays exactly like one without a list.
            if !world.is_core_only() || self.lua.is_some() || self.root.is_some() || self.obsolete {
                let directory = self.directory(data_dir)?;
                let index = self.index(&directory, language)?;
                let plan = world.resolve(&index).map_err(|e| {
                    let searched = self.searched(&directory, Origin::World);
                    searched.explain(&e).refusal(language)
                })?;
                validate_ids(&plan.ids().map(str::to_owned).collect::<Vec<_>>())
                    .map_err(|e| e.refusal(language))?;
                check_approval(&plan, approved, language)?;
                notices.extend(world.applied(&index, &plan));
                notices.extend(silent_scripts(&plan, approved, false));
                return Ok(Choice {
                    plan: Some(plan),
                    notices,
                });
            }
        }
        let requested = self
            .mods
            .as_ref()
            .or_else(|| selection.map(|m| &m.ids))
            .or(self.lua.as_ref());
        let Some(requested) = requested else {
            if self.root.is_some() || self.obsolete {
                return Err(refuse(
                    "--mods-dir와 --include-obsolete는 모드를 고르거나 조회할 때만 쓸 수 있습니다",
                    "--mods-dir and --include-obsolete require a mod selection or query",
                ));
            }
            return Ok(Choice {
                plan: None,
                notices,
            });
        };
        let directory = self.directory(data_dir)?;
        let index = self.index(&directory, language)?;
        let ids = requested.iter().map(String::as_str).collect::<Vec<_>>();
        let plan = if self.obsolete || selection.is_some() {
            index.resolve_existing(&ids)
        } else {
            index.resolve(&ids)
        }
        .map_err(|e| {
            let origin = if selection.is_some() && self.mods.is_none() {
                Origin::Save
            } else {
                Origin::Chosen
            };
            let searched = self.searched(&directory, origin);
            searched.explain(&e).refusal(language)
        })?;
        if let Some(selection) = selection {
            if !plan.ids().eq(selection.ids.iter().map(String::as_str)) {
                return Err(refuse(
                    "저장한 게임과 모드의 순서나 의존 관계가 다릅니다",
                    "changed saved mod order or dependencies",
                ));
            }
        }
        check_approval(&plan, approved, language)?;
        notices.extend(world.and_then(|w| w.difference(&index, &plan)));
        if selection.is_none() {
            notices.extend(silent_scripts(&plan, approved, true));
        }
        Ok(Choice {
            plan: Some(plan),
            notices,
        })
    }

    /// Add the artifacts of a BN world to the catalog. An import reads them
    /// beside the BN save, a resumed game from its own save.
    pub fn add_artifacts(
        &self,
        data: &mut Catalog,
        saved: Option<&crate::checkpoint::Checkpoint>,
    ) -> Result<()> {
        if let Some(checkpoint) = saved {
            let imported = checkpoint.compatibility.as_ref();
            let imported = imported.and_then(|setup| setup.imported.as_ref());
            return data.add_artifacts(imported.map_or(&[][..], BnSave::artifacts));
        }
        match &self.import {
            Some(path) => data.add_artifacts(&Catalog::read_artifact_file(path)?),
            None => Ok(()),
        }
    }

    pub fn read_import(&self, data: &Catalog) -> Result<Option<BnSave>> {
        self.import
            .as_deref()
            .map(|path| {
                ensure!(
                    path.symlink_metadata()?.is_file(),
                    "expected a regular BN save file"
                );
                if self.world {
                    BnSave::load_world(path, data)
                } else {
                    BnSave::load(path, data)
                }
            })
            .transpose()
    }

    pub fn setup(
        &self,
        data: &Catalog,
        plan: Option<&ModPlan>,
        imported: Option<BnSave>,
    ) -> Result<Option<Compatibility>> {
        let mods = if let Some(plan) = plan {
            let ids = plan.ids().map(str::to_owned).collect::<Vec<_>>();
            validate_ids(&ids)?;
            Some(Selection {
                ids,
                hash: data.mod_hash().context("missing mod fingerprint")?,
                lua_ids: self.lua.clone().unwrap_or_default(),
                lua_hash: None,
                lua_training: self.lua_training,
            })
        } else {
            None
        };
        Ok((imported.is_some() || mods.is_some()).then_some(Compatibility { imported, mods }))
    }
}

/// Both direct play and the graphical title screen must resolve the same
/// maps, including the selected mods' starting locations and buildings.
pub fn start_maps(
    data_dir: &Path,
    plan: Option<&ModPlan>,
) -> Result<(Catalog, crt_core::MapLibrary)> {
    match plan {
        Some(plan) => {
            let pair = plan.load_with_start_maps()?;
            check_core(&pair.0, data_dir)?;
            Ok(pair)
        }
        None => Catalog::load_with_start_maps(data_dir).context(crate::DATA_HINT),
    }
}

pub fn check_core(data: &Catalog, data_dir: &Path) -> Result<()> {
    if data.source() == Some(data_dir.canonicalize()?.as_path()) {
        return Ok(());
    }
    Err(Notice::new(
        "기본 모드의 데이터가 --data-dir와 다릅니다",
        "the mod core does not match --data-dir",
    )
    .into())
}

impl Compatibility {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.imported.is_some() || self.mods.is_some(),
            "empty compatibility settings"
        );
        if let Some(save) = &self.imported {
            save.validate()?;
        }
        if let Some(m) = &self.mods {
            validate_ids(&m.ids)?;
            validate_ids(&m.lua_ids)?;
            ensure!(
                !m.ids.is_empty()
                    && m.lua_ids.is_empty() == m.lua_hash.is_none()
                    && (!m.lua_training
                        || m.lua_ids.iter().any(|id| id == "lua_special_attack_demo"))
                    && m.lua_ids.iter().all(|id| m.ids.contains(id)),
                "invalid saved mod selection"
            );
        }
        Ok(())
    }

    pub fn report(&self, game: &Mission, state: &mut serde_json::Value) {
        if let Some(save) = &self.imported {
            state["bn_import"] = json!({
                "version":save.version(), "name":save.name(),
                "position":save.position(), "warnings":save.warnings()
            });
            if let Some(dose) = save.radiation() {
                state["bn_import"]["radiation"] = json!(dose);
            }
            if let Some(info) = save.mission_info() {
                state["bn_import"]["missions"] = info;
            }
            if let Some(lesson) = save.native_lesson() {
                state["bn_import"]["lesson"] = json!(lesson);
            }
            if let Some(study) = save.spell_study() {
                state["bn_import"]["spell_study"] = json!(study);
            }
            if let Some(mut info) = save.world_info() {
                if !game.world.traps_enabled() {
                    info.as_object_mut()
                        .expect("BN world report")
                        .remove("traps");
                }
                state["bn_import"]["world"] = info;
            }
        }
        if let Some(mods) = &self.mods {
            state["mods"] = json!(mods);
            if mods.lua_hash.is_some() {
                state["speed"] = json!(game.world.speed());
                #[cfg(feature = "lua")]
                {
                    state["lua_messages"] = json!(game.world.lua_messages().collect::<Vec<_>>());
                    if let Some(progress) = game.world.lua_rpg() {
                        state["lua_rpg"] = json!(progress);
                    }
                    if let Some(menu) = game.world.lua_start_menu() {
                        state["lua_menu"] = json!(menu);
                    }
                }
            }
        }
    }
}

/// Call this before Session::new so a restart uses the same initial state.
pub fn activate(
    game: &mut Mission,
    data: &Catalog,
    setup: Option<Compatibility>,
    approved: &[String],
) -> Result<()> {
    activate_with_maps(game, data, setup, approved, None)
}

/// Like [`activate`], and also attaches approved mods' `mapgen_functions` to
/// `maps` when present (or clears any previous attachment otherwise).
pub fn activate_with_maps(
    game: &mut Mission,
    data: &Catalog,
    setup: Option<Compatibility>,
    approved: &[String],
    maps: Option<&crt_core::MapLibrary>,
) -> Result<()> {
    activate_inner(game, data, setup, approved, maps, false)
}

/// Like [`activate_with_maps`], for restoring a saved campaign without
/// re-firing new-character `on_gain` callbacks before `restore_snapshot`.
pub fn restore_with_maps(
    game: &mut Mission,
    data: &Catalog,
    setup: Option<Compatibility>,
    approved: &[String],
    maps: Option<&crt_core::MapLibrary>,
) -> Result<()> {
    activate_inner(game, data, setup, approved, maps, true)
}

fn activate_inner(
    game: &mut Mission,
    data: &Catalog,
    mut setup: Option<Compatibility>,
    approved: &[String],
    maps: Option<&crt_core::MapLibrary>,
    restoring: bool,
) -> Result<()> {
    #[cfg(not(feature = "lua"))]
    let _ = (maps, restoring);
    #[cfg(feature = "lua")]
    if let Some(maps) = maps {
        maps.attach_mapgen(None, None);
    }
    let mut mods = setup.as_mut().and_then(|c| c.mods.as_mut());
    let fits = match (&mut mods, data.mod_hash()) {
        (None, None) => true,
        (Some(m), Some(hash)) => {
            // A new release changes the data. A save goes on with it if it has
            // the same mods in the same order, like one without mods. Scripts
            // keep a state that only the same files understand.
            let ids = data.mods().iter().map(|info| info.id.as_str());
            let fits = m.hash == hash
                || (game.world.in_wave(crt_core::gates::UI_WORLD_SETUP)
                    && m.lua_ids.is_empty()
                    && ids.eq(m.ids.iter()));
            m.hash = hash;
            fits
        }
        _ => false,
    };
    if !fits {
        return Err(Notice::new(
            "저장한 뒤에 모드나 BN 데이터가 바뀌었습니다. 저장할 때와 같은 파일이 필요합니다",
            "the mods or the BN data changed after the game was saved and need the same files again \
             (mod data fingerprint mismatch)",
        )
        .into());
    }
    ensure!(
        mods.as_ref().map_or(&[][..], |m| m.lua_ids.as_slice()) == approved,
        "restore requires the same explicit --lua-mods selection"
    );
    if !approved.is_empty() {
        #[cfg(not(feature = "lua"))]
        anyhow::bail!("--lua-mods requires a build with --features lua");
        #[cfg(feature = "lua")]
        {
            let selection = mods.context("Lua requires a mod selection")?;
            let ids = approved.iter().map(String::as_str).collect::<Vec<_>>();
            let runtime = if game.world.trap_effects_enabled() && ids.contains(&"bn") {
                data.start_lua_checked_for_traps(&ids, selection.lua_hash)?
            } else {
                data.start_lua_checked(&ids, selection.lua_hash)?
            };
            if runtime.requires_vehicles() && !game.world.vehicles_enabled() {
                game.world.enable_vehicles(
                    data.vehicle_catalog()?,
                    game.calendar().unwrap_or_default(),
                )?;
            }
            if restoring {
                game.world.enable_lua_for_restore(&runtime)?;
            } else {
                game.world.enable_lua(&runtime)?;
            }
            if let Some(maps) = maps {
                maps.attach_mapgen(Some(&runtime), game.world.wave());
                for line in maps.take_mapgen_notices() {
                    game.world.add_lua_notice(line);
                }
            }
            if game
                .campaign
                .as_ref()
                .is_some_and(|c| c.rules >= crate::mission::CampaignRules::LinkedDevices)
            {
                game.world.link_lua_devices(
                    game.valley.as_ref().map(|v| &v.region),
                    game.campaign
                        .as_ref()
                        .and_then(|c| c.stairs())
                        .map(|s| s.down),
                )?;
            }
            if game
                .campaign
                .as_ref()
                .is_some_and(|c| c.rules < crate::mission::CampaignRules::RpgProgression)
            {
                game.world.use_legacy_rpg()?;
            } else if game
                .campaign
                .as_ref()
                .is_some_and(|c| c.rules < crate::mission::CampaignRules::RpgTraits)
            {
                game.world.use_legacy_rpg_traits()?;
            } else if game
                .campaign
                .as_ref()
                .is_some_and(|c| c.rules < crate::mission::CampaignRules::RpgTraitSelection)
            {
                game.world.use_legacy_rpg_trait_selection()?;
            } else if game
                .campaign
                .as_ref()
                .is_some_and(|c| c.rules < crate::mission::CampaignRules::RpgScaling)
            {
                game.world.use_legacy_rpg_scaling()?;
            }
            if ids.contains(&"teleportation_tech")
                && game
                    .campaign
                    .as_ref()
                    .is_some_and(|c| c.rules >= crate::mission::CampaignRules::TeleporterControls)
            {
                game.world.enable_teleporter_controls()?;
            }
            if selection.lua_training {
                ensure!(
                    game.campaign.is_some() && ids.contains(&"lua_special_attack_demo"),
                    "Lua training requires a campaign and the approved demonstration mod"
                );
                game.world.add_lua_training_pair()?;
            }
            selection.lua_hash = Some(runtime.hash());
        }
    }
    game.compatibility = setup.map(Into::into);
    Ok(())
}

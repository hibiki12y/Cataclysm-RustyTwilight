//! Stateless pre-game requests shared by the lobby and local web client.
//! A preview has no side effects and a client cannot supply a resolved profile.
use std::{
    collections::BTreeMap,
    net::{SocketAddr, TcpStream},
    sync::{Arc, OnceLock},
};

use anyhow::{anyhow, ensure, Context, Result};
use crt_core::{
    character::{CharacterCatalog, CharacterOptions},
    setup::WorldSetup,
    Catalog, MapLibrary, OptionValue, Survivor,
};
use serde::Deserialize;

use super::{http, AllowedHosts};
use crate::{
    controls::Session,
    mission::{InjuryStart, PickupMode, PowerOptions, Start},
    translate::Languages,
    view::{
        creation::{self, Survivor as SurvivorLabel},
        screen, Language,
    },
};

pub(super) fn check_same_origin(
    req: &http::Request,
    local_addr: SocketAddr,
    extra: &AllowedHosts,
) -> bool {
    let Some(host) = req.header("host").map(str::trim) else {
        return false;
    };
    let Some(origin) = req.header("origin").map(str::trim) else {
        return false;
    };
    let authority = if let Some(rest) = origin.strip_prefix("https://") {
        rest
    } else if let Some(rest) = origin.strip_prefix("http://") {
        rest
    } else {
        return false;
    };
    authority.eq_ignore_ascii_case(host)
        && http::is_allowed_host_with_extra(authority, local_addr, extra)
}

pub(super) fn json_error(
    stream: &mut TcpStream,
    method: &str,
    status: u16,
    reason: &str,
    message: &str,
) {
    let body = serde_json::json!({ "ok": false, "error": message }).to_string();
    let _ = http::serve_json_status(stream, method, status, reason, &body, &[]);
}

/// Keep the seed as decimal text all the way through JavaScript. JSON numbers
/// cannot represent every seed that the native game accepts.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Draft {
    pub seed: String,
    pub character: CharacterOptions,
}

/// A draft whose effects a player wants to see before the game starts.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    seed: String,
    character: CharacterOptions,
    /// The options of the new world. They decide on the first day.
    #[serde(default)]
    options: BTreeMap<String, OptionValue>,
}

impl Draft {
    fn resolve(&mut self, characters: &CharacterCatalog) -> Result<u64> {
        ensure!(
            !self.seed.is_empty()
                && self.seed.len() <= 20
                && self.seed.bytes().all(|b| b.is_ascii_digit()),
            "invalid seed"
        );
        let seed = self.seed.parse()?;
        let options = &mut self.character;
        let scenario = characters
            .scenarios
            .get(&options.scenario)
            .context("unknown scenario")?;
        if let Some(location) = &options.location {
            ensure!(
                scenario.weighted_start_locations().contains(location),
                "invalid location"
            );
        } else {
            let location = scenario
                .random_start_location(seed)
                .context("no starting location")?;
            options.location = Some(location.to_owned());
        }
        if let Some(name) = options.name.as_deref() {
            ensure!(!name.chars().any(screen::unprintable), "invalid name");
        }
        Ok(seed)
    }
}

/// What a character can start with in one set of game data, and at most two
/// localized encodings of it. No player draft or login information goes into
/// this cache. It borrows nothing, so it can lie beside its catalog.
pub(super) struct Choices {
    characters: CharacterCatalog,
    ko: Language,
    en: Language,
    korean: OnceLock<String>,
    english: OnceLock<String>,
}

impl Choices {
    pub fn new(data: &Catalog, languages: &mut Languages) -> Result<Self> {
        languages.enable_survivor_names();
        let (ko, _) = languages.open(Language::Ko.locale());
        let (en, _) = languages.open(Language::En.locale());
        Ok(Self {
            characters: data.character_catalog()?,
            ko,
            en,
            korean: OnceLock::new(),
            english: OnceLock::new(),
        })
    }
}

/// Reads and checks drafts with the choices of one catalog.
pub(super) struct Creator<'a> {
    data: &'a Catalog,
    choices: Arc<Choices>,
    pub fixed_seed: Option<u64>,
}

impl std::ops::Deref for Creator<'_> {
    type Target = Choices;
    fn deref(&self) -> &Choices {
        &self.choices
    }
}

impl<'a> Creator<'a> {
    pub fn new(data: &'a Catalog, languages: &mut Languages) -> Result<Self> {
        let choices = Arc::new(Choices::new(data, languages)?);
        Ok(Self::over(data, choices))
    }

    /// `choices` must come from `data`.
    pub fn over(data: &'a Catalog, choices: Arc<Choices>) -> Self {
        Self {
            data,
            choices,
            fixed_seed: None,
        }
    }

    fn catalog(&self, lang: Language) -> &str {
        let encoded = if lang.korean() {
            &self.korean
        } else {
            &self.english
        };
        encoded
            .get_or_init(|| creation::catalog(self.data, &self.characters, lang, self.fixed_seed))
    }

    /// `options` are those of the new world.
    fn preview(
        &self,
        mut draft: Draft,
        options: BTreeMap<String, OptionValue>,
        lang: Language,
    ) -> Result<String> {
        let world = (!options.is_empty())
            .then(|| {
                self.data.for_world(&WorldSetup {
                    options,
                    ..Default::default()
                })
            })
            .transpose()
            .map_err(|text| anyhow!(text.en))?;
        let data = world.as_ref().unwrap_or(self.data);
        let seed = draft.resolve(&self.characters)?;
        ensure!(
            self.fixed_seed.map_or(true, |value| value == seed),
            "fixed seed"
        );
        let options = &mut draft.character;
        options.map_start = true;
        self.characters.retain_compatible_traits(data, options);
        self.characters.retain_compatible_bionics(data, options);
        let preview = self.characters.preview(data, options, seed)?;
        Ok(creation::preview(data, &self.characters, lang, options, &preview).to_string())
    }

    pub fn validate(&self, mut draft: Draft) -> Result<(u64, CharacterOptions)> {
        let seed = draft.resolve(&self.characters)?;
        ensure!(
            self.fixed_seed.map_or(true, |value| value == seed),
            "fixed seed"
        );
        let options = &mut draft.character;
        ensure!(options.name.is_some(), "missing name");
        options.map_start = true;
        self.characters.create(self.data, options, seed)?;
        Ok((seed, draft.character))
    }

    pub fn survivor(&self, options: &CharacterOptions) -> SurvivorLabel {
        creation::survivor(self.data, &self.characters, options, self.ko, self.en)
    }

    pub fn session(
        &self,
        maps: &'a MapLibrary,
        seed: u64,
        options: &CharacterOptions,
        lang: Language,
        setup: Option<&crate::compat::Compatibility>,
    ) -> Result<Session<'a>> {
        let mut mission = start(self.data, seed, options).prepare(self.data, Some(maps))?;
        let approved = setup.map_or(&[][..], |s| s.approved_scripts());
        crate::compat::activate_with_maps(
            &mut mission,
            self.data,
            setup.cloned(),
            approved,
            Some(maps),
        )?;
        mission.activate_start()?;
        #[cfg(feature = "lua")]
        for line in maps.take_mapgen_notices() {
            mission.world.add_lua_notice(line);
        }
        if mission.world.in_wave(crt_core::gates::UI_PICKUP_RULES) {
            mission.world.set_pickup_limit_capacity(true)?;
        }
        let mut session = Session::new(mission);
        session.set_export_language(lang);
        Ok(session)
    }

    /// `query` is the part of the request that names the language.
    pub fn serve(
        &self,
        req: &http::Request,
        query: &str,
        body: &[u8],
        stream: &mut TcpStream,
        local: SocketAddr,
        hosts: &AllowedHosts,
    ) {
        let lang = match query {
            "lang=ko" | "" => self.ko,
            "lang=en" => self.en,
            _ => return json_error(stream, &req.method, 400, "Bad Request", "invalid_language"),
        };
        if req.path == "/api/creation" {
            if !matches!(req.method.as_str(), "GET" | "HEAD") {
                let _ =
                    http::write_error(stream, 405, "Method Not Allowed", "Allow: GET, HEAD\r\n");
                return;
            }
            let _ = http::serve_json(stream, &req.method, self.catalog(lang));
            return;
        }
        if req.method != "POST" {
            let _ = http::write_error(stream, 405, "Method Not Allowed", "Allow: POST\r\n");
        } else if !check_same_origin(req, local, hosts) {
            json_error(stream, &req.method, 403, "Forbidden", "origin");
        } else if let Some(payload) = serde_json::from_slice::<Asked>(body)
            .ok()
            .and_then(|asked| {
                let draft = Draft {
                    seed: asked.seed,
                    character: asked.character,
                };
                self.preview(draft, asked.options, lang).ok()
            })
        {
            let _ = http::serve_json_status(stream, &req.method, 200, "OK", &payload, &[]);
        } else {
            json_error(stream, &req.method, 400, "Bad Request", "invalid_character");
        }
    }
}

pub(super) fn start<'s>(data: &Catalog, seed: u64, options: &'s CharacterOptions) -> Start<'s> {
    Start {
        seed: Some(seed),
        campaign: true,
        scenario_world: true,
        pickup: PickupMode::Manual,
        frontier_spawns: Some(false),
        powers: {
            let mod_magic = data.has_player_magic();
            PowerOptions {
                implants: data.implant_rules(),
                mod_magic,
                spell_progression: mod_magic && data.spell_progression(),
                arcana: mod_magic && data.arcana_enabled(),
                spell_effects: mod_magic && data.extended_spells(),
                ..Default::default()
            }
        },
        character: Some(options),
        survivor: Some(Survivor::new(data)),
        combat: true,
        ranged: true,
        injury_start: Some(InjuryStart::default()),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests;

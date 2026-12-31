//! Public character-creation information. Keep internal item state, RNG and
//! map layouts off the wire, including in a preview of a finished build.
use std::collections::{BTreeMap, BTreeSet};

use crt_core::{
    character::{
        Attributes, CharacterCatalog, CharacterOptions, CharacterPreview, CreationRules,
        StartingItem,
    },
    Catalog, Named, Newcomer,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::Language;
use crate::{
    controls::Session,
    mission::{Mission, Phase},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Label {
    pub ko: String,
    pub en: String,
}

/// Public labels for save selection and spectating. The account id is never
/// used as the in-game name, and the public data has no seed or file path.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Survivor {
    pub name: String,
    pub scenario: Label,
    pub profession: Label,
    pub location: Label,
}

impl Language {
    /// Resolve both the initial profession and the live character sheet
    /// through the same offline vocabulary.
    pub(super) fn addiction_name<'a>(self, data: &'a Catalog, id: &str) -> Option<&'a str> {
        let kind = data.addiction_type(id)?;
        Some(
            self.lookup_inline(&kind.name, None, None)
                .unwrap_or_else(|| self.creation_fallback("addiction", &kind.name, false)),
        )
    }

    pub(crate) fn perk_name(self, perk: &crt_core::Perk) -> &str {
        self.lookup_inline(&perk.name, None, None)
            .unwrap_or_else(|| self.creation_fallback("perk", &perk.name, false))
    }

    pub(super) fn perk_summary(self, data: &Catalog, id: &str) -> Option<String> {
        let perk = data.perk_catalog().ok()?.get(id).filter(|p| !p.hidden)?;
        let name = self.perk_name(perk);
        // Explain the benefit applied by World::reading_minute. It removes
        // the complexity penalty without changing the base reading time.
        let description =
            if id == "PROF_DICEMASTER" || perk.flags.contains("NO_READING_COMPLEXITY_PENALTY") {
                self.text(
                    "어려운 책을 읽을 때도 추가 시간이 들지 않습니다.",
                    "Complex books take no extra time to read.",
                )
                .to_owned()
            } else if let Some(text) = perk.description.as_deref() {
                self.creation_description("perk", text, None, false)
            } else {
                String::new()
            };
        Some(if description.is_empty() {
            name.to_owned()
        } else {
            format!("{name} · {description}")
        })
    }

    pub(crate) fn creation_description(
        self,
        kind: &str,
        raw: &str,
        context: Option<&str>,
        female: bool,
    ) -> String {
        for context in context.map(Some).into_iter().chain([None]) {
            if self
                .find(&crate::translate::Text { one: raw, context }, None)
                .is_some_and(|text| !text.trim().is_empty())
            {
                return self.translate_block(raw, context);
            }
        }
        // Style descriptions sometimes wrap across several paragraphs. The
        // offline fallback table has one line per entry. Keep the original
        // spacing for gettext and for any untranslated description.
        if kind == "style" && self.korean() {
            let key = raw.split_whitespace().collect::<Vec<_>>().join(" ");
            let translated = self.creation_fallback(kind, &key, female);
            if translated != key {
                return Language::En.translate_block(translated, None);
            }
        }
        let fallback = self.creation_fallback(kind, raw, female);
        Language::En.translate_block(fallback, None)
    }

    pub(super) fn scenario_title(self, raw: &str, female: bool) -> &str {
        let context = if female {
            "scenario_female"
        } else {
            "scenario_male"
        };
        self.lookup_inline(raw, Some(context), None)
            .or_else(|| self.lookup_inline(raw, None, None))
            .unwrap_or_else(|| self.creation_fallback("scenario", raw, female))
    }
}

pub(crate) fn survivor(
    data: &Catalog,
    characters: &CharacterCatalog,
    options: &CharacterOptions,
    ko: Language,
    en: Language,
) -> Survivor {
    let scene = &characters.scenarios[&options.scenario];
    let job = &characters.professions[&options.profession];
    let location = options.location.as_ref().unwrap_or(&scene.allowed_locs[0]);
    let label = |f: &dyn Fn(Language) -> String| Label {
        ko: f(ko),
        en: f(en),
    };
    Survivor {
        name: options.name.clone().unwrap_or_default(),
        scenario: label(&|l| l.scenario_title(&scene.name, options.female).to_owned()),
        profession: label(&|l| {
            l.profession_title(
                if options.female {
                    &job.female_name
                } else {
                    &job.name
                },
                options.female,
            )
            .to_owned()
        }),
        location: label(&|l| l.named(data, Named::StartLocation, location).to_owned()),
    }
}

/// Only information visible on the game screen belongs in a public listing.
/// Both labels are sent together so a spectator can change languages locally.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct RunInfo {
    pub phase: &'static str,
    pub hp: u32,
    pub max_hp: u32,
    pub day: u8,
    pub clock: Label,
    pub turns: u64,
    pub place: Label,
}

/// How the lobby calls the state of a run, and its end in the list of the
/// fallen. The words are in `lobby-protocol.js`.
pub(crate) fn outcome(mission: &Mission<'_>) -> &'static str {
    let world = &mission.world;
    match mission.phase {
        Phase::Exploring if world.victory().is_some() => "victory",
        Phase::Exploring => "exploring",
        Phase::FindBattery => "find_battery",
        Phase::ReachRelay => "reach_relay",
        Phase::Transmitted => "victory",
        Phase::TimedOut => "timed_out",
        Phase::Dead if world.victory().is_some_and(|won| won.sacrificed) => "sacrificed",
        Phase::Dead => "dead",
    }
}

impl RunInfo {
    pub(crate) fn new(game: &Session, survivor: &Survivor, [ko, en]: [Language; 2]) -> Self {
        let mission = &game.mission;
        let world = &mission.world;
        let now = mission.clock();
        let time = |ko| match now {
            Some(c) if world.shows_exact_time() => format!("{:02}:{:02}", c.hour, c.minute),
            Some(c) => crt_core::World::approx_time_label(c, ko).to_owned(),
            None => "—".to_owned(),
        };
        let region = mission.region_coord();
        let place = |language: Language, start: &str| {
            if mission.scenario_world() {
                return language.scenario_place(mission, world.active_zone(), world.player());
            }
            let area = if mission.scenario_region() == Some(region) {
                start
            } else {
                language.region(mission, region)
            };
            format!("{area} Z{:+}", world.elevation())
        };
        Self {
            phase: outcome(mission),
            hp: u32::from(world.hp()),
            max_hp: u32::from(crt_core::PLAYER_MAX_HP),
            day: now.map_or(1, |c| c.day),
            clock: Label {
                ko: time(true),
                en: time(false),
            },
            turns: world.elapsed_moves() / u64::from(crt_core::MOVES_PER_TURN),
            place: Label {
                ko: place(ko, &survivor.location.ko),
                en: place(en, &survivor.location.en),
            },
        }
    }
}

/// IDs are tokens for subsequent requests only. All text the player sees
/// comes from the loaded BN data and the active language's offline catalogs.
pub(crate) fn catalog(
    data: &Catalog,
    c: &CharacterCatalog,
    lang: Language,
    fixed_seed: Option<u64>,
) -> String {
    let rules = CreationRules::from_catalog(data);
    let mut traits = c
        .traits
        .values()
        .filter(|t| t.starting_trait)
        .map(|t| &t.id)
        .collect::<BTreeSet<_>>();
    let vehicle = |id: &Option<String>| {
        let prototype = data
            .vehicle_catalog()
            .ok()?
            .prototypes()
            .get(id.as_ref()?)?;
        let name = prototype.name.as_str();
        Some(
            lang.lookup_inline(name, None, None)
                .unwrap_or_else(|| lang.creation_fallback("vehicle", name, false)),
        )
    };
    let mut locations = BTreeSet::new();
    let mut professions = BTreeSet::new();
    let scenarios = c
        .scenarios_in_order()
        .filter(|s| s.selectable(data))
        .filter_map(|s| {
            let jobs = c
                .professions_in_order()
                .map(|p| &p.id)
                .filter(|p| c.permits(&s.id, p))
                .collect::<Vec<_>>();
            if jobs.is_empty() {
                return None;
            }
            professions.extend(jobs.iter().copied());
            // Every occurrence contributes to a random roll. The menu shows
            // each location once in the order of its first appearance.
            let slots = s.weighted_start_locations();
            if slots.is_empty() {
                return None;
            }
            let mut seen = BTreeSet::new();
            let choices = slots.iter().filter(|id| seen.insert(*id)).collect::<Vec<_>>();
            locations.extend(choices.iter().copied());
            traits.extend(s.traits.iter().chain(&s.forced_traits));
            let conditions = scenario_conditions(data, c, lang, s, &jobs);
            Some(json!({
                "id": s.id,
                "name": lang.scenario_title(&s.name, false),
                "female_name": lang.scenario_title(&s.name, true),
                "description": lang.creation_description("scenario", &s.description, Some("scen_desc_male"), false),
                "female_description": lang.creation_description("scenario", &s.description, Some("scen_desc_female"), true),
                "points": s.points, "locations": choices, "weighted_locations": slots, "professions": jobs,
                "locked": s.forced_traits, "challenge": s.flags.contains("CHALLENGE"),
                "forbids_bionics": s.forbids_bionics,
                "conditions": conditions, "vehicle": vehicle(&s.vehicle),
            }))
        })
        .collect::<Vec<_>>();
    let jobs = c.professions_in_order().filter(|job| professions.contains(&job.id)).map(|job| {
        traits.extend(job.allowed_traits.iter().chain(&job.traits));
        json!({
            "id": job.id, "name": lang.profession_title(&job.name, false),
            "female_name": lang.profession_title(&job.female_name, true),
            "description": lang.creation_description("profession", &job.description, Some("prof_desc_male"), false),
            "female_description": lang.creation_description("profession", &job.female_description, Some("prof_desc_female"), true),
            "age": job.age.filter(|_| rules.enforce_profession_age),
            "points": job.points, "skills": job.starting_skills(), "locked": job.traits,
            "addictions": job.addictions.iter().filter_map(|entry| {
                let name = lang.addiction_name(data, &entry.kind)?;
                Some(format!("{name} {}", entry.intensity))
            }).collect::<Vec<_>>(),
            "perks": job.perks.iter().filter_map(|id| lang.perk_summary(data, id)).collect::<Vec<_>>(),
            "vehicle": vehicle(&job.vehicle),
            "npc_count": job.npcs.len(),
            "pets": job.pets.iter().filter_map(|pet| {
                let def = data.monster_definition(&pet.name)?;
                (pet.amount > 0 && data.spawn_enabled(crt_core::SpawnKind::Monster, &pet.name))
                    .then(|| json!({"name": lang.monster_name(def), "count": pet.amount}))
            }).collect::<Vec<_>>(),
            "forbids_bionics": job.forbids_bionics,
            "spells": starting_spells(data, c, lang, &job.id, job.traits.iter().map(String::as_str)),
        })
    }).collect::<Vec<_>>();
    let traits = traits
        .into_iter()
        .map(|id| {
            let t = &c.traits[id];
            json!({"id": id, "name": lang.mutation_name(data, id), "points": t.points,
            "random": t.random_starting_trait.unwrap_or(t.starting_trait),
            "hair": t.types.contains("hair_style") || t.types.contains("hair_color"),
            "description": lang.mutation_desc(data, id).unwrap_or_default()})
        })
        .collect::<Vec<_>>();
    let skills = c.skills.values().filter(|s| !s.tags.contains("contextual_skill")).map(|s| {
        let name = lang.named(data, Named::Skill, &s.id);
        let fallback = lang.skill(&s.id);
        let name = if lang.korean() && name == s.name && fallback != s.id { fallback } else { name };
        json!({"id": s.id, "name": name, "description": lang.creation_description("skill", &s.description, None, false)})
    }).collect::<Vec<_>>();
    let starters = data
        .bionics()
        .filter(|b| {
            b.starting_bionic
                || c.scenarios
                    .values()
                    .any(|s| s.forced_bionics.contains(&b.id) || s.allowed_bionics.contains(&b.id))
                || c.professions
                    .values()
                    .any(|p| p.bionics.contains(&b.id) || p.allowed_bionics.contains(&b.id))
        })
        .collect::<Vec<_>>();
    let bionic_ids = starters
        .iter()
        .flat_map(|b| std::iter::once(&b.id).chain(&b.extras.included_bionics))
        .collect::<BTreeSet<_>>();
    let bionics = bionic_ids.into_iter().filter_map(|id| data.bionic(id)).map(|b| json!({
            "id": b.id, "name": lang.bionic_name(data, &b.id), "points": b.points,
            "description": lang.creation_description("bionic", &b.description, b.description_context.as_deref(), false),
        })).collect::<Vec<_>>();
    let locations = locations
        .into_iter()
        .map(|id: &String| json!({"id": id, "name": lang.named(data, Named::StartLocation, id)}))
        .collect::<Vec<_>>();
    json!({
        "fixed_seed": fixed_seed.map(|s| s.to_string()), "rules": rules,
        "scenarios": scenarios, "professions": jobs, "locations": locations,
        "skills": skills, "traits": traits, "bionics": bionics
    })
    .to_string()
}

/// `set_stats`: the lines beside each ability. `good` marks the green lines of
/// BN and `bad` the red ones.
fn stat_effects(lang: Language, stats: Attributes, body: &Newcomer) -> Value {
    let line = |mark: &str, ko: String, en: String| json!([lang.text(&ko, &en), mark]);
    let plain = |ko: &str, en: &str| line("", ko.into(), en.into());
    let short = |stat: u8, rate: f64| ((20. - f64::from(stat)) * rate).max(0.) as u32;
    let (hp, carry) = (body.head_hp, body.capacity_mg as f64 / 1e6);
    let hurt = f64::from(stats.strength) * 0.75;
    let strength = vec![
        line("", format!("기본 HP: {hp}"), format!("Base HP: {hp}")),
        line(
            "",
            format!("운반 무게: {carry:.1} kg"),
            format!("Carry weight: {carry:.1} kg"),
        ),
        line(
            "good",
            format!("근접 피해 보너스: +{hurt:.1}"),
            format!("Melee damage bonus: +{hurt:.1}"),
        ),
        plain(
            "근력은 여러 질병 및 독에 대한 저항력에 관여하며, 육체적 힘이 필요한 행동의 효율을 높여줍니다.",
            "Strength also makes you more resistant to many diseases and poisons, and makes actions which require brute force more effective.",
        ),
    ];
    let hit = f64::from(stats.dexterity) / 4.;
    let dodge = (100. / (2. + hit).max(1.)) as u32;
    let mut dexterity = vec![
        line(
            "good",
            format!("근접 명중률: +{hit:.2}"),
            format!("Melee to-hit bonus: +{hit:.2}"),
        ),
        line(
            "good",
            format!("목표 회피력 당 투척 페널티: +{dodge}"),
            format!("Throwing penalty per target's dodge: +{dodge}"),
        ),
    ];
    let range = short(stats.dexterity, 0.5);
    if range > 0 {
        dexterity.push(line(
            "bad",
            format!("원거리 명중률: -{range}"),
            format!("Ranged penalty: -{range}"),
        ));
    }
    dexterity.push(plain(
        "민첩성은 세밀함이 요구되는 행동을 향상시킵니다.",
        "Dexterity also enhances many actions which require finesse.",
    ));
    let (rust, craft) = (body.rust_percent, stats.intelligence);
    let read = body.read_percent;
    let slow = match read.cmp(&100) {
        std::cmp::Ordering::Less => "good",
        std::cmp::Ordering::Equal => "",
        std::cmp::Ordering::Greater => "bad",
    };
    let intelligence = vec![
        line(
            slow,
            format!("독서 시간: {read}%"),
            format!("Read times: {read}%"),
        ),
        line(
            "bad",
            format!("기술 망각: {rust}%"),
            format!("Skill rust: {rust}%"),
        ),
        line(
            "good",
            format!("제작시간 보너스: +{craft}%"),
            format!("Crafting bonus: +{craft}%"),
        ),
        plain(
            "지능은 물품 제작, 바이오닉 설치, NPC 와의 상호작용에 사용됩니다.",
            "Intelligence is also used when crafting, installing bionics, and interacting with NPCs.",
        ),
    ];
    let mut perception = Vec::new();
    let aim = short(stats.perception, 1.2);
    if aim > 0 {
        perception.push(line(
            "bad",
            format!("조준 페널티: -{aim}"),
            format!("Aiming penalty: -{aim}"),
        ));
    }
    let night = f64::from(stats.perception) / 3. - 1.;
    perception.push(line(
        "good",
        format!("야간 시야 보너스: +{night:.1}"),
        format!("Night vision bonus: +{night:.1}"),
    ));
    perception.push(plain(
        "지각력은 함정, 위장 중인 개체, 그리고 다른 흥미로운 것들을 발견하는데도 영향을 끼칩니다.",
        "Perception is also used for detecting traps, camouflaged creatures, and other things of interest.",
    ));
    json!({
        "strength": strength, "dexterity": dexterity,
        "intelligence": intelligence, "perception": perception,
    })
}

fn scenario_conditions(
    data: &Catalog,
    c: &CharacterCatalog,
    lang: Language,
    s: &crt_core::character::Scenario,
    jobs: &[&String],
) -> Vec<&'static str> {
    let mut conditions = Vec::new();
    if !s.starting_resident(data) {
        conditions.push(lang.text("추가 생존자 없음", "No extra survivor"));
    }
    for (flag, ko, en) in [
        (
            "BORDERED",
            "시작 지역을 둘러싼 암벽",
            "Rock wall around the starting region",
        ),
        ("INFECTED", "상처 감염", "Infected wound"),
        ("FIRE_START", "실내 화재", "Building on fire"),
        ("BAD_DAY", "만취 · 의욕 저하", "Drunk · low morale"),
        ("HELI_CRASH", "추락 부상", "Crash injuries"),
        ("WIN_START", "겨울", "Winter"),
        ("SUM_START", "여름", "Summer"),
        ("SUM_ADV_START", "2년차 여름", "Second summer"),
        ("AUT_START", "가을", "Autumn"),
    ] {
        if s.flags.contains(flag) {
            conditions.push(lang.text(ko, en));
        }
    }
    if s.surrounded(data) {
        conditions.push(lang.text("포위됨", "Surrounded"));
    }
    if s.forced_traits.contains("PROF_FERAL")
        || jobs
            .iter()
            .all(|id| c.professions[*id].traits.contains("PROF_FERAL"))
    {
        conditions.push(lang.text("맑은 정신 3일", "Lucidity for 3 days"));
    }
    conditions
}

pub(crate) fn preview(
    data: &Catalog,
    c: &CharacterCatalog,
    lang: Language,
    options: &CharacterOptions,
    preview: &CharacterPreview,
) -> Value {
    let profile = &preview.profile;
    let scene = &c.scenarios[&profile.scenario];
    let jobs = c
        .professions_in_order()
        .map(|p| &p.id)
        .filter(|p| c.permits(&scene.id, p))
        .collect::<Vec<_>>();
    let conditions = scenario_conditions(data, c, lang, scene, &jobs);
    let goals = scene
        .opening_missions(&c.professions[&profile.profession], data)
        .into_iter()
        .map(|q| lang.opening_goal(data, q))
        .collect::<Vec<_>>();
    let begin = crt_core::setup::Asked {
        scenario_day: Some(profile.start_day),
        wave: Some(crt_core::Wave::CURRENT),
        ..Default::default()
    };
    let begin = data.beginning(begin).expect("a checked world setup");
    let clock = begin.calendar.at(0);
    let date = if begin.random {
        let date = if lang.korean() {
            "무작위 날짜"
        } else {
            "a random day"
        };
        date.to_owned()
    } else {
        lang.calendar_date(clock)
    };
    let year = if lang.korean() {
        format!("{}년차", clock.year)
    } else {
        format!("Year {}", clock.year)
    };
    let start = format!("{year} {date} · {:02}:{:02}", clock.hour, clock.minute);
    let styles = preview
        .style_choices
        .iter()
        .map(|(grant, ids)| {
            let selected = &preview.styles[grant];
            let style = data.martial_style(selected).expect("resolved starting style");
            let description = lang.creation_description("style", &style.description, style.description_context.as_deref(), false);
            let techniques = style.techniques.iter().filter_map(|id| {
                let name = lang.technique_name(data, id);
                (name != id).then_some(name)
            }).collect::<Vec<_>>();
            json!({
                "grant": grant, "selected": selected, "description": description, "techniques": techniques,
                "choices": ids.iter().map(|id| json!({
                    "id": id, "name": lang.style_name(data, id),
                })).collect::<Vec<_>>(),
            })
        })
        .collect::<Vec<_>>();
    let power_j = preview
        .implants
        .iter()
        .filter_map(|id| data.bionic(id))
        .map(|b| u64::from(b.capacity_j))
        .sum::<u64>();
    let mut items: Vec<(String, u32)> = Vec::new();
    for item in &profile.items {
        let name = gear_name(data, lang, item);
        if let Some(entry) = items.iter_mut().find(|(label, _)| *label == name) {
            entry.1 = entry.1.saturating_add(item.count);
        } else {
            items.push((name, item.count));
        }
    }
    json!({
        "valid": preview.check_budget(options.freeform).is_ok(),
        "points": profile.points, "advantages": preview.advantages, "disadvantages": preview.disadvantages,
        "traits": options.traits, "resolved_traits": profile.traits, "available_traits": c.available_traits(data, options),
        "bionics": options.bionics, "installed": preview.implants, "power_j": power_j,
        "styles": styles,
        "stat_effects": stat_effects(lang, options.stats, &Newcomer::new(data, &profile.traits, options.stats)),
        "available_bionics": c.available_bionics(data, options),
        "skills": profile.skills, "age": profile.age, "location": profile.location, "start": start, "conditions": conditions, "missions": goals,
        "items": items.into_iter().map(|(name, count)| json!({"name": name, "count": count})).collect::<Vec<_>>(),
        "spells": starting_spells(data, c, lang, &options.profession, profile.traits.iter().map(String::as_str)),
    })
}

/// Starting spells granted by a profession and its traits/starting mutations
/// when the active mod set enables player magic (`#214`).
fn starting_spells<'a>(
    data: &Catalog,
    chars: &CharacterCatalog,
    lang: Language,
    profession: &str,
    traits: impl IntoIterator<Item = &'a str>,
) -> Vec<Value> {
    if !data.has_player_magic() {
        return Vec::new();
    }
    let mut starters = BTreeMap::<String, u8>::new();
    if let Some(job) = chars.professions.get(profession) {
        for entry in &job.spells {
            if let Some(spell) = data.spell(&entry.id).filter(|s| s.supported()) {
                let level = entry.level.min(spell.level_cap);
                starters
                    .entry(entry.id.clone())
                    .and_modify(|v| *v = (*v).max(level))
                    .or_insert(level);
            }
        }
    }
    for trait_id in traits {
        if let Some(tr) = chars.traits.get(trait_id) {
            for (spell_id, raw_level) in &tr.spells_learned {
                if let Some(spell) = data.spell(spell_id).filter(|s| s.supported()) {
                    let level = (*raw_level).min(spell.level_cap);
                    starters
                        .entry(spell_id.clone())
                        .and_modify(|v| *v = (*v).max(level))
                        .or_insert(level);
                }
            }
        }
    }
    starters
        .into_iter()
        .map(|(id, level)| {
            let name = lang.spell_name(data, &id).to_owned();
            json!({ "id": id, "name": name, "level": level })
        })
        .collect()
}

/// The name of an item with its amount, its parts and all that lies inside.
fn gear_name(data: &Catalog, lang: Language, item: &StartingItem) -> String {
    let mut name = lang.item_name_by_id(data, &item.id).to_owned();
    let def = data.item_definition(&item.id);
    let stack = def.filter(|def| def.count_by_charges);
    let amount = item
        .charges
        .or_else(|| stack.map(|def| def.default_charges.into()));
    if let Some(charges) = amount.filter(|&n| n > 1) {
        name.push_str(&format!(" ({charges})"));
    }
    let holder = item.container.as_deref();
    let mut inside: Vec<_> = holder.map(|_| name.clone()).into_iter().collect();
    inside.extend(item.gun_mods.iter().chain(&item.contents).map(|inner| {
        let inner_name = gear_name(data, lang, inner);
        match inner.count {
            1 => inner_name,
            n => format!("{inner_name} ×{n}"),
        }
    }));
    if let Some(id) = holder {
        name = lang.item_name_by_id(data, id).to_owned();
    }
    if !inside.is_empty() {
        name.push_str(&format!(" ({})", inside.join(", ")));
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use crt_core::setup::WorldSetup;
    use std::path::Path;

    /// What: `preview` reports effective scenario `conditions` after world
    /// `STARTING_NPC` and `STATIC_NPC` overrides in both English and Korean.
    /// Why: Wilderness must drop "No extra survivor" when `STARTING_NPC=always`
    /// and Evacuee must show it when `STARTING_NPC=never` or `STATIC_NPC=false`.
    /// How: build `for_world` catalogs for each override and inspect `conditions`.
    #[test]
    fn preview_conditions_reflect_starting_npc_overrides() {
        let base =
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap();
        let make_world = |pairs: &[(&str, &str)]| {
            let mut setup = WorldSetup::default();
            for (k, v) in pairs {
                setup.set_option(k, v).unwrap();
            }
            base.for_world(&setup).unwrap()
        };
        let cases = [
            ("wilderness", vec![], true),
            ("wilderness", vec![("STARTING_NPC", "always")], false),
            ("evacuee", vec![], false),
            ("evacuee", vec![("STARTING_NPC", "never")], true),
            (
                "evacuee",
                vec![("STATIC_NPC", "false"), ("STARTING_NPC", "always")],
                true,
            ),
        ];
        for (scenario, overrides, expects_no_extra) in cases {
            let data = make_world(&overrides);
            let chars = data.character_catalog().unwrap();
            let opts = CharacterOptions {
                scenario: scenario.into(),
                profession: "unemployed".into(),
                map_start: true,
                ..Default::default()
            };
            let prev = chars.preview(&data, &opts, 42).unwrap();
            for lang in [Language::En, Language::Ko] {
                let value = preview(&data, &chars, lang, &opts, &prev);
                let label = lang.text("추가 생존자 없음", "No extra survivor");
                let has = value["conditions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|item| item == label);
                assert_eq!(has, expects_no_extra, "{scenario} {overrides:?} {lang:?}");
            }
        }
    }

    /// Checks: `starting_spells` exposes deduplicated profession and trait
    /// starting spells (capped at `level_cap`) when player magic is active,
    /// and stays empty when magic mods are not loaded. Why: `#214`.
    /// How: inspect `preview` JSON on vanilla BN vs `bn,MagicalNights`.
    #[test]
    fn starting_spells_include_profession_and_trait_spells() {
        let mods_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
        let index = crt_core::mods::ModIndex::discover(&mods_root).unwrap();
        let plain = index
            .resolve_existing(&["bn"])
            .unwrap()
            .load_for_mission()
            .unwrap();
        let plain_chars = plain.character_catalog().unwrap();
        let plain_opts = CharacterOptions {
            scenario: "evacuee".into(),
            profession: "unemployed".into(),
            map_start: true,
            ..Default::default()
        };
        let plain_prev = plain_chars.preview(&plain, &plain_opts, 42).unwrap();
        assert_eq!(
            preview(&plain, &plain_chars, Language::En, &plain_opts, &plain_prev)["spells"],
            json!([])
        );

        let mn_plan = index.resolve_existing(&["MagicalNights"]).unwrap();
        let mut mn = mn_plan.load_for_mission().unwrap();
        crate::mission::PowerOptions::prepare_mod_magic(&mut mn, Some(&mn_plan)).unwrap();
        let mn_chars = mn.character_catalog().unwrap();
        let mn_opts = CharacterOptions {
            scenario: "magic_basement".into(),
            profession: "novice_stormshaper".into(),
            map_start: true,
            ..Default::default()
        };
        let mn_prev = mn_chars.preview(&mn, &mn_opts, 42).unwrap();
        let shown = preview(&mn, &mn_chars, Language::En, &mn_opts, &mn_prev);
        let ids: BTreeMap<String, u64> = shown["spells"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["id"].as_str().unwrap().to_owned(),
                    row["level"].as_u64().unwrap(),
                )
            })
            .collect();
        assert_eq!(ids.get("create_rune_stormshaper"), Some(&0));
        assert_eq!(ids.get("lightning_bolt"), Some(&1));
        assert_eq!(ids.get("windrun"), Some(&1));
        assert!(ids.contains_key("crystallize_mana"));
    }
}

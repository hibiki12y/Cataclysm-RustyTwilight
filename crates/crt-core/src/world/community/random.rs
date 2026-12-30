//! Residents that BN creates at random, in `game::perhaps_add_random_npc`
//! and `npc::randomize`. BN leaves `RANDOM_NPC` off.
//!
//! A game keeps only the seed, the class and the time of each arrival. The
//! person is built again from them: a template with a name and a mission, and
//! an independent faction of their own. A restored game repeats that before
//! it reads the residents.
use super::data::Rules;
use super::{
    Duty, Faction, Goal, MissionDefinition, NpcTemplate, Reputation, State, World, MAX_NPCS,
};
use crate::{fingerprint::Fingerprint, gates, random::Random, Point, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock};

const HOUR: u64 = 3600 * MOVES_PER_TURN as u64;
/// The default of BN for `NPC_DENSITY`, in thousandths.
const DENSITY: u32 = 100;
const CHANCE_TAG: u64 = 0x6e70_635f_6f64_6473;
const BIRTH_TAG: u64 = 0x6e70_635f_626f_726e;
const PERSON_TAG: u64 = 0x6e70_635f_7768_6f6d;
const PLACE_TAG: u64 = 0x6e70_635f_6c61_6e64;
const KOREAN_TAG: u64 = 0x6e70_635f_6b6f_5f4b;
const TEMPLATE: &str = "random_npc_";
pub(super) const TEAM: &str = "profession_follower_";
pub(super) const OPENER: &str = "scenario_starting_npc";

/// The rules of the arrivals and the people who came so far.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RandomNpcs {
    /// `NPC_DENSITY` in thousandths.
    density: u32,
    seed: u64,
    /// The player asked for them at the start of the campaign.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    chosen: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    born: Vec<Birth>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
struct Birth {
    npc: u32,
    seed: u64,
    class: String,
    created: u64,
}

/// Given and family names of one file of `data/names`, for women and men.
struct Names {
    given: [Vec<String>; 2],
    family: Vec<String>,
}

impl Names {
    fn english() -> &'static Self {
        static NAMES: OnceLock<Names> = OnceLock::new();
        NAMES.get_or_init(|| {
            Self::read(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../data/names/en.json"
            )))
        })
    }

    fn korean() -> &'static Self {
        static NAMES: OnceLock<Names> = OnceLock::new();
        NAMES.get_or_init(|| {
            Self::read(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../data/names/ko.json"
            )))
        })
    }

    fn read(source: &str) -> Self {
        #[derive(Deserialize)]
        struct Row {
            usage: String,
            name: String,
            #[serde(default)]
            gender: String,
        }
        let rows: Vec<Row> = serde_json::from_str(source).expect("BN name records");
        let mut names = Self {
            given: [Vec::new(), Vec::new()],
            family: Vec::new(),
        };
        for Row {
            usage,
            name,
            gender,
        } in rows
        {
            match (usage.as_str(), gender.as_str()) {
                ("given", "female") => names.given[0].push(name),
                ("given", "male") => names.given[1].push(name),
                ("family", _) => names.family.push(name),
                ("universal", _) => {
                    names.given[0].push(name.clone());
                    names.given[1].push(name.clone());
                    names.family.push(name);
                }
                _ => {}
            }
        }
        names
    }

    fn pick(&self, rolls: &mut Random, male: bool) -> String {
        let given = pick(rolls, &self.given[usize::from(male)]);
        format!("{given} {}", pick(rolls, &self.family))
    }
}

fn pick<'a>(rolls: &mut Random, from: &'a [String]) -> &'a str {
    &from[rolls.below(from.len() as u64) as usize]
}

/// `npc_class::random_common`: one of the common classes, and sometimes
/// no particular one.
fn class_of(rules: &Rules, seed: u64) -> String {
    let common: Vec<_> = rules
        .classes
        .iter()
        .filter(|(_, class)| class.common)
        .map(|(id, _)| id)
        .collect();
    let mut rolls = Random(seed);
    let plain = common.is_empty() || rolls.below(common.len() as u64) == 0;
    if plain {
        "NC_NONE".to_owned()
    } else {
        common[rolls.below(common.len() as u64) as usize].clone()
    }
}

/// A mission of `ORIGIN_ANY_NPC` that needs nothing placed for its giver.
/// The others want a map or a target that only the start of a game builds.
fn offers(job: &MissionDefinition) -> bool {
    job.any_npc && local_mission(job)
}

fn local_mission(job: &MissionDefinition) -> bool {
    matches!(
        job.goal,
        Goal::Item { .. } | Goal::ItemGroup { .. } | Goal::Days(_)
    ) && !job.uses_mission_route()
        && job.encounter().is_none()
        && job.mission_item_site().is_none()
}

/// Keep the same BN name pool for profession teammates and later arrivals.
fn resident_name(rules: &Rules, rolls: &mut Random) -> Result<(String, bool)> {
    let male = rolls.below(2) == 0;
    for _ in 0..64 {
        let next = Names::english().pick(rolls, male);
        // A name of its own also gives a faction of its own.
        if !rules.factions.contains_key(&format!("solo_{next}"))
            && rules.templates.values().all(|t| t.name != next)
        {
            return Ok((next, male));
        }
    }
    anyhow::bail!("no free resident name")
}

/// The name of this resident for Korean players, from BN's Korean list.
///
/// BN rolls one name in the language of the program. One world of CRT has
/// players of several languages and starts the same for each of them, so its
/// residents keep the English name, and this one is only shown. It takes rolls
/// of its own: the draws of the world do not depend on it.
fn add_korean_name(rules: &mut Rules, name: &str, male: bool) {
    let seed = name.bytes().fold(KOREAN_TAG, |seed, byte| {
        Random(seed ^ u64::from(byte)).next()
    });
    let mut rolls = Random(seed);
    let taken = |next: &String| rules.korean_names.values().any(|known| known == next);
    let korean = (0..64)
        .map(|_| Names::korean().pick(&mut rolls, male))
        .find(|next| !taken(next));
    if let Some(korean) = korean {
        rules.korean_names.insert(name.to_owned(), korean);
    }
}

/// Add the person of this arrival to the definitions of the game.
fn register(rules: &mut Rules, birth: &Birth, korean: bool) -> Result<()> {
    let mut rolls = Random(birth.seed ^ PERSON_TAG);
    let (name, male) = resident_name(rules, &mut rolls)?;
    if korean {
        add_korean_name(rules, &name, male);
    }
    let jobs: Vec<_> = rules
        .missions
        .values()
        .filter(|job| offers(job))
        .map(|job| job.id.clone())
        .collect();
    let mission = (!jobs.is_empty()).then(|| pick(&mut rolls, &jobs).to_owned());
    let mut faction: Faction = rules
        .factions
        .get("no_faction")
        .context("missing BN independent faction")?
        .clone();
    faction.name.clone_from(&name);
    let faction_id = format!("solo_{name}");
    let id = format!("{TEMPLATE}{}", birth.npc);
    ensure!(
        rules.classes.contains_key(&birth.class) && !rules.templates.contains_key(&id),
        "invalid random resident"
    );
    rules.topics.set_man(&id, male);
    rules.factions.insert(faction_id.clone(), faction);
    rules.templates.insert(
        id.clone(),
        NpcTemplate {
            id,
            name,
            class: birth.class.clone(),
            // Nobody wrote a talk for them, so the mood picks the topic.
            chat: "TALK_NONE".into(),
            faction: faction_id,
            mission,
            hostile: false,
            shopkeeper: false,
            shop_class: false,
        },
    );
    Ok(())
}

/// `npc_overmap::spawn_chance_in_hour`.
fn chance(count: usize, density: f64) -> f64 {
    if density <= 0.0 {
        return 0.0;
    }
    let expected = 56.0 * density;
    let crowding = count as f64 / expected;
    if crowding < 1.0 {
        (density / 24.0).min(1.0)
    } else {
        (1.0 / 24.0) / crowding
    }
}

impl World<'_> {
    /// What a Korean player calls the resident of this name. Only residents
    /// with a rolled name have another one, and only in worlds that began with
    /// this rule: nobody whom a player knows is renamed.
    pub fn korean_resident_name<'a>(&'a self, name: &'a str) -> &'a str {
        let community = self.community.as_ref();
        let known = community.and_then(|c| c.data.0.korean_names.get(name));
        known.map_or(name, String::as_str)
    }

    /// BN searches one submap around the northwest submap of the player's
    /// overmap tile. Profession teammates join after that search in BN.
    pub(in crate::world) fn start_scenario_resident(
        &mut self,
        seed: u64,
        landing: Option<Point>,
    ) -> Result<()> {
        use crate::{overmap::SECTOR_SIZE, Direction};

        let korean = self.in_wave(gates::NPC_KOREAN_NAMES);
        let center = self.player;
        let nearby = |a: u16, b: u16| (a / SECTOR_SIZE * 2).abs_diff(b / (SECTOR_SIZE / 2)) <= 1;
        if self.npcs().any(|npc| {
            npc.alive()
                && npc.zone == self.active_zone()
                && !npc.template.starts_with(TEAM)
                && nearby(center.x, npc.position.x)
                && nearby(center.y, npc.position.y)
        }) {
            return Ok(());
        }
        // BN's preferred square is the player's position minus southeast.
        // Choose another free neighbor if that square is unsafe or occupied.
        let preferred = center.neighbor(Direction::NorthWest);
        let square = self
            .companion_squares(seed, landing, 1)
            .into_iter()
            .filter(|&p| self.npc_square_free(p) && !self.dangerous_trap(p))
            .min_by_key(|&p| Some(p) != preferred);
        let (Some(at), Some(community)) = (square, self.community.as_mut()) else {
            return Ok(());
        };
        let rules = &community.data.0;
        if community.state.npcs.len() >= MAX_NPCS
            || rules.templates.contains_key(OPENER)
            || !rules.factions.contains_key("no_faction")
        {
            return Ok(());
        }
        let mut rolls = Random(seed ^ u64::from_le_bytes(*b"npc_open"));
        let mut classes = ["NC_DOCTOR", "NC_NONE"];
        if rolls.below(2) != 0 {
            classes.reverse();
        }
        let Some(class) = classes
            .into_iter()
            .find(|id| rules.classes.contains_key(*id))
        else {
            return Ok(());
        };
        // NC_NONE is BN's null class. npc::randomize draws a common class
        // for it. Keep that roll independent of the name and opening quest.
        let class = if class == "NC_NONE" {
            class_of(rules, seed ^ u64::from_le_bytes(*b"npc_role"))
        } else {
            class.to_owned()
        };
        let (name, male) = resident_name(rules, &mut rolls)?;
        let jobs: Vec<_> = rules
            .missions
            .values()
            .filter(|job| job.events.rewards.opener && local_mission(job))
            .map(|job| &job.id)
            .collect();
        let mission =
            (!jobs.is_empty()).then(|| jobs[rolls.below(jobs.len() as u64) as usize].clone());
        let npc = NpcTemplate {
            id: OPENER.into(),
            name,
            class,
            chat: "TALK_SHELTER".into(),
            faction: "no_faction".into(),
            mission,
            hostile: false,
            shopkeeper: false,
            shop_class: false,
        };
        let mut hash = Fingerprint::new();
        hash.record(&(community.state.rules, &npc, male))?;
        let rules = Arc::make_mut(&mut community.data.0);
        rules.topics.set_man(OPENER, male);
        if korean {
            add_korean_name(rules, &npc.name, male);
        }
        rules.templates.insert(OPENER.into(), npc);
        community.state.rules = hash.finish();
        self.spawn_npc_seeded(OPENER, at, seed)?;
        Ok(())
    }

    /// BN grants one teammate per profession entry even on a lone start.
    /// Register them before the mission journal records the original allies.
    pub fn start_profession_followers(
        &mut self,
        classes: &[String],
        seed: u64,
        landing: Option<Point>,
        starts_away: bool,
    ) -> Result<()> {
        if classes.is_empty() {
            return Ok(());
        }
        ensure!(self.elapsed_moves == 0, "profession already in play");
        let korean = self.in_wave(gates::NPC_KOREAN_NAMES);
        let mut rolls = Random(seed ^ PERSON_TAG);
        let mut hash = Fingerprint::new();
        let squares = self.team_squares(seed, landing);
        let c = self.community.as_mut().context("missing community")?;
        hash.record(&(c.state.rules, classes))?;
        let rules = Arc::make_mut(&mut c.data.0);
        for (slot, class) in classes.iter().enumerate() {
            let id = format!("{TEAM}{slot}");
            ensure!(
                rules.classes.contains_key(class) && !rules.templates.contains_key(&id),
                "invalid starting NPC class {class}"
            );
            let (name, male) = resident_name(rules, &mut rolls)?;
            let npc = NpcTemplate {
                id: id.clone(),
                name,
                class: class.clone(),
                chat: "TALK_FRIEND".into(),
                faction: "your_followers".into(),
                mission: None,
                hostile: false,
                shopkeeper: false,
                shop_class: false,
            };
            hash.record(&(&npc, male))?;
            rules.topics.set_man(&id, male);
            if korean {
                add_korean_name(rules, &npc.name, male);
            }
            rules.templates.insert(id, npc);
        }
        c.state.rules = hash.finish();
        for (slot, at) in squares.into_iter().take(classes.len()).enumerate() {
            let id = self.spawn_npc_seeded(&format!("{TEAM}{slot}"), at, seed)?;
            // Do not let ordinary stair travel split the team on an
            // intermediate floor. They join on the actual starting map.
            if !starts_away {
                self.npc_mut(id).duty = Duty::Follow;
            }
        }
        Ok(())
    }

    fn team_squares(&self, seed: u64, landing: Option<Point>) -> Vec<Point> {
        self.companion_squares(seed ^ PLACE_TAG, landing, 10)
            .into_iter()
            .filter(|&p| self.npc_square_free(p))
            .collect()
    }

    pub(in crate::world) fn bring_starting_followers(&mut self, seed: u64) {
        let ids = self
            .npcs()
            .filter(|n| n.zone == "valley" && n.template.starts_with(TEAM))
            .map(|n| n.id)
            .collect::<Vec<_>>();
        if ids.is_empty() {
            return;
        }
        let zone = self.active_zone().to_owned();
        for (id, at) in ids.into_iter().zip(self.team_squares(seed, None)) {
            let n = self.npc_mut(id);
            n.zone.clone_from(&zone);
            n.position = at;
            n.duty = Duty::Follow;
        }
    }

    /// Turn random residents on for a new game. `chosen` is the start option.
    /// The options of the data or of an imported world can ask for them too.
    pub fn start_random_npcs(&mut self, chosen: bool, seed: u64) -> Result<()> {
        if !self.in_wave(gates::NPC_RANDOM) || self.community.is_none() {
            ensure!(!chosen, "random residents need newer rules and residents");
            return Ok(());
        }
        let options = self.map.catalog().options();
        let density = self.world_options().random_npcs.or_else(|| {
            let wanted = chosen || options.bool("RANDOM_NPC") == Some(true);
            wanted.then(|| {
                options
                    .number("NPC_DENSITY")
                    .map_or(DENSITY, |d| (d.clamp(0.0, 100.0) * 1000.0).round() as u32)
            })
        });
        let Some(density) = density else {
            return Ok(());
        };
        ensure!(
            self.elapsed_moves == 0,
            "random residents need a new campaign"
        );
        let community = self.community.as_mut().expect("checked");
        ensure!(community.state.random.is_none(), "random residents twice");
        community.state.random = Some(Box::new(RandomNpcs {
            density,
            seed,
            chosen,
            born: Vec::new(),
        }));
        Ok(())
    }

    fn random_npc_rules(&self) -> Option<&RandomNpcs> {
        self.community.as_ref()?.state.random.as_deref()
    }

    pub fn random_npcs_enabled(&self) -> bool {
        self.random_npc_rules().is_some()
    }

    /// Whether the start option asked for them.
    pub fn random_npcs_chosen(&self) -> bool {
        self.random_npc_rules().is_some_and(|r| r.chosen)
    }

    /// The factions that arrivals brought. They are no part of the rules that
    /// a checkpoint compares.
    pub(in crate::world) fn random_npc_factions(&self) -> Vec<&str> {
        self.community
            .iter()
            .flat_map(|c| &c.data.0.templates)
            .filter(|(id, _)| id.starts_with(TEMPLATE))
            .map(|(_, t)| t.faction.as_str())
            .collect()
    }

    /// Once for every hour that has passed, BN may add one person.
    pub(in crate::world) fn advance_random_npcs(&mut self, start: u64) {
        if self.random_npc_rules().is_none() {
            return;
        }
        for hour in start / HOUR + 1..=self.elapsed_moves / HOUR {
            if self.hp == 0 {
                return;
            }
            self.random_npc_hour(hour);
        }
    }

    fn random_npc_hour(&mut self, hour: u64) {
        let rules = self.random_npc_rules().expect("checked");
        let (seed, density) = (rules.seed, f64::from(rules.density) / 1000.0);
        let alive = self.npcs().filter(|n| n.alive()).count();
        let odds = chance(alive, density);
        if Random(seed ^ CHANCE_TAG ^ hour).uniform() >= odds || self.npcs().count() >= MAX_NPCS {
            return;
        }
        let Some((zone, at)) = self.random_npc_square(seed ^ PLACE_TAG ^ hour) else {
            return;
        };
        let birth_seed = Random(seed ^ BIRTH_TAG ^ hour).next();
        let korean = self.in_wave(gates::NPC_KOREAN_NAMES);
        let mut next = self.clone();
        let community = next.community.as_mut().expect("checked");
        let birth = Birth {
            npc: community.state.npcs.len() as u32 + 1,
            seed: birth_seed,
            class: class_of(&community.data.0, birth_seed),
            created: hour * HOUR,
        };
        if register(Arc::make_mut(&mut community.data.0), &birth, korean).is_err() {
            return;
        }
        let id = format!("{TEMPLATE}{}", birth.npc);
        let faction = community.data.templates()[&id].faction.clone();
        let standing = Reputation::from(&community.data.factions()[&faction]);
        community.state.factions.insert(faction, standing);
        if next.spawn_npc_on(&id, at, birth_seed, zone).is_err() {
            return;
        }
        let community = next.community.as_mut().expect("checked");
        community
            .state
            .random
            .as_mut()
            .expect("checked")
            .born
            .push(birth);
        *self = next;
    }

    /// BN places them far around the player on the ground. Here that is a
    /// free square of a visited ground map, out of the survivor's sight.
    fn random_npc_square(&self, seed: u64) -> Option<(String, Point)> {
        let zones: Vec<_> = self
            .visited_zones()
            .filter(|id| self.zone_map(id).is_some_and(|m| m.elevation() == 0))
            .map(str::to_owned)
            .collect();
        if zones.is_empty() {
            return None;
        }
        let mut rolls = Random(seed);
        for _ in 0..400 {
            let zone = &zones[rolls.below(zones.len() as u64) as usize];
            let map = self.zone_map(zone)?;
            let at = Point {
                x: rolls.below(u64::from(map.width())) as u16,
                y: rolls.below(u64::from(map.height())) as u16,
            };
            if self.spawn_square_free(zone, at) && (zone != self.active_zone() || !self.can_see(at))
            {
                return Some((zone.clone(), at));
            }
        }
        None
    }

    /// Build the people of a saved game again, before its residents are read.
    pub(super) fn restore_random_npcs(&mut self, saved: &State) -> Result<()> {
        let now = self.elapsed_moves;
        let korean = self.in_wave(gates::NPC_KOREAN_NAMES);
        let community = self.community.as_mut().expect("enabled");
        let start = community.state.random.as_deref();
        let Some(rules) = saved.random.as_deref() else {
            ensure!(start.is_none(), "random resident rules changed");
            return Ok(());
        };
        ensure!(
            start.is_some_and(|s| s.born.is_empty()
                && (s.density, s.seed, s.chosen) == (rules.density, rules.seed, rules.chosen)),
            "random resident rules changed"
        );
        ensure!(
            rules.density > 0 || rules.born.is_empty(),
            "invalid random resident"
        );
        let first = community.state.npcs.len() as u32 + 1;
        let data = Arc::make_mut(&mut community.data.0);
        let (mut last_id, mut last_hour) = (first - 1, 0);
        for birth in &rules.born {
            let hour = birth.created / HOUR;
            ensure!(
                birth.created % HOUR == 0
                    && hour > last_hour
                    && birth.created <= now
                    && birth.npc > last_id
                    && birth.seed == Random(rules.seed ^ BIRTH_TAG ^ hour).next()
                    && birth.class == class_of(data, birth.seed)
                    && saved
                        .npcs
                        .get(birth.npc as usize - 1)
                        .is_some_and(|n| n.template == format!("{TEMPLATE}{}", birth.npc)),
                "invalid random resident"
            );
            register(data, birth, korean)?;
            (last_id, last_hour) = (birth.npc, hour);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;

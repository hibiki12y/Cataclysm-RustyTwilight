//! The game data of the lobby, one set for each list of mods.
//!
//! A set is a catalog, its maps and what a character can start with. Players
//! with the same list share it. A room keeps its set alive for as long as it
//! runs, and a set that nobody uses makes room for another. One thread loads
//! them one after the other, so a player who tries out mods cannot take the
//! processor away from those who play.

use std::{
    collections::{BTreeMap, VecDeque},
    panic::{catch_unwind, AssertUnwindSafe},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};

use anyhow::Result;
use crt_core::{
    mods::ModPlan,
    setup::{Bilingual, WorldSetup},
    Catalog, MapLibrary, OptionValue,
};

use super::auth::{hex_encode, sha256};
use crate::{
    compat::{self, Compatibility},
    translate::Languages,
    web::creation::{Choices, Creator},
};

/// Sets that the server holds beside its own.
pub(crate) const DEFAULT_PACKS: usize = 6;
/// More than one set for each user is never of use.
pub(crate) const MAX_PACKS: usize = super::MAX_LOBBY_USERS;

/// How often the loader looks for sets that nobody uses any more.
const TICK: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug)]
pub(super) struct Limits {
    /// Sets beside the one of the server. None lets nobody choose mods.
    pub packs: usize,
    /// An account keeps a set for so long after its last request for it,
    /// which is the time to create a character.
    pub hold: Duration,
    /// A set that nobody plays with or asks for is dropped after this time.
    pub idle: Duration,
    /// An account can start this many loads in each `window`.
    pub loads: usize,
    pub window: Duration,
    /// How long a player waits for a set before the server gives up.
    pub patience: Duration,
}

impl Limits {
    pub fn new(packs: usize) -> Self {
        Self {
            packs,
            hold: Duration::from_secs(120),
            idle: Duration::from_secs(600),
            loads: 6,
            window: Duration::from_secs(60),
            patience: Duration::from_secs(45),
        }
    }
}

/// Why a player does not get a set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    /// The operator does not let players choose mods.
    Closed,
    /// Others use every set. The wait is known unless all of them play.
    Full(Option<Duration>),
    /// This account loaded too many sets in a short time.
    TooOften(Duration),
    /// The files of these mods cannot be loaded.
    Broken,
    /// The load did not end in time, or the server stops.
    Slow,
}

impl Refusal {
    /// The status, its reason and the code that the browser explains.
    pub fn code(self) -> (u16, &'static str, &'static str) {
        match self {
            Self::Closed => (403, "Forbidden", "mods_closed"),
            Self::Full(_) => (503, "Service Unavailable", "mods_full"),
            Self::TooOften(_) => (429, "Too Many Requests", "mods_too_often"),
            Self::Broken => (422, "Unprocessable Content", "mods_broken"),
            Self::Slow => (503, "Service Unavailable", "mods_slow"),
        }
    }

    /// Whole seconds until another try makes sense.
    pub fn wait(self) -> Option<u64> {
        match self {
            Self::Full(wait) => wait,
            Self::TooOften(wait) => Some(wait),
            _ => None,
        }
        .map(|wait| wait.as_secs() + 1)
    }
}

enum Source<'a> {
    Shared(&'a Catalog, &'a MapLibrary),
    Own(Box<(Catalog, MapLibrary)>),
}

/// The options of a world that decide what a character can choose: no cities
/// at all, how points are spent, and whether professions have an age.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Rules {
    wild: bool,
    /// The letter of the pools, if they are not BN's.
    pools: Option<char>,
    ageless: bool,
}

const POOLS: [(char, &str); 2] = [('m', "multi_pool"), ('n', "no_freeform")];

impl Rules {
    /// Read them from an address such as `cna`. Each set of rules has only one
    /// spelling, so a browser cannot fill the shelf with the same choices.
    pub fn parse(text: &str) -> Option<Self> {
        let mut rules = Self::default();
        for c in text.chars().take(3) {
            match c {
                'c' => rules.wild = true,
                'a' => rules.ageless = true,
                c => rules.pools = Some(POOLS.iter().find(|(letter, _)| *letter == c)?.0),
            }
        }
        (rules.text() == text).then_some(rules)
    }

    fn text(self) -> String {
        let letters = [
            self.wild.then_some('c'),
            self.pools,
            self.ageless.then_some('a'),
        ];
        letters.into_iter().flatten().collect()
    }

    fn of(setup: &WorldSetup) -> Self {
        let value = |id| setup.options.get(id);
        let pools = POOLS.iter().find(|(_, name)| {
            matches!(value("CHARACTER_POINT_POOLS"), Some(OptionValue::Text(text)) if text == name)
        });
        Self {
            wild: value("CITY_SIZE") == Some(&OptionValue::Int(0)),
            pools: pools.map(|(letter, _)| *letter),
            ageless: value("ENFORCE_PROFESSION_AGE_RANGE") == Some(&OptionValue::Bool(false)),
        }
    }

    /// The smallest world with these rules.
    pub fn setup(self) -> WorldSetup {
        let pools = POOLS.iter().find(|(letter, _)| Some(*letter) == self.pools);
        let options = [
            self.wild.then_some(("CITY_SIZE", OptionValue::Int(0))),
            pools.map(|(_, name)| ("CHARACTER_POINT_POOLS", OptionValue::Text((*name).into()))),
            self.ageless
                .then_some(("ENFORCE_PROFESSION_AGE_RANGE", OptionValue::Bool(false))),
        ];
        let options = options.into_iter().flatten();
        WorldSetup {
            options: options.map(|(id, value)| (id.to_owned(), value)).collect(),
            ..Default::default()
        }
    }
}

/// A set keeps the choices of so many other rules. Each takes some megabytes.
const OTHER_CHOICES: usize = 3;

/// One set of game data.
pub(super) struct Pack<'a> {
    pub key: String,
    source: Source<'a>,
    choices: Arc<Choices>,
    /// What a character can start with under other options of the world.
    others: Mutex<BTreeMap<Rules, Arc<Choices>>>,
    /// What a new game with this set writes into its save.
    pub compatibility: Option<Compatibility>,
    pub languages: Arc<Mutex<Languages>>,
}

impl<'a> Pack<'a> {
    /// The set that the server itself was started with.
    pub fn shared(
        plan: Option<&ModPlan>,
        (data, maps): (&'a Catalog, &'a MapLibrary),
        compatibility: Option<Compatibility>,
        mut languages: Languages,
    ) -> Result<Self> {
        Ok(Self {
            key: key(plan),
            source: Source::Shared(data, maps),
            choices: Arc::new(Choices::new(data, &mut languages)?),
            others: Mutex::default(),
            compatibility,
            languages: Arc::new(Mutex::new(languages)),
        })
    }

    /// Another set over the same data, for tests that load many of them.
    #[cfg(test)]
    fn twin(&self, plan: Option<&ModPlan>) -> Self {
        let Source::Shared(data, maps) = self.source else {
            panic!("only the set of the server has twins");
        };
        Self {
            key: key(plan),
            source: Source::Shared(data, maps),
            choices: Arc::clone(&self.choices),
            others: Mutex::default(),
            compatibility: None,
            languages: Arc::clone(&self.languages),
        }
    }

    pub fn data(&self) -> &Catalog {
        match &self.source {
            Source::Shared(data, _) => data,
            Source::Own(pair) => &pair.0,
        }
    }

    pub fn maps(&self) -> &MapLibrary {
        match &self.source {
            Source::Shared(_, maps) => maps,
            Source::Own(pair) => &pair.1,
        }
    }

    /// The set under the options of one world. The mods of the set are those of
    /// the world already.
    pub fn world(&self, setup: &WorldSetup) -> Result<World<'_, 'a>, Bilingual> {
        let changed = if setup.is_default() {
            None
        } else {
            Some(self.data().for_world(setup)?)
        };
        Ok(World {
            pack: self,
            changed,
        })
    }

    pub fn mod_ids(&self) -> Option<&[String]> {
        self.compatibility.as_ref().and_then(Compatibility::mod_ids)
    }

    pub fn approved(&self) -> &[String] {
        let setup = self.compatibility.as_ref();
        setup.map_or(&[], Compatibility::approved_scripts)
    }
}

/// A set of game data under the options of one world.
pub(super) struct World<'p, 'a> {
    pack: &'p Pack<'a>,
    changed: Option<Catalog>,
}

impl World<'_, '_> {
    pub fn data(&self) -> &Catalog {
        self.changed.as_ref().unwrap_or_else(|| self.pack.data())
    }

    pub fn creator(&self) -> Result<Creator<'_>> {
        // An option that a mod fixes is gone from the setup, and its value is
        // in the choices of the set.
        let rules = Rules::of(self.data().world_setup());
        if rules == Rules::default() {
            return Ok(Creator::over(self.data(), Arc::clone(&self.pack.choices)));
        }
        if let Some(choices) = lock(&self.pack.others).get(&rules) {
            return Ok(Creator::over(self.data(), Arc::clone(choices)));
        }
        let choices = Choices::new(self.data(), &mut lock(&self.pack.languages))?;
        let choices = Arc::new(choices);
        let mut others = lock(&self.pack.others);
        if others.len() >= OTHER_CHOICES {
            others.pop_first();
        }
        others.insert(rules, Arc::clone(&choices));
        Ok(Creator::over(self.data(), choices))
    }
}

/// The address of a set. It depends on the mods and their order alone, so a
/// browser can go on with it after the server has started again. The game
/// without a plan and one that names only the core have different saves.
pub(super) fn key(plan: Option<&ModPlan>) -> String {
    let Some(plan) = plan else {
        return "0".repeat(KEY_LENGTH);
    };
    let ids: Vec<_> = plan.ids().collect();
    let mut key = hex_encode(&sha256(ids.join("\n").as_bytes()));
    key.truncate(KEY_LENGTH);
    key
}

const KEY_LENGTH: usize = 16;

pub(super) fn valid_key(key: &str) -> bool {
    super::valid_save_id(key)
}

/// Reads sets from the disk. The translations are shared by all sets whose
/// mods bring the same ones, because an open language is never closed again.
pub(super) struct Shop {
    data_dir: PathBuf,
    /// The scripts that the operator allows.
    approved: Vec<String>,
    languages: Mutex<BTreeMap<Vec<PathBuf>, Arc<Mutex<Languages>>>>,
}

impl Shop {
    pub fn new(data_dir: &Path, approved: &[String]) -> Self {
        Self {
            data_dir: data_dir.to_path_buf(),
            approved: approved.to_vec(),
            languages: Mutex::default(),
        }
    }

    pub fn load<'a>(&self, plan: Option<&ModPlan>) -> Result<Pack<'a>> {
        let (mut data, maps) = compat::start_maps(&self.data_dir, plan)?;
        data.enable_implant_rules();
        crate::mission::PowerOptions::prepare_mod_magic(&mut data, plan)?;
        let active = |id: &&String| plan.is_some_and(|p| p.ids().any(|other| other == *id));
        let scripts: Vec<_> = self.approved.iter().filter(active).cloned().collect();
        let options = compat::Options {
            lua: (!scripts.is_empty()).then_some(scripts),
            ..Default::default()
        };
        let compatibility = options.setup(&data, plan, None)?;
        let languages = {
            let mut shelf = lock(&self.languages);
            let folders = Languages::translated(plan);
            let made = || Arc::new(Mutex::new(Languages::new(&self.data_dir, plan)));
            Arc::clone(shelf.entry(folders).or_insert_with(made))
        };
        let choices = Choices::new(&data, &mut lock(&languages))?;
        Ok(Pack {
            key: key(plan),
            source: Source::Own(Box::new((data, maps))),
            choices: Arc::new(choices),
            others: Mutex::default(),
            compatibility,
            languages,
        })
    }
}

enum Stage<'a> {
    Waiting(Option<ModPlan>),
    Loading,
    Ready(Arc<Pack<'a>>),
    Broken,
}

struct Entry<'a> {
    stage: Stage<'a>,
    used: Instant,
}

impl Entry<'_> {
    /// The registry holds one reference, and every room holds another.
    fn played(&self) -> bool {
        matches!(&self.stage, Stage::Ready(pack) if Arc::strong_count(pack) > 1)
    }

    fn pending(&self) -> bool {
        matches!(self.stage, Stage::Waiting(_) | Stage::Loading)
    }
}

#[derive(Default)]
struct State<'a> {
    entries: BTreeMap<String, Entry<'a>>,
    queue: VecDeque<String>,
    /// The set that an account chose last, and until when it stays.
    holds: BTreeMap<String, (String, Instant)>,
    loads: BTreeMap<String, VecDeque<Instant>>,
    /// Sets on their way out. The loader frees them, which takes a while.
    dropped: Vec<Arc<Pack<'a>>>,
    closed: bool,
}

/// What a player finds after asking for a set.
pub(super) enum Stand<'a> {
    Ready(Arc<Pack<'a>>),
    /// The number of sets that load before this one.
    Loading(usize),
}

type Load<'a> = Box<dyn Fn(Option<&ModPlan>) -> Result<Pack<'a>> + Send + Sync + 'a>;

pub(super) struct Packs<'a> {
    own: Arc<Pack<'a>>,
    load: Load<'a>,
    limits: Limits,
    state: Mutex<State<'a>>,
    changed: Condvar,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl<'a> Packs<'a> {
    pub fn new(own: Pack<'a>, limits: Limits, load: Load<'a>) -> Self {
        Self {
            own: Arc::new(own),
            load,
            limits,
            state: Mutex::default(),
            changed: Condvar::new(),
        }
    }

    /// The set that the server was started with. It always stays.
    pub fn own(&self) -> &Arc<Pack<'a>> {
        &self.own
    }

    /// Ask for a set without waiting for it. This starts a load if the
    /// account may do so, and keeps the set for the account.
    pub fn ask(&self, account: &str, plan: Option<&ModPlan>) -> Result<Stand<'a>, Refusal> {
        let key = key(plan);
        if key == self.own.key {
            lock(&self.state).holds.remove(account);
            return Ok(Stand::Ready(Arc::clone(&self.own)));
        }
        if self.limits.packs == 0 {
            return Err(Refusal::Closed);
        }
        let now = Instant::now();
        let mut state = lock(&self.state);
        if state.closed {
            return Err(Refusal::Slow);
        }
        state.refresh(now, &self.limits);
        if let Some(entry) = state.entries.get_mut(&key) {
            entry.used = now;
            let stand = match &entry.stage {
                Stage::Ready(pack) => Stand::Ready(Arc::clone(pack)),
                Stage::Broken => return Err(Refusal::Broken),
                Stage::Waiting(_) | Stage::Loading => Stand::Loading(state.ahead(&key)),
            };
            state.hold(account, &key, now + self.limits.hold);
            return Ok(stand);
        }
        let loads = state.loads.entry(account.to_owned()).or_default();
        if loads.len() >= self.limits.loads {
            let wait = self.limits.window.saturating_sub(now - loads[0]);
            return Err(Refusal::TooOften(wait));
        }
        // The set that this account chose before counts as free now.
        let before = state.holds.remove(account);
        if let Err(refusal) = state.make_room(now, self.limits.packs) {
            state.holds.extend(before.map(|b| (account.to_owned(), b)));
            return Err(refusal);
        }
        let loads = state.loads.entry(account.to_owned()).or_default();
        loads.push_back(now);
        state.queue.push_back(key.clone());
        let stage = Stage::Waiting(plan.cloned());
        state
            .entries
            .insert(key.clone(), Entry { stage, used: now });
        state.hold(account, &key, now + self.limits.hold);
        let ahead = state.ahead(&key);
        drop(state);
        self.changed.notify_all();
        Ok(Stand::Loading(ahead))
    }

    /// Like `ask`, but wait until the set is there.
    pub fn open(&self, account: &str, plan: Option<&ModPlan>) -> Result<Arc<Pack<'a>>, Refusal> {
        let deadline = Instant::now() + self.limits.patience;
        loop {
            if let Stand::Ready(pack) = self.ask(account, plan)? {
                return Ok(pack);
            }
            let key = key(plan);
            let left = deadline.saturating_duration_since(Instant::now());
            let state = lock(&self.state);
            let waits = |state: &mut State<'a>| {
                !state.closed && state.entries.get(&key).is_some_and(Entry::pending)
            };
            let (state, over) = self
                .changed
                .wait_timeout_while(state, left, waits)
                .unwrap_or_else(|e| e.into_inner());
            if over.timed_out() || state.closed {
                return Err(Refusal::Slow);
            }
        }
    }

    /// Drop any pre-game reservation held by `account` so another player can
    /// immediately reuse the slot when no room keeps the set alive.
    pub fn release(&self, account: &str) {
        lock(&self.state).holds.remove(account);
    }

    /// A set by its address, if it is loaded. `account` keeps it for longer.
    pub fn find(&self, account: Option<&str>, key: &str) -> Option<Arc<Pack<'a>>> {
        if key == self.own.key {
            return Some(Arc::clone(&self.own));
        }
        let now = Instant::now();
        let mut state = lock(&self.state);
        let entry = state.entries.get_mut(key)?;
        let Stage::Ready(pack) = &entry.stage else {
            return None;
        };
        let pack = Arc::clone(pack);
        if let Some(account) = account {
            entry.used = now;
            state.hold(account, key, now + self.limits.hold);
        }
        Some(pack)
    }

    /// Load what players ask for until the server stops.
    pub fn run(&self, shutdown: &AtomicBool) {
        loop {
            let mut state = lock(&self.state);
            if shutdown.load(Ordering::Acquire) {
                state.closed = true;
                drop(state);
                return self.changed.notify_all();
            }
            state.refresh(Instant::now(), &self.limits);
            let dropped = std::mem::take(&mut state.dropped);
            if !dropped.is_empty() {
                // Free the memory before another set takes some.
                drop(state);
                drop(dropped);
                continue;
            }
            let Some(key) = state.queue.pop_front() else {
                let waited = self.changed.wait_timeout(state, TICK);
                drop(waited.unwrap_or_else(|e| e.into_inner()));
                continue;
            };
            let Some(entry) = state.entries.get_mut(&key) else {
                continue;
            };
            let Stage::Waiting(plan) = std::mem::replace(&mut entry.stage, Stage::Loading) else {
                continue;
            };
            drop(state);
            let loaded = catch_unwind(AssertUnwindSafe(|| (self.load)(plan.as_ref())));
            let stage = match loaded {
                Ok(Ok(pack)) => Stage::Ready(Arc::new(pack)),
                Ok(Err(err)) => {
                    eprintln!("crt --lobby could not load a set of mods: {err:#}");
                    Stage::Broken
                }
                Err(_) => Stage::Broken,
            };
            let used = Instant::now();
            lock(&self.state).entries.insert(key, Entry { stage, used });
            self.changed.notify_all();
        }
    }
}

impl<'a> State<'a> {
    /// How many sets load before this one.
    fn ahead(&self, key: &str) -> usize {
        let loading = |e: &&Entry<'_>| matches!(e.stage, Stage::Loading);
        match self.queue.iter().position(|k| k == key) {
            Some(place) => place + self.entries.values().filter(loading).count(),
            None => 0,
        }
    }

    fn hold(&mut self, account: &str, key: &str, until: Instant) {
        self.holds
            .insert(account.to_owned(), (key.to_owned(), until));
    }

    fn held(&self, key: &str) -> bool {
        self.holds.values().any(|(held, _)| held == key)
    }

    /// Forget what is over. A set in a room counts as used until the room
    /// closes.
    fn refresh(&mut self, now: Instant, limits: &Limits) {
        self.holds.retain(|_, (_, until)| *until > now);
        self.loads.retain(|_, starts| {
            while starts.front().is_some_and(|t| now - *t >= limits.window) {
                starts.pop_front();
            }
            !starts.is_empty()
        });
        let mut over = vec![];
        for (key, entry) in &mut self.entries {
            if entry.played() {
                entry.used = now;
            }
            let age = now.saturating_duration_since(entry.used);
            let end = match entry.stage {
                Stage::Ready(_) => limits.idle,
                // The next try can go better, for example after a full disk.
                Stage::Broken => limits.window,
                Stage::Waiting(_) | Stage::Loading => continue,
            };
            if age >= end {
                over.push(key.clone());
            }
        }
        for key in over {
            if !self.held(&key) {
                self.discard(&key);
            }
        }
    }

    fn discard(&mut self, key: &str) {
        self.queue.retain(|k| k != key);
        if let Some(Entry {
            stage: Stage::Ready(pack),
            ..
        }) = self.entries.remove(key)
        {
            self.dropped.push(pack);
        }
    }

    /// Let go of the sets that were not used for the longest time until one
    /// more fits. Nobody loses a set that a room or another player needs.
    fn make_room(&mut self, now: Instant, limit: usize) -> Result<(), Refusal> {
        loop {
            let kept = |e: &&Entry<'_>| !matches!(e.stage, Stage::Broken);
            if self.entries.values().filter(kept).count() < limit {
                return Ok(());
            }
            let free = self.entries.iter().filter(|(key, entry)| {
                let idle = matches!(entry.stage, Stage::Ready(_) | Stage::Waiting(_));
                idle && !entry.played() && !self.held(key)
            });
            let Some(oldest) = free.min_by_key(|(_, e)| e.used).map(|(k, _)| k.clone()) else {
                return Err(Refusal::Full(self.next_free(now)));
            };
            self.discard(&oldest);
        }
    }

    /// When the first set gets free that nobody plays with, if nobody asks
    /// for it again.
    fn next_free(&self, now: Instant) -> Option<Duration> {
        let end = |key: &str| {
            let ends = self.holds.values().filter(|(held, _)| held == key);
            ends.map(|(_, until)| *until).max()
        };
        let free = self.entries.iter().filter(|(_, entry)| !entry.played());
        let ends = free.filter_map(|(key, _)| end(key));
        ends.min().map(|end| end.saturating_duration_since(now))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{atomic::AtomicUsize, Weak};

    use crt_core::mods::ModIndex;

    use super::*;
    use crate::client::tests::checkout;

    const SOON: Duration = Duration::from_secs(20);

    fn plan(id: &str) -> ModPlan {
        let mods = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
        let index = ModIndex::discover(&mods).unwrap();
        index.resolve(&["bn", id]).unwrap()
    }

    /// A registry whose sets are twins of the checkout, so a load costs
    /// nothing. The loader runs beside the test and stops after it. Broken
    /// lists are those that hold MMA, and it dies for DinoMod.
    fn with_packs(limits: Limits, test: impl FnOnce(&Packs<'_>, &AtomicUsize)) {
        let (data, maps) = checkout();
        let languages = Languages::new(Path::new("missing"), None);
        let own = Pack::shared(None, (data, maps), None, languages).unwrap();
        let twins = own.twin(None);
        let loads = AtomicUsize::new(0);
        let load = |plan: Option<&ModPlan>| {
            loads.fetch_add(1, Ordering::AcqRel);
            let has = |id: &str| plan.unwrap().ids().any(|other| other == id);
            anyhow::ensure!(!has("MMA"), "a broken mod");
            assert!(!has("DinoMod"), "a mod that breaks the loader");
            Ok(twins.twin(plan))
        };
        let packs = Packs::new(own, limits, Box::new(load));
        let shutdown = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| packs.run(&shutdown));
            // A failed test must stop the loader too, or it never ends.
            let result = catch_unwind(AssertUnwindSafe(|| test(&packs, &loads)));
            shutdown.store(true, Ordering::Release);
            if let Err(panic) = result {
                std::panic::resume_unwind(panic);
            }
        });
    }

    fn limits(packs: usize) -> Limits {
        Limits {
            loads: 100,
            patience: SOON,
            ..Limits::new(packs)
        }
    }

    fn keys(packs: &Packs<'_>) -> Vec<String> {
        lock(&packs.state).entries.keys().cloned().collect()
    }

    fn gone(pack: &Weak<Pack<'_>>) -> bool {
        let end = Instant::now() + SOON;
        while pack.strong_count() > 0 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        pack.strong_count() == 0
    }

    /// Two players with the same list must share one set, and the list of the
    /// server must not load again. Otherwise 32 users would need 32 times the
    /// memory. Open the same list for two accounts and compare the pointers.
    #[test]
    fn players_with_the_same_list_share_a_set() {
        with_packs(limits(2), |packs, loads| {
            let list = plan("speedydex");
            let first = packs.open("lee", Some(&list)).unwrap();
            let second = packs.open("kim", Some(&list)).unwrap();
            assert!(Arc::ptr_eq(&first, &second));
            assert_eq!(first.key, key(Some(&list)));
            assert!(Arc::ptr_eq(&packs.open("lee", None).unwrap(), packs.own()));
            assert_eq!(loads.load(Ordering::Acquire), 1);
            assert!(packs.find(None, &first.key).is_some());
            assert!(packs.find(None, "0123456789abcdef").is_none());
        });
    }

    /// The memory of the server has room for a few sets. A new one must take
    /// the place of one that nobody plays with, a room must keep its own, and
    /// a player must hear how long to wait when all are taken. Fill two places
    /// with a room and a player who still creates a character, and ask again.
    #[test]
    fn a_full_registry_drops_only_what_nobody_needs() {
        with_packs(limits(2), |packs, _| {
            let room = packs.open("lee", Some(&plan("speedydex"))).unwrap();
            let chosen = packs.open("kim", Some(&plan("exotic_ammo"))).unwrap();
            let chosen_key = chosen.key.clone();
            let unused = Arc::downgrade(&chosen);
            drop(chosen);
            let refused = packs.open("park", Some(&plan("fuji_mpp")));
            let Err(refusal @ Refusal::Full(Some(wait))) = refused.map(|_| ()) else {
                panic!("the character creation of another player lost its data");
            };
            assert!(wait <= Duration::from_secs(120) && refusal.wait() > Some(0));

            // Another choice of the same player gives the first one back.
            let next = packs.open("kim", Some(&plan("fuji_mpp"))).unwrap();
            assert!(gone(&unused), "the memory of the old set");
            assert!(!keys(packs).contains(&chosen_key));
            let refused = packs.open("park", Some(&plan("exotic_ammo")));
            assert_eq!(refused.map(|_| ()), Err(Refusal::Full(None)));
            assert_eq!(keys(packs).len(), 2);
            drop((room, next));
        });
    }

    /// One account must not keep the loader busy for the others. Let it load
    /// two lists, which is its limit here. The third must be refused with a
    /// wait, while a loaded list and other accounts go on.
    #[test]
    fn an_account_loads_a_few_sets_in_a_minute() {
        let limits = Limits {
            loads: 2,
            ..limits(6)
        };
        with_packs(limits, |packs, _| {
            for id in ["speedydex", "exotic_ammo"] {
                packs.open("lee", Some(&plan(id))).unwrap();
            }
            let third = plan("fuji_mpp");
            let refused = packs.open("lee", Some(&third)).map(|_| ());
            assert!(matches!(refused, Err(Refusal::TooOften(w)) if w <= limits.window));
            packs.open("lee", Some(&plan("speedydex"))).unwrap();
            packs.open("kim", Some(&third)).unwrap();
            packs.open("lee", Some(&third)).unwrap();
        });
    }

    /// A mod with bad files must not stop the server or be read again on each
    /// request. The first list here gives an error and the second a panic.
    #[test]
    fn a_broken_set_is_refused_and_the_loader_goes_on() {
        with_packs(limits(2), |packs, loads| {
            for id in ["MMA", "DinoMod", "MMA", "DinoMod"] {
                let refused = packs.open("lee", Some(&plan(id)));
                assert_eq!(refused.map(|_| ()), Err(Refusal::Broken), "{id}");
            }
            assert_eq!(loads.load(Ordering::Acquire), 2);
            packs.open("lee", Some(&plan("speedydex"))).unwrap();
        });
        with_packs(limits(0), |packs, _| {
            let refused = packs.open("lee", Some(&plan("speedydex")));
            assert_eq!(refused.map(|_| ()), Err(Refusal::Closed));
        });
    }

    /// The memory of a set must come back after a while without a player, but
    /// not while a room still uses it. Take short times and watch the sets.
    #[test]
    fn an_unused_set_goes_after_a_while() {
        let limits = Limits {
            hold: Duration::from_millis(20),
            idle: Duration::from_millis(50),
            ..limits(2)
        };
        with_packs(limits, |packs, _| {
            let room = packs.open("lee", Some(&plan("speedydex"))).unwrap();
            let other = packs.open("kim", Some(&plan("exotic_ammo"))).unwrap();
            let left = Arc::downgrade(&other);
            drop(other);
            assert!(gone(&left));
            assert_eq!(keys(packs), [room.key.as_str()]);
            let left = Arc::downgrade(&room);
            drop(room);
            assert!(gone(&left));
        });
    }

    /// Releasing a hold frees a slot immediately when no other account or
    /// active room needs the set, without dropping shared or running sets.
    #[test]
    fn releasing_a_hold_frees_only_unshared_unused_sets() {
        with_packs(limits(1), |packs, _| {
            let list = plan("speedydex");
            let first = packs.open("lee", Some(&list)).unwrap();
            let unused = Arc::downgrade(&first);
            drop(first);
            assert!(matches!(
                packs.open("kim", Some(&plan("exotic_ammo"))).map(|_| ()),
                Err(Refusal::Full(Some(_)))
            ));

            // Shared hold: releasing one account keeps the other's reservation.
            let _shared = packs.open("park", Some(&list)).unwrap();
            drop(_shared);
            packs.release("lee");
            assert!(matches!(
                packs.open("kim", Some(&plan("exotic_ammo"))).map(|_| ()),
                Err(Refusal::Full(Some(_)))
            ));

            // Once all holds are released with zero rooms, the slot frees immediately.
            packs.release("park");
            let next = packs.open("kim", Some(&plan("exotic_ammo"))).unwrap();
            assert!(gone(&unused));
            drop(next);
            packs.release("kim");

            // An active room reference keeps the set alive even after release.
            let room = packs.open("lee", Some(&list)).unwrap();
            packs.release("lee");
            assert_eq!(
                packs.open("kim", Some(&plan("exotic_ammo"))).map(|_| ()),
                Err(Refusal::Full(None))
            );
            drop(room);
        });
    }
}

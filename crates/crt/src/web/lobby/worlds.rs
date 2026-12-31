//! The mods that a player asks for: checks of the list and the requests that
//! load it. A request names only ids, and the server looks them up in the
//! folders that the operator gave it.

#[cfg(test)]
mod tests;

use std::{collections::BTreeMap, fs, net::TcpStream, path::Path, sync::Arc};

use anyhow::Result;

use crt_core::{
    mods::{Misfit, ModIndex, ModPlan},
    setup::{mod_entries, random_world_name, world_options, Bilingual, ModEntry, WorldSetup},
    OptionValue,
};
use serde::{Deserialize, Serialize};

use super::{
    auth::{fill_random, write_atomic_private, AuthStore},
    packs::{valid_key, Pack, Refusal, Rules, Stand},
    RequestCtx,
};
use crate::{
    compat,
    web::{
        creation::{check_same_origin, json_error},
        http,
    },
};

/// A list never needs more ids than there are mods.
const MAX_IDS: usize = 256;

/// Mods that bring something without their scripts, and what is missing then.
/// The other mods with scripts do nothing useful without them.
const PARTLY: [(&str, &str, &str); 2] = [
    (
        "civilians",
        "이 서버는 스크립트를 실행하지 않습니다. 시민이 건물 안에 미리 배치되지 않고 시체를 훼손하지도 \
         않으며, 모드의 설정 메뉴도 없습니다. 좀비 무리에 섞인 시민은 나타납니다.",
        "This server runs no scripts. No civilians wait inside buildings, none pulp corpses, and the \
         settings menu of the mod is missing. Civilians still appear among the groups of zombies.",
    ),
    (
        "weather_variants",
        "이 서버는 스크립트를 실행하지 않습니다. 지자기 폭풍이 바이오닉을 충전하지 않습니다.",
        "This server runs no scripts. A geomagnetic storm does not charge bionics.",
    ),
];

/// One mod on the page of a new world.
#[derive(Serialize)]
struct Offer {
    #[serde(flatten)]
    entry: ModEntry,
    /// Why a player cannot choose it.
    blocked: Option<Bilingual>,
    /// What it does not do on this server.
    lacks: Option<Bilingual>,
    /// The options of the world that it sets above every choice.
    fixes: BTreeMap<&'static str, OptionValue>,
}

/// What one mod sets, without the mods that it needs. A mod whose files are
/// broken is refused when it loads, so this needs no error.
fn fixes(index: &ModIndex, id: &str) -> BTreeMap<&'static str, OptionValue> {
    let read = || index.resolve(&[compat::CORE, id]).ok()?.options().ok();
    let options = read().map(|options| world_options(&options));
    let fixed = options.into_iter().flatten().filter_map(|option| {
        let fix = option.fixed?;
        (fix.mod_id.as_deref() == Some(id)).then_some((option.id, fix.value))
    });
    fixed.collect()
}

/// The mods whose scripts a player would need but does not get.
fn stays_off(id: &str, approved: &[String]) -> bool {
    !approved.iter().any(|other| other == id) && !PARTLY.iter().any(|(other, ..)| *other == id)
}

/// The answer to a page that asks which mods there are. It stays the same for
/// as long as the server runs.
pub(super) fn offers(index: Option<&ModIndex>, own: &Pack) -> String {
    let offer = |entry: ModEntry| {
        let off = entry.scripts && !entry.core;
        let blocked = (off && stays_off(&entry.id, own.approved())).then(|| {
            Bilingual::new(
                "스크립트로 움직이는 모드입니다. 이 서버는 스크립트를 실행하지 않으므로 고를 수 없습니다.",
                "This mod works through scripts. This server does not run them, so it cannot be chosen.",
            )
        });
        let missing = PARTLY.iter().find(|(id, ..)| {
            off && *id == entry.id && !own.approved().iter().any(|other| other == id)
        });
        let lacks = missing.map(|&(_, ko, en)| Bilingual::new(ko, en));
        let fixes = match index {
            Some(index) if !entry.core && blocked.is_none() => fixes(index, &entry.id),
            _ => BTreeMap::new(),
        };
        Offer {
            entry,
            blocked,
            lacks,
            fixes,
        }
    };
    let mods: Vec<_> = index
        .map(mod_entries)
        .into_iter()
        .flatten()
        .map(offer)
        .collect();
    let core = [compat::CORE.to_owned()];
    // The page learns from the mods which options they fix. Only a fix of the
    // core data belongs to every world.
    let mut options = world_options(own.data().options());
    for option in &mut options {
        option.fixed = option.fixed.take().filter(|fix| fix.mod_id.is_none());
    }
    serde_json::json!({
        "ok": true,
        "open": index.is_some(),
        "defaults": own.mod_ids().unwrap_or(&core),
        "mods": mods,
        "options": options,
    })
    .to_string()
}

/// What the list of saves shows of a world. It lies beside the save, because
/// reading a whole save for one line would take too long.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct WorldLabel {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// How many mods lie over the core.
    pub mods: usize,
}

const LABEL_FILE: &str = "world.json";

impl WorldLabel {
    pub fn new(ids: Option<&[String]>, setup: &WorldSetup) -> Self {
        let mods = ids.into_iter().flatten().filter(|id| *id != compat::CORE);
        Self {
            name: setup.name.clone(),
            mods: mods.count(),
        }
    }

    /// A save of an older release has none. Its line only shows less then.
    pub fn read(dir: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(dir.join(LABEL_FILE)).ok()?).ok()
    }

    /// Write the label if the folder lacks it or it says something else. The
    /// game can start without it.
    pub fn keep(&self, dir: &Path) {
        if Self::read(dir).as_ref() == Some(self) {
            return;
        }
        let bytes = serde_json::to_vec(self).expect("a label of text and numbers");
        if let Err(err) = write_atomic_private(&dir.join(LABEL_FILE), &bytes) {
            eprintln!("crt --lobby could not label a world: {err:#}");
        }
    }

    pub fn discard(dir: &Path) {
        let _ = fs::remove_file(dir.join(LABEL_FILE));
    }
}

/// Why a game cannot start with the mods of a player.
#[derive(Debug)]
pub(super) enum Problem {
    /// Not a list that this server could ever load.
    Invalid,
    Misfit(Misfit),
    /// These mods need scripts, which only the operator can allow.
    Scripts(Vec<String>),
    /// The save names mods in another order than they load in now.
    Changed,
    /// A name or an option that the page would not send.
    World(Bilingual),
    Refused(Refusal),
}

impl From<Refusal> for Problem {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl Problem {
    pub fn send(&self, stream: &mut TcpStream, method: &str) {
        let mut body = serde_json::json!({ "ok": false });
        let (status, reason, error) = match self {
            Self::Invalid => (400, "Bad Request", "mods_invalid"),
            Self::Changed => (409, "Conflict", "mods_changed"),
            Self::World(text) => {
                body["text"] = serde_json::json!(text);
                (400, "Bad Request", "world_invalid")
            }
            Self::Refused(refusal) => {
                body["wait"] = refusal.wait().into();
                refusal.code()
            }
            Self::Scripts(ids) => {
                body["mods"] = ids.as_slice().into();
                (400, "Bad Request", "mods_scripts")
            }
            Self::Misfit(misfit) => {
                let (error, ids) = match misfit {
                    Misfit::Missing(mods) => {
                        let ids = mods.iter().map(|m| m.id.as_str()).collect();
                        ("mods_missing", ids)
                    }
                    Misfit::Obsolete { id } => ("mods_obsolete", vec![id.as_str()]),
                    Misfit::Conflict { id, other } => {
                        ("mods_conflict", vec![id.as_str(), other.as_str()])
                    }
                    Misfit::Cycle { .. } | Misfit::Core => ("mods_invalid", vec![]),
                };
                body["mods"] = ids.into();
                (400, "Bad Request", error)
            }
        };
        body["error"] = error.into();
        let _ = http::serve_json_status(stream, method, status, reason, &body.to_string(), &[]);
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ask {
    mods: Vec<String>,
    expected_user: Option<String>,
}

impl<'d> RequestCtx<'_, 'd> {
    /// The load order of a list, or none for the game without mods.
    fn plan(&self, ids: &[String], saved: bool) -> Result<Option<ModPlan>, Problem> {
        if ids.len() > MAX_IDS || compat::validate_ids(ids).is_err() {
            return Err(Problem::Invalid);
        }
        if !saved && ids.iter().all(|id| id == compat::CORE) {
            return Ok(None);
        }
        let index = self.mods.ok_or(Refusal::Closed)?;
        let names: Vec<_> = ids.iter().map(String::as_str).collect();
        let plan = if saved {
            index.resolve_existing(&names)
        } else {
            index.resolve(&names)
        };
        let plan = plan.map_err(Problem::Misfit)?;
        if saved {
            let same = plan.ids().eq(names);
            return if same {
                Ok(Some(plan))
            } else {
                Err(Problem::Changed)
            };
        }
        // The operator may start the server with any mods.
        let own = self.packs.own();
        if own.mod_ids().is_some_and(|ids| plan.ids().eq(ids)) {
            return Ok(Some(plan));
        }
        let scripts = plan.ids().filter(|id| {
            let info = &index.entries()[*id];
            !info.core && info.has_scripts() && stays_off(id, own.approved())
        });
        let scripts: Vec<_> = scripts.map(str::to_owned).collect();
        if !scripts.is_empty() {
            return Err(Problem::Scripts(scripts));
        }
        Ok(Some(plan))
    }

    /// The set for a new game, once it is loaded. Without a list these are the
    /// mods of the operator.
    pub(super) fn pack(&self, account: &str, ids: &[String]) -> Result<Arc<Pack<'d>>, Problem> {
        if ids.is_empty() {
            return Ok(Arc::clone(self.packs.own()));
        }
        let plan = self.plan(ids, false)?;
        Ok(self.packs.open(account, plan.as_ref())?)
    }

    /// The set of a save, which names its mods in their load order.
    pub(super) fn saved_pack(
        &self,
        account: &str,
        ids: Option<&[String]>,
    ) -> Result<Arc<Pack<'d>>, Problem> {
        // The set of the server needs no list of mods to look anything up.
        let own = self.packs.own();
        if own.mod_ids() == ids {
            return Ok(Arc::clone(own));
        }
        let plan = ids.map(|ids| self.plan(ids, true)).transpose()?.flatten();
        Ok(self.packs.open(account, plan.as_ref())?)
    }

    /// Split `lang=ko&mods=KEY&rules=c` into the language, the loaded set and
    /// the rules for a character. Without a key this is the set of the server.
    pub(super) fn creation<'q>(
        &self,
        query: &'q str,
        account: Option<&str>,
    ) -> Option<(&'q str, Arc<Pack<'d>>, Rules)> {
        let (query, rules) = match query.split_once("&rules=") {
            Some((query, rules)) => (query, Rules::parse(rules)?),
            None => (query, Rules::default()),
        };
        let Some((query, key)) = query.split_once("&mods=") else {
            return Some((query, Arc::clone(self.packs.own()), rules));
        };
        let pack = valid_key(key).then(|| self.packs.find(account, key))??;
        Some((query, pack, rules))
    }

    /// One of BN's names for a world, chosen at random.
    pub(super) fn serve_name(&self, req: &http::Request, stream: &mut TcpStream) {
        let method = &req.method;
        let korean = match req.query.as_str() {
            "lang=ko" => true,
            "lang=en" => false,
            _ => return json_error(stream, method, 400, "Bad Request", "invalid_language"),
        };
        let mut roll = [0; 8];
        if fill_random(&mut roll).is_err() {
            return json_error(stream, method, 500, "Internal Server Error", "no_name");
        }
        let name = random_world_name(korean, u64::from_le_bytes(roll));
        let _ = http::serve_json(
            stream,
            method,
            &serde_json::json!({ "name": name }).to_string(),
        );
    }

    /// Tell which mods there are, or load those of a list. The browser asks
    /// again until they are there.
    pub(super) fn serve_mods(
        &self,
        req: &http::Request,
        body: &[u8],
        stream: &mut TcpStream,
        auth: &AuthStore,
    ) {
        let method = &req.method;
        if matches!(method.as_str(), "GET" | "HEAD") {
            let _ = http::serve_json(stream, method, self.offers);
            return;
        }
        if method != "POST" {
            let allow = "Allow: GET, HEAD, POST\r\n";
            let _ = http::write_error(stream, 405, "Method Not Allowed", allow);
            return;
        }
        if !check_same_origin(req, self.local_addr, self.allowed_hosts) {
            return json_error(stream, method, 403, "Forbidden", "origin");
        }
        let (bucket, owner) = match auth.authenticate(req) {
            Some((_, user)) => (user.user.clone(), Some(user.user)),
            // Anonymous visitors on a guest lobby share one mod-pack bucket
            // without minting a guest session or temp save directory.
            None if auth.guest_idle.is_some() => ("__guest__".to_owned(), None),
            None => return json_error(stream, method, 401, "Unauthorized", "Sign in required."),
        };
        let Ok(ask) = serde_json::from_slice::<Ask>(body) else {
            return Problem::Invalid.send(stream, method);
        };
        if ask.expected_user.is_some() && ask.expected_user != owner {
            return json_error(stream, method, 409, "Conflict", "account_changed");
        }
        let plan = match self.plan(&ask.mods, false) {
            Ok(plan) => plan,
            Err(problem) => return problem.send(stream, method),
        };
        let (status, reason, mut answer) = match self.packs.ask(&bucket, plan.as_ref()) {
            Ok(Stand::Ready(_)) => (200, "OK", serde_json::json!({ "ready": true })),
            Ok(Stand::Loading(ahead)) => {
                let answer = serde_json::json!({ "ready": false, "ahead": ahead });
                (202, "Accepted", answer)
            }
            Err(refusal) => return Problem::Refused(refusal).send(stream, method),
        };
        answer["ok"] = true.into();
        answer["key"] = super::packs::key(plan.as_ref()).into();
        answer["mods"] = plan.iter().flat_map(ModPlan::ids).collect();
        let _ = http::serve_json_status(stream, method, status, reason, &answer.to_string(), &[]);
    }
}

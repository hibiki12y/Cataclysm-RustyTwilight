//! Source paths come exclusively from the player's coordinates. Only committed
//! SQLite pages are safe to read with immutable=1, which suppresses all sidecars.
use super::limits::{
    check_values, ImportLimit, LimitExceeded, MAX_MAP_RECORD, MAX_REGION_RECORD, MAX_TOTAL,
};
use anyhow::{ensure, Context, Result};
use std::{
    fs,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};

fn regular(root: &Path, relative: &str) -> Result<Option<PathBuf>> {
    let mut path = root.to_owned();
    let mut parts = relative.split('/').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        let meta = match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            meta => meta?,
        };
        ensure!(
            if parts.peek().is_some() {
                meta.is_dir()
            } else {
                meta.is_file()
            },
            "unexpected BN file type at {}",
            path.display()
        );
    }
    Ok(Some(path))
}

pub(super) struct Source {
    root: PathBuf,
    remaining: usize,
    /// The version of the survivor's save, which BN's map loader goes by.
    pub(super) version: u8,
    #[cfg(feature = "bn-sqlite")]
    db: Option<rusqlite::Connection>,
    /// The file name of the survivor without its extension: BN keeps what he
    /// remembers beside it, in files or in a database of his own.
    player: String,
    #[cfg(feature = "bn-sqlite")]
    player_db: Option<rusqlite::Connection>,
}

pub(super) struct RawRecord {
    file: Option<PathBuf>,
    blob: Option<Vec<u8>>,
    zlib: bool,
    too_large: bool,
}

pub(super) enum RawDecoded {
    Bytes { bytes: Vec<u8>, valid: Result<()> },
    TooLarge,
}

impl RawRecord {
    /// Decompress and run `check_values` off the SQLite thread.
    pub(super) fn decode(&self, max: usize) -> Result<RawDecoded> {
        if self.too_large {
            return Ok(RawDecoded::TooLarge);
        }
        let bytes = if let Some(data) = &self.blob {
            if self.zlib {
                #[cfg(feature = "bn-sqlite")]
                {
                    use miniz_oxide::inflate::TINFLStatus;
                    match miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, max) {
                        Ok(bytes) => bytes,
                        Err(e) if e.status == TINFLStatus::HasMoreOutput => {
                            return Ok(RawDecoded::TooLarge);
                        }
                        Err(_) => anyhow::bail!("invalid or oversized zlib record"),
                    }
                }
                #[cfg(not(feature = "bn-sqlite"))]
                {
                    anyhow::bail!("unsupported BN compression");
                }
            } else {
                data.clone()
            }
        } else if let Some(file) = &self.file {
            let mut bytes = Vec::new();
            fs::File::open(file)?
                .take(max as u64 + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() > max {
                return Ok(RawDecoded::TooLarge);
            }
            bytes
        } else {
            return Ok(RawDecoded::Bytes {
                bytes: Vec::new(),
                valid: Ok(()),
            });
        };
        let valid = check_values(&bytes).map_err(Into::into);
        Ok(RawDecoded::Bytes { bytes, valid })
    }
}

impl Source {
    /// Fetch raw record metadata or compressed SQLite blob without inflating.
    pub(super) fn fetch_map_raw(&self, path: &str) -> Result<Option<RawRecord>> {
        #[cfg(feature = "bn-sqlite")]
        if let Some(db) = self.db.as_ref() {
            let max = MAX_MAP_RECORD;
            let mut query = db.prepare(
                "SELECT compression, length(data), CASE WHEN length(data) <= ?2 THEN data END FROM files WHERE path=?1 LIMIT 2",
            )?;
            let mut rows = query.query(rusqlite::params![path, i64::try_from(max)?])?;
            let Some(row) = rows.next()? else {
                return Ok(None);
            };
            let compression: Option<String> = row.get(0)?;
            if usize::try_from(row.get::<_, i64>(1)?)? > max {
                return Ok(Some(RawRecord {
                    file: None,
                    blob: None,
                    zlib: false,
                    too_large: true,
                }));
            }
            let blob = row.get_ref(2)?.as_blob()?.to_vec();
            let zlib = match compression.as_deref() {
                None => false,
                Some("zlib") => true,
                _ => anyhow::bail!("unsupported BN compression"),
            };
            ensure!(rows.next()?.is_none(), "duplicate BN record");
            return Ok(Some(RawRecord {
                file: None,
                blob: Some(blob),
                zlib,
                too_large: false,
            }));
        }
        let Some(file) = regular(&self.root, path)? else {
            return Ok(None);
        };
        Ok(Some(RawRecord {
            file: Some(file),
            blob: None,
            zlib: false,
            too_large: false,
        }))
    }

    pub(super) fn charge_bytes(&mut self, len: usize, max: usize) -> Result<()> {
        let limit = self.remaining.min(max);
        if len > limit {
            let (kind, cap) = if limit < max {
                (ImportLimit::TotalBytes, MAX_TOTAL)
            } else {
                (ImportLimit::RecordBytes, max)
            };
            return Err(LimitExceeded {
                limit: kind,
                max: cap as u64,
            }
            .into());
        }
        self.remaining -= len;
        Ok(())
    }

    pub(super) fn limit_error(&self, max: usize) -> anyhow::Error {
        let limit = self.remaining.min(max);
        let (kind, cap) = if limit < max {
            (ImportLimit::TotalBytes, MAX_TOTAL)
        } else {
            (ImportLimit::RecordBytes, max)
        };
        LimitExceeded {
            limit: kind,
            max: cap as u64,
        }
        .into()
    }

    pub(super) fn open(save: &Path) -> Result<Self> {
        ensure!(
            save.symlink_metadata()?.is_file(),
            "expected a regular BN save file"
        );
        let root = save
            .canonicalize()?
            .parent()
            .context("missing BN world directory")?
            .to_owned();
        let db_path = regular(&root, "map.sqlite3")?;
        #[cfg(not(feature = "bn-sqlite"))]
        ensure!(
            db_path.is_none(),
            "SQLite BN worlds require --features bn-sqlite"
        );
        #[cfg(feature = "bn-sqlite")]
        let db = db_path
            .map(|path| open_db(&root, &path, "map.sqlite3"))
            .transpose()?;
        let player = save
            .file_stem()
            .and_then(|stem| stem.to_str())
            .filter(|stem| !stem.is_empty() && !stem.contains(['/', '\\']))
            .unwrap_or_default()
            .to_owned();
        #[cfg(feature = "bn-sqlite")]
        let player_db = match regular(&root, &format!("{player}.sqlite3"))? {
            Some(path) if db.is_some() && !player.is_empty() => {
                Some(open_db(&root, &path, &format!("{player}.sqlite3"))?)
            }
            _ => None,
        };
        Ok(Self {
            root,
            remaining: MAX_TOTAL,
            version: 30,
            #[cfg(feature = "bn-sqlite")]
            db,
            player,
            #[cfg(feature = "bn-sqlite")]
            player_db,
        })
    }

    /// The squares and notes that the survivor remembers. `key` is the name of
    /// the record in his database and `file` its place beside the save. None
    /// when BN never wrote it.
    pub(super) fn read_player(&mut self, key: &str, file: &str) -> Result<Option<Vec<u8>>> {
        if self.player.is_empty() {
            return Ok(None);
        }
        let file = format!("{}{file}", self.player);
        self.read_up_to(key, &file, MAX_REGION_RECORD, true)
    }

    /// A map, a ceiling or the world options.
    pub(super) fn read(&mut self, path: &str) -> Result<Option<Vec<u8>>> {
        self.read_up_to(path, path, MAX_MAP_RECORD, false)
    }

    /// An overmap or `master.gsav`, which hold a whole region.
    pub(super) fn read_region(&mut self, path: &str) -> Result<Option<Vec<u8>>> {
        self.read_up_to(path, path, MAX_REGION_RECORD, false)
    }

    /// Whether BN saved any map record inside the area at `[ox, oy, z]`.
    pub(super) fn has_area(&self, [ox, oy, z]: super::Abs) -> Result<bool> {
        let (x0, y0) = (ox.div_euclid(24), oy.div_euclid(24));
        for y in y0..y0 + 5 {
            for x in x0..x0 + 5 {
                let path = format!(
                    "maps/{}.{}.{z}/{x}.{y}.{z}.map",
                    x.div_euclid(32),
                    y.div_euclid(32)
                );
                #[cfg(feature = "bn-sqlite")]
                if let Some(db) = self.db.as_ref() {
                    let found: bool = db.query_row(
                        "SELECT EXISTS(SELECT 1 FROM files WHERE path=?1)",
                        [path.as_str()],
                        |row| row.get(0),
                    )?;
                    if found {
                        return Ok(true);
                    }
                    continue;
                }
                if regular(&self.root, &path)?.is_some() {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn read_up_to(
        &mut self,
        path: &str,
        file: &str,
        max: usize,
        player: bool,
    ) -> Result<Option<Vec<u8>>> {
        let limit = self.remaining.min(max);
        let too_large = || {
            let (limit, max) = if limit < max {
                (ImportLimit::TotalBytes, MAX_TOTAL)
            } else {
                (ImportLimit::RecordBytes, max)
            };
            LimitExceeded {
                limit,
                max: max as u64,
            }
        };
        let bytes = self.record(path, file, limit, player, &too_large);
        let bytes = bytes.with_context(|| format!("reading BN world record {path}"))?;
        if let Some(bytes) = &bytes {
            if bytes.len() > limit {
                return Err(too_large().into());
            }
            check_values(bytes)?;
            self.remaining -= bytes.len();
        }
        Ok(bytes)
    }

    #[cfg_attr(not(feature = "bn-sqlite"), allow(unused_variables))]
    fn record(
        &self,
        path: &str,
        file: &str,
        limit: usize,
        player: bool,
        too_large: &dyn Fn() -> LimitExceeded,
    ) -> Result<Option<Vec<u8>>> {
        #[cfg(feature = "bn-sqlite")]
        if player && self.db.is_some() && self.player_db.is_none() {
            // A database world keeps nothing of the survivor outside his own.
            return Ok(None);
        }
        #[cfg(feature = "bn-sqlite")]
        if let Some(db) = if player {
            self.player_db.as_ref()
        } else {
            self.db
                .as_ref()
                .filter(|_| !matches!(path, "master.gsav" | "worldoptions.json"))
        } {
            let mut query=db.prepare("SELECT compression, length(data), CASE WHEN length(data) <= ?2 THEN data END FROM files WHERE path=?1 LIMIT 2")?;
            let mut rows = query.query(rusqlite::params![path, i64::try_from(limit)?])?;
            let Some(row) = rows.next()? else {
                return Ok(None);
            };
            let compression: Option<String> = row.get(0)?;
            if usize::try_from(row.get::<_, i64>(1)?)? > limit {
                return Err(too_large().into());
            }
            let data = row.get_ref(2)?.as_blob()?;
            let bytes = match compression.as_deref() {
                None => data.to_vec(),
                Some("zlib") => {
                    use miniz_oxide::inflate::TINFLStatus;
                    miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, limit).map_err(
                        |e| match e.status {
                            TINFLStatus::HasMoreOutput => too_large().into(),
                            _ => anyhow::anyhow!("invalid or oversized zlib record"),
                        },
                    )?
                }
                _ => anyhow::bail!("unsupported BN compression"),
            };
            ensure!(rows.next()?.is_none(), "duplicate BN record");
            return Ok(Some(bytes));
        }
        let Some(file) = regular(&self.root, file)? else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        fs::File::open(file)?
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)?;
        Ok(Some(bytes))
    }
}

#[cfg(feature = "bn-sqlite")]
fn open_db(root: &Path, path: &Path, name: &str) -> Result<rusqlite::Connection> {
    use rusqlite::{Connection, OpenFlags as Flags};
    use std::fmt::Write;
    for sidecar in [format!("{name}-wal"), format!("{name}-journal")] {
        let name = sidecar.as_str();
        if let Some(sidecar) = regular(root, name)? {
            ensure!(
                sidecar.metadata()?.len() == 0,
                "close BN and checkpoint the database before importing {name}"
            );
        }
    }
    // Encode URI delimiters in the directory as data. Windows canonicalize()
    // returns the extended-length prefix even for ordinary drive letters.
    let raw = path.to_str().context("BN SQLite path requires UTF-8")?;
    #[cfg(windows)]
    let raw = raw.strip_prefix(r"\\?\").unwrap_or(raw).replace('\\', "/");
    #[cfg(windows)]
    ensure!(
        raw.as_bytes().get(1) == Some(&b':'),
        "expected a local drive"
    );
    let mut uri = String::from("file:");
    #[cfg(windows)]
    uri.push('/');
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || b"/:._-".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            write!(uri, "%{byte:02X}")?;
        }
    }
    uri.push_str("?mode=ro&immutable=1");
    let db = Connection::open_with_flags(
        uri,
        Flags::SQLITE_OPEN_READ_ONLY | Flags::SQLITE_OPEN_URI | Flags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; PRAGMA temp_store=MEMORY;")?;
    db.set_limit(
        rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH,
        (MAX_REGION_RECORD + 4096) as i32,
    )?;
    let found:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_list WHERE schema='main' AND name='files' AND type='table')",[],|row|row.get(0))?;
    ensure!(found, "missing BN files table");
    Ok(db)
}

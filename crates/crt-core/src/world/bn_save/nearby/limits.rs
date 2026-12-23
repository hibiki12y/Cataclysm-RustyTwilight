//! The caps of a BN import. BN itself has no world-wide limit: these protect
//! memory, the checkpoint and the save format. Nothing here reads a file.
use std::fmt;

/// Connected 120×120 areas of one import.
pub(in crate::world) const MAX_AREAS: usize = 256;
/// Item records of all areas, without the survivor.
pub(in crate::world::bn_save) const MAX_ITEMS: usize = 1 << 18;
/// Item records, vehicles, vehicle parts and spawn markers that are read,
/// also those of neighbors that are rejected later.
pub(in crate::world::bn_save) const MAX_READ_RECORDS: usize = 1 << 19;
/// Item records of the survivor, nested ones included.
pub(in crate::world::bn_save) const MAX_CARRIED: usize = 1 << 15;
/// Physical ids an import may issue: half of what a save can hold.
pub(in crate::world) const MAX_NEW_OBJECTS: u64 = 1 << 19;
pub(super) const MAX_VEHICLES: usize = 2048;
pub(super) const MAX_RESIDENTS: usize = 2048;
pub(super) const MAX_MONSTERS: usize = 1 << 15;
/// Maps, ceilings and `worldoptions.json`.
pub(super) const MAX_MAP_RECORD: usize = 8 << 20;
/// `o.X.Y` and `master.gsav`.
pub(super) const MAX_REGION_RECORD: usize = 32 << 20;
pub(super) const MAX_TOTAL: usize = 256 << 20;
/// JSON values of one record. A decoded value takes about 32 bytes.
pub(in crate::world::bn_save) const MAX_VALUES: usize = 1 << 23;
/// JSON text of the furniture and terrain variables of all areas.
pub(super) const MAX_TILE_TEXT: usize = 16 << 20;

/// Which cap stopped an import. The client has a Korean text for each one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImportLimit {
    SaveBytes,
    RecordBytes,
    TotalBytes,
    RecordValues,
    TileText,
    ItemState,
    WorldItems,
    ReadRecords,
    CarriedItems,
    Objects,
    Vehicles,
    Residents,
    Monsters,
}

/// An import that is larger than one of the caps.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LimitExceeded {
    pub limit: ImportLimit,
    pub max: u64,
}

impl fmt::Display for LimitExceeded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use ImportLimit::*;
        let (n, mib) = (self.max, self.max >> 20);
        match self.limit {
            SaveBytes => write!(f, "BN save exceeds {mib} MiB"),
            RecordBytes => write!(f, "A BN world record exceeds {mib} MiB"),
            TotalBytes => write!(f, "The connected BN world exceeds {mib} MiB"),
            RecordValues => write!(f, "A BN record has more than {n} JSON values"),
            TileText => write!(f, "The BN tile variables exceed {mib} MiB"),
            ItemState => write!(f, "The BN item variables exceed {mib} MiB"),
            WorldItems => write!(f, "The BN world has more than {n} items"),
            ReadRecords => write!(
                f,
                "The BN areas have more than {n} items, vehicle parts and spawn points"
            ),
            CarriedItems => write!(f, "The BN survivor carries more than {n} items"),
            Objects => write!(f, "The BN world needs more than {n} item packs"),
            Vehicles => write!(f, "The BN world has more than {n} vehicles"),
            Residents => write!(f, "The BN world has more than {n} residents"),
            Monsters => write!(f, "The BN world has more than {n} monsters"),
        }
    }
}

impl std::error::Error for LimitExceeded {}

/// Room that is left under one cap.
#[derive(Clone, Copy, Debug)]
pub(in crate::world::bn_save) struct Budget {
    limit: ImportLimit,
    max: usize,
    left: usize,
}

impl Budget {
    pub(in crate::world::bn_save) fn new(limit: ImportLimit) -> Self {
        use ImportLimit::*;
        let max = match limit {
            SaveBytes => super::super::LIMIT,
            RecordBytes => MAX_REGION_RECORD,
            TotalBytes => MAX_TOTAL,
            RecordValues => MAX_VALUES,
            TileText => MAX_TILE_TEXT,
            ItemState => super::super::items::MAX_STATE_BYTES,
            WorldItems => MAX_ITEMS,
            ReadRecords => MAX_READ_RECORDS,
            CarriedItems => MAX_CARRIED,
            Objects => MAX_NEW_OBJECTS as usize,
            Vehicles => MAX_VEHICLES,
            Residents => MAX_RESIDENTS,
            Monsters => MAX_MONSTERS,
        };
        Self::of(limit, max)
    }

    pub(in crate::world::bn_save) fn of(limit: ImportLimit, max: usize) -> Self {
        Self {
            limit,
            max,
            left: max,
        }
    }

    pub(in crate::world::bn_save) fn take(&mut self, n: usize) -> Result<(), LimitExceeded> {
        self.left = self.left.checked_sub(n).ok_or_else(|| self.exceeded())?;
        Ok(())
    }

    pub(in crate::world::bn_save) fn used(&self) -> usize {
        self.max - self.left
    }

    pub(in crate::world::bn_save) fn exceeded(&self) -> LimitExceeded {
        LimitExceeded {
            limit: self.limit,
            max: self.max as u64,
        }
    }
}

/// Refuse a text with more than [`MAX_VALUES`] values before serde sees it.
pub(in crate::world::bn_save) fn check_values(json: &[u8]) -> Result<(), LimitExceeded> {
    count_values(json, Budget::new(ImportLimit::RecordValues))
}

/// Count `,` `:` `[` `{` outside strings in one pass. Each value of a JSON
/// text follows one of them, or starts the text.
fn count_values(json: &[u8], mut left: Budget) -> Result<(), LimitExceeded> {
    let (mut string, mut escaped) = (false, false);
    for &byte in json {
        if string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                string = false;
            }
        } else if byte == b'"' {
            string = true;
        } else if matches!(byte, b',' | b':' | b'[' | b'{') {
            left.take(1)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: each budget accepts exactly its cap and refuses one more. Why:
    /// the caps are the only bound on memory. How: take the cap, then one.
    #[test]
    fn every_budget_accepts_its_cap_and_refuses_one_more() {
        use ImportLimit::*;
        for limit in [
            TileText,
            ItemState,
            WorldItems,
            ReadRecords,
            CarriedItems,
            Objects,
            Vehicles,
            Residents,
            Monsters,
        ] {
            let mut budget = Budget::new(limit);
            let max = budget.max;
            assert_eq!(budget.take(max), Ok(()));
            assert_eq!(budget.used(), max);
            assert_eq!(
                budget.take(1),
                Err(LimitExceeded {
                    limit,
                    max: max as u64
                })
            );
        }
        assert_eq!(Budget::new(CarriedItems).max, 32768);
        assert_eq!(Budget::new(WorldItems).max, 262_144);
    }

    /// What: the value count of a record. Why: a small file of `0,0,0` must
    /// be refused before it is decoded, and text inside a string is not a
    /// value. How: count real texts against small and real caps.
    #[test]
    fn values_are_counted_outside_strings_only() {
        let three = Budget::of(ImportLimit::RecordValues, 3);
        assert!(count_values(br#"[0,"a,b:[{",1]"#, three).is_ok());
        assert!(count_values(br#"["\",[,:",1,2]"#, three).is_ok());
        assert!(count_values(br#"["\\",1,2,3]"#, three).is_err());
        let exact = format!("[{}0]", "0,".repeat(MAX_VALUES - 1));
        assert!(check_values(exact.as_bytes()).is_ok());
        let over = format!("[{}0]", "0,".repeat(MAX_VALUES));
        assert_eq!(
            check_values(over.as_bytes()).unwrap_err().to_string(),
            "A BN record has more than 8388608 JSON values"
        );
    }

    /// What: the connected world has one byte budget. Why: many records, each
    /// under its own cap, must not fill the memory. How: read one record of
    /// 8 MiB again and again; the 33rd passes 256 MiB.
    #[test]
    fn all_records_together_have_a_byte_cap() {
        let dir = std::env::temp_dir().join(format!("crt-total-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("save"), "{}").unwrap();
        std::fs::write(dir.join("map"), vec![b' '; MAX_MAP_RECORD]).unwrap();
        let mut source = super::super::source::Source::open(&dir.join("save")).unwrap();
        for _ in 0..MAX_TOTAL / MAX_MAP_RECORD {
            source.read("map").unwrap().unwrap();
        }
        let error = source.read("map").unwrap_err();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            error.downcast_ref::<LimitExceeded>().map(|e| e.limit),
            Some(ImportLimit::TotalBytes)
        );
    }
}

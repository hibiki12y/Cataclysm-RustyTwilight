//! FNV-1a over stable BN names and resolved data. Stream JSON into the
//! checksum to avoid copying a second set of item definitions into memory.

use std::io::{self, Write};

use serde::Serialize;

pub(crate) struct Fingerprint(u64);

impl Fingerprint {
    pub(crate) fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    #[inline]
    pub(crate) fn update(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    }

    pub(crate) fn record(&mut self, data: &impl Serialize) -> serde_json::Result<()> {
        serde_json::to_writer(self, data)
    }

    pub(crate) fn finish(self) -> u64 {
        self.0
    }
}

impl Write for Fingerprint {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.update(bytes);
        Ok(bytes.len())
    }

    /// Most writes are a single quote or comma.
    #[inline]
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.update(bytes);
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

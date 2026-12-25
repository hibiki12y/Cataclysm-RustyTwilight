//! Portable AArch64 backend hook (currently delegates to the bit-exact scalar
//! reference; NEON kernels can drop in here behind `detected()`).

use crate::{KernelTable, SCALAR_TABLE};

pub(crate) fn detected() -> bool {
    false
}

pub(crate) fn table() -> KernelTable {
    SCALAR_TABLE
}

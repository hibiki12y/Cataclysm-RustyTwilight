/// The release whose rules the fixed key scripts were written for. A script
/// with exact numbers plays by it, so that a new rule which only changes
/// fights leaves the script alone. A test of a new rule must not use it.
pub const PINNED_RELEASE: &str = "0.209.0";

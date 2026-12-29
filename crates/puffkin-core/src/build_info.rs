use std::sync::OnceLock;

pub const RUSTC_VERSION: &str = env!("RUSTC_VERSION");

/// The commit the server was built from.
pub struct Commit {
    pub hash: &'static str,
    pub full_hash: &'static str,
    /// When the commit was made, in UTC.
    pub time: &'static str,
}

static COMMIT: OnceLock<Commit> = OnceLock::new();
static VERSION: OnceLock<&str> = OnceLock::new();
static IS_RELEASE: OnceLock<bool> = OnceLock::new();

/// Called by the executable at startup. Reading the commit in this crate's build script would
/// recompile the crate and its dependents after every commit.
pub fn set_commit(commit: Commit) {
    let _ = COMMIT.set(commit);
}

/// Called by the executable at startup, because only a release knows its version. `Cargo.toml` has
/// the first one of a series.
pub fn set_version(version: &'static str, is_release: bool) {
    let _ = VERSION.set(version);
    let _ = IS_RELEASE.set(is_release);
}

#[must_use]
pub fn version() -> &'static str {
    VERSION.get().copied().unwrap_or(env!("CARGO_PKG_VERSION"))
}

/// Whether this build was published with its version, see `ci/release.py`.
#[must_use]
pub fn is_release() -> bool {
    IS_RELEASE.get().is_some_and(|is_release| *is_release)
}

#[must_use]
pub fn commit() -> &'static Commit {
    COMMIT.get().unwrap_or(&Commit {
        hash: "unknown",
        full_hash: "unknown",
        time: "unknown",
    })
}

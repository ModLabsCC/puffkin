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

/// Called by the executable at startup. Reading the commit in this crate's build script would
/// recompile the crate and its dependents after every commit.
pub fn set_commit(commit: Commit) {
    let _ = COMMIT.set(commit);
}

#[must_use]
pub fn commit() -> &'static Commit {
    COMMIT.get().unwrap_or(&Commit {
        hash: "unknown",
        full_hash: "unknown",
        time: "unknown",
    })
}

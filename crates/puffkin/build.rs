use std::process::Command;

fn main() {
    // Short hash (7 chars) for display, full hash for hover text
    let git_hash_short = git(&["rev-parse", "--short=7", "HEAD"]);
    let git_hash_full = git(&["rev-parse", "HEAD"]);
    let git_commit_time = git(&[
        "log",
        "-1",
        "--date=format-local:%Y-%m-%d %H:%M:%S UTC",
        "--format=%cd",
    ]);

    // Windows only gives the main thread 1 MiB, which a debug build fills up. Linux gives it 8.
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        println!("cargo::rustc-link-arg-bins=/STACK:{}", 8 * 1024 * 1024);
    }

    // Every commit and checkout adds a line to this log. Git knows where it is in a worktree. A
    // file that doesn't exist would link the server again in every build.
    let head_log = git(&["rev-parse", "--git-path", "logs/HEAD"]);
    println!("cargo::rerun-if-changed={head_log}");
    println!("cargo::rustc-env=GIT_HASH={git_hash_short}");
    println!("cargo::rustc-env=GIT_HASH_FULL={git_hash_full}");
    println!("cargo::rustc-env=GIT_COMMIT_TIME={git_commit_time}");
}

fn git(args: &[&str]) -> String {
    match Command::new("git").args(args).env("TZ", "UTC").output() {
        Ok(output) if output.status.success() => {
            String::from_utf8_lossy(&output.stdout).trim().to_string()
        }
        _ => "unknown".to_string(),
    }
}

"""Give a new checkout of Puffkin the results of earlier builds, so it doesn't start from zero."""

import argparse
import contextlib
import hashlib
import os
import shutil
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
# Not in AppData, because Windows gives packaged apps their own view of that folder.
DEFAULT_CACHE = Path.home() / ".cache" / "puffkin-build"
CACHE = Path(os.environ.get("PUFFKIN_BUILD_CACHE") or DEFAULT_CACHE).absolute()
SHARED = CACHE / "src"
DEFAULT_COMMAND = ["build", "--locked", "-p", "puffkin"]
# Files the build needs that are not in the repository, and the script that downloads them if they
# are missing. It holds the Minecraft version, so files from another version of it are outdated.
DOWNLOADED = Path("assets/datapack")
DOWNLOADER = Path("crates/puffkin-data/build.rs")
COPY_THREADS = 32


def git(folder, *args):
    command = ["git", "-C", str(folder), *args]
    return subprocess.run(command, check=True, capture_output=True, text=True).stdout.strip()


def tool(name):
    return shutil.which(name) or str(Path.home() / ".cargo" / "bin" / name)


@contextlib.contextmanager
def lock():
    """Only one build or copy at a time, so nobody copies a half-finished build."""
    CACHE.mkdir(parents=True, exist_ok=True)
    with (CACHE / "lock").open("a+") as file:
        if os.name == "nt":
            import msvcrt

            waiting = False
            while True:
                try:
                    file.seek(0)
                    msvcrt.locking(file.fileno(), msvcrt.LK_NBLCK, 1)
                    break
                except OSError:
                    if not waiting:
                        print("Waiting for another build of the cache")
                        waiting = True
                    time.sleep(1)
        else:
            import fcntl

            fcntl.flock(file, fcntl.LOCK_EX)
        yield


def install_wrapper():
    source = HERE / "rustc_wrapper.rs"
    # Each version gets its own file, because Windows can't replace a program that is running.
    version = hashlib.sha256(source.read_text(encoding="utf-8").encode()).hexdigest()[:12]
    wrapper = CACHE / f"rustc-wrapper-{version}{'.exe' if os.name == 'nt' else ''}"
    if not wrapper.exists():
        command = [tool("rustc"), "--edition", "2024", "-O", str(source), "-o", str(wrapper)]
        subprocess.run(command, check=True)
    return wrapper


def configure(folder, wrapper):
    config = folder / ".cargo" / "config.toml"
    text = f'[build]\nrustc-wrapper = "{wrapper.as_posix()}"\n'
    if os.name == "nt":
        # Clippy needs it for --all-features. A command without it would compile aws-lc-sys and
        # everything that uses it again.
        text += '\n[env]\nAWS_LC_SYS_PREBUILT_NASM = "1"\n'
    if not config.exists():
        config.parent.mkdir(exist_ok=True)
        config.write_text(text, encoding="utf-8")
    elif config.read_text(encoding="utf-8") != text:
        print(f"{config} has other settings. Delete it and run this again to replace them")


def update_shared_checkout():
    """Move the shared checkout forward to the commit of main that this checkout is based on."""
    if not (SHARED / ".git").exists():
        subprocess.run(["git", "init", "--quiet", str(SHARED)], check=True)
    base = git(ROOT, "merge-base", "HEAD", "origin/main")
    current = subprocess.run(
        ["git", "-C", str(SHARED), "rev-parse", "--verify", "--quiet", "HEAD"],
        capture_output=True,
        text=True,
    ).stdout.strip()
    is_older = subprocess.run(
        ["git", "-C", str(ROOT), "merge-base", "--is-ancestor", base, current or "none"],
        capture_output=True,
    )
    if current and is_older.returncode == 0:
        return
    git(SHARED, "fetch", "--quiet", "--depth", "1", ROOT.as_uri(), base)
    changed = git(SHARED, "diff", "--name-only", current, base).splitlines() if current else []
    if DOWNLOADER.as_posix() in changed:
        shutil.rmtree(SHARED / DOWNLOADED, ignore_errors=True)
    if "Cargo.lock" in changed:
        # Cargo never deletes the results for the old dependencies, and every checkout would get
        # a copy of them.
        shutil.rmtree(SHARED / "target", ignore_errors=True)
    # Git only writes the files that differ, so Cargo keeps the results for all the others.
    git(SHARED, "checkout", "--quiet", "--force", "--detach", base)


def drop_old_toolchain():
    """Results of another compiler are useless and would stay forever."""
    version = subprocess.run(
        [tool("rustc"), "-vV"], check=True, capture_output=True, text=True, cwd=SHARED
    ).stdout
    marker = CACHE / "rustc-version"
    if not marker.exists() or marker.read_text(encoding="utf-8") != version:
        shutil.rmtree(SHARED / "target", ignore_errors=True)
        marker.write_text(version, encoding="utf-8")


def profile_folder(command):
    for index, arg in enumerate(command):
        if arg in ("--release", "-r"):
            return "release"
        if arg == "--profile" or arg.startswith("--profile="):
            name = arg.partition("=")[2] or command[index + 1]
            return {"dev": "debug", "test": "debug", "bench": "release"}.get(name, name)
    return "debug"


def copy_tree(source, target):
    """Copy a folder with the times of its files, which tell Cargo what is up to date.

    The folder gets its name at the end, so an interrupted copy is never taken for a complete one.
    """
    partial = target.with_name(f"{target.name}.partial")
    if partial.exists():
        shutil.rmtree(partial)
    folders, files = [], []
    for folder, _, filenames in os.walk(source):
        relative = Path(folder).relative_to(source)
        folders.append(relative)
        files += [relative / name for name in filenames]
    # Cargo and rustc_wrapper.rs link some results to a second name. As copies they would need the
    # space twice.
    first, links = {}, {}
    for file in files:
        info = (source / file).stat()
        original = first.setdefault((info.st_dev, info.st_ino), file)
        if original is not file:
            links[file] = original
    for folder in folders:
        (partial / folder).mkdir(parents=True, exist_ok=True)
    with ThreadPoolExecutor(COPY_THREADS) as pool:
        list(pool.map(lambda file: shutil.copy2(source / file, partial / file), first.values()))
    for file, original in links.items():
        os.link(partial / original, partial / file)
    for folder in reversed(folders):
        shutil.copystat(source / folder, partial / folder)
    partial.rename(target)


def copy_source_times():
    """Give each file the time it has in the shared checkout, or the current one if it differs.

    Cargo compares these times with those of the build results. A file that differs has to be
    newer than all of them, or Cargo would use a result that was built from other code.
    """

    def tracked(folder):
        entries = git(folder, "-c", "core.quotePath=false", "ls-files", "-s").splitlines()
        return {name: info.split()[1] for info, name in (entry.split("\t", 1) for entry in entries)}

    def listed(*args):
        return set(git(ROOT, "-c", "core.quotePath=false", *args).splitlines())

    def refresh():
        """Let Git compare files whose time changed, or it lists them as modified."""
        subprocess.run(["git", "-C", str(ROOT), "update-index", "-q", "--refresh"], check=False)

    refresh()
    shared, own = tracked(SHARED), tracked(ROOT)
    changed = {name for name in shared.keys() | own.keys() if shared.get(name) != own.get(name)}
    changed |= listed("diff-files", "--name-only")
    changed |= listed("ls-files", "--others", "--exclude-standard")
    now = time.time_ns()
    changed_folders = {folder for name in changed for folder in Path(name).parents}
    for name in own.keys() | changed:
        file = ROOT / name
        if not file.is_file():
            continue
        time_ns = now if name in changed else (SHARED / name).stat().st_mtime_ns
        os.utime(file, ns=(time_ns, time_ns))
    for folder in {folder for name in own for folder in Path(name).parents} - {Path(".")}:
        time_ns = now if folder in changed_folders else (SHARED / folder).stat().st_mtime_ns
        os.utime(ROOT / folder, ns=(time_ns, time_ns))
    refresh()
    return len(changed)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "command",
        nargs=argparse.REMAINDER,
        help=f"the Cargo command to prepare, by default: {' '.join(DEFAULT_COMMAND)}",
    )
    command = parser.parse_args().command or DEFAULT_COMMAND
    profile = profile_folder(command)
    target = ROOT / "target" / profile

    with lock():
        wrapper = install_wrapper()
        configure(ROOT, wrapper)
        if target.exists():
            print(f"{target} already has results, so nothing is copied")
            return
        update_shared_checkout()
        # Only this tool uses the shared checkout, so its settings can always be replaced.
        (SHARED / ".cargo" / "config.toml").unlink(missing_ok=True)
        configure(SHARED, wrapper)
        drop_old_toolchain()
        print(f"Updating the shared build in {SHARED}")
        environment = {k: v for k, v in os.environ.items() if k != "CARGO_TARGET_DIR"}
        started = time.monotonic()
        build = subprocess.run([tool("cargo"), *command], cwd=SHARED, env=environment)
        if build.returncode != 0:
            sys.exit("The shared build failed, so nothing was copied")
        built = time.monotonic()
        same_download = (ROOT / DOWNLOADER).read_bytes() == (SHARED / DOWNLOADER).read_bytes()
        if same_download and not (ROOT / DOWNLOADED).exists():
            copy_tree(SHARED / DOWNLOADED, ROOT / DOWNLOADED)
        changed = copy_source_times()
        # Last, because Cargo would trust the results even if the times were still missing.
        copy_tree(SHARED / "target" / profile, target)
        print(
            f"Built in {built - started:.0f} s, copied in {time.monotonic() - built:.0f} s, "
            f"{changed} files differ from the shared checkout"
        )


if __name__ == "__main__":
    main()

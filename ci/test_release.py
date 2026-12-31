"""Checks how ci/release.py counts versions and writes the release notes. Run: python3 -m unittest discover -s ci"""

import http.client
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import release


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name) / "checkout"
        self.last = Path(folder.name) / "last"
        self.root.mkdir()
        self.last.mkdir()
        (self.last / f"{release.PROGRAM}.version").touch()
        for name, value in {"ROOT": self.root, "LAST": self.last}.items():
            patch = mock.patch.object(release, name, value)
            patch.start()
            self.addCleanup(patch.stop)
        self.git("init", "--quiet", "--initial-branch=main")
        self.git("remote", "add", "origin", str(self.root))
        self.commit("feat: start", "Cargo.toml", 'version = "0.4.0+26.4.1-26.70"\n')

    def git(self, *command):
        author = ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"]
        subprocess.run(["git", *author, *command], cwd=self.root, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    def commit(self, title, path, text="", pull=None):
        if pull:
            self.git("switch", "--create", f"pull-{pull}")
        file = self.root / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text, encoding="utf-8")
        self.git("add", ".")
        self.git("commit", "--allow-empty", "--message", "wip" if pull else title)
        if pull:
            self.git("switch", "main")
            self.git("merge", "--no-ff", "--message", f"Merge pull request #{pull} from ModLabsCC/branch\n\n{title}", f"pull-{pull}")

    def next(self):
        return release.next_version(release.releases())

    def test_counts_from_the_last_release(self):
        self.assertEqual(self.next(), "0.4.0")
        self.git("tag", "v0.4.0")
        self.assertIsNone(self.next())
        self.commit("feat(world): caves", "crates/world.rs", pull=7)
        self.assertEqual(self.next(), "0.4.1")
        # Ten comes after nine, and an annotated tag is not its own commit.
        self.git("tag", "v0.4.9")
        self.git("tag", "--annotate", "--message", "Ten", "v0.4.10")
        self.assertIsNone(self.next())
        self.commit("fix: one", "crates/one.rs", pull=8)
        self.commit("refactor(plugin)!: rename", "crates/two.rs", pull=9)
        self.assertEqual(self.next(), "0.5.0")

    def test_a_raised_version_wins(self):
        self.git("tag", "v0.4.3")
        self.commit("build: prepare 1.0", "Cargo.toml", 'version = "1.0.0+26.4.1-26.70"\n')
        self.assertEqual(self.next(), "1.0.0")

    def test_only_the_program_gets_a_new_version(self):
        self.git("tag", "v0.4.0")
        self.commit("docs: more", "crates/puffkin/README.md")
        self.commit("test: more", "assets/tests/one.json")
        self.commit("ci: more", "ci/build.sh")
        self.assertIsNone(self.next())
        # Without the last program there would be nothing to download.
        (self.last / f"{release.PROGRAM}.version").unlink()
        self.assertEqual(self.next(), "0.4.1")

    def test_notes_list_what_was_merged(self):
        self.git("tag", "v0.4.0")
        self.commit("feat(world): caves", "crates/a.rs", pull=7)
        self.commit("fix: a crash", "crates/b.rs")
        self.commit("feat(plugin)!: new names", "crates/c.rs", pull=8)
        self.commit("docs: nobody needs this", "README.md", pull=9)
        text = release.notes("0.5.0", "0.4.0", release.changes("v0.4.0"))
        self.assertTrue(text.startswith(
            "## Needs a change from you\n\n- **plugin:** new names (#8)\n\n"
            "## New\n\n- **world:** caves (#7)\n\n"
            "## Fixed\n\n- a crash\n\n"
            "[All changes](https://github.com/ModLabsCC/puffkin/compare/v0.4.0...v0.5.0)\n"))
        self.assertNotIn("nobody", text)

    def test_a_dropped_upload_starts_over(self):
        file = self.root / release.ARCHIVE
        file.write_bytes(b"program")
        asset = {"name": file.name, "url": "asset"}
        kept, sent = [], []

        def github(method, address, content=None, kind=None, size=None):
            if method == "GET":
                return [{"name": "other", "url": "other"}, *kept]
            if method == "DELETE":
                self.assertEqual(address, "asset")
                return kept.clear()
            self.assertEqual(address, f"upload?name={file.name}")
            # GitHub refuses a name that the release has already.
            self.assertEqual(kept, [])
            sent.append(content.read())
            kept.append(asset)
            if len(sent) < drops:
                raise http.client.RemoteDisconnected("closed")

        draft = {"url": "release", "upload_url": "upload{?name,label}"}
        with mock.patch.object(release, "github", github), mock.patch.object(release.time, "sleep"):
            drops = 3
            release.upload(draft, file)
            self.assertEqual((sent, kept), ([b"program"] * 3, [asset]))
            drops = 100
            kept.clear()
            with self.assertRaises(http.client.RemoteDisconnected):
                release.upload(draft, file)


if __name__ == "__main__":
    unittest.main()

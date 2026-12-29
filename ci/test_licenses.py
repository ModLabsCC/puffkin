"""Checks how ci/licenses.py finds the licences. Run: python3 -m unittest discover -s ci"""

import tempfile
import unittest
from pathlib import Path

import licenses


class LicensesTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.standard = self.root / "standard"
        self.standard.mkdir()
        (self.standard / "Apache-2.0.txt").write_text("Apache", encoding="utf-8")
        (self.standard / "LLVM-exception.txt").write_text("LLVM", encoding="utf-8")

    def package(self, name, license, files, source="registry+https://github.com/rust-lang/crates.io-index"):
        folder = self.root / name
        for path, text in {"Cargo.toml": "", **files}.items():
            (folder / path).parent.mkdir(parents=True, exist_ok=True)
            (folder / path).write_text(text, encoding="utf-8")
        return {"name": name, "version": "1.0.0", "license": license, "source": source, "repository": None, "manifest_path": str(folder / "Cargo.toml")}

    def test_leaves_out_macros_and_what_only_the_build_needs(self):
        def package(id, kind="lib"):
            return {"id": id, "name": id, "version": "1.0.0", "targets": [{"kind": [kind]}]}

        def node(id, **deps):
            return {"id": id, "deps": [{"pkg": pkg, "dep_kinds": [{"kind": kind}]} for pkg, kind in deps.items()]}

        got = licenses.shipped({
            "packages": [package("puffkin"), package("a"), package("b"), package("derive", "proc-macro"), package("syn"), package("cc"), package("tests")],
            "resolve": {"nodes": [node("puffkin", a=None, cc="build", tests="dev"), node("a", b=None, derive=None), node("b"), node("derive", syn=None), node("syn"), node("cc"), node("tests")]},
        })
        self.assertEqual([package["name"] for package in got], ["a", "b", "puffkin"])

    def test_takes_all_texts_also_those_of_bundled_code(self):
        zstd = self.package("zstd", "MIT", {"LICENSE.md": "Rust", "zstd/COPYING": "C", "src/license.rs": "no text"})
        self.assertEqual(sorted(licenses.texts(zstd, self.standard)), ["C", "Rust"])

    def test_a_part_of_a_repository_has_its_texts(self):
        (self.root / "soulshale/.git").mkdir(parents=True)
        (self.root / "soulshale/NOTICE").write_text("Notice", encoding="utf-8")
        (self.root / "soulshale/LICENSE").write_text("License", encoding="utf-8")
        nbt = self.package("soulshale/crates/nbt", "Apache-2.0", {}, "git+https://github.com/hthoene/soulshale")
        self.assertEqual(sorted(licenses.texts(nbt, self.standard)), ["License", "Notice"])

    def test_only_apache_works_without_a_text_because_the_others_name_the_authors(self):
        self.assertEqual(licenses.texts(self.package("rtc", "MIT/Apache-2.0", {}), self.standard), ["Apache"])
        self.assertEqual(licenses.texts(self.package("cranelift", "Apache-2.0 WITH LLVM-exception", {}), self.standard), ["Apache", "LLVM"])
        for license in ["MIT", "Apache-2.0 AND MIT", None]:
            with self.subTest(license), self.assertRaises(ValueError):
                licenses.texts(self.package("new", license, {"NOTICE": "Not the license"}), self.standard)

    def test_says_where_the_source_code_is(self):
        crate = {"name": "colored", "version": "3.1.0", "source": "registry+https://github.com/rust-lang/crates.io-index"}
        self.assertEqual(licenses.origin(crate), "https://crates.io/crates/colored/3.1.0")
        part = {"name": "nbt", "version": "0.1.0", "source": "git+https://github.com/hthoene/soulshale?rev=341fb46#341fb4674125"}
        self.assertEqual(licenses.origin(part), "https://github.com/hthoene/soulshale/tree/341fb4674125")

    def test_writes_the_same_text_once(self):
        got = licenses.write([("a 1.0.0", "Same\n  text"), ("b 1.0.0", "Same text\r\n"), ("b 1.0.0", "Other")])
        self.assertEqual(got.count("text"), 1)
        self.assertIn("a 1.0.0, b 1.0.0", got)


if __name__ == "__main__":
    unittest.main()

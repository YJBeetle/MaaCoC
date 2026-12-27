"""Local release-gate checks. All gh calls are mocked."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import publish_release as release


class Gate(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name)
        for os, file in [("macOS", "MaaCoC.dmg"), ("Windows", "MaaCoC.exe"), ("Linux", "MaaCoC.deb")]:
            path = self.root / f"maacoc-{os}" / file
            path.parent.mkdir()
            path.write_bytes(file.encode())
        self.draft = None
        self.uploads = 0
        self.published = False
        self.commit = "abc"
        self.corrupt = False
        mock = patch.object(release, "gh", self.fake_gh)
        mock.start()
        self.addCleanup(mock.stop)

    def fake_gh(self, *args):
        if "--paginate" in args:
            return json.dumps([[self.draft]] if self.draft else [[]])
        if args[:2] == ("release", "create"):
            self.assertIn("--draft", args)
            self.assertIn("--verify-tag", args)
            self.draft = dict(tag_name=args[2], draft=True, id=1, assets=[], body=args[args.index("--notes")+1])
        elif args[:2] == ("release", "upload"):
            self.uploads += 1
            files = [Path(p) for p in args[args.index("--clobber")+1:]]
            self.draft["assets"] = [
                dict(name=p.name, size=p.stat().st_size, digest=release.sha256(p), state="uploaded") for p in files
            ]
            if self.corrupt:
                self.draft["assets"][0]["digest"] = None
        elif "--jq" in args:
            return self.commit
        else:
            self.assertEqual(args, ("api", "--method", "PATCH", "repos/a/b/releases/1", "-F", "draft=false"))
            self.published = True
            self.draft["draft"] = False

    def run_gate(self, run_id="12"):
        release.publish(self.root, "a/b", "v0.1.0", "abc", run_id)

    def test_complete_and_never_overwrite_published(self):
        self.run_gate()
        self.assertTrue(self.published)
        self.assertEqual(len(self.draft["assets"]), 4)
        self.assertEqual(len((self.root / "SHA256SUMS").read_text().splitlines()), 3)
        with self.assertRaises(RuntimeError):
            self.run_gate()
        self.assertEqual(self.uploads, 1)

    def test_moved_tag_keeps_release_private(self):
        self.commit = "different"
        with self.assertRaisesRegex(RuntimeError, "标签"):
            self.run_gate()
        self.assertTrue(self.draft["draft"])
        self.assertFalse(self.published)

    def test_missing_empty_duplicate(self):
        exe = self.root / "maacoc-Windows/MaaCoC.exe"
        exe.unlink()
        with self.assertRaises(ValueError):
            self.run_gate()
        exe.touch()
        with self.assertRaises(ValueError):
            self.run_gate()
        exe.write_bytes(b"valid")
        exe.with_name("other.exe").write_bytes(b"extra")
        with self.assertRaises(ValueError):
            self.run_gate()
        self.assertIsNone(self.draft)

    def test_digest_mismatch_only_same_run_can_retry(self):
        self.corrupt = True
        with self.assertRaises(RuntimeError):
            self.run_gate()
        self.assertFalse(self.published)
        self.corrupt = False
        with self.assertRaises(RuntimeError):
            self.run_gate("13")
        self.assertEqual(self.uploads, 1)
        self.run_gate()
        self.assertTrue(self.published)


if __name__ == "__main__":
    unittest.main()

"""Local release-gate checks. All gh calls are mocked."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import call, patch

import publish_release as release


class Gate(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name)
        # download-artifact keeps one directory per artifact. Uploading several
        # globs preserves the subdirectories below their common bundle root.
        self.dmg = self.root / "maacoc-macOS/dmg/MaaCoC_0.1.0_aarch64.dmg"
        self.exe = self.root / "maacoc-Windows/nsis/MaaCoC_0.1.0_x64-setup.exe"
        self.deb = self.root / "maacoc-Linux/deb/MaaCoC_0.1.0_amd64.deb"
        self.appimage = self.root / "maacoc-Linux/appimage/MaaCoC_0.1.0_amd64.AppImage"
        for path in (self.dmg, self.exe, self.deb, self.appimage, self.root / "maacoc-macOS/macos/MaaCoC.app/Contents/MacOS/MaaCoC"):
            path.parent.mkdir(parents=True)
            path.write_bytes(path.name.encode())
        self.draft = None
        self.visible = lambda draft: draft
        self.creates = 0
        self.patches = 0
        self.uploads = []
        self.published = False
        self.commit = "abc"
        self.move_on_upload = False
        self.interrupt = False
        self.corrupt = False
        mock = patch.object(release, "gh", self.fake_gh)
        mock.start()
        self.addCleanup(mock.stop)
        self.sleep = self.enterContext(patch.object(release, "sleep"))

    def fake_gh(self, *args):
        if "--paginate" in args:
            visible = self.visible(self.draft) if self.draft else None
            return json.dumps([[visible]] if visible else [[]])
        if args[:2] == ("release", "create"):
            self.creates += 1
            self.assertIn("--draft", args)
            self.assertIn("--verify-tag", args)
            self.draft = dict(tag_name=args[2], draft=True, id=1, assets=[], body=args[args.index("--notes")+1])
        elif args[:2] == ("release", "upload"):
            files = [Path(p) for p in args[args.index("--clobber") + 1:]]
            names = [p.name for p in files]
            self.uploads.append(names)
            assets = self.draft["assets"]
            assets[:] = [a for a in assets if a["name"] not in names]
            for p in files:
                digest = None if self.corrupt and p == self.dmg else release.sha256(p)
                assets.append(dict(name=p.name, size=p.stat().st_size, digest=digest, state="uploaded"))
                if self.interrupt:
                    raise RuntimeError("模拟上传中断")
            if self.move_on_upload:
                self.commit = "different"
        elif "--jq" in args:
            return self.commit
        else:
            self.assertEqual(args, ("api", "--method", "PATCH", "repos/a/b/releases/1", "-F", "draft=false"))
            self.patches += 1
            self.published = True
            self.draft["draft"] = False

    def run_gate(self, run_id="12"):
        release.publish(self.root, "a/b", "v0.1.0", "abc", run_id)

    def test_complete_and_never_overwrite_published(self):
        self.run_gate()
        self.sleep.assert_not_called()
        self.assertTrue(self.published)
        self.assertEqual(len(self.draft["assets"]), 5)
        self.assertIn("AppImage", self.draft["body"])
        self.assertEqual(len((self.root / "SHA256SUMS").read_text().splitlines()), 4)
        with self.assertRaises(RuntimeError):
            self.run_gate()
        self.assertEqual(self.uploads, [[self.dmg.name, self.exe.name, self.deb.name, self.appimage.name, "SHA256SUMS"]])

    def test_delayed_draft_and_upload_only_retry_reads(self):
        def pending(draft, **fields):
            first, *rest = draft["assets"]
            return dict(draft, assets=[dict(first, **fields), *rest])

        views = iter([
            lambda d: None, lambda d: None, lambda d: d,  # creation
            lambda d: None, lambda d: dict(d, assets=d["assets"][:-1]),
            lambda d: pending(d, state="starter"), lambda d: pending(d, digest=None),
            lambda d: d,
        ])
        self.visible = lambda draft: next(views)(draft)
        self.run_gate()
        self.assertEqual(self.sleep.call_args_list, [call(n) for n in (1, 2, 1, 2, 4, 8)])
        self.assertEqual((self.creates, len(self.uploads), self.patches), (1, 1, 1))

    def test_missing_draft_times_out_without_recreating(self):
        self.visible = lambda draft: None
        with self.assertRaisesRegex(RuntimeError, "未找到本次草稿"):
            self.run_gate()
        self.assertEqual(self.sleep.call_args_list, [call(n) for n in (1, 2, 4, 8, 16)])
        self.assertEqual((self.creates, len(self.uploads), self.patches), (1, 0, 0))

    def test_foreign_draft_after_delay_stops_before_upload(self):
        self.visible = lambda draft: dict(draft, body="another workflow") if self.sleep.called else None
        with self.assertRaisesRegex(RuntimeError, "拒绝覆盖"):
            self.run_gate()
        self.sleep.assert_called_once_with(1)
        self.assertEqual((self.creates, len(self.uploads), self.patches), (1, 0, 0))

    def test_missing_assets_time_out_without_reuploading(self):
        self.visible = lambda draft: dict(draft, assets=[])
        with self.assertRaisesRegex(RuntimeError, "不完整"):
            self.run_gate()
        self.assertEqual(self.sleep.call_args_list, [call(n) for n in (1, 2, 4, 8, 16)])
        self.assertEqual((self.creates, len(self.uploads), self.patches), (1, 1, 0))
        self.assertTrue(self.draft["draft"])

    def test_invalid_draft_or_assets_after_upload_stop_immediately(self):
        for field, value, reason in [
            ("id", 2, "草稿已变化"), ("body", "foreign", "拒绝覆盖"), ("draft", False, "拒绝覆盖"),
            ("name", "other.zip", "意外附件"), ("name", self.exe.name, "重复附件"),
            ("size", 1, "大小"), ("digest", "sha256:" + "0" * 64, "摘要"),
        ]:
            with self.subTest(field=field, value=value):
                self.draft = None
                self.uploads.clear()
                self.creates = 0

                def visible(draft):
                    if not self.uploads:
                        return draft
                    if field in draft:
                        return {**draft, field: value}
                    first, *rest = draft["assets"]
                    return dict(draft, assets=[{**first, field: value}, *rest])

                self.visible = visible
                with self.assertRaisesRegex(RuntimeError, reason):
                    self.run_gate()
                self.sleep.assert_not_called()
                self.assertEqual((self.creates, len(self.uploads), self.patches), (1, 1, 0))

    def test_linux_requires_both_formats_before_drafting(self):
        for path in [self.appimage, self.deb]:
            path.unlink()
            with self.assertRaisesRegex(ValueError, "Linux"):
                self.run_gate()
            self.assertIsNone(self.draft)
            path.write_bytes(b"valid")

    def test_stale_tag_cannot_create_draft(self):
        self.commit = "different"
        with self.assertRaisesRegex(RuntimeError, "标签"):
            self.run_gate()
        self.assertIsNone(self.draft)

    def test_moved_tag_keeps_release_private(self):
        self.move_on_upload = True
        with self.assertRaisesRegex(RuntimeError, "标签"):
            self.run_gate()
        self.assertTrue(self.draft["draft"])
        self.assertFalse(self.published)
        self.commit = "abc"
        self.run_gate()
        self.assertEqual(len(self.uploads), 1)
        self.assertTrue(self.published)

    def test_missing_empty_duplicate(self):
        exe = self.exe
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
        self.assertEqual(len(self.uploads), 1)
        self.run_gate()
        self.assertEqual(self.uploads[1], [self.dmg.name])
        self.assertTrue(self.published)

    def test_resume_partial_upload_without_deleting_good_asset(self):
        self.interrupt = True
        with self.assertRaisesRegex(RuntimeError, "中断"):
            self.run_gate()
        self.sleep.assert_not_called()
        self.assertEqual((self.creates, len(self.uploads), self.patches), (1, 1, 0))
        self.assertTrue(self.draft["draft"])
        self.interrupt = False
        self.run_gate()
        self.assertEqual(self.uploads[1], [self.exe.name, self.deb.name, self.appimage.name, "SHA256SUMS"])
        self.assertTrue(self.published)

    def test_reject_unexpected_draft_asset_before_upload(self):
        self.interrupt = True
        with self.assertRaisesRegex(RuntimeError, "中断"):
            self.run_gate()
        self.draft["assets"].append(dict(name="someone-elses.zip"))
        with self.assertRaisesRegex(RuntimeError, "意外附件"):
            self.run_gate()
        self.assertEqual(len(self.uploads), 1)
        self.assertFalse(self.published)


if __name__ == "__main__":
    unittest.main()

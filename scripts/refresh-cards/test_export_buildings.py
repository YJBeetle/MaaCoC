"""离线验证索引逻辑，设置 MAACOC_ASSET_APK 后再验证本地实际素材。"""

import hashlib
import json
import os
import struct
import tempfile
import unittest
import zipfile
from pathlib import Path

from PIL import Image

import export_buildings as buildings
import extract_ui


class BuildingTests(unittest.TestCase):
    def test_base_symbols_only(self):
        exports = [(prefix + "1", i) for i, prefix in enumerate(buildings.PREFIXES.values())]
        variants = ["goldmine_lvl1_boost", "gold_storage_lvl1_v2", "npc_gold_storage_lvl1",
                    "elixir_storage_level1_halloween", "goldmine_lvl0", "elixir_pump_lvl2_base"]
        groups = buildings.select_symbols(exports + [(name, 9) for name in variants])
        self.assertEqual([len(group) for group in groups.values()], [1] * 6)
        with self.assertRaisesRegex(ValueError, "重复"):
            buildings.select_symbols(exports + [exports[0]])
        with self.assertRaisesRegex(ValueError, "等级缺失"):
            buildings.select_symbols(exports + [("goldmine_lvl3", 101)])
        with self.assertRaisesRegex(ValueError, "等级缺失"):
            buildings.select_symbols(exports[1:])

    def test_separate_attachments(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            apk = root / "fake.apk"
            with zipfile.ZipFile(apk, "w") as z:
                for i, name in enumerate(["ui.sc", "ui_2.sctx", "buildings.sc", "buildings_43.sctx",
                                          "buildings2.sc", "buildings_cc.sc", "../buildings.sc"]):
                    path = f"source_assets:/sc/{name}\0".encode()
                    header = struct.pack("<III", 1, 12 + len(path), len(path))
                    z.writestr(f"assets/base-attachments/{i}.scattachment", header + path + b"data")
            extract_ui.extract(apk, root / "ui", verbose=False)
            extract_ui.extract(apk, root / "sc", stem="buildings", verbose=False)
            self.assertEqual(sorted(p.name for p in (root / "ui").iterdir()), ["ui.sc", "ui_2.sctx"])
            self.assertEqual(sorted(p.name for p in (root / "sc").iterdir()),
                             ["buildings.sc", "buildings_43.sctx"])
            with self.assertRaises(ValueError):
                buildings.export(apk, root / "bad")
            self.assertFalse((root / "bad").exists())

    @unittest.skipUnless(os.getenv("MAACOC_ASSET_APK"), "未指定本地 APK")
    def test_actual_pngs(self):
        with tempfile.TemporaryDirectory() as temp:
            out = Path(temp) / "buildings"
            counts = buildings.export(Path(os.environ["MAACOC_ASSET_APK"]), out)
            entries = json.loads((out / "index.json").read_text())["buildings"]
            self.assertEqual(len(entries), sum(counts.values()))
            self.assertEqual(len({r["sha256"] for r in entries}), len(entries))
            for entry in entries:
                path = out / entry["file"]
                self.assertEqual(hashlib.sha256(path.read_bytes()).hexdigest(), entry["sha256"])
                with Image.open(path) as img:
                    self.assertEqual(img.mode, "RGBA")
                    self.assertEqual(list(img.size), entry["size"])
                    self.assertIsNotNone(img.getbbox())


if __name__ == "__main__":
    unittest.main()

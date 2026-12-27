"""Optional OpenCV checks. The basic replay tests remain standard-library only."""
import json
import os
from pathlib import Path
import unittest
from unittest.mock import patch

try:
    import calibrate_buildings as cb
except ModuleNotFoundError as error:
    if error.name not in ("cv2", "numpy"):
        raise
    cb = None


def peak(x, scale=.4, score=.7):
    return dict(score=score, scale=scale, boxCenter=[x, 100], center=[x, 90])


@unittest.skipIf(cb is None, "未安装可选的 NumPy 和 OpenCV")
class CalibrationTests(unittest.TestCase):
    def test_globe_center_excludes_base_and_near_transparent_edges(self):
        sprite = cb.np.zeros((100, 80, 4), dtype=cb.np.uint8)
        sprite[10:50, 20:60, 3] = 80
        sprite[50:100, :, 3] = 255
        sprite[1:5, :, 3] = 3
        self.assertEqual(cb.anchor(sprite, "elixir_storage"), (.5, .3))
        self.assertEqual(cb.anchor(sprite, "gold_storage"), (.5, .5))
        self.assertEqual(cb.anchor(sprite[::2, ::2], "elixir_storage"), (.5, .3))
        sprite[10:50, 20:60, 3] = 245
        self.assertEqual(cb.anchor(sprite, "elixir_storage"), (.5, .5))

    def test_scale_requires_distinct_positions_two_classes_and_majority(self):
        common = {"a": [peak(100), peak(200)], "b": [peak(300)]}
        self.assertEqual(cb.common_scale(common), .4)
        self.assertIsNone(cb.common_scale({"a": [peak(100), peak(200), peak(300)]}))
        self.assertIsNone(cb.common_scale({"a": [peak(100), peak(200)], "b": [peak(205)]}))
        tied = dict(common, c=[peak(x, .38) for x in (400, 500, 600)])
        self.assertIsNone(cb.common_scale(tied))

    def test_compare_uses_original_and_shifted_positions_once(self):
        peaks = [peak(100), peak(101)]
        labels = [[100, 90]]
        hits, missing, extra = cb.compare(peaks, labels, 8, "center")
        self.assertEqual((len(hits), len(missing), len(extra)), (1, 0, 1))
        self.assertEqual((hits[0]["errorPx"], hits[0]["boxErrorPx"]), (0, 10))
        self.assertEqual(cb.compare(peaks, labels, 8, "boxCenter")[0], [])
        self.assertEqual(labels, [[100, 90]])

    def test_common_scale_recovers_secondary_peaks_without_counting_a_location_twice(self):
        image = cb.FRAMES / next(iter(cb.NEGATIVES))
        a = [peak(100), peak(200), peak(400, .38), peak(400, .40, .65)]
        b = [peak(300), peak(405, .40, .45)]
        with patch.object(cb, "scan", side_effect=[a, b]):
            left, right = cb.report(image, {"a": [], "b": []}, .30, 8, None)
        self.assertEqual(left["commonScale"], .40)
        self.assertEqual(left["scaleRejected"], [a[2]])
        self.assertEqual(left["candidates"], [a[0], a[1], a[3]])
        self.assertEqual(right["candidates"], [b[0]])

    def test_bad_labels_fail_and_unlabelled_frame_is_not_a_negative(self):
        image = cb.FRAMES / next(iter(cb.NEGATIVES))
        with self.assertRaisesRegex(ValueError, "与标注不符"):
            list(cb.report(image, {}, .30, 8, {"sha256": "invalid"}))
        with patch.object(cb, "scan", return_value=[peak(200)]):
            row, = cb.report(image, {"gold_storage": []}, .30, 8, None)
        self.assertEqual(row["candidates"], [peak(200)])
        self.assertNotIn("extra", row)

    def test_fast_estimate_uses_original_coordinates_and_all_levels_for_final_scan(self):
        rng = cb.np.random.default_rng(35)
        frame = rng.integers(0, 256, (720, 1280, 3), dtype=cb.np.uint8)
        field = cb.battlefield(frame)

        def sprite(x, level):
            return level, .38, field[100:135, x:x + 39].copy(), (19, 12)

        banks = {"a": [sprite(60, 19), sprite(200, 20), sprite(360, 7)], "b": [sprite(500, 15)]}
        coarse = cb.coarse_templates(banks)
        self.assertEqual([level for level, *_ in coarse["a"]], [19, 20])
        self.assertEqual(coarse["a"][0][2].shape, (17, 19))
        _, passed, scale, info = cb.detect(frame, banks, .30, coarse)
        self.assertEqual(scale, .38)
        self.assertEqual(info, {"estimatedScale": .38, "fallback": False})
        self.assertEqual([p["center"] for p in passed["a"] if p["level"] == 7],
                         [[cb.FIELD_LEFT + 379, cb.FIELD_TOP + 112]])

    def test_full_resolution_refinement_recovers_a_neighbouring_scale_near_bottom(self):
        rng = cb.np.random.default_rng(20)
        frame = rng.integers(0, 256, (720, 1280, 3), dtype=cb.np.uint8)
        # A 70-pixel building with its lower edge just above the card icons.
        pattern = cb.detail(frame)[519:589, 320:390].copy()
        bank = [(18, .46, cb.cv.resize(pattern, (67, 67)), (33, 33)), (18, .48, pattern, (35, 35))]
        candidate = {"level": 18, "scale": .46, "boxCenter": [354 - cb.FIELD_LEFT, 552 - cb.FIELD_TOP]}
        verified = cb.refine(cb.battlefield(frame), bank, candidate, .30)
        self.assertEqual(verified["scale"], .48)
        hits = cb.scan(frame, bank, .30)
        self.assertEqual([p["center"] for p in hits if p["score"] >= .30], [[355, 554]])

    def test_fast_falls_back_to_all_scales_if_estimate_is_missing_or_unconfirmed(self):
        image = cb.FRAMES / next(iter(cb.NEGATIVES))
        banks = {kind: [(1, .38), (1, .40)] for kind in ("a", "b")}
        full = {"a": [peak(100), peak(200)], "b": [peak(300)]}
        for estimate, reason in [(None, "noConsensus"), (.38, "unconfirmedScale")]:
            with self.subTest(reason=reason), patch.object(cb, "estimate_scale", return_value=estimate):
                scans = [full["a"], full["b"]]
                if estimate is not None:
                    scans = [[peak(150, .38)], []] + scans
                with patch.object(cb, "scan", side_effect=scans) as scan:
                    rows = list(cb.report(image, banks, .30, 8, None, coarse={}))
                self.assertEqual([call.args[1] for call in scan.call_args_list[-2:]], list(banks.values()))
                for row in rows:
                    self.assertEqual(row["fast"], {"estimatedScale": estimate, "fallback": True, "reason": reason})
                    self.assertEqual(row["commonScale"], .40)
                    self.assertEqual(row["candidates"], full[row["kind"]])

    @unittest.skipUnless(os.getenv("MAACOC_BUILDING_SPRITES"), "设置 MAACOC_BUILDING_SPRITES 以验证真实导出素材")
    def test_real_materials_against_stored_labels(self):
        folder = Path(os.environ["MAACOC_BUILDING_SPRITES"])
        banks = {k: list(cb.templates(folder, cb.JOINT_SCALES, k)) for k in cb.KINDS}
        coarse = cb.coarse_templates(banks)
        samples = json.loads(cb.SAMPLES.read_text(encoding="utf-8"))
        for name, sha in cb.NEGATIVES.items():
            samples.append(dict(file=name, sha256=sha, targets=[], gold_storage=[], darkelixir_storage=[]))
        for sample in samples:
            args = (cb.FRAMES / sample["file"], banks, .30, 8, sample)
            full = list(cb.report(*args))
            fast = list(cb.report(*args, coarse=coarse))
            self.assertEqual(len(full), len(fast))
            for row, accelerated in zip(full, fast):
                with self.subTest(file=row["file"], kind=row["kind"]):
                    self.assertFalse(row["missed"], row)
                    self.assertFalse(row["extra"], row)
                    self.assertNotIn("fast", row)
                    self.assertEqual(accelerated["fast"]["fallback"], sample["file"] in cb.NEGATIVES)
                    for key in ("commonScale", "matched", "missed", "extra", "boxMatched"):
                        self.assertEqual(row[key], accelerated[key])


if __name__ == "__main__":
    unittest.main()

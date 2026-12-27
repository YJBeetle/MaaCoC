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

    @unittest.skipUnless(os.getenv("MAACOC_BUILDING_SPRITES"), "设置 MAACOC_BUILDING_SPRITES 以验证真实导出素材")
    def test_real_materials_against_stored_labels(self):
        folder = Path(os.environ["MAACOC_BUILDING_SPRITES"])
        banks = {k: list(cb.templates(folder, cb.JOINT_SCALES, k)) for k in cb.KINDS}
        samples = json.loads(cb.SAMPLES.read_text(encoding="utf-8"))
        for name, sha in cb.NEGATIVES.items():
            samples.append(dict(file=name, sha256=sha, targets=[], gold_storage=[], darkelixir_storage=[]))
        for sample in samples:
            for row in cb.report(cb.FRAMES / sample["file"], banks, .30, 8, sample):
                with self.subTest(file=row["file"], kind=row["kind"]):
                    self.assertFalse(row["missed"], row)
                    self.assertFalse(row["extra"], row)


if __name__ == "__main__":
    unittest.main()

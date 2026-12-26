import unittest

from replay import evaluate, mirrored, nearest_mean, presets, score


class ReplayTests(unittest.TestCase):
    def test_reference_frames(self):
        records = evaluate()
        self.assertEqual(len(records), 3)
        distances = [r["meanDistancePx"]["default"]["spell"] for r in records]
        self.assertGreater(distances[0]["left"], distances[0]["mirror"])
        self.assertLess(distances[1]["left"], distances[1]["mirror"])
        self.assertLess(distances[2]["left"], distances[2]["mirror"])

    def test_mirror_and_nearest(self):
        self.assertEqual(mirrored([(0, 80)]), [(1279, 80)])
        self.assertEqual(nearest_mean([(0, 0), (3, 4)], [(0, 0), (12, 20)]), 2.5)

    def test_reject_missing_or_outside_targets(self):
        for targets in ([], [(80, 690)], [(1280, 110)]):
            with self.assertRaises(ValueError):
                score(targets, presets())

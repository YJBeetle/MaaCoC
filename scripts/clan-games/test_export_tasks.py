"""离线测试，不需要真实资源包。"""

import lzma
import tempfile
import unittest
import zipfile
from pathlib import Path

from export_tasks import build_index, table


class TaskExportTests(unittest.TestCase):
    def setUp(self):
        self.task = dict(Name="Example", TaskType="DestroyBuilding", ProgressType="Accumulative",
                         IconSWF="sc/a.sc", IconExportName="symbol", Score="150", DurationMinutes="60",
                         Disabled="", Quantity="2", Quantity2="", Data1="Tower", Data2="",
                         TID="TID_BATTLEPASS_EXAMPLE")

    def test_filters_and_types(self):
        rows = [self.task, dict(self.task, Disabled="TRUE"), dict(self.task, Score="0"),
                dict(self.task, DurationMinutes="0"), dict(self.task, Name="Another", Score="300")]
        items = build_index(rows)
        self.assertEqual([item["score"] for item in items], [300, 150])
        self.assertEqual(items[1], dict(name="Example", taskType="DestroyBuilding", progressType="Accumulative",
                                        icon="sc/a.sc#symbol", score=150, durationMinutes=60,
                                        quantity=2, quantity2=None, data1="Tower", data2=None))

    def test_rejects_conflicts(self):
        with self.assertRaisesRegex(ValueError, "冲突"):
            build_index([self.task, dict(self.task, Name="Other")])
        with self.assertRaisesRegex(ValueError, "重复任务名"):
            build_index([self.task, dict(self.task, Score="300")])
        with self.assertRaisesRegex(ValueError, "没有可用"):
            build_index([dict(self.task, Disabled="TRUE")])

    def test_archive_and_plain_csv(self):
        csv_data = b'Name,Column\nString,String\n"A,1",B\n'
        compressed = lzma.compress(csv_data, format=lzma.FORMAT_ALONE)
        payload = b"Sig:" + bytes(64) + compressed[:5] + len(csv_data).to_bytes(4, "little") + compressed[13:]
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            path = root / "assets/logic/tasks.csv"
            path.parent.mkdir(parents=True)
            path.write_bytes(csv_data)
            with zipfile.ZipFile(root / "test.apk", "w") as archive:
                archive.writestr("assets/logic/tasks.csv", payload)
            for source in (root, root / "test.apk"):
                self.assertEqual(table(source, "logic/tasks"), [{"Name": "A,1", "Column": "B"}])


if __name__ == "__main__":
    unittest.main()

#!/usr/bin/env python3
"""从本地资源 APK 或其解包目录生成部落竞赛索引。只用 Python 标准库。"""

import argparse
import csv
import io
import json
import lzma
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DEFAULT_OUT = ROOT / "engine/src/clan_tasks.json"
LOCAL_OUT = ROOT / "var/clan-games/tasks-localized.json"


def table(source, name):
    path = f"assets/{name}.csv"
    if source.is_dir():
        data = (source / path).read_bytes()
    else:
        with zipfile.ZipFile(source) as archive:
            data = archive.read(path)
    # SC 的 CSV 容器有可选的 Sig: 元数据，LZMA 原始长度字段仅占 4 字节。
    if data.startswith(b"Sig:"):
        data = data[68:]
    if data.startswith(b"]"):
        data = lzma.decompress(data[:9] + bytes(4) + data[9:], format=lzma.FORMAT_ALONE)
    rows = csv.DictReader(io.StringIO(data.decode("utf-8-sig"), newline=""), strict=True)
    types = next(rows, None)
    if not types or types[rows.fieldnames[0]].lower() != "string":
        raise ValueError(f"{path} 缺少字段类型行")
    return list(rows)


def build_index(rows):
    tasks = []
    keys = {}
    names = set()
    for row in rows:
        name = row["Name"]
        if row["Disabled"].lower() in ("true", "1"):
            continue
        if row["Disabled"].lower() not in ("", "false", "0"):
            raise ValueError(f"{name} 未知 Disabled 值")
        # 部分竞赛任务复用了通行证文案，不能按 TID 前缀筛选。
        score, minutes = int(row["Score"]), int(row["DurationMinutes"])
        if score <= 0 or minutes <= 0:
            continue
        if not all(row[k] for k in ("Name", "TaskType", "ProgressType", "IconSWF", "IconExportName")):
            raise ValueError(f"{name} 任务或图标字段缺失")
        icon = f'{row["IconSWF"]}#{row["IconExportName"]}'
        if (icon, score) in keys:
            raise ValueError(f'{icon} {score} 分冲突：{keys[icon, score]}、{name}')
        if name in names:
            raise ValueError(f"重复任务名 {name}")
        keys[icon, score] = name
        names.add(name)
        tasks.append(dict(name=name, taskType=row["TaskType"], progressType=row["ProgressType"],
                          icon=icon, score=score, durationMinutes=minutes,
                          quantity=int(row["Quantity"]) if row["Quantity"] else None,
                          quantity2=int(row["Quantity2"]) if row["Quantity2"] else None,
                          data1=row["Data1"] or None, data2=row["Data2"] or None))
    if not tasks:
        raise ValueError("没有可用的部落竞赛任务")
    return sorted(tasks, key=lambda task: task["name"])


def localized(source, rows, tasks):
    result = {task["name"]: {} for task in tasks}
    patches = table(source, "localization/texts_patch")
    for lang, filename in (("CN", "cn"), ("EN", "texts")):
        texts = {r["TID"]: r[lang] for r in table(source, f"localization/{filename}")}
        texts.update({r["TID"]: r[lang] for r in patches if r[lang]})
        for row in rows:
            if row["Name"] in result:
                result[row["Name"]][lang] = dict(title=texts.get(row["TID"]), info=texts.get(row["InfoTID"]))
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="split_install_time_asset_pack.apk 或包含 assets 的目录")
    parser.add_argument("--out", type=Path, default=DEFAULT_OUT, help=f"索引路径，默认为 {DEFAULT_OUT}")
    parser.add_argument("--localized", action="store_true", help=f"另存本地中英文对照到 {LOCAL_OUT}")
    args = parser.parse_args()
    try:
        rows = table(args.source, "logic/tasks")
        tasks = build_index(rows)
        if args.localized:
            labels = localized(args.source, rows, tasks)
            LOCAL_OUT.parent.mkdir(parents=True, exist_ok=True)
            LOCAL_OUT.write_text(json.dumps(labels, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        lines = ",\n".join("    " + json.dumps(t, ensure_ascii=False) for t in tasks)
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text('{\n  "schemaVersion": 1,\n  "tasks": [\n' + lines + '\n  ]\n}\n', encoding="utf-8")
        print(f"{len(tasks)} 条任务，{len({t['icon'] for t in tasks})} 个图标 → {args.out}")
    except (OSError, ValueError, KeyError, csv.Error, zipfile.BadZipFile, lzma.LZMAError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    main()

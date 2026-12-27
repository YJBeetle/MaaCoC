#!/usr/bin/env python3
"""从本地资源 APK 渲染部落竞赛任务图标，供 export_icons.py 生成识别特征。"""

import argparse
import json
import re
import shutil
import struct
import sys
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "scripts/refresh-cards"), str(ROOT / "scripts")]
import scframes
import scrender
import sctx2png


def task_groups(path):
    data = json.loads(path.read_text(encoding="utf-8"))
    if data["schemaVersion"] != 1 or not data["tasks"]:
        raise ValueError("任务索引版本不支持或内容为空")
    groups = {}
    for task in data["tasks"]:
        icon, score, name = task["icon"], task["score"], task["name"]
        match = re.fullmatch(r"sc/(ui|buildings2?)\.sc#(.+)", icon)
        if not match or not name or not 0 < score <= 65535:
            raise ValueError(f"无效任务 {name} {icon} {score}")
        scores = groups.setdefault(match[1], {}).setdefault(icon, {})
        if str(score) in scores:
            raise ValueError(f"图标和分数重复 {icon} {score}")
        scores[str(score)] = name
    return groups


def extract(apk, directory, stems):
    # extract_ui.extract 不支持 buildings2。一次扫描附件，只保留用到的组与数字纹理页。
    pattern = re.compile(rb"source_assets:/sc/((ui|buildings2?)(?:\.sc|_[0-9]+\.sctx))")
    with zipfile.ZipFile(apk) as archive:
        for entry in archive.infolist():
            if not entry.filename.startswith("assets/base-attachments/") or not entry.filename.endswith(".scattachment"):
                continue
            with archive.open(entry) as source:
                header = source.read(12)
                if len(header) != 12:
                    continue
                version, offset, length = struct.unpack("<III", header)
                if version != 1 or length > 256 or not 12 + length <= offset < entry.file_size:
                    continue
                match = pattern.fullmatch(source.read(length).rstrip(b"\0"))
                if not match or match[2].decode("ascii") not in stems:
                    continue
                source.seek(offset)
                with (directory / match[1].decode("ascii")).open("xb") as target:
                    shutil.copyfileobj(source, target)


def render_group(source, tasks, out):
    sc = scframes.ScFile(scframes.load_sc(source), source)
    renderer = scrender.Renderer(sc, sctx2png.atlas_image)
    symbols = dict(sc.exports())
    folder = out / source.stem
    folder.mkdir()
    records = {}
    for icon, scores in sorted(tasks.items()):
        symbol = icon.split("#", 1)[1]
        if symbol not in symbols:
            raise ValueError(f"资源包缺少任务图标 {icon}")
        obj = symbols[symbol]
        result = renderer.render(obj, frame=0)
        if result is None or not result[0].getbbox():
            raise ValueError(f"任务图标首帧为空 {icon}")
        image, _, pages = result
        path = folder / f"{obj}.png"
        image.save(path)
        records[icon] = dict(id=obj, tasks=scores, file=path.relative_to(out).as_posix(),
                             size=image.size, pages=pages)
    return records


def render(apk, tasks, out):
    out = out.resolve()
    if not out.is_relative_to((ROOT / "var").resolve()) or out.exists():
        raise ValueError("请指定仓库 var/ 下尚不存在的输出目录")
    groups = task_groups(tasks)
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out.parent) as temp:
        folder = Path(temp)
        stage = folder / "output"
        stage.mkdir()
        extract(apk, folder, groups)
        index = {}
        for stem, entries in sorted(groups.items()):
            index.update(render_group(folder / f"{stem}.sc", entries, stage))
        (stage / "index.json").write_text(json.dumps(index, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        stage.rename(out)
    return len(index)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("apk", type=Path, help="本地 split_install_time_asset_pack.apk")
    parser.add_argument("--tasks", type=Path, default=ROOT / "engine/src/clan_tasks.json")
    parser.add_argument("--out", type=Path, default=ROOT / "var/clan-games/icons")
    args = parser.parse_args()
    try:
        print(f"{render(args.apk, args.tasks, args.out)} 个图标 → {args.out}")
    except (OSError, ValueError, KeyError, zipfile.BadZipFile) as exc:
        parser.error(str(exc))

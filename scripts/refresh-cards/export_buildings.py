#!/usr/bin/env python3
"""从本地资源 APK 或 buildings.sc 按等级导出家乡资源建筑首帧。"""

import argparse
import hashlib
import json
import re
import sys
import tempfile
import zipfile
from pathlib import Path

from PIL import Image, ImageDraw

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
import extract_ui
import scframes
import scrender
import sctx2png


# 只接受原始完整符号。过滤战争、活动、加速及单独的地基图层。
PREFIXES = {
    "goldmine": "goldmine_lvl",
    "elixir_pump": "elixir_pump_lvl",
    "darkelixir_pump": "darkelixir_pump_lvl",
    "gold_storage": "gold_storage_lvl",
    "elixir_storage": "elixir_storage_level",
    "darkelixir_storage": "darkelixir_storage_level",
}


def select_symbols(exports):
    groups = {kind: {} for kind in PREFIXES}
    for name, obj_id in exports:
        for kind, prefix in PREFIXES.items():
            if not name.startswith(prefix):
                continue
            suffix = name[len(prefix):]
            if not re.fullmatch(r"[1-9][0-9]*", suffix):
                continue
            level = int(suffix)
            if level in groups[kind]:
                raise ValueError(f"重复建筑符号 {name}")
            groups[kind][level] = (name, obj_id)
    for kind, levels in groups.items():
        if sorted(levels) != list(range(1, len(levels) + 1)) or not levels:
            raise ValueError(f"{kind} 等级缺失，请检查新版符号名。已找到 {sorted(levels)}")
    return groups


def render(source, out):
    data = scframes.load_sc(source)
    sc = scframes.ScFile(data, source)
    renderer = scrender.Renderer(sc, sctx2png.atlas_image)
    groups = select_symbols(sc.exports())
    records = []
    preview = Image.new("RGB", (1120, sum((len(g)+9)//10 for g in groups.values())*128), "#303442")
    draw = ImageDraw.Draw(preview)
    row = 0
    for kind, levels in groups.items():
        (out / kind).mkdir()
        for i, (level, (name, obj_id)) in enumerate(sorted(levels.items())):
            result = renderer.render(obj_id, frame=0)
            if result is None or not result[0].getbbox():
                raise ValueError(f"{name} 首帧为空")
            image, _, pages = result
            path = out / kind / f"{level:02}.png"
            image.save(path)
            records.append(dict(kind=kind, level=level, symbol=name, object_id=obj_id,
                                pages=pages, size=image.size, file=path.relative_to(out).as_posix(),
                                sha256=hashlib.sha256(path.read_bytes()).hexdigest()))
            image.thumbnail((104, 100))
            x, y = i % 10 * 112, (row + i // 10) * 128
            preview.paste(image, (x + (112-image.width)//2, y + 100-image.height), image)
            draw.text((x+2, y+104), f"{kind} {level}", fill="white", font_size=9)
        row += (len(levels)+9)//10
    preview.save(out / "preview.png")
    manifest = dict(source_sha256=hashlib.sha256(data).hexdigest(), frame=0, buildings=records)
    (out / "index.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    return {kind: len(levels) for kind, levels in groups.items()}


def export(source, out):
    if out.exists():
        raise ValueError(f"请选择新的输出目录，避免混入旧版素材 {out}")
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out.parent) as temp:
        stage = Path(temp) / "output"
        stage.mkdir()
        if source.suffix.lower() == ".apk":
            extract_ui.extract(source, Path(temp) / "sc", stem="buildings", verbose=False)
            source = Path(temp) / "sc" / "buildings.sc"
        counts = render(source, stage)
        stage.rename(out)
    return counts


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("source", type=Path, help="本地资源 APK 或带同目录外置纹理的 buildings.sc")
    cli.add_argument("out", type=Path, help="尚不存在的输出目录")
    args = cli.parse_args()
    try:
        print(export(args.source, args.out))
    except (OSError, ValueError, zipfile.BadZipFile) as exc:
        cli.exit(1, f"{cli.prog}: {exc}\n")

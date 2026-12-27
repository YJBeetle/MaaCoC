#!/usr/bin/env python3
"""从资源 APK 提取家乡卡牌使用的 ui.sc 和外置图集。"""

import argparse
import re
import shutil
import struct
import tempfile
import zipfile
from pathlib import Path


def extract(apk: Path, out: Path, *, stem="ui", verbose=True):
    """提取家乡 SC 文件与同名数字页，排除其他村庄和变体。"""
    if stem not in ("ui", "buildings"):
        raise ValueError(f"不支持的素材组 {stem}")
    pattern = re.compile(rf"source_assets:/sc/({stem}\.sc|{stem}_[0-9]+\.sctx)".encode("ascii"))
    out.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(apk) as archive, tempfile.TemporaryDirectory(dir=out.parent) as temp:
        stage = Path(temp)
        for entry in archive.infolist():
            if not entry.filename.startswith("assets/base-attachments/") or not entry.filename.endswith(".scattachment"):
                continue
            with archive.open(entry) as source:
                header = source.read(12)
                if len(header) != 12:
                    continue
                version, offset, length = struct.unpack("<III", header)
                if version != 1 or not 12 + length <= offset < entry.file_size or length > 256:
                    continue
                name = pattern.fullmatch(source.read(length).rstrip(b"\0"))
                if not name:
                    continue
                path = stage / name[1].decode("ascii")
                source.read(offset - 12 - length)
                with path.open("xb") as target:
                    shutil.copyfileobj(source, target)
        if not (stage / f"{stem}.sc").is_file():
            raise ValueError(f"APK 中没有找到家乡的 {stem}.sc")
        out.mkdir(parents=True, exist_ok=True)
        for path in sorted(stage.iterdir()):
            path.replace(out / path.name)
            if verbose:
                print(out / path.name)


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("apk", type=Path, help="已拉取的资源 APK")
    cli.add_argument("out", type=Path, help="保存 ui.sc 和图集的目录")
    args = cli.parse_args()
    try:
        extract(args.apk, args.out)
    except (OSError, ValueError, zipfile.BadZipFile) as exc:
        cli.exit(1, f"{cli.prog}: {exc}\n")


if __name__ == "__main__":
    main()

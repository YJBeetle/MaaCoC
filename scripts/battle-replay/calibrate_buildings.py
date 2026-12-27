"""Evaluate exported storage sprites against local screenshots. Never controls the game."""
import argparse
import hashlib
import json
import math
from pathlib import Path

import cv2 as cv
import numpy as np

from replay import FRAMES, SAMPLES, evaluate

# The original labels mark the liquid, not the center of the sprite's bounding box.
NEGATIVES = ("0043-VictoryReturnHome.png", "0044-ModeSelectFindMatch.png")


def detail(image):
    gray = cv.cvtColor(image, cv.COLOR_BGR2GRAY)
    blurred = cv.GaussianBlur(gray, (9, 9), 1.7)
    return cv.subtract(gray, blurred, dtype=cv.CV_32F)


def templates(folder, scales):
    index = json.loads((folder / "index.json").read_text(encoding="utf-8"))
    for row in index["buildings"]:
        if row["kind"] != "elixir_storage":
            continue
        path = folder / row["file"]
        data = path.read_bytes()
        if hashlib.sha256(data).hexdigest() != row["sha256"]:
            raise ValueError(f"素材校验失败 {path}")
        sprite = cv.imdecode(np.frombuffer(data, np.uint8), cv.IMREAD_UNCHANGED)
        # Composite before resizing so transparent edge pixels do not darken the outline.
        alpha = sprite[:, :, 3:4] / 255
        rgb = (sprite[:, :, :3] * alpha + np.array([90, 125, 130]) * (1 - alpha)).astype(np.uint8)
        for scale in scales:
            small = cv.resize(rgb, None, fx=scale, fy=scale, interpolation=cv.INTER_AREA)
            if min(small.shape[:2]) >= 28:
                yield row["level"], scale, detail(small)


def scan(frame, sprites, threshold):
    field = detail(frame[50:585, 135:1145])
    peaks = []
    for level, scale, pattern in sprites:
        h, w = pattern.shape
        scores = cv.matchTemplate(field, pattern, cv.TM_CCOEFF_NORMED)
        # Keep even the strongest sub-threshold peak for diagnostics.
        while True:
            _, score, _, (x, y) = cv.minMaxLoc(scores)
            peaks.append({"center": [x + 135 + w // 2, y + 50 + h // 2],
                          "score": score, "level": level, "scale": scale})
            if score < threshold:
                break
            cv.circle(scores, (x, y), 18, -1, -1)
    distinct = []
    for peak in sorted(peaks, key=lambda p: -p["score"]):
        if all(math.dist(peak["center"], other["center"]) > 18 for other in distinct):
            distinct.append(peak)
            if peak["score"] < threshold:
                break
    return distinct


def report(record, sprites, threshold, tolerance):
    frame = cv.imread(str(FRAMES / record["file"]))
    if frame is None or frame.shape != (720, 1280, 3):
        raise ValueError(record["file"])
    peaks = scan(frame, sprites, threshold)
    remaining = list(record["targets"])
    hits, extra = [], []
    for peak in peaks:
        if peak["score"] < threshold:
            break
        point = peak["center"]
        closest = min(remaining, key=lambda p: math.dist(point, p), default=None)
        if closest and math.dist(point, closest) <= tolerance:
            remaining.remove(closest)
            hits.append(peak)
        else:
            extra.append(peak)
    return {"file": record["file"], "tolerance": tolerance, "matched": hits, "missed": remaining, "extra": extra,
            "bestRejected": next((p for p in peaks if p["score"] < threshold), None)}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="对照 APK 圣水库首帧与实拍标注，输出逐图匹配和漏检")
    parser.add_argument("folder", type=Path, help="export_buildings.py 输出的 resource-buildings 目录")
    parser.add_argument("--scales", type=float, nargs="+", default=[.34, .36, .38, .40, .42, .44])
    parser.add_argument("--threshold", type=float, default=.30)
    parser.add_argument("--tolerance", type=int, choices=range(1, 19), default=8, help="中心位置误差上限，默认 8 像素")
    args = parser.parse_args()
    if not 0 < args.threshold <= 1 or any(not .1 <= s <= 1 for s in args.scales):
        parser.error("阈值须在 (0,1]，缩放须在 [0.1,1]")
    bank = list(templates(args.folder, args.scales))
    if not bank:
        parser.error("没有可用的圣水库素材")
    samples = evaluate(SAMPLES, FRAMES)
    samples.extend({"file": name, "targets": []} for name in NEGATIVES)
    for sample in samples:
        print(json.dumps(report(sample, bank, args.threshold, args.tolerance), ensure_ascii=False))

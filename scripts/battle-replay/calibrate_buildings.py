"""Evaluate exported storage sprites against local screenshots. Never controls the game."""
import argparse
import hashlib
import json
import math
from collections import Counter
from pathlib import Path

import cv2 as cv
import numpy as np

from replay import FRAMES, SAMPLES

KINDS = ("elixir_storage", "gold_storage", "darkelixir_storage")
SCALES = (.34, .36, .38, .40, .42, .44)
JOINT_SCALES = (*SCALES, .46, .48, .50)
# Include the thin strip above the card icons so low buildings fit in full.
FIELD_LEFT, FIELD_TOP, FIELD_RIGHT, FIELD_BOTTOM = 135, 50, 1145, 592
MIN_SEPARATION = 18
NEGATIVES = {
    "0043-VictoryReturnHome.png": "05b9bc0f516777ec340ca30b12d4649cc1b60f8c12f73b58dd5cbed760b2eef0",
    "0044-ModeSelectFindMatch.png": "a12162f7574cb872e23f1cfb011f74b06d69a27f6a7703c9332490165ba0b7c7",
}


def detail(image):
    gray = cv.cvtColor(image, cv.COLOR_BGR2GRAY)
    blurred = cv.GaussianBlur(gray, (9, 9), 1.7)
    return cv.subtract(gray, blurred, dtype=cv.CV_32F)


def anchor(sprite, kind):
    """Return a normalized landmark independent of the labels and camera scale."""
    # The elixir labels mark the glass globe, above the pedestal. Use the
    # semi-transparent part of the exported image, excluding near-opaque
    # trim, the transparent background and faint antialiasing at its edge.
    if kind == "elixir_storage":
        alpha = sprite[:, :, 3]
        ys, xs = np.where((alpha >= 16) & (alpha < 240))
        h, w = alpha.shape
        if len(xs) >= .05 * h * w:
            return (xs.mean() + .5) / w, (ys.mean() + .5) / h
    return .5, .5


def templates(folder, scales, kind="elixir_storage"):
    index = json.loads((folder / "index.json").read_text(encoding="utf-8"))
    for row in index["buildings"]:
        if row["kind"] != kind:
            continue
        path = folder / row["file"]
        data = path.read_bytes()
        if hashlib.sha256(data).hexdigest() != row["sha256"]:
            raise ValueError(f"素材校验失败 {path}")
        sprite = cv.imdecode(np.frombuffer(data, np.uint8), cv.IMREAD_UNCHANGED)
        if sprite is None or sprite.ndim != 3 or sprite.shape[2] != 4 or sprite.dtype != np.uint8:
            raise ValueError(f"需要带透明通道的 8 位 PNG {path}")
        ax, ay = anchor(sprite, kind)
        # Composite before resizing so transparent edge pixels do not darken the outline.
        alpha = sprite[:, :, 3:4] / 255
        bgr = (sprite[:, :, :3] * alpha + np.array([90, 125, 130]) * (1 - alpha)).astype(np.uint8)
        for scale in scales:
            small = cv.resize(bgr, None, fx=scale, fy=scale, interpolation=cv.INTER_AREA)
            h, w = small.shape[:2]
            if min(h, w) >= 28:
                yield row["level"], scale, detail(small), (int(ax * w), int(ay * h))


def battlefield(frame):
    return detail(frame[FIELD_TOP:FIELD_BOTTOM, FIELD_LEFT:FIELD_RIGHT])


def matches(field, pattern, threshold, radius):
    scores = cv.matchTemplate(field, pattern, cv.TM_CCOEFF_NORMED)
    # Keep the strongest sub-threshold peak for full-resolution diagnostics.
    while True:
        _, score, _, (x, y) = cv.minMaxLoc(scores)
        yield x, y, score
        if score < threshold:
            break
        cv.circle(scores, (x, y), radius, -1, -1)


def scan(frame, sprites, threshold):
    field = battlefield(frame)
    peaks = []
    for level, scale, pattern, (ax, ay) in sprites:
        h, w = pattern.shape
        for x, y, score in matches(field, pattern, threshold, MIN_SEPARATION):
            peaks.append({"center": [x + FIELD_LEFT + ax, y + FIELD_TOP + ay],
                          "boxCenter": [x + FIELD_LEFT + w // 2, y + FIELD_TOP + h // 2],
                          "score": score, "level": level, "scale": scale})
    return peaks


def distinct(by_kind):
    """One vote per physical building, independent of the choice of anchor."""
    candidates = [(kind, p) for kind, peaks in by_kind.items() for p in peaks]
    votes = []
    for kind, p in sorted(candidates, key=lambda item: -item[1]["score"]):
        if all(math.dist(p["boxCenter"], q["boxCenter"]) > MIN_SEPARATION for _, q in votes):
            votes.append((kind, p))
    return votes


def common_scale(by_kind):
    """Require a strict majority across distinct buildings and two kinds."""
    votes = distinct(by_kind)
    if votes:
        scale, count = Counter(p["scale"] for _, p in votes).most_common(1)[0]
        kinds = {kind for kind, p in votes if p["scale"] == scale}
        if count >= 3 and count > len(votes) / 2 and len(kinds) >= 2:
            return scale
    return None


def half_size(pattern):
    # Keep each coarse pixel aligned to a 2x2 block, even for odd-sized sprites.
    h, w = (n // 2 for n in pattern.shape)
    return cv.resize(pattern[:2 * h, :2 * w], (w, h), interpolation=cv.INTER_AREA)


def coarse_templates(banks):
    """Use the three highest levels and every fifth level only for estimating scale."""
    coarse = {}
    for kind, bank in banks.items():
        highest = max(level for level, *_ in bank)
        coarse[kind] = [(level, scale, half_size(pattern)) for level, scale, pattern, _ in bank
                        if level >= highest - 2 or level % 5 == 0]
    return coarse


def refine(field, bank, peak, threshold):
    """Recheck nearby scales of the same sprite in a small full-resolution crop."""
    x, y = peak["boxCenter"]
    best = None
    for level, scale, pattern, _ in bank:
        # Two 0.02 scale steps either way account for rounding in the coarse image.
        if level != peak["level"] or abs(scale - peak["scale"]) > .04 + 1e-9:
            continue
        h, w = pattern.shape
        left, top = max(0, x - w // 2 - 5), max(0, y - h // 2 - 5)
        crop = field[top:y + (h + 1) // 2 + 5, left:x + (w + 1) // 2 + 5]
        if crop.shape[0] < h or crop.shape[1] < w:
            continue
        _, score, _, (u, v) = cv.minMaxLoc(cv.matchTemplate(crop, pattern, cv.TM_CCOEFF_NORMED))
        if score >= threshold and (best is None or score > best["score"]):
            best = {"score": score, "scale": scale, "boxCenter": [left + u + w // 2, top + v + h // 2]}
    return best


def estimate_scale(frame, banks, coarse, threshold):
    field = battlefield(frame)
    small = half_size(field)
    cutoff = max(.40, threshold)
    candidates = {kind: [] for kind in banks}
    for kind, bank in coarse.items():
        for level, scale, pattern in bank:
            h, w = pattern.shape
            for x, y, score in matches(small, pattern, cutoff, MIN_SEPARATION // 2):
                if score >= cutoff:
                    candidates[kind].append({"score": score, "scale": scale, "level": level,
                                             "boxCenter": [2 * x + w, 2 * y + h]})
    votes = {kind: [] for kind in banks}
    for kind, peak in distinct(candidates)[:16]:
        verified = refine(field, banks[kind], peak, threshold)
        if verified is not None:
            votes[kind].append(verified)
    return common_scale(votes)


def scan_banks(frame, banks, threshold):
    raw = {kind: scan(frame, bank, threshold) for kind, bank in banks.items()}
    passed = {kind: [p for p in peaks if p["score"] >= threshold] for kind, peaks in raw.items()}
    return raw, passed, common_scale(passed) if len(banks) > 1 else None


def detect(frame, banks, threshold, coarse=None):
    """Only a confirmed scale can replace a full scan. Never return coarse coordinates."""
    info = None
    if coarse is not None:
        estimate = estimate_scale(frame, banks, coarse, threshold)
        info = {"estimatedScale": estimate, "fallback": False}
        if estimate is not None:
            focused = {k: [item for item in bank if item[1] == estimate] for k, bank in banks.items()}
            raw, passed, scale = scan_banks(frame, focused, threshold)
            if scale == estimate:
                return raw, passed, scale, info
        info.update(fallback=True, reason="noConsensus" if estimate is None else "unconfirmedScale")
    return (*scan_banks(frame, banks, threshold), info)


def compare(peaks, targets, tolerance, key):
    remaining = list(targets)
    hits, extra = [], []
    for peak in peaks:
        point = peak[key]
        closest = min(remaining, key=lambda p: math.dist(point, p), default=None)
        if closest is not None and math.dist(point, closest) <= tolerance:
            remaining.remove(closest)
            hits.append({**peak, "target": closest,
                         "errorPx": round(math.dist(peak["center"], closest), 2),
                         "boxErrorPx": round(math.dist(peak["boxCenter"], closest), 2)})
        else:
            extra.append(peak)
    return hits, remaining, extra


def report(path, banks, threshold, tolerance, sample, *, coarse=None):
    data = path.read_bytes()
    if sample is not None and hashlib.sha256(data).hexdigest() != sample.get("sha256"):
        raise ValueError(f"{path} 与标注不符，需重新检查")
    frame = cv.imdecode(np.frombuffer(data, np.uint8), cv.IMREAD_COLOR)
    if not data.startswith(b"\x89PNG\r\n\x1a\n") or frame is None or frame.shape != (720, 1280, 3):
        raise ValueError(f"{path} 只接受 1280×720 PNG")
    # Choose all detections before reading target coordinates.
    raw, passed, scale, info = detect(frame, banks, threshold, coarse)
    joint = len(banks) > 1
    # A level may score slightly higher at a neighbouring scale. Reconsider
    # all peaks at the chosen scale before suppressing duplicate positions.
    selected = distinct({k: [p for p in peaks if not joint or p["scale"] == scale]
                         for k, peaks in passed.items()})
    for kind, peaks in passed.items():
        row = {"file": path.name, "kind": kind, "tolerance": tolerance,
               "bestRejected": max((p for p in raw[kind] if p["score"] < threshold),
                                   key=lambda p: p["score"], default=None)}
        if info is not None:
            row["fast"] = info
        if joint:
            row["commonScale"] = scale
            row["scaleRejected"] = [p for _, p in distinct({kind: peaks}) if p["scale"] != scale]
        peaks = [p for k, p in selected if k == kind]
        if sample is None:
            row["candidates"] = peaks
        else:
            targets = sample.get("targets" if kind == "elixir_storage" else kind)
            if not isinstance(targets, list) or not all(len(p) == 2 and 0 <= p[0] < 1280 and 40 <= p[1] <= 560
                                                       for p in targets):
                raise ValueError(f"{path} 缺少 {kind} 标注或坐标超出范围")
            hits, missed, extra = compare(peaks, targets, tolerance, "center")
            baseline, _, _ = compare(peaks, targets, tolerance, "boxCenter")
            row.update(matched=hits, missed=missed, extra=extra, boxMatched=len(baseline))
        yield row


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="对照 APK 仓库首帧与实拍标注，输出逐图匹配和漏检")
    parser.add_argument("folder", type=Path, help="export_buildings.py 输出的 resource-buildings 目录")
    parser.add_argument("--scales", type=float, nargs="+", help="默认单类 0.34～0.44，联合 0.34～0.50，间隔 0.02")
    parser.add_argument("--threshold", type=float, default=.30)
    parser.add_argument("--tolerance", type=int, choices=range(1, 19), default=8, help="中心位置误差上限，默认 8 像素")
    parser.add_argument("--kind", choices=(*KINDS, "all"), default=KINDS[0])
    parser.add_argument("--fast", action="store_true", help="联合扫描时先估计比例，无法确认时回退全量扫描")
    parser.add_argument("--frames", type=Path, default=FRAMES, help="自定义标注的图片根目录")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--samples", type=Path, help="自定义标注 JSON")
    mode.add_argument("--inspect", type=Path, nargs="+", help="盲扫未标注的 1280×720 截图，输出候选")
    args = parser.parse_args()
    if args.fast and args.kind != "all":
        parser.error("--fast 需要 --kind all 以便不同仓库共同确认比例")
    scales = args.scales or (JOINT_SCALES if args.kind == "all" else SCALES)
    if not 0 < args.threshold <= 1 or any(not .1 <= s <= 1 for s in scales):
        parser.error("阈值须在 (0,1]，缩放须在 [0.1,1]")
    kinds = KINDS if args.kind == "all" else (args.kind,)
    banks = {k: list(templates(args.folder, scales, k)) for k in kinds}
    for kind, bank in banks.items():
        if not bank:
            parser.error(f"没有可用的 {kind} 素材")
    coarse = coarse_templates(banks) if args.fast else None
    if args.inspect:
        cases = [(path, None) for path in args.inspect]
    else:
        samples = json.loads((args.samples or SAMPLES).read_text(encoding="utf-8"))
        cases = [(args.frames / s["file"], s) for s in samples]
        if args.samples is None:
            negative = dict(targets=[], gold_storage=[], darkelixir_storage=[])
            cases.extend((FRAMES / name, dict(negative, sha256=sha)) for name, sha in NEGATIVES.items())
    for path, sample in cases:
        for row in report(path, banks, args.threshold, args.tolerance, sample, coarse=coarse):
            print(json.dumps(row, ensure_ascii=False))

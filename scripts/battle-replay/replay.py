"""Offline geometry review. No controller, no inferred loot, no pipeline writes."""
import argparse
import hashlib
import json
import math
import re
import struct
import subprocess
from pathlib import Path
from statistics import mean

ROOT = Path(__file__).resolve().parents[2]
FRAMES = ROOT / "tests/fixtures/frames"
SAMPLES = Path(__file__).with_name("samples.json")


def read_targets(filename, troop, spell):
    # MaaCoC pipelines contain whole-line comments and trailing commas.
    text = (ROOT / "assets/pipeline" / filename).read_text(encoding="utf-8")
    nodes = json.loads(re.sub(r",(\s*[}\]])", r"\1", re.sub(r"(?m)^\s*//.*$", "", text)))

    def centers(names):
        result = []
        for name in names:
            x, y, *size = nodes[name]["target"]
            if size:
                width, height = size
                x += (width - 1) / 2
                y += (height - 1) / 2
            result.append((x, y))
        return result

    return {"troop": centers(troop), "spell": centers([spell + str(i) for i in range(1, 6)])}


def presets():
    return {
        "default": read_targets("main.json", ["DeployUnit"], "DeploySpell"),
        "spread": read_targets("left-spread.json", ["SpreadUnit1", "SpreadUnit2", "SpreadUnit3"], "SpreadSpell"),
    }


def mirrored(points):
    return [(1279 - x, y) for x, y in points]


def nearest_mean(targets, positions):
    """Unweighted mean of the distance from each target to its nearest point."""
    return round(mean(min(math.dist(target, pos) for pos in positions) for target in targets), 1)


def score(targets, plans):
    if not targets or not all(len(p) == 2 and 0 <= p[0] < 1280 and 40 <= p[1] <= 560 for p in targets):
        raise ValueError("请标注至少一个可见目标，要求 X 0～1279、Y 40～560")
    return {
        name: {
            kind: {"left": nearest_mean(targets, points), "mirror": nearest_mean(targets, mirrored(points))}
            for kind, points in plan.items()
        }
        for name, plan in plans.items()
    }


def compare(result, targets):
    """Compare each detected center with a distinct annotated tank."""
    if result["stage"] != "preparation":
        raise ValueError(f"{result['file']} 未命中备战界面")
    direction = result.get("direction") or {}
    remaining = list(targets)
    matched = 0
    for point in direction.get("targets", []):
        if remaining:
            closest = min(remaining, key=lambda target: math.dist(target, point))
            if math.dist(closest, point) <= 8:
                matched += 1
                remaining.remove(closest)
    return {"direction": direction.get("side"), "matched": matched,
            "unmatched": len(direction.get("targets", [])) - matched,
            "recommendation": result.get("recommendation"), "firstMatch": result.get("firstMatch")}


def evaluate(samples=SAMPLES, frames=FRAMES, engine=None):
    plans = presets()
    results = []
    for sample in json.loads(samples.read_text(encoding="utf-8")):
        path = frames / sample["file"]
        png = path.read_bytes()
        if (png[:8] != b"\x89PNG\r\n\x1a\n" or png[12:16] != b"IHDR"
                or struct.unpack(">II", png[16:24]) != (1280, 720)):
            raise ValueError(f"{path} 只接受 1280×720 PNG")
        if hashlib.sha256(png).hexdigest() != sample["sha256"]:
            raise ValueError(f"{path} 与标注不符，需重新检查")
        record = {"file": path.name, "targets": sample["targets"], "meanDistancePx": score(sample["targets"], plans)}
        if engine:
            raw = subprocess.check_output([engine.resolve(), "replay", path.resolve()], cwd=ROOT)
            record["observed"] = compare(json.loads(raw), sample["targets"])
        results.append(record)
    return results


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="对照现有投放点和水平镜像点，测量已标注建筑与最近落点的平均屏幕距离")
    parser.add_argument("--samples", type=Path, default=SAMPLES)
    parser.add_argument("--frames", type=Path, default=FRAMES)
    parser.add_argument("--engine", type=Path, help="调用本地 maacoc-engine replay 核对识别结果")
    args = parser.parse_args()
    for record in evaluate(args.samples, args.frames, args.engine):
        print(json.dumps(record, ensure_ascii=False))

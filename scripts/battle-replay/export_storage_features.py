"""Export contrast landmarks for storage_vision.rs from a local 19.32.21 dump.

From the repository root:
python3 -B scripts/battle-replay/export_storage_features.py \
    var/coc-unpack/19.32.21-190032022/resource-buildings engine/src/storage_features.bin

Records contain relative positions only. No source colours, alpha, intensities,
or original images are needed at runtime. The level range reflects the high-tier
layouts under test. Recheck against the labelled battle frames after updating.
"""
import argparse
import struct
from pathlib import Path

import cv2 as cv

from calibrate_buildings import templates

# Order is the field identifier used by storage_vision.rs.
LEVELS = (("elixir_storage", 12, 20), ("gold_storage", 12, 20), ("darkelixir_storage", 8, 14))


def peaks(detail, count, radius):
    """Spread extrema apart and express offsets in original sprite units."""
    field = detail.copy()
    result = []
    for _ in range(count):
        _, value, _, (x, y) = cv.minMaxLoc(field)
        if value <= 0:
            raise ValueError("Not enough distinct extrema for the storage descriptor")
        result.append((2 * x + 1 - field.shape[1], 2 * y + 1 - field.shape[0]))
        cv.circle(field, (x, y), radius, -1, -1)
    return result


def export(folder):
    output = bytearray()
    for kind, (name, start, end) in enumerate(LEVELS):
        sprites = {level: (detail, anchor) for level, _, detail, anchor in templates(folder, [.5], name)}
        for level in range(start, end + 1):
            detail, (ax, ay) = sprites[level]
            h, w = detail.shape
            seeds = peaks(detail, 24, 5)
            positive = peaks(detail, 64, 3)
            negative = peaks(-detail, 64, 3)
            output.extend(struct.pack("4b", kind, level, 2 * ax - w, 2 * ay - h))
            for x, y in seeds + positive + negative:
                output.extend(struct.pack("bb", x, y))
    return output


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("file", type=Path)
    args = parser.parse_args()
    args.file.write_bytes(export(args.folder))

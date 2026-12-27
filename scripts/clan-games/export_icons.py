#!/usr/bin/env python3
"""Build normalized local contrast descriptors from the offline Clan Games icon index."""
import argparse
import json
import struct
from pathlib import Path

import cv2 as cv
import numpy as np

GRID = 18
DEFAULT = Path(__file__).resolve().parents[2] / 'engine/src/clan_icons.bin'


def describe(sprite):
    """Center on a neutral card backing; keep aspect ratio and remove low frequencies."""
    height, width = sprite.shape[:2]
    side = max(height, width)
    square = np.full((side, side), 203.0)
    alpha = sprite[:, :, 3] / 255.0
    gray = sprite[:, :, :3] @ [0.114, 0.587, 0.299]
    x, y = (side - width) // 2, (side - height) // 2
    square[y:y + height, x:x + width] = alpha * gray + (1 - alpha) * 203
    cells = cv.resize(square, (GRID, GRID), interpolation=cv.INTER_AREA)
    cells -= 0.8 * cv.blur(cells, (3, 3), borderType=cv.BORDER_REPLICATE)
    cells -= cells.mean()
    size = np.linalg.norm(cells)
    if size < 1:
        raise ValueError('empty descriptor')
    return np.rint(cells * (384 / size)).clip(-127, 127).astype('i1').tobytes()


def export(folder):
    index = json.loads((folder / 'index.json').read_text(encoding='utf-8'))
    data = bytearray()
    for name, entry in sorted(index.items()):
        key = name.encode('utf-8')
        sprite = cv.imread(str(folder / entry['file']), cv.IMREAD_UNCHANGED)
        if sprite is None or sprite.ndim != 3 or sprite.shape[2] != 4:
            raise ValueError(f'expected BGRA sprite for {name}')
        if name == 'sc/buildings.sc#worker_building':
            # The challenge shows the hut without the detached sign from the village.
            _, _, stats, _ = cv.connectedComponentsWithStats((sprite[:, :, 3] > 60).astype('uint8'))
            x, y, w, h = stats[1 + np.argmax(stats[1:, cv.CC_STAT_AREA]), :4]
            sprite = sprite[y:y + h, x:x + w]
        scores = sorted(map(int, entry['tasks']))
        if not scores or scores[0] <= 0:
            raise ValueError(f'missing score for {name}')
        data.extend(struct.pack('<BB', len(key), len(scores)))
        data.extend(key)
        data.extend(struct.pack(f'<{len(scores)}H', *scores))
        data.extend(describe(sprite))
    if not data:
        raise ValueError('empty icon index')
    return data


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('folder', type=Path, help='Directory containing index.json and exported PNGs')
    parser.add_argument('--out', type=Path, default=DEFAULT)
    args = parser.parse_args()
    args.out.write_bytes(export(args.folder))

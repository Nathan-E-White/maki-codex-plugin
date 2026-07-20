#!/usr/bin/env python3
"""Remove chroma-key edge contamination from a packaged Codex pet atlas."""

from __future__ import annotations

import argparse
from collections import deque
import math
from pathlib import Path

from PIL import Image


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input")
    parser.add_argument("output")
    parser.add_argument("--key", default="#FF00FF")
    parser.add_argument("--threshold", type=float, default=150.0)
    args = parser.parse_args()

    key = tuple(bytes.fromhex(args.key.removeprefix("#")))
    if len(key) != 3:
        raise SystemExit("chroma key must be #RRGGBB")

    input_path = Path(args.input).expanduser().resolve()
    output_path = Path(args.output).expanduser().resolve()
    with Image.open(input_path) as opened:
        image = opened.convert("RGBA")

    data = bytearray(image.tobytes())
    width, height = image.size
    pixel_count = width * height
    candidates = bytearray(pixel_count)
    transparent = bytearray(pixel_count)
    for pixel in range(pixel_count):
        index = pixel * 4
        red, green, blue, alpha = data[index : index + 4]
        if alpha == 0:
            data[index : index + 4] = bytes((0, 0, 0, 0))
            transparent[pixel] = 1
            continue
        distance = math.sqrt(
            (red - key[0]) ** 2 + (green - key[1]) ** 2 + (blue - key[2]) ** 2
        )
        magenta_dominant = (
            red >= 35
            and blue >= 35
            and min(red, blue) - green >= 24
            and abs(red - blue) <= 160
        )
        if distance <= args.threshold or magenta_dominant:
            candidates[pixel] = 1

    def neighbors(pixel: int):
        x = pixel % width
        y = pixel // width
        for offset_y in (-1, 0, 1):
            for offset_x in (-1, 0, 1):
                if offset_x == 0 and offset_y == 0:
                    continue
                next_x = x + offset_x
                next_y = y + offset_y
                if 0 <= next_x < width and 0 <= next_y < height:
                    yield next_y * width + next_x

    queue: deque[int] = deque()
    removed_mask = bytearray(pixel_count)
    for pixel in range(pixel_count):
        if candidates[pixel] and any(transparent[nearby] for nearby in neighbors(pixel)):
            removed_mask[pixel] = 1
            queue.append(pixel)

    while queue:
        pixel = queue.popleft()
        for nearby in neighbors(pixel):
            if candidates[nearby] and not removed_mask[nearby]:
                removed_mask[nearby] = 1
                queue.append(nearby)

    removed = sum(removed_mask)
    for pixel, should_remove in enumerate(removed_mask):
        if should_remove:
            index = pixel * 4
            data[index : index + 4] = bytes((0, 0, 0, 0))

    image = Image.frombytes("RGBA", image.size, bytes(data))
    output_path.parent.mkdir(parents=True, exist_ok=True)
    image.save(
        output_path,
        format="WEBP",
        lossless=True,
        quality=100,
        method=6,
        exact=True,
    )
    print(f"removed {removed} chroma-adjacent pixels; wrote {output_path}")


if __name__ == "__main__":
    main()

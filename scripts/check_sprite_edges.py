#!/usr/bin/env python3
"""Check sprite PNG edges for partial alpha and magenta-ish opaque pixels."""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

from PIL import Image


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Inspect PNG sprites for partial-alpha and magenta-ish edge pixels."
    )
    parser.add_argument(
        "paths",
        nargs="+",
        help="One or more PNG file paths to inspect.",
    )
    parser.add_argument(
        "--allow-magenta",
        action="store_true",
        help="Skip failing on magenta-ish opaque pixels (e.g. for backgrounds).",
    )
    return parser.parse_args()


def check_image(path: Path, allow_magenta: bool) -> bool:
    """Return True if the image passes all checks, False otherwise."""
    with Image.open(path) as img:
        rgba = img.convert("RGBA")
        width, height = rgba.size
        pixels = list(rgba.getdata())

    partial_alpha = 0
    opaque_count = 0
    magenta_count = 0

    for r, g, b, a in pixels:
        if 0 < a < 255:
            partial_alpha += 1
        elif a == 255:
            opaque_count += 1
            if r > g + 40 and b > g + 40:
                magenta_count += 1

    magenta_pct = (magenta_count / opaque_count * 100.0) if opaque_count > 0 else 0.0
    failed = partial_alpha > 0 or (not allow_magenta and magenta_pct >= 0.1)
    status = "FAIL" if failed else "OK"

    print(
        f"[{status}] {path} ({width}x{height}): "
        f"partial_alpha={partial_alpha}, "
        f"magenta_opaque={magenta_count} ({magenta_pct:.3f}%)"
    )
    return not failed


def main() -> int:
    args = parse_args()
    all_ok = True

    for raw_path in args.paths:
        path = Path(raw_path)
        if not path.is_file():
            print(f"[FAIL] {path}: file not found", file=sys.stderr)
            all_ok = False
            continue
        if not check_image(path, allow_magenta=args.allow_magenta):
            all_ok = False

    return 0 if all_ok else 1


if __name__ == "__main__":
    raise SystemExit(main())

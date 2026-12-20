#!/usr/bin/env python3
"""Slice a horizontal sprite/icon strip or pack multiple raw PNGs into a uniform strip.

Reuses magenta chroma-keying, hard alpha thresholding, edge despilling, and output
path resolution from `scripts/generate_asset.py`.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

from PIL import Image

# Ensure sibling module `generate_asset.py` is importable when run from repo root.
_SCRIPTS_DIR = Path(__file__).resolve().parent
if str(_SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(_SCRIPTS_DIR))

from generate_asset import (  # noqa: E402
    apply_hard_alpha,
    despill_edges,
    key_out_magenta,
    resolve_output_path,
)


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Slice a raw horizontal sprite strip or pack individual PNGs with shared scale and palette."
    )
    src = parser.add_mutually_exclusive_group(required=True)
    src.add_argument(
        "--input",
        default=None,
        help="Path to raw horizontal sprite/icon strip PNG.",
    )
    src.add_argument(
        "--pack-files",
        nargs="+",
        default=None,
        help="Pack multiple individual raw PNGs into one uniform horizontal strip.",
    )
    parser.add_argument(
        "--frames",
        type=int,
        default=None,
        help="Expected frame count (inferred from --pack-files length when packing).",
    )
    parser.add_argument(
        "--output",
        default=None,
        help="Output strip filename (bare filename saves into assets/sprites/<output>).",
    )
    parser.add_argument(
        "--split-dir",
        default=None,
        help="Save each sliced item as an individual autocropped PNG inside this directory.",
    )
    parser.add_argument(
        "--split-names",
        default=None,
        help="Comma-separated output names (without .png) used with --split-dir.",
    )
    size_grp = parser.add_mutually_exclusive_group()
    size_grp.add_argument(
        "--frame-height",
        type=int,
        default=None,
        help="Target native pixel height for the tallest frame (shared scale across all frames).",
    )
    size_grp.add_argument(
        "--frame-width",
        type=int,
        default=None,
        help="Target native pixel width for the widest frame (shared scale across all frames).",
    )
    parser.add_argument(
        "--tolerance",
        type=int,
        default=70,
        help="Color distance tolerance for keying out #FF00FF magenta (default: 70).",
    )
    parser.add_argument(
        "--colors",
        type=int,
        default=48,
        help="Quantize all frames to one shared palette of N colors (0 disables; default: 48).",
    )
    parser.add_argument(
        "--pad",
        type=int,
        default=2,
        help="Transparent padding around each packed frame cell in pixels (default: 2).",
    )
    parser.add_argument(
        "--force-grid",
        action="store_true",
        help="Split horizontal opaque bounding width evenly into N slices even if gaps exist.",
    )
    parser.add_argument(
        "--no-key",
        action="store_true",
        help="Skip magenta keying and despill passes (use when input is already transparent).",
    )
    return parser.parse_args()


def preprocess_image(image: Image.Image, tolerance: int, no_key: bool) -> Image.Image:
    rgba = image.convert("RGBA")
    if no_key:
        return rgba
    rgba = key_out_magenta(rgba, tolerance=tolerance)
    rgba = apply_hard_alpha(rgba)
    rgba = despill_edges(rgba, radius=2)
    return rgba


def find_horizontal_spans(image: Image.Image) -> list[tuple[int, int]]:
    """Find contiguous [start, end) column spans containing any non-transparent pixel."""
    alpha = image.getchannel("A")
    width, height = alpha.size
    px = alpha.load()

    spans: list[tuple[int, int]] = []
    in_span = False
    start = 0

    for x in range(width):
        has_opaque = False
        for y in range(height):
            if px[x, y] > 0:
                has_opaque = True
                break
        if has_opaque and not in_span:
            start = x
            in_span = True
        elif not has_opaque and in_span:
            spans.append((start, x))
            in_span = False

    if in_span:
        spans.append((start, width))

    if not spans:
        return []

    # Ignore tiny specks whose width < 3% of the mean span width, or < 4 px when width > 300 px.
    mean_width = sum(end - start for start, end in spans) / len(spans)
    min_width = mean_width * 0.03
    if width > 300:
        min_width = max(min_width, 4.0)

    filtered = [(s, e) for s, e in spans if (e - s) >= min_width]
    return filtered


def crop_tight(image: Image.Image) -> Image.Image:
    bbox = image.getbbox()
    if bbox is None:
        return Image.new("RGBA", (1, 1), (0, 0, 0, 0))
    return image.crop(bbox)


def slice_strip(image: Image.Image, n_frames: int, force_grid: bool) -> list[Image.Image]:
    bbox = image.getbbox()
    if bbox is None:
        raise ValueError("Input image is completely transparent after keying.")

    spans = [] if force_grid else find_horizontal_spans(image)

    if force_grid or len(spans) < n_frames:
        left, _, right, _ = bbox
        total_w = right - left
        spans = []
        for i in range(n_frames):
            x0 = left + (i * total_w) // n_frames
            x1 = left + ((i + 1) * total_w) // n_frames
            if x1 <= x0:
                x1 = min(image.width, x0 + 1)
            spans.append((x0, x1))
    elif len(spans) > n_frames:
        while len(spans) > n_frames:
            best_idx = 0
            best_gap = spans[1][0] - spans[0][1]
            for i in range(1, len(spans) - 1):
                gap = spans[i + 1][0] - spans[i][1]
                if gap < best_gap:
                    best_gap = gap
                    best_idx = i
            spans[best_idx] = (spans[best_idx][0], spans[best_idx + 1][1])
            del spans[best_idx + 1]

    height = image.height
    return [crop_tight(image.crop((x0, 0, x1, height))) for x0, x1 in spans]


def scale_slices(
    slices: list[Image.Image],
    frame_height: int | None,
    frame_width: int | None,
) -> list[Image.Image]:
    if frame_height is not None:
        max_h = max(s.height for s in slices)
        scale = frame_height / max_h
    elif frame_width is not None:
        max_w = max(s.width for s in slices)
        scale = frame_width / max_w
    else:
        scale = 1.0

    result: list[Image.Image] = []
    for s in slices:
        if scale != 1.0:
            new_w = max(1, round(s.width * scale))
            new_h = max(1, round(s.height * scale))
            resized = (
                s.convert("RGBa")
                .resize((new_w, new_h), Image.Resampling.BOX)
                .convert("RGBA")
            )
        else:
            resized = s.convert("RGBA")
        result.append(apply_hard_alpha(resized))
    return result


def quantize_shared_palette(slices: list[Image.Image], colors: int) -> list[Image.Image]:
    """Compute ONE shared palette across all slices and apply it without dithering."""
    if colors <= 0:
        return slices

    opaque_rgb: list[tuple[int, int, int]] = []
    for s in slices:
        px = s.load()
        w, h = s.size
        for y in range(h):
            for x in range(w):
                r, g, b, a = px[x, y]
                if a > 0:
                    opaque_rgb.append((r, g, b))

    if not opaque_rgb:
        return slices

    sample = Image.new("RGB", (len(opaque_rgb), 1))
    sample.putdata(opaque_rgb)
    shared_palette = sample.quantize(
        colors=colors,
        method=Image.Quantize.MEDIANCUT,
        dither=Image.Dither.NONE,
    )

    quantized_slices: list[Image.Image] = []
    for s in slices:
        alpha = s.getchannel("A")
        q_rgb = (
            s.convert("RGB")
            .quantize(palette=shared_palette, dither=Image.Dither.NONE)
            .convert("RGB")
        )
        out = q_rgb.convert("RGBA")
        out.putalpha(alpha)
        quantized_slices.append(out)

    return quantized_slices


def main() -> int:
    args = parse_args()

    if args.frame_height is not None and args.frame_height <= 0:
        print("Error: --frame-height must be > 0.", file=sys.stderr)
        return 1
    if args.frame_width is not None and args.frame_width <= 0:
        print("Error: --frame-width must be > 0.", file=sys.stderr)
        return 1
    if args.colors < 0:
        print("Error: --colors must be >= 0.", file=sys.stderr)
        return 1
    if args.pad < 0:
        print("Error: --pad must be >= 0.", file=sys.stderr)
        return 1

    if args.split_dir:
        if not args.split_names:
            print("Error: --split-names is required when using --split-dir.", file=sys.stderr)
            return 1
    elif not args.output:
        print("Error: --output is required unless --split-dir is specified.", file=sys.stderr)
        return 1

    if args.pack_files:
        n_frames = args.frames if args.frames is not None else len(args.pack_files)
        if n_frames != len(args.pack_files):
            print(
                f"Error: --frames ({n_frames}) does not match number of --pack-files ({len(args.pack_files)}).",
                file=sys.stderr,
            )
            return 1
        slices: list[Image.Image] = []
        for path_str in args.pack_files:
            path = Path(path_str)
            if not path.is_file():
                print(f"Error: file not found: {path}", file=sys.stderr)
                return 1
            with Image.open(path) as img:
                processed = preprocess_image(img, args.tolerance, args.no_key)
            slices.append(crop_tight(processed))
    else:
        if args.frames is None or args.frames <= 0:
            print("Error: --frames (> 0) is required when using --input.", file=sys.stderr)
            return 1
        in_path = Path(args.input)
        if not in_path.is_file():
            print(f"Error: input file not found: {in_path}", file=sys.stderr)
            return 1
        with Image.open(in_path) as img:
            processed = preprocess_image(img, args.tolerance, args.no_key)
        try:
            slices = slice_strip(processed, args.frames, args.force_grid)
        except ValueError as exc:
            print(f"Error: {exc}", file=sys.stderr)
            return 1

    slices = scale_slices(slices, args.frame_height, args.frame_width)

    if args.colors > 0:
        slices = quantize_shared_palette(slices, args.colors)

    if not args.no_key:
        slices = [despill_edges(s, radius=2) for s in slices]

    if args.split_dir:
        names = [n.strip() for n in args.split_names.split(",") if n.strip()]
        if len(names) != len(slices):
            print(
                f"Error: --split-names count ({len(names)}) does not match sliced frame count ({len(slices)}).",
                file=sys.stderr,
            )
            return 1
        split_dir = Path(args.split_dir)
        split_dir.mkdir(parents=True, exist_ok=True)
        saved: list[dict] = []
        for name, s in zip(names, slices):
            cropped = crop_tight(s)
            filename = name if name.lower().endswith(".png") else f"{name}.png"
            dest = split_dir / filename
            cropped.save(dest, format="PNG")
            saved.append(
                {
                    "name": Path(filename).stem,
                    "path": str(dest),
                    "width": cropped.width,
                    "height": cropped.height,
                }
            )
        print(json.dumps({"splitDir": str(split_dir), "count": len(saved), "files": saved}))
        return 0

    cell_w = max(s.width for s in slices) + 2 * args.pad
    cell_h = max(s.height for s in slices) + 2 * args.pad
    sheet = Image.new("RGBA", (cell_w * len(slices), cell_h), (0, 0, 0, 0))

    for i, s in enumerate(slices):
        x = i * cell_w + (cell_w - s.width) // 2
        y = cell_h - s.height - args.pad
        sheet.paste(s, (x, y), s)

    out_path = resolve_output_path(args.output)
    sheet.save(out_path, format="PNG")
    print(
        json.dumps(
            {
                "output": str(out_path),
                "frames": len(slices),
                "frameWidth": cell_w,
                "frameHeight": cell_h,
                "width": sheet.width,
                "height": sheet.height,
            }
        )
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

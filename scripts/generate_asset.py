#!/usr/bin/env python3
"""Generate game sprite assets using Google's Gemini image model (Nano Banana).

Reads GEMINI_API_KEY from `.env`, appends a solid #FF00FF magenta background
instruction to the prompt by default, keys out magenta with a tolerance,
autocrops transparent margins, and saves the result as PNG in `assets/sprites/`.
"""

from __future__ import annotations

import argparse
import os
import sys
from io import BytesIO
from pathlib import Path

from dotenv import load_dotenv
from PIL import Image, ImageFilter

DEFAULT_MODEL = "gemini-3.1-flash-image"
DEFAULT_OUTPUT_DIR = Path("assets/sprites")
DEFAULT_RAW_DIR = Path("assets/raw")
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"
MAGENTA_RGB = (255, 0, 255)
MAGENTA_SUFFIX = (
    " Isolated on a completely flat, solid, uniform pure magenta (#FF00FF) background."
    " No shadows, no gradients, no floor, no background elements, crisp clean edges."
)


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Generate a sprite PNG with Gemini / Nano Banana and transparent background."
    )
    parser.add_argument(
        "--prompt",
        default=None,
        help="Image generation prompt (required unless --from-raw is used).",
    )
    parser.add_argument(
        "--output",
        required=True,
        help="Output filename (saved inside assets/sprites/ unless a path is given).",
    )
    parser.add_argument(
        "--model",
        default=DEFAULT_MODEL,
        help=f"Gemini image model name (default: {DEFAULT_MODEL}).",
    )
    parser.add_argument(
        "--tolerance",
        type=int,
        default=60,
        help="Color distance tolerance for keying out #FF00FF magenta (default: 60).",
    )
    parser.add_argument(
        "--no-magenta",
        action="store_true",
        help="Do not append the #FF00FF background instruction and skip magenta keying.",
    )
    parser.add_argument(
        "--no-autocrop",
        action="store_true",
        help="Skip cropping empty transparent margins.",
    )
    parser.add_argument(
        "--aspect-ratio",
        default=None,
        help="Optional aspect ratio passed to ImageConfig (e.g. 16:9, 1:1).",
    )
    parser.add_argument(
        "--reference",
        action="append",
        default=None,
        help="Path to a reference image to include in the prompt (repeatable).",
    )
    parser.add_argument(
        "--save-raw",
        action="store_true",
        help="Save untouched raw output to assets/raw/<output_stem>_raw.png.",
    )
    parser.add_argument(
        "--from-raw",
        default=None,
        help="Skip API call and run post-processing on an existing raw image file.",
    )
    parser.add_argument(
        "--soft-alpha",
        action="store_true",
        help="Use feathered alpha when keying instead of hard binary alpha.",
    )
    parser.add_argument(
        "--no-despill",
        action="store_true",
        help="Skip 2-px edge-band magenta despill when keying.",
    )
    parser.add_argument(
        "--pixel-width",
        type=int,
        default=None,
        help="Downscale image to this pixel width using BOX resampling.",
    )
    parser.add_argument(
        "--colors",
        type=int,
        default=0,
        help="Quantize palette to N colors using MEDIANCUT (0 disables; default: 0).",
    )
    parser.add_argument(
        "--env-file",
        default=".env",
        help="Path to the .env file containing GEMINI_API_KEY (default: .env).",
    )
    return parser.parse_args()


def resolve_output_path(output: str) -> Path:
    path = Path(output)
    if path.suffix.lower() != ".png":
        path = path.with_suffix(".png")
    if path.parent == Path("."):
        path = DEFAULT_OUTPUT_DIR / path
    path.parent.mkdir(parents=True, exist_ok=True)
    return path


def key_out_magenta(image: Image.Image, tolerance: int) -> Image.Image:
    """Replace pixels close to #FF00FF with smooth alpha feathering."""
    rgba = image.convert("RGBA")
    pixels = rgba.load()
    width, height = rgba.size
    mr, mg, mb = MAGENTA_RGB

    # Weiche Zone: ab 65 % der Toleranz wird Alpha sanft ausgeblendet
    inner_tol = tolerance * 0.65
    inner_sq = inner_tol * inner_tol
    outer_sq = tolerance * tolerance
    tol_range = outer_sq - inner_sq

    for y in range(height):
        for x in range(width):
            r, g, b, a = pixels[x, y]
            dr = r - mr
            dg = g - mg
            db = b - mb
            dist_sq = dr * dr + dg * dg + db * db

            if dist_sq <= inner_sq:
                pixels[x, y] = (r, g, b, 0)
            elif dist_sq <= outer_sq:
                # Sanfter Übergang von 0% zu 100% Deckkraft
                alpha_factor = (dist_sq - inner_sq) / tol_range
                new_a = int(a * alpha_factor)
                pixels[x, y] = (r, g, b, new_a)

    return rgba


def apply_hard_alpha(image: Image.Image) -> Image.Image:
    """Threshold alpha to binary 0 or 255 to avoid semi-transparent magenta rims."""
    rgba = image.convert("RGBA")
    alpha = rgba.getchannel("A").point(lambda a: 255 if a >= 128 else 0)
    rgba.putalpha(alpha)
    return rgba


def despill_edges(image: Image.Image, radius: int = 2) -> Image.Image:
    """Remove magenta spill on opaque pixels within Chebyshev distance `radius` of a==0."""
    rgba = image.convert("RGBA")
    alpha = rgba.getchannel("A")
    min_alpha = alpha.filter(ImageFilter.MinFilter(size=radius * 2 + 1))

    pixels = rgba.load()
    min_alpha_px = min_alpha.load()
    width, height = rgba.size

    for y in range(height):
        for x in range(width):
            if min_alpha_px[x, y] != 0:
                continue
            r, g, b, a = pixels[x, y]
            if a != 255:
                continue
            m = min(r, b)
            if m > g:
                excess = m - g
                pixels[x, y] = (max(0, r - excess), g, max(0, b - excess), a)

    return rgba


def downscale_pixel_grid(
    image: Image.Image,
    pixel_width: int,
    *,
    premultiplied: bool,
    hard_alpha: bool,
) -> Image.Image:
    """Downscale image to target pixel width using BOX resampling."""
    width, height = image.size
    if width <= 0 or height <= 0:
        return image
    target_height = max(1, round(height * pixel_width / width))
    if premultiplied:
        resized = (
            image.convert("RGBa")
            .resize((pixel_width, target_height), Image.Resampling.BOX)
            .convert("RGBA")
        )
        if hard_alpha:
            resized = apply_hard_alpha(resized)
        return resized
    return image.convert("RGBA").resize(
        (pixel_width, target_height), Image.Resampling.BOX
    )


def quantize_palette(image: Image.Image, colors: int) -> Image.Image:
    """Quantize RGB colors via MEDIANCUT computed from opaque pixels, preserving alpha."""
    rgba = image.convert("RGBA")
    alpha = rgba.getchannel("A")
    rgb = rgba.convert("RGB")
    pixels = rgba.load()
    width, height = rgba.size
    opaque_rgb = [
        (r, g, b)
        for y in range(height)
        for x in range(width)
        for r, g, b, a in (pixels[x, y],)
        if a > 0
    ]
    if not opaque_rgb:
        return rgba
    if len(opaque_rgb) == width * height:
        quantized_rgb = rgb.quantize(
            colors=colors,
            method=Image.Quantize.MEDIANCUT,
            dither=Image.Dither.NONE,
        ).convert("RGB")
    else:
        sample = Image.new("RGB", (len(opaque_rgb), 1))
        sample.putdata(opaque_rgb)
        palette_img = sample.quantize(colors=colors, method=Image.Quantize.MEDIANCUT)
        quantized_rgb = rgb.quantize(
            palette=palette_img,
            dither=Image.Dither.NONE,
        ).convert("RGB")
    result = quantized_rgb.convert("RGBA")
    result.putalpha(alpha)
    return result


def save_raw_image(image_bytes: bytes, output_path: Path) -> Path:
    """Save untouched raw image bytes to assets/raw/<output_stem>_raw.png."""
    DEFAULT_RAW_DIR.mkdir(parents=True, exist_ok=True)
    raw_path = DEFAULT_RAW_DIR / f"{output_path.stem}_raw.png"
    if image_bytes.startswith(PNG_SIGNATURE):
        raw_path.write_bytes(image_bytes)
    else:
        Image.open(BytesIO(image_bytes)).save(raw_path, format="PNG")
    return raw_path


def autocrop(image: Image.Image) -> Image.Image:
    """Crop transparent borders around non-transparent content."""
    bbox = image.getbbox()
    if bbox is None:
        return image
    return image.crop(bbox)


def generate_image_bytes(
    client,
    model: str,
    prompt: str,
    *,
    types_module,
    aspect_ratio: str | None = None,
    reference_paths: list[str] | None = None,
) -> bytes:
    """Call the Gemini image model and return the raw image bytes."""
    config_kwargs: dict = {"response_modalities": ["IMAGE"]}
    if aspect_ratio:
        if hasattr(types_module, "ImageConfig"):
            config_kwargs["image_config"] = types_module.ImageConfig(
                aspect_ratio=aspect_ratio
            )
        else:
            print(
                "Warnung: installierte google-genai-Version unterstützt types.ImageConfig nicht; "
                f"fahre ohne --aspect-ratio={aspect_ratio} fort.",
                file=sys.stderr,
            )

    ref_images = [Image.open(p) for p in (reference_paths or [])]
    try:
        contents = [*ref_images, prompt] if ref_images else prompt
        response = client.models.generate_content(
            model=model,
            contents=contents,
            config=types_module.GenerateContentConfig(**config_kwargs),
        )
    finally:
        for img in ref_images:
            img.close()

    candidates = getattr(response, "candidates", None) or []
    for candidate in candidates:
        content = getattr(candidate, "content", None)
        parts = getattr(content, "parts", None) or []
        for part in parts:
            inline_data = getattr(part, "inline_data", None)
            if inline_data and inline_data.data:
                return inline_data.data

    raise RuntimeError("Die API-Antwort enthielt keine Bilddaten.")


def post_process(image: Image.Image, args: argparse.Namespace) -> Image.Image:
    """Run the post-processing pipeline on a raw PIL image."""
    if not args.no_magenta:
        image = key_out_magenta(image, tolerance=args.tolerance)
        if not args.soft_alpha:
            image = apply_hard_alpha(image)
        if not args.no_despill:
            image = despill_edges(image, radius=2)
        if args.pixel_width is not None:
            image = downscale_pixel_grid(
                image,
                args.pixel_width,
                premultiplied=True,
                hard_alpha=not args.soft_alpha,
            )
        if args.colors > 0:
            image = quantize_palette(image, args.colors)
        if not args.no_despill and (args.pixel_width is not None or args.colors > 0):
            image = despill_edges(image, radius=2)
    else:
        if args.pixel_width is not None:
            image = downscale_pixel_grid(
                image,
                args.pixel_width,
                premultiplied=False,
                hard_alpha=False,
            )
        if args.colors > 0:
            image = quantize_palette(image, args.colors)

    if not args.no_autocrop:
        image = autocrop(image)

    return image


def main() -> int:
    args = parse_args()

    if not args.from_raw and not args.prompt:
        print(
            "Fehler: --prompt ist erforderlich, wenn --from-raw nicht angegeben ist.",
            file=sys.stderr,
        )
        return 1

    if args.pixel_width is not None and args.pixel_width <= 0:
        print("Fehler: --pixel-width muss > 0 sein.", file=sys.stderr)
        return 1

    if args.colors < 0:
        print("Fehler: --colors muss >= 0 sein.", file=sys.stderr)
        return 1

    output_path = resolve_output_path(args.output)

    if args.from_raw:
        raw_path = Path(args.from_raw)
        if not raw_path.is_file():
            print(f"Fehler: Raw-Datei nicht gefunden: {raw_path}", file=sys.stderr)
            return 1
        print(f"Verarbeite vorhandenes Raw-Bild '{raw_path}' ...")
        with Image.open(raw_path) as raw_img:
            image = raw_img.convert("RGBA")
    else:
        load_dotenv(dotenv_path=args.env_file)
        api_key = os.getenv("GEMINI_API_KEY")
        if not api_key:
            print(
                f"Fehler: GEMINI_API_KEY wurde weder in '{args.env_file}' noch in der Umgebung gefunden.",
                file=sys.stderr,
            )
            return 1

        from google import genai
        from google.genai import types

        prompt = args.prompt.strip()
        if not args.no_magenta:
            prompt = f"{prompt}{MAGENTA_SUFFIX}"

        client = genai.Client(api_key=api_key)

        print(f"Generiere Bild mit Modell '{args.model}' ...")
        try:
            image_bytes = generate_image_bytes(
                client,
                args.model,
                prompt,
                types_module=types,
                aspect_ratio=args.aspect_ratio,
                reference_paths=args.reference,
            )
        except Exception as exc:
            print(f"Fehler bei der Bildgenerierung: {exc}", file=sys.stderr)
            return 1

        if args.save_raw:
            raw_path = save_raw_image(image_bytes, output_path)
            print(f"Raw gespeichert: {raw_path}")

        image = Image.open(BytesIO(image_bytes))

    image = post_process(image, args)
    image.save(output_path, format="PNG")
    print(f"Gespeichert: {output_path} ({image.width}x{image.height} px)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

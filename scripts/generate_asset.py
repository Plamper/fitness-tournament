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
from google import genai
from google.genai import types
from PIL import Image

DEFAULT_MODEL = "gemini-3.1-flash-image"
DEFAULT_OUTPUT_DIR = Path("assets/sprites")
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
        required=True,
        help="Image generation prompt.",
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
        help="Do not append the #FF00FF background instruction to the prompt.",
    )
    parser.add_argument(
        "--no-autocrop",
        action="store_true",
        help="Skip cropping empty transparent margins.",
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


def autocrop(image: Image.Image) -> Image.Image:
    """Crop transparent borders around non-transparent content."""
    bbox = image.getbbox()
    if bbox is None:
        return image
    return image.crop(bbox)


def generate_image_bytes(client: genai.Client, model: str, prompt: str) -> bytes:
    """Call the Gemini image model and return the raw image bytes."""
    response = client.models.generate_content(
        model=model,
        contents=prompt,
        config=types.GenerateContentConfig(
            response_modalities=["IMAGE"],
        ),
    )

    candidates = getattr(response, "candidates", None) or []
    for candidate in candidates:
        content = getattr(candidate, "content", None)
        parts = getattr(content, "parts", None) or []
        for part in parts:
            inline_data = getattr(part, "inline_data", None)
            if inline_data and inline_data.data:
                return inline_data.data

    raise RuntimeError("Die API-Antwort enthielt keine Bilddaten.")


def main() -> int:
    args = parse_args()

    load_dotenv(dotenv_path=args.env_file)
    api_key = os.getenv("GEMINI_API_KEY")
    if not api_key:
        print(
            f"Fehler: GEMINI_API_KEY wurde weder in '{args.env_file}' noch in der Umgebung gefunden.",
            file=sys.stderr,
        )
        return 1

    prompt = args.prompt.strip()
    if not args.no_magenta:
        prompt = f"{prompt}{MAGENTA_SUFFIX}"

    output_path = resolve_output_path(args.output)
    client = genai.Client(api_key=api_key)

    print(f"Generiere Bild mit Modell '{args.model}' ...")
    try:
        image_bytes = generate_image_bytes(client, args.model, prompt)
    except Exception as exc:
        print(f"Fehler bei der Bildgenerierung: {exc}", file=sys.stderr)
        return 1

    image = Image.open(BytesIO(image_bytes))
    image = key_out_magenta(image, tolerance=args.tolerance)

    if not args.no_autocrop:
        image = autocrop(image)

    image.save(output_path, format="PNG")
    print(f"Gespeichert: {output_path} ({image.width}x{image.height} px)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

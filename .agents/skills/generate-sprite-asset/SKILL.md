---
name: generate-sprite-asset
description: Generate transparent PNG sprite assets via `scripts/generate_asset.py` using Google's Gemini image model (`gemini-3.1-flash-image`), automatic `#FF00FF` magenta chroma-keying with smooth alpha feathering, and autocropping into `assets/sprites/`. Use when generating game sprites, icons, or isolated art assets for this workspace.
---

# Generate Sprite Asset

Use `scripts/generate_asset.py` to generate isolated PNG sprites with transparent backgrounds from text prompts via the `google-genai` SDK.

## Prerequisites

- Run inside the Nix dev shell (`nix develop`), which provides `python3` with `google-genai`, `python-dotenv`, and `pillow` (configured in `flake.nix`).
- `GEMINI_API_KEY` must be set in `.env` (or in the environment, or passed via `--env-file`).

## Basic Usage

```bash
nix develop --command python3 scripts/generate_asset.py \
  --prompt "pixel art dumbbell icon" \
  --output dumbbell.png
```

If `--output` is a bare filename (no directory), the script saves it to `assets/sprites/<output>` and ensures the `.png` extension and parent directory exist.

## Options

| Flag | Default | Description |
|------|---------|-------------|
| `--prompt` | *(required)* | Image generation prompt. |
| `--output` | *(required)* | Output filename (under `assets/sprites/` unless a path is given). |
| `--model` | `gemini-3.1-flash-image` | Gemini image model name. |
| `--tolerance` | `60` | RGB color distance tolerance for keying out `#FF00FF` magenta. Alpha feathers smoothly from 65% to 100% of this tolerance. |
| `--no-magenta` | `false` | Skip appending the `#FF00FF` flat magenta background instruction to the prompt. |
| `--no-autocrop` | `false` | Skip cropping transparent margins around the subject. |
| `--env-file` | `.env` | Path to the `.env` file containing `GEMINI_API_KEY`. |

## Prompting Tips

- Describe the subject clearly (style, angle, lighting) without specifying a background; by default the script appends an instruction for a flat, uniform `#FF00FF` magenta background with no shadows, gradients, or floor.
- Avoid using bright magenta/hot pink in the subject itself, since it will be keyed out.
- If slight magenta fringes remain on edges, increase `--tolerance` (e.g. `80`–`100`). If subject edges get eaten away, lower `--tolerance` (e.g. `35`–`45`).

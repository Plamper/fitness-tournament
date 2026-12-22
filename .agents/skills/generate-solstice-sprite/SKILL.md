---
name: generate-solstice-sprite
description: Generate native 32x32 transparent PNG pixel art sprites for small items, loot, weapons, shields, icons, and badges using the ComfyUI MCP server (`comfy-mcp`) and the `comfyui-pixel-art-nodes` Solstice Prism model. Use for crisp 32x32 game items instead of Gemini chroma-keyed generation.
---

# Generate Solstice 32×32 Sprite

Use the **ComfyUI MCP server** (`comfy-mcp`) with the **`comfyui-pixel-art-nodes`** Solstice Prism pipeline to generate native 32×32 RGBA pixel art sprites with real transparency (no magenta chroma-keying needed).

Use this skill for **small objects** (`32×32` items, weapons, shields, loot, UI icons, badges). For larger scenes, backgrounds, bosses, or animated character sheets, use `generate-sprite-asset` (`scripts/generate_asset.py`).

## Prerequisites

1. Verify ComfyUI is running locally via `comfy-mcp` `server_info` (`http://127.0.0.1:8188`).
2. Confirm `comfyui-pixel-art-nodes` is installed (`PixelArtModelPicker`, `PixelArtTextEncoderLoader`, `PixelArtClipEncode`, `PixelArtSampler`).

## Required Node Configuration

Always use these exact settings:

| Node | Input | Value | Why |
|------|-------|-------|-----|
| `PixelArtModelPicker` | `family` | `"Solstice"` | Purpose-built pixel art diffusion model |
| `PixelArtModelPicker` | `release` | `"d62-1211"` | Current recommended release |
| `PixelArtModelPicker` | `weight` | `"safetensors"` | Native PyTorch weights |
| `PixelArtModelPicker` | `student` | `"student-20-step"` | Turbo 20-step distilled model |
| `PixelArtTextEncoderLoader` | `encoder` | `"Solstice Prism 140M"` | **Never** use `"Solstice (HF cache)"` |
| `PixelArtTextEncoderLoader` | `weight_dtype` | `"default"` | Safe default for ROCm/CPU |
| `PixelArtTextEncoderLoader` | `allow_download` | `true` | Downloads encoder if missing |
| `PixelArtSampler` | `cuda_graph` | `false` | Required for AMD ROCm |
| `PixelArtSampler` | `scheduler` | `"pixel_art_uniform"` | Trained uniform 1→0 schedule |
| `PixelArtSampler` | `steps` | `0` | Uses checkpoint default (`20`) |
| `PixelArtSampler` | `guidance` | `1.0` | Appropriate for Turbo student model |
| `PixelArtSampler` | `shift` | `1.0` | Trained shift value |
| `PixelArtSampler` | `core_loops` | `0` | Uses checkpoint default |
| `PixelArtSampler` | `preview_every` | `0` | Avoids unnecessary preview overhead |

## Prompt Rules

- **Lowercase, comma-separated** noun phrases.
- **Do NOT** include `"pixel art"`, `"sprite"`, `"32x32"`, or background words.
- Specify view/orientation clearly:
  - Icons, badges, shields, armor: `front view`
  - Swords, axes, halberds, staffs: `diagonal`
- Example prompts:
  - `"blue steel heater shield with silver rim and rivets, front view"`
  - `"golden rectangular tower shield with embossed sun emblem, front view"`
  - `"steel knight broadsword with bronze crossguard and pommel, diagonal"`
  - `"frost halberd polearm, long wooden handle, curved pale blue ice axe blade and spike tip, diagonal"`
  - `"golden five pointed star badge with red ribbons hanging below, front view"`

## Workflow Template (API Format)

To generate multiple items efficiently, **share nodes `"1"` and `"2"`** across all items in one workflow JSON so Solstice loads only once. Set `batch_size: 4` (or `8` for tricky silhouettes like halberds/badges) to review candidates on a contact sheet and pick the cleanest seed.

```json
{
  "1": {
    "class_type": "PixelArtModelPicker",
    "_meta": { "title": "Solstice d62-1211 Turbo 20-step" },
    "inputs": {
      "family": "Solstice",
      "release": "d62-1211",
      "weight": "safetensors",
      "student": "student-20-step"
    }
  },
  "2": {
    "class_type": "PixelArtTextEncoderLoader",
    "_meta": { "title": "Solstice Prism 140M" },
    "inputs": {
      "encoder": "Solstice Prism 140M",
      "weight_dtype": "default",
      "allow_download": true
    }
  },
  "10": {
    "class_type": "PixelArtClipEncode",
    "_meta": { "title": "Encode item" },
    "inputs": {
      "model": ["1", 0],
      "clip": ["2", 0],
      "prompt": "iron heater shield with gold rivets, front view"
    }
  },
  "11": {
    "class_type": "PixelArtSampler",
    "_meta": { "title": "Sample 32x32" },
    "inputs": {
      "model": ["1", 0],
      "conditioning": ["10", 0],
      "seed": 101,
      "steps": 0,
      "guidance": 1.0,
      "preview_every": 0,
      "scheduler": "pixel_art_uniform",
      "shift": 1.0,
      "cuda_graph": false,
      "core_loops": 0,
      "batch_size": 4
    }
  },
  "12": {
    "class_type": "SaveImage",
    "_meta": { "title": "Save item" },
    "inputs": {
      "images": ["11", 0],
      "filename_prefix": "solstice_ft/item_name"
    }
  }
}
```

## Execution Loop

1. Write the workflow JSON to the conversation scratch directory.
2. Pre-flight with `validate_workflow(workflow_path=...)` — verify `valid: true`, `error_count: 0`.
3. Submit with `run_workflow(workflow_path=..., wait=false)`.
4. Poll with `job(action="wait", prompt_id=..., timeout_seconds=300)` (a batch of 52 32×32 sprites typically finishes in ~20s).
5. Download outputs with `fetch_outputs(prompt_id=..., out_dir=...)`.
6. Build an enlarged contact sheet (`Image.NEAREST`, 3×–4×) comparing candidates side-by-side against any existing sprite, and visually inspect before choosing.
7. Re-roll any item with weak silhouette or stray pixels using a more specific prompt and `batch_size: 8`.

## Post-Processing & Validation

1. **Autocrop tightly** to the alpha bounding box (`im.getbbox()`), matching existing assets in `assets/sprites/`. Solstice natively outputs clean binary `0`/`255` alpha (still verify with `a < 128 -> 0, else 255` if needed).
2. **Check weapon orientation**: All arena weapons should point **bottom-left → top-right** (handle/hilt at bottom-left, blade/head at top-right). If a chosen candidate points the opposite way, flip it with `im.transpose(Image.FLIP_LEFT_RIGHT)` before saving and adjusting `hiltOrigin`.
3. **Run edge verification**:
   ```bash
   python3 scripts/check_sprite_edges.py assets/sprites/<files>.png
   ```
   Solstice occasionally emits tiny pinkish/magenta decorative spark pixels on glowing cyan or magic items (e.g. lightning blades). Recolor any flagged magenta-ish opaque pixels to match the item's palette (e.g. cyan) and re-run the check until every file reports `[OK]` (`partial_alpha=0, magenta_opaque=0`).
4. **Rebuild the arena bundle** so updated PNGs are copied to `public/assets/arena/`:
   ```bash
   cd arena && npm run build
   ```

## Arena (Phaser) Integration Gotchas

- **Do not use nearest-neighbor-crushed `_mini.png` sprites in the Phaser scene.** Downscaling a 26–30 px Solstice sprite to 13–15 px with `Image.NEAREST` drops outline pixels and looks jagged. Instead, reference the **full autocropped sprite** in `arena/src/config.js` and scale it down gently (`scale: 0.48–0.72` relative to hero `px`). `ArenaStage.js` already applies `makeCrisp` (`FilterMode.NEAREST`).
- **Keep `baseAngle: 0` on diagonal weapons.** Rotating a crisp small pixel sprite by 8°–12° at idle stair-steps its 1 px outlines. Because Solstice diagonal weapons already sit at ~45°, `baseAngle: 0` keeps them sharp like in the HTML UI.
- **Check `hiltOrigin` and shield depth.** In `arena/src/PlayerEntity.js`, hero shields use `depthBase + 0.03` so they render cleanly in front of the hero body (still behind the weapon at `depthBase + 0.05`).
- After overwriting PNGs with the same filenames, hard-refresh the browser (`Ctrl+Shift+R`) to bypass cached textures/JS.

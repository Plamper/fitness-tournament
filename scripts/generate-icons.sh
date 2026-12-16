#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ICONS_DIR="$ROOT_DIR/public/assets/icons"

if ! command -v magick >/dev/null 2>&1; then
  echo "error: ImageMagick 'magick' is required to regenerate PNG/ICO icons" >&2
  exit 1
fi

# Standard icons (transparent outer corners outside rounded tile)
magick -background none -density 384 "$ICONS_DIR/icon.svg" -resize 192x192 "$ICONS_DIR/icon-192.png"
magick -background none -density 384 "$ICONS_DIR/icon.svg" -resize 512x512 "$ICONS_DIR/icon-512.png"

# Maskable icons (opaque full-bleed background, artwork inside 80% safe zone)
magick -background "#0d0c0c" -density 384 "$ICONS_DIR/icon-maskable.svg" -resize 192x192 -alpha remove -alpha off "$ICONS_DIR/icon-maskable-192.png"
magick -background "#0d0c0c" -density 384 "$ICONS_DIR/icon-maskable.svg" -resize 512x512 -alpha remove -alpha off "$ICONS_DIR/icon-maskable-512.png"

# Apple Touch Icon (180x180 opaque dark background so iOS applies its own squircle mask cleanly)
magick -background "#0d0c0c" -density 384 "$ICONS_DIR/icon-maskable.svg" -resize 180x180 -alpha remove -alpha off "$ICONS_DIR/apple-touch-icon.png"
cp "$ICONS_DIR/apple-touch-icon.png" "$ROOT_DIR/public/apple-touch-icon.png"

# Multi-size favicon.ico
magick -background none -density 384 "$ICONS_DIR/icon.svg" -define icon:auto-resize=32,16 "$ROOT_DIR/public/favicon.ico"

echo "Generated PWA icons in $ICONS_DIR and $ROOT_DIR/public/"

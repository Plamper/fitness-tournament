import Phaser from 'phaser';

/**
 * Sets NEAREST filtering on all listed texture keys that exist in the scene.
 * Keeps pixel-art sprites and VFX crisp when scaled up.
 */
export function makeCrisp(scene, ...keys) {
  for (const key of keys) {
    if (scene.textures.exists(key)) {
      scene.textures.get(key).setFilter(Phaser.Textures.FilterMode.NEAREST);
    }
  }
}

function createCanvas(scene, key, width, height, drawFn) {
  if (scene.textures.exists(key)) {
    return;
  }
  const tex = scene.textures.createCanvas(key, width, height);
  const ctx = tex.getContext();
  ctx.clearRect(0, 0, width, height);
  ctx.imageSmoothingEnabled = false;
  drawFn(ctx, width, height);
  tex.refresh();
}

function drawGrid(ctx, rows, palette) {
  for (let y = 0; y < rows.length; y++) {
    const row = rows[y];
    for (let x = 0; x < row.length; x++) {
      const ch = row[x];
      const color = palette[ch];
      if (!color) continue;
      ctx.fillStyle = color;
      ctx.fillRect(x, y, 1, 1);
    }
  }
}

function drawPixelLine(ctx, x0, y0, x1, y1, color) {
  let ix0 = Math.round(x0);
  let iy0 = Math.round(y0);
  const ix1 = Math.round(x1);
  const iy1 = Math.round(y1);
  const dx = Math.abs(ix1 - ix0);
  const dy = Math.abs(iy1 - iy0);
  const sx = ix0 < ix1 ? 1 : -1;
  const sy = iy0 < iy1 ? 1 : -1;
  let err = dx - dy;

  ctx.fillStyle = color;
  for (;;) {
    ctx.fillRect(ix0, iy0, 1, 1);
    if (ix0 === ix1 && iy0 === iy1) break;
    const e2 = err * 2;
    if (e2 > -dy) {
      err -= dy;
      ix0 += sx;
    }
    if (e2 < dx) {
      err += dx;
      iy0 += sy;
    }
  }
}

function smoothstep(edge0, edge1, x) {
  const t = Math.max(0, Math.min(1, (x - edge0) / (edge1 - edge0)));
  return t * t * (3 - 2 * t);
}

/**
 * Generates all procedural pixel-art and HD gradient textures used by the arena.
 * Pixel textures receive NEAREST filtering; HD textures remain LINEAR.
 */
export function createProceduralTextures(scene) {
  const pixelKeys = [];
  const hdKeys = [];

  const addPixel = (key, w, h, drawFn) => {
    createCanvas(scene, key, w, h, drawFn);
    pixelKeys.push(key);
  };

  const addHd = (key, w, h, drawFn) => {
    createCanvas(scene, key, w, h, drawFn);
    hdKeys.push(key);
  };

  // --- Solid white utility pixels ---
  addPixel('px', 1, 1, (ctx) => {
    ctx.fillStyle = '#ffffff';
    ctx.fillRect(0, 0, 1, 1);
  });

  addPixel('px2', 2, 2, (ctx) => {
    ctx.fillStyle = '#ffffff';
    ctx.fillRect(0, 0, 2, 2);
  });

  // --- Basalt stone chunks (5x5 to 6x6) ---
  const stonePal = {
    O: '#1d1a18',
    M: '#524a42',
    H: '#8a7e6e',
  };

  addPixel('chunk_stone_0', 5, 5, (ctx) => {
    drawGrid(ctx, [
      '.OOO.',
      'OHHMO',
      'OHMMO',
      'OMMMO',
      '.OOO.',
    ], stonePal);
  });

  addPixel('chunk_stone_1', 6, 5, (ctx) => {
    drawGrid(ctx, [
      '.OOOO.',
      'OHHMMO',
      'OHMMMO',
      'OMMMO.',
      '.OOO..',
    ], stonePal);
  });

  addPixel('chunk_stone_2', 6, 6, (ctx) => {
    drawGrid(ctx, [
      '..OOO.',
      '.OHHMO',
      'OHMMMO',
      'OHMMMO',
      'OMMMO.',
      '.OOO..',
    ], stonePal);
  });

  // --- Iron plate shards (5x5 to 6x6) ---
  const ironPal = {
    O: '#181a1e',
    B: '#5b6470',
    H: '#9aa8b8',
    R: '#dce6f2',
  };

  addPixel('chunk_iron_0', 6, 5, (ctx) => {
    drawGrid(ctx, [
      'OOOOO.',
      'OHHBBO',
      'OHRBBO',
      'OBBBBO',
      '.OOOO.',
    ], ironPal);
  });

  addPixel('chunk_iron_1', 5, 6, (ctx) => {
    drawGrid(ctx, [
      '.OOO.',
      'OHHBO',
      'OHBBO',
      'OBRBO',
      'OBBO.',
      '.OO..',
    ], ironPal);
  });

  // --- Crisp stepped pixel crescent slash arc (48x48) ---
  addPixel('slash_arc', 48, 48, (ctx) => {
    const cx = 19;
    const cy = 24;
    const outerR = 20.5;
    const innerCx = 13.5;
    const innerCy = 24;
    const innerR = 19.0;

    for (let y = 0; y < 48; y++) {
      for (let x = 0; x < 48; x++) {
        const dxO = x + 0.5 - cx;
        const dyO = y + 0.5 - cy;
        const dO = Math.hypot(dxO, dyO);

        if (dO > outerR || dxO < -2) continue;

        const dxI = x + 0.5 - innerCx;
        const dyI = y + 0.5 - innerCy;
        const dI = Math.hypot(dxI, dyI);

        if (dI < innerR) continue;

        // Taper vertical extent cleanly to sharp crescent tips.
        const angle = Math.atan2(dyO, dxO);
        if (Math.abs(angle) > 1.38) continue;

        const edgeOuter = outerR - dO;
        const edgeInner = dI - innerR;
        const isCore = edgeOuter >= 1.25 && edgeInner >= 1.25;

        // Opaque stepped pixel edges (alpha always 1.0).
        ctx.fillStyle = isCore ? '#ffffff' : '#e6eef8';
        ctx.fillRect(x, y, 1, 1);
      }
    }
  });

  // --- Crisp diagonal molten slash band (64x18) ---
  addPixel('slash_cleave', 64, 18, (ctx) => {
    const halfW = 31.5;
    for (let x = 0; x < 64; x++) {
      const nx = (x - halfW) / halfW; // -1..1
      const profile = Math.max(0, 1 - nx * nx);
      const halfThick = Math.pow(profile, 0.65) * 6.2;
      if (halfThick < 0.45) continue;

      // Subtle diagonal tilt across the canvas.
      const centerY = 9 + nx * 2.2;
      const coreThick = Math.max(0, halfThick * 0.36);
      const midThick = Math.max(0, halfThick * 0.72);

      for (let y = 0; y < 18; y++) {
        const dist = Math.abs(y + 0.5 - centerY);
        if (dist > halfThick) continue;

        if (dist <= coreThick) {
          ctx.fillStyle = '#fffef0';
        } else if (dist <= midThick) {
          ctx.fillStyle = '#ff8c24';
        } else {
          ctx.fillStyle = '#c0201a';
        }
        ctx.fillRect(x, y, 1, 1);
      }
    }
  });

  // --- Stepped pixel ice crystal spike (11x28) ---
  addPixel('spike_ice', 11, 28, (ctx) => {
    const O = '#1e4d6b';
    const B = '#5ac8e8';
    const H = '#e8fbff';
    const D = '#3996b8';

    for (let y = 0; y < 28; y++) {
      // Stepped taper from flat 11-wide base to 1px tip.
      let halfW;
      if (y === 0) halfW = 0;
      else if (y <= 3) halfW = 1;
      else if (y <= 8) halfW = 2;
      else if (y <= 14) halfW = 3;
      else if (y <= 21) halfW = 4;
      else halfW = 5;

      const x0 = 5 - halfW;
      const x1 = 5 + halfW;

      for (let x = x0; x <= x1; x++) {
        const isBorder = x === x0 || x === x1 || y === 0 || y === 27;
        if (isBorder) {
          ctx.fillStyle = O;
        } else if (x === x0 + 1 || (halfW <= 1 && x === 5 && y <= 5)) {
          ctx.fillStyle = H;
        } else if (x >= x1 - 1 && halfW >= 2) {
          ctx.fillStyle = D;
        } else {
          ctx.fillStyle = B;
        }
        ctx.fillRect(x, y, 1, 1);
      }
    }
    // Crisp flat highlight glint along left facet ridge.
    ctx.fillStyle = H;
    ctx.fillRect(4, 9, 1, 6);
    ctx.fillRect(3, 15, 1, 8);
  });

  // --- Tiny crystal diamond pixel shard (3x5) ---
  addPixel('shard_ice', 3, 5, (ctx) => {
    drawGrid(ctx, [
      '.H.',
      'OHB',
      'HWB',
      'OBO',
      '.O.',
    ], {
      O: '#1e4d6b',
      B: '#5ac8e8',
      H: '#e8fbff',
      W: '#ffffff',
    });
  });

  // --- Crisp pixel half-dome with 1-px tiled hex grid (96x56) ---
  addPixel('hexdome', 96, 56, (ctx) => {
    const cx = 48;
    const baseY = 54;
    const rx = 46;
    const ry = 50;

    const insideDome = (x, y) => {
      if (y > baseY || y < 1) return false;
      const nx = (x + 0.5 - cx) / rx;
      const ny = (y + 0.5 - baseY) / ry;
      return nx * nx + ny * ny <= 1.0;
    };

    const normDist = (x, y) => {
      const nx = (x + 0.5 - cx) / rx;
      const ny = (y + 0.5 - baseY) / ry;
      return Math.hypot(nx, ny);
    };

    // Soft translucent cyan interior tint.
    for (let y = 0; y <= baseY; y++) {
      for (let x = 0; x < 96; x++) {
        if (!insideDome(x, y)) continue;
        const d = normDist(x, y);
        const alpha = d > 0.82 ? 0.28 : 0.10 + d * 0.10;
        ctx.fillStyle = `rgba(90, 200, 232, ${alpha.toFixed(3)})`;
        ctx.fillRect(x, y, 1, 1);
      }
    }

    // Draw crisp 1-px tiled hexagons into an offscreen pixel pass and mask to dome.
    const hexCanvas = document.createElement('canvas');
    hexCanvas.width = 96;
    hexCanvas.height = 56;
    const hctx = hexCanvas.getContext('2d');
    hctx.imageSmoothingEnabled = false;

    const r = 6;
    const hexW = Math.round(r * Math.sqrt(3));
    const stepX = hexW;
    const stepY = Math.round(r * 1.5);

    for (let row = -1; row <= 8; row++) {
      const hy = row * stepY + 4;
      const offsetX = (row & 1) ? Math.floor(stepX / 2) : 0;
      for (let col = -1; col <= 11; col++) {
        const hx = col * stepX + offsetX;
        const pts = [];
        for (let i = 0; i < 6; i++) {
          const a = (Math.PI / 3) * i + Math.PI / 6;
          pts.push([hx + Math.cos(a) * r, hy + Math.sin(a) * r]);
        }
        for (let i = 0; i < 6; i++) {
          const p0 = pts[i];
          const p1 = pts[(i + 1) % 6];
          drawPixelLine(hctx, p0[0], p0[1], p1[0], p1[1], '#70e0ff');
        }
      }
    }

    const hexData = hctx.getImageData(0, 0, 96, 56).data;
    for (let y = 0; y <= baseY; y++) {
      for (let x = 0; x < 96; x++) {
        const idx = (y * 96 + x) * 4;
        if (hexData[idx + 3] === 0 || !insideDome(x, y)) continue;
        const d = normDist(x, y);
        const alpha = 0.32 + Math.pow(d, 1.8) * 0.55;
        ctx.fillStyle = `rgba(110, 224, 255, ${Math.min(0.95, alpha).toFixed(3)})`;
        ctx.fillRect(x, y, 1, 1);
      }
    }

    // Crisp pixel rim along the upper arc.
    for (let y = 0; y <= baseY; y++) {
      for (let x = 0; x < 96; x++) {
        const d = normDist(x, y);
        if (d >= 0.94 && d <= 1.0 && y < baseY) {
          const upper = (baseY - y) / ry;
          if (d >= 0.965 && upper > 0.35) {
            ctx.fillStyle = '#f0fdff';
          } else if (upper > 0.15) {
            ctx.fillStyle = '#7ce8ff';
          } else {
            ctx.fillStyle = '#38b4dc';
          }
          ctx.fillRect(x, y, 1, 1);
        }
      }
    }

    // Flat base rim line.
    ctx.fillStyle = '#5ac8e8';
    ctx.fillRect(cx - rx + 1, baseY, rx * 2 - 2, 1);
    ctx.fillStyle = '#1e4d6b';
    ctx.fillRect(cx - rx + 2, baseY + 1, rx * 2 - 4, 1);
  });

  // --- HD radial glow (128x128, white 1.0 -> 0.35 -> 0.0) ---
  addHd('glow', 128, 128, (ctx, w, h) => {
    const grad = ctx.createRadialGradient(w / 2, h / 2, 0, w / 2, h / 2, w / 2);
    grad.addColorStop(0.0, 'rgba(255, 255, 255, 1.0)');
    grad.addColorStop(0.38, 'rgba(255, 255, 255, 0.35)');
    grad.addColorStop(1.0, 'rgba(255, 255, 255, 0.0)');
    ctx.fillStyle = grad;
    ctx.fillRect(0, 0, w, h);
  });

  // --- HD god-ray beam (64x512, horizontal gaussian + soft vertical fade) ---
  addHd('ray', 64, 512, (ctx, w, h) => {
    const img = ctx.createImageData(w, h);
    const data = img.data;
    const sigma = w * 0.2;
    const invTwoSigmaSq = 1 / (2 * sigma * sigma);

    for (let y = 0; y < h; y++) {
      const v = y / (h - 1);
      const topFade = smoothstep(0.0, 0.22, v);
      const bottomFade = 1.0 - smoothstep(0.68, 1.0, v);
      const vAlpha = topFade * bottomFade;

      for (let x = 0; x < w; x++) {
        const dx = x + 0.5 - w / 2;
        const hAlpha = Math.exp(-dx * dx * invTwoSigmaSq);
        const a = Math.round(Math.max(0, Math.min(1, hAlpha * vAlpha)) * 255);
        const idx = (y * w + x) * 4;
        data[idx] = 255;
        data[idx + 1] = 255;
        data[idx + 2] = 255;
        data[idx + 3] = a;
      }
    }
    ctx.putImageData(img, 0, 0);
  });

  // --- HD tilt-shift mask (4x256: 1.0 at top 0..22%, fade to 0.0 at 48%) ---
  addHd('tiltmask', 4, 256, (ctx, w, h) => {
    const img = ctx.createImageData(w, h);
    const data = img.data;
    for (let y = 0; y < h; y++) {
      const t = y / (h - 1);
      let alpha;
      if (t <= 0.22) alpha = 1.0;
      else if (t >= 0.48) alpha = 0.0;
      else alpha = 1.0 - smoothstep(0.22, 0.48, t);

      const a = Math.round(alpha * 255);
      for (let x = 0; x < w; x++) {
        const idx = (y * w + x) * 4;
        data[idx] = 255;
        data[idx + 1] = 255;
        data[idx + 2] = 255;
        data[idx + 3] = a;
      }
    }
    ctx.putImageData(img, 0, 0);
  });

  // --- HD warm atmospheric dusk haze gradient (4x256, peak around 52%) ---
  addHd('mist', 4, 256, (ctx, w, h) => {
    const grad = ctx.createLinearGradient(0, 0, 0, h);
    grad.addColorStop(0.0, 'rgba(130, 96, 78, 0.0)');
    grad.addColorStop(0.28, 'rgba(168, 122, 88, 0.12)');
    grad.addColorStop(0.52, 'rgba(214, 162, 114, 0.28)');
    grad.addColorStop(0.76, 'rgba(156, 112, 82, 0.10)');
    grad.addColorStop(1.0, 'rgba(84, 62, 52, 0.0)');
    ctx.fillStyle = grad;
    ctx.fillRect(0, 0, w, h);
  });

  // --- HD cool indigo-slate top grade (4x256, fading to transparent ~55%) ---
  addHd('grade_cool', 4, 256, (ctx, w, h) => {
    const grad = ctx.createLinearGradient(0, 0, 0, h);
    grad.addColorStop(0.0, 'rgba(24, 34, 68, 0.50)');
    grad.addColorStop(0.26, 'rgba(30, 42, 78, 0.24)');
    grad.addColorStop(0.55, 'rgba(32, 46, 82, 0.0)');
    grad.addColorStop(1.0, 'rgba(32, 46, 82, 0.0)');
    ctx.fillStyle = grad;
    ctx.fillRect(0, 0, w, h);
  });

  // Apply NEAREST to pixel textures and explicitly preserve LINEAR on HD textures
  // (important when global game config sets pixelArt: true).
  makeCrisp(scene, ...pixelKeys);
  for (const key of hdKeys) {
    if (scene.textures.exists(key)) {
      scene.textures.get(key).setFilter(Phaser.Textures.FilterMode.LINEAR);
    }
  }

  return { pixelKeys, hdKeys };
}

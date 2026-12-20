import Phaser from 'phaser';
import { DEPTH, FONT_DISPLAY } from './config.js';
import { COSMETICS } from './cosmetics.js';

const DEBRIS_KEYS = [
  'chunk_stone_0',
  'chunk_stone_1',
  'chunk_stone_2',
  'chunk_iron_0',
  'chunk_iron_1',
];

const DEBRIS_POOL_SIZE = 32;
const DEBRIS_FADE_START_S = 1.2;
const DEBRIS_LIFE_S = 1.7;

export class VfxEngine {
  constructor(scene, boss) {
    this.scene = scene;
    this.boss = boss;
    this.isWebGL = scene.renderer.type === Phaser.WEBGL;
    this._destroyed = false;

    this.px = 3;
    this.floorY = Math.round(scene.scale.height * 0.78);
    this.width = scene.scale.width;
    this.height = scene.scale.height;

    this._timers = new Set();
    this._tweens = new Set();
    this._tempObjects = new Set();
    this._activeBarrelFilters = new Set();

    // Reusable target read by void mote particles on emit.
    this._moteTarget = { x: 0, y: 0 };

    // Kick off non-blocking font load for crisp damage numbers.
    this._fontReady = this._loadDisplayFont();

    // Reusable debris pool (32 stone & iron chunk images).
    this.debrisPool = [];
    for (let i = 0; i < DEBRIS_POOL_SIZE; i++) {
      const key = DEBRIS_KEYS[i % DEBRIS_KEYS.length];
      const img = scene.add.image(0, 0, key)
        .setVisible(false)
        .setDepth(DEPTH.DEBRIS);
      this.debrisPool.push({
        img,
        active: false,
        vx: 0,
        vy: 0,
        age: 0,
        floorY: this.floorY,
        rotDeg: 0,
        spinDir: 1,
        spinAccum: 0,
        spinInterval: 0.08,
        settled: false,
      });
    }

    // Reusable burst ParticleEmitters (relative to emitter at 0, 0).
    this.sparkEmitter = scene.add.particles(0, 0, 'px2', {
      emitting: false,
      maxAliveParticles: 160,
      lifespan: { min: 220, max: 460 },
      speed: { min: 120, max: 320 },
      angle: { min: 0, max: 360 },
      gravityY: 500,
      scale: { start: 1.5, end: 0 },
      alpha: { start: 1, end: 0, ease: 'Quad.easeIn' },
      color: [0xfff4d0, 0xffd27a, 0xffa040],
      blendMode: Phaser.BlendModes.ADD,
    }).setDepth(DEPTH.FX);

    this.emberEmitter = scene.add.particles(0, 0, 'px2', {
      emitting: false,
      maxAliveParticles: 120,
      lifespan: { min: 420, max: 820 },
      speed: { min: 70, max: 240 },
      angle: { min: 200, max: 340 },
      gravityY: -90,
      scale: { start: 1.4, end: 0 },
      alpha: { start: 1, end: 0, ease: 'Quad.easeIn' },
      color: COSMETICS.crimson_slash.palette,
      blendMode: Phaser.BlendModes.ADD,
    }).setDepth(DEPTH.FX);

    this.moteEmitter = scene.add.particles(0, 0, 'px2', {
      emitting: false,
      maxAliveParticles: 120,
      lifespan: { min: 180, max: 260 },
      moveToX: () => this._moteTarget.x,
      moveToY: () => this._moteTarget.y,
      scale: { start: 1.5, end: 0.25 },
      alpha: { start: 0.95, end: 0.2 },
      color: COSMETICS.void_rift.palette,
      blendMode: Phaser.BlendModes.ADD,
    }).setDepth(DEPTH.FX);

    this.shardEmitter = scene.add.particles(0, 0, 'shard_ice', {
      emitting: false,
      maxAliveParticles: 120,
      lifespan: { min: 380, max: 720 },
      speed: { min: 90, max: 260 },
      angle: { min: 200, max: 340 },
      gravityY: 680,
      rotate: { min: -180, max: 180 },
      scale: { start: 2, end: 0.8 },
      alpha: { start: 1, end: 0, ease: 'Cubic.easeIn' },
      color: COSMETICS.frost_shatter.palette,
      blendMode: Phaser.BlendModes.NORMAL,
    }).setDepth(DEPTH.FX);
  }

  _loadDisplayFont() {
    if (typeof document === 'undefined' || !document.fonts?.load) {
      return Promise.resolve();
    }
    const fontPromise = document.fonts.load('16px "Press Start 2P"').catch(() => {});
    const timeoutPromise = new Promise((resolve) => setTimeout(resolve, 1500));
    return Promise.race([fontPromise, timeoutPromise]);
  }

  setMetrics({ px, floorY, width, height }) {
    if (typeof px === 'number' && px > 0) this.px = px;
    if (typeof floorY === 'number') this.floorY = floorY;
    if (typeof width === 'number') this.width = width;
    if (typeof height === 'number') this.height = height;
  }

  _isAlive() {
    return !this._destroyed && Boolean(this.scene) && !this.scene.sys?.isDestroyed?.();
  }

  _fillTint(obj, color) {
    if (this.isWebGL && obj && !obj.isDestroyed) {
      obj.setTint(color).setTintMode(Phaser.TintModes.FILL);
    }
  }

  _addTint(obj, color) {
    if (this.isWebGL && obj && !obj.isDestroyed) {
      obj.setTint(color).setTintMode(Phaser.TintModes.ADD);
    }
  }

  _clearTint(obj) {
    if (this.isWebGL && obj && !obj.isDestroyed) {
      obj.clearTint();
    }
  }

  _trackTemp(obj) {
    this._tempObjects.add(obj);
    return obj;
  }

  _destroyTemp(obj) {
    if (!obj) return;
    this._tempObjects.delete(obj);
    if (!obj.isDestroyed) {
      obj.destroy();
    }
  }

  _delay(ms, callback) {
    if (!this._isAlive()) return null;
    const timer = this.scene.time.delayedCall(ms, () => {
      this._timers.delete(timer);
      if (this._isAlive()) {
        callback();
      }
    });
    this._timers.add(timer);
    return timer;
  }

  _tween(config) {
    if (!this._isAlive()) return null;
    const userComplete = config.onComplete;
    const tween = this.scene.tweens.add({
      ...config,
      onComplete: (...args) => {
        this._tweens.delete(tween);
        if (this._isAlive() && userComplete) {
          userComplete(...args);
        }
      },
    });
    this._tweens.add(tween);
    return tween;
  }

  _spawnGlow(x, y, color, radiusScale, alpha, duration, depth = DEPTH.FX) {
    const glow = this._trackTemp(
      this.scene.add.image(x, y, 'glow')
        .setDepth(depth)
        .setBlendMode(Phaser.BlendModes.ADD)
        .setAlpha(alpha)
        .setScale(radiusScale)
    );
    if (this.isWebGL) {
      glow.setTint(color);
    }
    this._tween({
      targets: glow,
      alpha: 0,
      scale: radiusScale * 1.25,
      duration,
      ease: 'Cubic.easeOut',
      onComplete: () => this._destroyTemp(glow),
    });
    return glow;
  }

  _getBossAnchor() {
    const sprite = this.boss?.sprite ?? this.boss;
    const rawX = typeof sprite?.x === 'number' ? sprite.x : this.width * 0.5;
    const rawY = typeof sprite?.y === 'number' ? sprite.y : this.floorY - 40 * this.px;

    if (sprite && typeof sprite.getBounds === 'function') {
      const b = sprite.getBounds();
      if (b.width > 0 && b.height > 0) {
        return {
          sprite,
          cx: b.centerX,
          cy: b.centerY,
          headY: b.top + b.height * 0.14,
          feetY: b.bottom,
          width: b.width,
          height: b.height,
        };
      }
    }

    const estH = 96 * this.px;
    const estW = 80 * this.px;
    return {
      sprite,
      cx: rawX,
      cy: rawY,
      headY: rawY - estH * 0.42,
      feetY: this.floorY,
      width: estW,
      height: estH,
    };
  }

  _triggerJuice(preset, isCrit) {
    const mult = isCrit ? 1.6 : 1;
    this.scene.hitStop?.(Math.round(preset.hitStop * (isCrit ? 1.25 : 1)));
    this.scene.shake?.(preset.shake[0], preset.shake[1] * mult);
    this.scene.screenFlash?.(
      preset.flash.color,
      Math.min(0.36, preset.flash.alpha * mult),
      preset.flash.ms
    );
    this.scene.bloomPulse?.(Math.min(0.45, preset.bloom * mult));
  }

  _explodeSparks(x, y, { count, speed, gravity, palette, isCrit = false }) {
    const scaleStart = Math.max(1, this.px * 0.55) * (isCrit ? 1.25 : 1);
    const total = Math.max(1, Math.round(count * (isCrit ? 1.6 : 1)));
    this.sparkEmitter.updateConfig({
      speed: { min: speed[0] * (this.px / 3), max: speed[1] * (this.px / 3) },
      gravityY: gravity * (this.px / 3),
      color: palette,
      scale: { start: scaleStart, end: 0 },
      lifespan: { min: 220, max: isCrit ? 520 : 420 },
    });
    this.sparkEmitter.explode(total, x, y);
  }

  update(dtMs) {
    if (!this._isAlive()) return;
    const dt = Math.min(Math.max(dtMs, 0), 100) / 1000;
    const gravity = 860 * Math.max(0.75, this.px / 3);

    for (let i = 0; i < this.debrisPool.length; i++) {
      const p = this.debrisPool[i];
      if (!p.active) continue;

      p.age += dt;
      if (p.age >= DEBRIS_LIFE_S) {
        p.active = false;
        p.img.setVisible(false);
        continue;
      }

      if (!p.settled) {
        p.vy += gravity * dt;
        p.img.x += p.vx * dt;
        p.img.y += p.vy * dt;

        if (p.img.y >= p.floorY && p.vy > 0) {
          p.img.y = p.floorY;
          p.vy = -p.vy * 0.45;
          p.vx *= 0.8;

          if (Math.abs(p.vy) < 30 * Math.max(0.75, this.px / 3)) {
            p.vy = 0;
            p.settled = Math.abs(p.vx) < 12;
          }
        } else if (p.img.y >= p.floorY && Math.abs(p.vx) > 0.5) {
          p.vx *= Math.pow(0.8, dt * 12);
          if (Math.abs(p.vx) < 10) {
            p.vx = 0;
            p.settled = true;
          }
        }

        // 90-degree stepped rotation while moving.
        if (!p.settled) {
          p.spinAccum += dt;
          if (p.spinAccum >= p.spinInterval) {
            p.spinAccum -= p.spinInterval;
            p.rotDeg = (p.rotDeg + 90 * p.spinDir) % 360;
            p.img.angle = p.rotDeg;
          }
        }
      }

      // Alpha fade after 1.2s.
      if (p.age > DEBRIS_FADE_START_S) {
        const t = (p.age - DEBRIS_FADE_START_S) / (DEBRIS_LIFE_S - DEBRIS_FADE_START_S);
        p.img.setAlpha(Math.max(0, 1 - t));
      } else {
        p.img.setAlpha(1);
      }
    }
  }

  spawnDebris(x, y, count = 16, { isDeath = false } = {}) {
    if (!this._isAlive()) return;
    const scaleFactor = Math.max(1, this.px);
    const speedScale = Math.max(0.75, this.px / 3);
    const spawnCount = Math.min(count, DEBRIS_POOL_SIZE);

    for (let n = 0; n < spawnCount; n++) {
      let entry = this.debrisPool.find((d) => !d.active);
      if (!entry) {
        // Recycle the oldest active chunk if pool is full.
        entry = this.debrisPool[0];
        for (let i = 1; i < this.debrisPool.length; i++) {
          if (this.debrisPool[i].age > entry.age) entry = this.debrisPool[i];
        }
      }

      const key = DEBRIS_KEYS[Math.floor(Math.random() * DEBRIS_KEYS.length)];
      const spreadX = isDeath ? 280 : 190;
      const minUp = isDeath ? 260 : 150;
      const maxUp = isDeath ? 520 : 340;

      entry.active = true;
      entry.age = 0;
      entry.settled = false;
      entry.vx = Phaser.Math.FloatBetween(-spreadX, spreadX) * speedScale;
      entry.vy = -Phaser.Math.FloatBetween(minUp, maxUp) * speedScale;
      entry.floorY = this.floorY + Math.random() * 6 * this.px;
      entry.rotDeg = Math.floor(Math.random() * 4) * 90;
      entry.spinDir = Math.random() < 0.5 ? -1 : 1;
      entry.spinAccum = 0;
      entry.spinInterval = Phaser.Math.FloatBetween(0.055, 0.11);

      entry.img
        .setTexture(key)
        .setPosition(
          x + Phaser.Math.FloatBetween(-10, 10) * this.px,
          y + Phaser.Math.FloatBetween(-10, 8) * this.px
        )
        .setScale(scaleFactor)
        .setAlpha(1)
        .setAngle(entry.rotDeg)
        .setDepth(DEPTH.DEBRIS)
        .setVisible(true);
    }
  }

  playAttackVfx(cosmeticId, { isCrit = false } = {}) {
    if (!this._isAlive()) return Promise.resolve();
    const preset = COSMETICS[cosmeticId] ?? COSMETICS.default_strike;

    switch (preset.core) {
      case 'lightning':
        return this._playLightning(preset, isCrit);
      case 'cleave':
        return this._playCleave(preset, isCrit);
      case 'ice_spikes':
        return this._playIceSpikes(preset, isCrit);
      case 'void':
        return this._playVoid(preset, isCrit);
      case 'slash':
      default:
        return this._playSlash(preset, isCrit);
    }
  }

  _playSlash(preset, isCrit) {
    return new Promise((resolve) => {
      const anchor = this._getBossAnchor();
      const baseScale = this.px * 1.35 * (isCrit ? 1.25 : 1);
      const tilt = Phaser.Math.FloatBetween(-20, 20);

      const slash = this._trackTemp(
        this.scene.add.image(anchor.cx, anchor.cy, 'slash_arc')
          .setDepth(DEPTH.FX + 1)
          .setScale(baseScale * 0.4, baseScale)
          .setAngle(tilt)
          .setAlpha(1)
      );
      this._fillTint(slash, preset.palette[0]);

      this._tween({
        targets: slash,
        scaleX: baseScale * 1.1,
        duration: 95,
        ease: 'Cubic.easeOut',
      });

      this._delay(45, () => {
        this._fillTint(slash, preset.palette[1]);
        this._spawnGlow(
          anchor.cx,
          anchor.cy,
          preset.light,
          (this.px * 0.95) * (isCrit ? 1.35 : 1),
          isCrit ? 0.85 : 0.65,
          240,
          DEPTH.FX
        );
        this._explodeSparks(anchor.cx, anchor.cy, {
          count: preset.sparks.count,
          speed: preset.sparks.speed,
          gravity: preset.sparks.gravity,
          palette: preset.palette,
          isCrit,
        });
        this._triggerJuice(preset, isCrit);
        resolve();
      });

      this._delay(105, () => {
        this._tween({
          targets: slash,
          alpha: 0,
          scaleY: baseScale * 0.85,
          duration: 140,
          ease: 'Quad.easeOut',
          onComplete: () => this._destroyTemp(slash),
        });
      });
    });
  }

  _buildLightningPaths(startX, startY, endX, endY, snap) {
    const snapVal = (v) => Math.round(v / snap) * snap;
    const segments = 9;
    const main = [];

    for (let i = 0; i <= segments; i++) {
      const t = i / segments;
      const baseX = Phaser.Math.Linear(startX, endX, t);
      const baseY = Phaser.Math.Linear(startY, endY, t);
      const jitter = i === 0 || i === segments
        ? 0
        : Phaser.Math.FloatBetween(-18, 18) * this.px * (1 - Math.abs(t - 0.5) * 0.4);
      main.push({ x: snapVal(baseX + jitter), y: snapVal(baseY) });
    }

    // Two short fork branches sprouting from intermediate segments.
    const forks = [];
    const branchIndices = [3, 6];
    for (let b = 0; b < branchIndices.length; b++) {
      const root = main[branchIndices[b]];
      const dir = b === 0 ? -1 : 1;
      const pts = [{ x: root.x, y: root.y }];
      let fx = root.x;
      let fy = root.y;
      for (let s = 1; s <= 3; s++) {
        fx += dir * Phaser.Math.FloatBetween(8, 16) * this.px;
        fy += Phaser.Math.FloatBetween(12, 24) * this.px;
        pts.push({ x: snapVal(fx), y: snapVal(fy) });
      }
      forks.push(pts);
    }

    return { main, forks };
  }

  _strokePolyline(g, pts) {
    if (pts.length < 2) return;
    g.beginPath();
    g.moveTo(pts[0].x, pts[0].y);
    for (let i = 1; i < pts.length; i++) {
      g.lineTo(pts[i].x, pts[i].y);
    }
    g.strokePath();
  }

  _drawLightningBolt(g, startX, endX, endY) {
    const snap = Math.max(2, Math.round(2 * this.px));
    const { main, forks } = this._buildLightningPaths(startX, -20, endX, endY, snap);
    g.clear();

    // Thick cyan outer glow stroke.
    g.lineStyle(Math.max(4, 6 * this.px), 0x2fb8ff, 0.35);
    this._strokePolyline(g, main);
    for (const fork of forks) {
      g.lineStyle(Math.max(2, 3.5 * this.px), 0x2fb8ff, 0.28);
      this._strokePolyline(g, fork);
    }

    // Bright cyan mid stroke.
    g.lineStyle(Math.max(2, 3 * this.px), 0x9ff4ff, 0.85);
    this._strokePolyline(g, main);
    for (const fork of forks) {
      g.lineStyle(Math.max(1.5, 1.8 * this.px), 0x9ff4ff, 0.75);
      this._strokePolyline(g, fork);
    }

    // Crisp white core stroke.
    g.lineStyle(Math.max(1, 1.5 * this.px), 0xffffff, 1);
    this._strokePolyline(g, main);
    for (const fork of forks) {
      g.lineStyle(Math.max(1, this.px), 0xffffff, 0.9);
      this._strokePolyline(g, fork);
    }
  }

  _playLightning(preset, isCrit) {
    return new Promise((resolve) => {
      const anchor = this._getBossAnchor();
      const targetX = anchor.cx + Phaser.Math.FloatBetween(-10, 10) * this.px;
      const startX = targetX + Phaser.Math.FloatBetween(-26, 26) * this.px;

      // Brief wind-up charge glow near sky / head.
      this._spawnGlow(targetX, Math.max(12, anchor.headY - 24 * this.px), preset.light, this.px * 0.5, 0.45, 90, DEPTH.FX);

      this._delay(55, () => {
        const bolt = this._trackTemp(
          this.scene.add.graphics().setDepth(DEPTH.FX + 2)
        );
        this._drawLightningBolt(bolt, startX, targetX, anchor.headY);

        this._spawnGlow(
          targetX,
          anchor.headY,
          preset.light,
          this.px * (isCrit ? 1.65 : 1.25),
          isCrit ? 0.95 : 0.78,
          280,
          DEPTH.FX
        );
        this._explodeSparks(targetX, anchor.headY, {
          count: preset.sparks.count,
          speed: preset.sparks.speed,
          gravity: preset.sparks.gravity,
          palette: preset.palette,
          isCrit,
        });
        this._triggerJuice(preset, isCrit);
        resolve();

        // Flicker 3x every 40ms.
        let step = 0;
        const flicker = () => {
          step += 1;
          if (step === 1) {
            bolt.setAlpha(0.25);
            this._delay(40, flicker);
          } else if (step === 2) {
            this._drawLightningBolt(bolt, startX, targetX, anchor.headY);
            bolt.setAlpha(1);
            this._delay(40, flicker);
          } else if (step === 3) {
            bolt.setAlpha(0.35);
            this._delay(40, flicker);
          } else if (step === 4) {
            this._drawLightningBolt(bolt, startX, targetX, anchor.headY);
            bolt.setAlpha(0.9);
            this._delay(40, flicker);
          } else {
            this._tween({
              targets: bolt,
              alpha: 0,
              duration: 90,
              ease: 'Quad.easeOut',
              onComplete: () => this._destroyTemp(bolt),
            });
          }
        };
        this._delay(40, flicker);
      });
    });
  }

  _playCleave(preset, isCrit) {
    return new Promise((resolve) => {
      const anchor = this._getBossAnchor();
      const angleDeg = -35;
      const rad = Phaser.Math.DegToRad(angleDeg);
      const travel = 52 * this.px;
      const dx = Math.cos(rad) * travel;
      const dy = Math.sin(rad) * travel;
      const scale = this.px * 1.15 * (isCrit ? 1.25 : 1);

      const cleave = this._trackTemp(
        this.scene.add.image(anchor.cx - dx * 0.55, anchor.cy - dy * 0.55, 'slash_cleave')
          .setDepth(DEPTH.FX + 1)
          .setAngle(angleDeg)
          .setScale(scale * 0.75, scale)
          .setAlpha(1)
      );

      this._tween({
        targets: cleave,
        x: anchor.cx + dx * 0.55,
        y: anchor.cy + dy * 0.55,
        scaleX: scale * 1.25,
        duration: 120,
        ease: 'Cubic.easeOut',
        onComplete: () => {
          this._tween({
            targets: cleave,
            alpha: 0,
            scaleY: scale * 0.35,
            duration: 160,
            ease: 'Quad.easeOut',
            onComplete: () => this._destroyTemp(cleave),
          });
        },
      });

      this._delay(60, () => {
        // Ember burst along the slash diagonal.
        const emberCount = Math.round(preset.embers.count * (isCrit ? 1.6 : 1));
        const emberScale = Math.max(1, this.px * 0.5) * (isCrit ? 1.2 : 1);
        this.emberEmitter.updateConfig({
          speed: { min: 70 * (this.px / 3), max: 240 * (this.px / 3) },
          gravityY: -95 * (this.px / 3),
          color: preset.palette,
          scale: { start: emberScale, end: 0 },
          lifespan: { min: 380, max: 760 },
        });
        this.emberEmitter.explode(emberCount, anchor.cx, anchor.cy);

        // Lingering orange heat glow over 420ms.
        this._spawnGlow(
          anchor.cx,
          anchor.cy,
          preset.light,
          this.px * (isCrit ? 1.55 : 1.2),
          isCrit ? 0.8 : 0.62,
          preset.heat?.ms ?? 420,
          DEPTH.FX
        );

        this._triggerJuice(preset, isCrit);
        resolve();
      });
    });
  }

  _playIceSpikes(preset, isCrit) {
    return new Promise((resolve) => {
      const anchor = this._getBossAnchor();
      const count = preset.spikes ?? 6;
      const spread = Math.max(anchor.width * 0.9, 64 * this.px);
      const half = spread * 0.5;
      const offsets = [];
      for (let i = 0; i < count; i++) {
        const t = count > 1 ? i / (count - 1) : 0.5;
        offsets.push(Phaser.Math.Linear(-half, half, t));
      }

      // Erupt inward-to-outward slightly or left-to-right staggered 30ms.
      const spikes = [];
      const scaleBase = this.px * (isCrit ? 1.15 : 1);
      const shardPerSpike = Math.max(1, Math.round(((preset.shards ?? 24) * (isCrit ? 1.6 : 1)) / count));

      offsets.forEach((ox, idx) => {
        this._delay(idx * 30, () => {
          const sx = Math.round(anchor.cx + ox + Phaser.Math.FloatBetween(-4, 4) * this.px);
          const sy = Math.round(this.floorY + 2 * this.px);
          const distRatio = 1 - Math.abs(ox) / Math.max(1, half);
          const targetScaleY = scaleBase * (0.85 + distRatio * 0.55);

          const spike = this._trackTemp(
            this.scene.add.image(sx, sy, 'spike_ice')
              .setOrigin(0.5, 1)
              .setDepth(DEPTH.FX + (idx % 2))
              .setScale(scaleBase, 0)
              .setAngle(Phaser.Math.FloatBetween(-10, 10) + (ox / Math.max(1, half)) * 8)
          );
          spikes.push(spike);

          this._tween({
            targets: spike,
            scaleY: targetScaleY,
            duration: 140,
            ease: 'Back.easeOut',
          });
        });
      });

      // Resolve at impact peak (~90ms, when center spikes erupt).
      this._delay(90, () => {
        this._spawnGlow(
          anchor.cx,
          this.floorY - 18 * this.px,
          preset.light,
          this.px * (isCrit ? 1.45 : 1.15),
          isCrit ? 0.72 : 0.55,
          300,
          DEPTH.FX
        );
        this._triggerJuice(preset, isCrit);
        resolve();
      });

      // Hold 240ms after the last spike finishes erupting, then shatter into shards.
      const shatterAt = (count - 1) * 30 + 140 + 240;
      this._delay(shatterAt, () => {
        this.shardEmitter.updateConfig({
          speed: { min: 90 * (this.px / 3), max: 260 * (this.px / 3) },
          gravityY: 680 * (this.px / 3),
          scale: { start: Math.max(1, this.px * 0.9), end: Math.max(0.5, this.px * 0.35) },
          color: preset.palette,
        });

        for (const spike of spikes) {
          if (!spike || spike.isDestroyed) continue;
          const burstY = spike.y - 14 * spike.scaleY;
          this.shardEmitter.explode(shardPerSpike, spike.x, burstY);
          this._destroyTemp(spike);
        }
      });
    });
  }

  _playVoid(preset, isCrit) {
    return new Promise((resolve) => {
      const anchor = this._getBossAnchor();
      const windupMs = 160;
      const startRadius = 46 * this.px;
      const endRadius = 8 * this.px;
      const ringState = { r: startRadius, alpha: 0.95 };

      const ring = this._trackTemp(
        this.scene.add.graphics().setDepth(DEPTH.FX + 1)
      );

      const drawSteppedRing = (radius, alpha) => {
        ring.clear();
        const rSnap = Math.max(2, Math.round(radius / Math.max(1, this.px)) * Math.max(1, this.px));
        const segments = 24;
        ring.lineStyle(Math.max(2, Math.round(2 * this.px)), preset.palette[1], alpha);
        ring.beginPath();
        for (let i = 0; i <= segments; i++) {
          const a = (Phaser.Math.TAU * i) / segments;
          const px = anchor.cx + Math.round((Math.cos(a) * rSnap) / Math.max(1, this.px)) * Math.max(1, this.px);
          const py = anchor.cy + Math.round((Math.sin(a) * rSnap) / Math.max(1, this.px)) * Math.max(1, this.px);
          if (i === 0) ring.moveTo(px, py);
          else ring.lineTo(px, py);
        }
        ring.strokePath();

        ring.lineStyle(Math.max(1, Math.round(this.px)), preset.palette[0], alpha * 0.85);
        ring.beginPath();
        for (let i = 0; i <= segments; i++) {
          const a = (Phaser.Math.TAU * i) / segments;
          const px = anchor.cx + Math.cos(a) * Math.max(1, rSnap - this.px);
          const py = anchor.cy + Math.sin(a) * Math.max(1, rSnap - this.px);
          if (i === 0) ring.moveTo(px, py);
          else ring.lineTo(px, py);
        }
        ring.strokePath();
      };

      drawSteppedRing(ringState.r, ringState.alpha);
      this._tween({
        targets: ringState,
        r: endRadius,
        duration: windupMs,
        ease: 'Cubic.easeIn',
        onUpdate: () => drawSteppedRing(ringState.r, ringState.alpha),
        onComplete: () => {
          this._tween({
            targets: ringState,
            r: 58 * this.px,
            alpha: 0,
            duration: 180,
            ease: 'Cubic.easeOut',
            onUpdate: () => drawSteppedRing(ringState.r, ringState.alpha),
            onComplete: () => this._destroyTemp(ring),
          });
        },
      });

      // Swirling shadow motes pulling into boss core.
      this._moteTarget.x = anchor.cx;
      this._moteTarget.y = anchor.cy;
      const moteCount = Math.round((preset.motes ?? 28) * (isCrit ? 1.4 : 1));
      const moteScale = Math.max(1, this.px * 0.55);
      this.moteEmitter.updateConfig({
        scale: { start: moteScale, end: 0.2 },
        lifespan: { min: 130, max: 190 },
        color: preset.palette,
      });
      for (let i = 0; i < moteCount; i++) {
        const a = (Phaser.Math.TAU * i) / moteCount + Phaser.Math.FloatBetween(-0.15, 0.15);
        const dist = startRadius * Phaser.Math.FloatBetween(0.75, 1.25);
        this.moteEmitter.explode(1, anchor.cx + Math.cos(a) * dist, anchor.cy + Math.sin(a) * dist);
      }

      // Implosion peak.
      this._delay(windupMs, () => {
        this._spawnGlow(
          anchor.cx,
          anchor.cy,
          preset.light,
          this.px * (isCrit ? 1.55 : 1.2),
          isCrit ? 0.85 : 0.68,
          280,
          DEPTH.FX
        );

        // Camera Barrel distortion (WebGL only, removed cleanly on complete).
        if (this.isWebGL && this.scene.cameras?.main?.filters?.external) {
          const external = this.scene.cameras.main.filters.external;
          const amountStart = preset.distortion?.barrel ?? 0.92;
          const distortMs = preset.distortion?.ms ?? 260;
          const barrel = external.addBarrel(amountStart);
          this._activeBarrelFilters.add(barrel);

          this._tween({
            targets: barrel,
            amount: 1.0,
            duration: distortMs,
            ease: 'Cubic.easeOut',
            onComplete: () => {
              this._activeBarrelFilters.delete(barrel);
              if (this._isAlive() && this.scene.cameras?.main?.filters?.external) {
                this.scene.cameras.main.filters.external.remove(barrel, true);
              }
            },
          });
        }

        // Chromatic ghost split from current boss texture.
        const bossSprite = anchor.sprite;
        if (bossSprite?.texture?.key && bossSprite.frame) {
          const offset = (preset.chroma?.offset ?? 2) * this.px * (isCrit ? 1.4 : 1);
          const chromaMs = preset.chroma?.ms ?? 200;
          const basePos = bossSprite.parentContainer
            ? bossSprite.getWorldTransformMatrix().transformPoint(0, 0)
            : { x: bossSprite.x, y: bossSprite.y };
          const leftGhost = this._createChromaGhost(bossSprite, basePos.x, basePos.y, -offset, 0xff3a6a);
          const rightGhost = this._createChromaGhost(bossSprite, basePos.x, basePos.y, offset, 0x3a8aff);

          this._tween({
            targets: leftGhost,
            x: basePos.x - offset * 0.2,
            alpha: 0,
            duration: chromaMs,
            ease: 'Quad.easeOut',
            onComplete: () => this._destroyTemp(leftGhost),
          });
          this._tween({
            targets: rightGhost,
            x: basePos.x + offset * 0.2,
            alpha: 0,
            duration: chromaMs,
            ease: 'Quad.easeOut',
            onComplete: () => this._destroyTemp(rightGhost),
          });
        }

        this._triggerJuice(preset, isCrit);
        resolve();
      });
    });
  }

  _createChromaGhost(source, worldX, worldY, offsetX, tintColor) {
    const ghost = this._trackTemp(
      this.scene.add.image(worldX + offsetX, worldY, source.texture.key, source.frame.name)
        .setOrigin(source.originX, source.originY)
        .setScale(source.scaleX, source.scaleY)
        .setFlip(source.flipX, source.flipY)
        .setAngle(source.angle)
        .setDepth(Math.max(DEPTH.BOSS - 1, (source.depth ?? DEPTH.BOSS) + 1))
        .setBlendMode(Phaser.BlendModes.ADD)
        .setAlpha(0.7)
    );
    this._addTint(ghost, tintColor);
    return ghost;
  }

  spawnShieldDome(x, y) {
    if (!this._isAlive()) return;
    const scale = Math.max(1, this.px);
    const domeX = Math.round(x);
    const domeY = Math.round(y);

    const dome = this._trackTemp(
      this.scene.add.image(domeX, domeY, 'hexdome')
        .setOrigin(0.5, 1)
        .setDepth(DEPTH.FX + 2)
        .setScale(scale, 0)
        .setAlpha(1)
    );
    this._fillTint(dome, 0x5ac8e8);

    const glow = this._spawnGlow(
      domeX,
      domeY - 22 * scale,
      0x5ac8e8,
      scale * 1.45,
      0.7,
      780,
      DEPTH.FX + 1
    );

    // Pop vertically from scaleY = 0.
    this._tween({
      targets: dome,
      scaleY: scale,
      duration: 180,
      ease: 'Back.easeOut',
    });

    // Cyan -> white tint flash -> natural hexdome texture.
    this._delay(90, () => {
      this._fillTint(dome, 0xffffff);
      this._delay(90, () => {
        this._clearTint(dome);
      });
    });

    // Expanding ripple ring along the shield base.
    const ripple = this._trackTemp(
      this.scene.add.graphics().setDepth(DEPTH.FX + 1)
    );
    const rippleState = { rx: 14 * scale, ry: 5 * scale, alpha: 0.9 };
    const drawRipple = () => {
      ripple.clear();
      ripple.lineStyle(Math.max(1, Math.round(1.5 * scale)), 0x9ff4ff, rippleState.alpha);
      ripple.strokeEllipse(domeX, domeY - 2 * scale, rippleState.rx * 2, rippleState.ry * 2);
    };
    drawRipple();
    this._tween({
      targets: rippleState,
      rx: 68 * scale,
      ry: 16 * scale,
      alpha: 0,
      duration: 320,
      ease: 'Cubic.easeOut',
      onUpdate: drawRipple,
      onComplete: () => this._destroyTemp(ripple),
    });

    // 12 cyan sparkles along the dome arc.
    this.sparkEmitter.updateConfig({
      speed: { min: 45 * (this.px / 3), max: 140 * (this.px / 3) },
      gravityY: -35 * (this.px / 3),
      color: [0xffffff, 0x9ff4ff, 0x2fb8ff],
      scale: { start: Math.max(1, this.px * 0.55), end: 0 },
      lifespan: { min: 320, max: 560 },
    });
    for (let i = 0; i < 12; i++) {
      const a = Math.PI + (Math.PI * (i + 0.5)) / 12;
      const sx = domeX + Math.cos(a) * 40 * scale;
      const sy = domeY + Math.sin(a) * 42 * scale;
      this.sparkEmitter.explode(1, sx, sy);
    }

    // Hold 600ms, then dissolve with Stepped ease (4 steps).
    this._delay(180 + 600, () => {
      this._tween({
        targets: dome,
        alpha: 0,
        duration: 320,
        ease: 'Stepped',
        easeParams: [4],
        onComplete: () => {
          this._destroyTemp(dome);
          if (glow && !glow.isDestroyed) this._destroyTemp(glow);
        },
      });
    });
  }

  async spawnDamageNumber({ x, y, text, color = '#fff4d0', isCrit = false, actor = '' }) {
    await this._fontReady;
    if (!this._isAlive()) return;

    // Multiple of 8 device px clamped reasonably for the viewport.
    const rawBase = isCrit ? 24 : 16;
    const viewportCap = Math.max(16, Math.floor(Math.min(this.width, this.height) * 0.085 / 8) * 8);
    const scaled = Math.round((rawBase * Math.max(1, this.px / 3)) / 8) * 8;
    const fontSize = Phaser.Math.Clamp(scaled, isCrit ? 16 : 8, Math.min(isCrit ? 40 : 32, viewportCap));
    const strokeThickness = Math.max(2, Math.round(2 * this.px));
    const shadowOff = Math.max(1, Math.round(this.px));
    const resolution = Math.min(2, (typeof window !== 'undefined' ? window.devicePixelRatio : 1) || 1);

    const startX = Math.round(x);
    const startY = Math.round(y);
    const container = this._trackTemp(
      this.scene.add.container(startX, startY).setDepth(DEPTH.NUMBERS)
    );

    const numText = this.scene.add.text(0, 0, String(text), {
      fontFamily: FONT_DISPLAY,
      fontSize: `${fontSize}px`,
      color,
      stroke: '#120a06',
      strokeThickness,
      shadow: {
        offsetX: shadowOff,
        offsetY: shadowOff,
        color: '#120a06',
        blur: 0,
        stroke: true,
        fill: true,
      },
      resolution,
    }).setOrigin(0.5);
    container.add(numText);

    if (actor) {
      const actorSize = Math.max(8, Math.round((fontSize * 0.5) / 8) * 8);
      const actorText = this.scene.add.text(
        0,
        -Math.round(fontSize * 0.85),
        String(actor).toUpperCase(),
        {
          fontFamily: FONT_DISPLAY,
          fontSize: `${actorSize}px`,
          color: '#e8e0d0',
          stroke: '#120a06',
          strokeThickness: Math.max(2, Math.round(1.5 * this.px)),
          shadow: {
            offsetX: Math.max(1, Math.round(this.px * 0.75)),
            offsetY: Math.max(1, Math.round(this.px * 0.75)),
            color: '#120a06',
            blur: 0,
            stroke: true,
            fill: true,
          },
          resolution,
        }
      ).setOrigin(0.5);
      container.add(actorText);
    }

    if (isCrit) {
      container.setScale(0.45);
      this._tween({
        targets: container,
        scale: 1,
        duration: 210,
        ease: 'Back.easeOut',
      });
    } else {
      container.setScale(0.82);
      this._tween({
        targets: container,
        scale: 1,
        duration: 120,
        ease: 'Quad.easeOut',
      });
    }

    this._tween({
      targets: container,
      y: startY - Math.round(24 * this.px),
      alpha: 0,
      duration: 900,
      ease: 'Cubic.easeOut',
      onComplete: () => this._destroyTemp(container),
    });
  }

  destroy() {
    if (this._destroyed) return;
    this._destroyed = true;

    // Remove and destroy any active camera barrel filters.
    const external = this.scene?.cameras?.main?.filters?.external;
    for (const filter of this._activeBarrelFilters) {
      if (external) {
        external.remove(filter, true);
      } else if (filter?.destroy) {
        filter.destroy();
      }
    }
    this._activeBarrelFilters.clear();

    // Cancel tracked timers.
    for (const timer of this._timers) {
      timer?.remove?.(false);
    }
    this._timers.clear();

    // Stop tracked tweens.
    for (const tween of this._tweens) {
      tween?.stop?.();
    }
    this._tweens.clear();

    // Destroy transient VFX game objects.
    for (const obj of this._tempObjects) {
      if (obj && !obj.isDestroyed) {
        obj.destroy();
      }
    }
    this._tempObjects.clear();

    // Destroy pooled debris images.
    for (const entry of this.debrisPool) {
      if (entry.img && !entry.img.isDestroyed) {
        entry.img.destroy();
      }
    }
    this.debrisPool.length = 0;

    // Destroy particle emitters.
    for (const emitter of [this.sparkEmitter, this.emberEmitter, this.moteEmitter, this.shardEmitter]) {
      if (emitter && !emitter.isDestroyed) {
        emitter.destroy();
      }
    }
  }
}

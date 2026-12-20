import Phaser from 'phaser';
import {
  DEPTH,
  FLOOR_Y_NORM,
  HERO_X_NORM_DESKTOP,
  HERO_X_NORM_MOBILE,
  BOSS_X_NORM_DESKTOP,
  BOSS_X_NORM_MOBILE,
  BG_BRAZIER_FLAMES,
  SPRITESHEETS,
  WEAPONS,
  SHIELDS,
  DEFAULT_EQUIPMENT,
  DEFAULT_VALUES,
  REPLAY_AUTO,
} from './config.js';
import { createProceduralTextures, makeCrisp } from './textures.js';
import { COSMETICS } from './cosmetics.js';
import { PlayerEntity } from './PlayerEntity.js';
import { BossEntity } from './BossEntity.js';
import { VfxEngine } from './VfxEngine.js';
import { attach, detach } from './bridge.js';

export class ArenaStage extends Phaser.Scene {
  constructor() {
    super('ArenaStage');

    this.isWebGL = false;
    this.reducedMotion = false;
    this.viewW = 1024;
    this.viewH = 768;

    this.postFx = {
      bloom: true,
      rays: true,
      tiltShift: true,
    };

    this.bloom = null;
    this.bloomBaseline = 0.55;
    this.vignette = null;

    this.activeCosmeticId = Object.keys(COSMETICS)[0] || 'default_strike';
    this._equipment = { ...DEFAULT_EQUIPMENT };

    this._camX = 0;
    this._camY = 0;
    this._pointerTargetX = 0;
    this._pointerTargetY = 0;
    this._fps = 60;

    this._queue = [];
    this._processing = false;
    this._isAutoReplaying = false;
    this._destroyed = false;

    this._timers = new Set();
    this._hitStopTimer = null;
    this._rayTweens = [];
    this._emberSources = [];

    this._onResize = (gameSize) => this.layout(gameSize);
    this._onPointerMove = (pointer) => this._handlePointerMove(pointer);
    this._onMotionChange = (event) => this.setReducedMotion(Boolean(event.matches));
    this._onShutdown = () => this._shutdown();
  }

  _schedule(fn, delayMs) {
    const id = window.setTimeout(() => {
      this._timers.delete(id);
      if (!this._destroyed) {
        fn();
      }
    }, delayMs);
    this._timers.add(id);
    return id;
  }

  _clearTimer(id) {
    if (id !== null) {
      window.clearTimeout(id);
      this._timers.delete(id);
    }
  }

  _wait(delayMs) {
    return new Promise((resolve) => {
      this._schedule(resolve, delayMs);
    });
  }

  preload() {
    this.load.setPath(import.meta.env.BASE_URL);
    this.load.image('arena_bg_colosseum', 'arena_bg_colosseum.png');

    for (const s of Object.values(SPRITESHEETS)) {
      this.load.spritesheet(s.key, s.file, {
        frameWidth: s.frameWidth,
        frameHeight: s.frameHeight,
      });
    }

    for (const w of Object.values(WEAPONS)) {
      this.load.image(w.key, w.file);
    }

    for (const sh of Object.values(SHIELDS)) {
      this.load.image(sh.key, sh.file);
    }
  }

  create() {
    this._destroyed = false;
    this.isWebGL = this.renderer.type === Phaser.WEBGL;
    this._mql = window.matchMedia?.('(prefers-reduced-motion: reduce)') || null;
    this.reducedMotion = Boolean(this._mql?.matches);
    this._mql?.addEventListener?.('change', this._onMotionChange);

    const { pixelKeys } = createProceduralTextures(this);
    const sheetKeys = Object.values(SPRITESHEETS).map((s) => s.key);
    const weaponKeys = Object.values(WEAPONS).map((w) => w.key);
    const shieldKeys = Object.values(SHIELDS).map((sh) => sh.key);

    makeCrisp(
      this,
      'arena_bg_colosseum',
      ...sheetKeys,
      ...weaponKeys,
      ...shieldKeys,
      ...pixelKeys
    );

    if (!this.anims.exists('brazier_burn')) {
      this.anims.create({
        key: 'brazier_burn',
        frames: this.anims.generateFrameNumbers('arena_fg_brazier_anim', { start: 0, end: 2 }),
        frameRate: 7,
        repeat: -1,
      });
    }

    // 1. Background sharp & tilt-shift blurred copy (WebGL only)
    this.bgSharp = this.add
      .image(0, 0, 'arena_bg_colosseum')
      .setOrigin(0.5, 1)
      .setScrollFactor(0.35)
      .setDepth(DEPTH.BG);

    this.bgBlur = this.add
      .image(0, 0, 'arena_bg_colosseum')
      .setOrigin(0.5, 1)
      .setScrollFactor(0.35)
      .setDepth(DEPTH.BG_BLUR)
      .setVisible(this.isWebGL);

    if (this.isWebGL) {
      this.bgBlur.enableFilters();
      this.bgBlur.filters.internal.addBlur(1, 2, 2, 1).setPaddingOverride(null);
      this.bgBlur.filters.internal.addMask('tiltmask');
    }

    // 2. Warm dusk mist & cool multiply grade
    this.mist = this.add
      .image(0, 0, 'mist')
      .setOrigin(0.5, 0.5)
      .setScrollFactor(0.5)
      .setAlpha(0.36)
      .setDepth(DEPTH.MIST);

    this.gradeCool = this.add
      .image(0, 0, 'grade_cool')
      .setOrigin(0.5, 0.5)
      .setScrollFactor(0)
      .setBlendMode(Phaser.BlendModes.MULTIPLY)
      .setAlpha(0.42)
      .setDepth(DEPTH.MIST);

    // 3. God rays sweeping gently from upper-right sunlit arches onto boss
    this.rays = [];
    const rayConfigs = [
      { depth: DEPTH.RAYS_BACK, baseAlpha: 0.16, baseAngle: 30, swing: 4, duration: 7200, widthMul: 0.22 },
      { depth: DEPTH.RAYS_BACK, baseAlpha: 0.11, baseAngle: 22, swing: 3.5, duration: 9400, widthMul: 0.18 },
      { depth: DEPTH.RAYS_FRONT, baseAlpha: 0.06, baseAngle: 26, swing: 3, duration: 8600, widthMul: 0.15 },
    ];
    for (const cfg of rayConfigs) {
      const ray = this.add
        .image(0, 0, 'ray')
        .setOrigin(0.5, 0)
        .setBlendMode(Phaser.BlendModes.ADD)
        .setTint(0xffdfa8)
        .setAlpha(cfg.baseAlpha)
        .setAngle(cfg.baseAngle)
        .setScrollFactor(0.45)
        .setDepth(cfg.depth);
      this.rays.push({ sprite: ray, cfg });
    }

    // 4. Atmospheric dust emitters
    this._dustBackZone = new Phaser.Geom.Rectangle(0, 0, this.scale.width, this.scale.height);
    this.dustBack = this.add
      .particles(0, 0, 'px2', {
        frequency: 260,
        quantity: 1,
        lifespan: { min: 4500, max: 8000 },
        speedX: { min: -10, max: 14 },
        speedY: { min: -14, max: -4 },
        scale: { min: 0.6, max: 1.2 },
        alpha: { start: 0.34, end: 0 },
        tint: [0xf6d8a8, 0xe8b878],
        blendMode: Phaser.BlendModes.ADD,
        maxAliveParticles: 24,
        emitZone: { type: 'random', source: this._dustBackZone },
      })
      .setScrollFactor(0.65)
      .setDepth(DEPTH.DUST_BACK);

    this._dustFrontZone = new Phaser.Geom.Rectangle(0, 0, this.scale.width, this.scale.height);
    this.dustFront = this.add
      .particles(0, 0, 'px2', {
        frequency: 520,
        quantity: 1,
        lifespan: { min: 3500, max: 6500 },
        speedX: { min: -18, max: 22 },
        speedY: { min: -20, max: -6 },
        scale: { min: 1.2, max: 2.2 },
        alpha: { start: 0.28, end: 0 },
        tint: [0xffdfb0, 0xf2b574],
        blendMode: Phaser.BlendModes.ADD,
        maxAliveParticles: 10,
        emitZone: { type: 'random', source: this._dustFrontZone },
      })
      .setScrollFactor(1.15)
      .setDepth(DEPTH.DUST_FRONT);

    // 5. Background brazier glow halos
    this.bgHalos = BG_BRAZIER_FLAMES.map((_pt, index) =>
      this.add
        .image(0, 0, 'glow')
        .setOrigin(0.5, 0.5)
        .setBlendMode(Phaser.BlendModes.ADD)
        .setTint(0xff9a3c)
        .setAlpha(0.45)
        .setScrollFactor(0.35)
        .setDepth(DEPTH.HALO_BG)
        .setData('phase', index * 2.1)
    );

    // 6. Player & Boss Entities + VFX Engine (wired mutually)
    this.player = new PlayerEntity(this);
    this.boss = new BossEntity(this, null);
    this.vfx = new VfxEngine(this, this.boss);
    this.boss.vfx = this.vfx;

    // 7. Foreground framing animated braziers, flame halos, and warm floor pools
    this.fgLeft = this.add
      .sprite(0, 0, 'arena_fg_brazier_anim')
      .setOrigin(0.5, 1)
      .setVertexRoundMode('full')
      .setScrollFactor(1.35)
      .setDepth(DEPTH.FG)
      .play('brazier_burn');

    this.fgRight = this.add
      .sprite(0, 0, 'arena_fg_brazier_anim')
      .setOrigin(0.5, 1)
      .setFlipX(true)
      .setVertexRoundMode('full')
      .setScrollFactor(1.35)
      .setDepth(DEPTH.FG)
      .play({ key: 'brazier_burn', startFrame: 1 });

    this.fgHalos = [0, 1].map((index) =>
      this.add
        .image(0, 0, 'glow')
        .setOrigin(0.5, 0.5)
        .setBlendMode(Phaser.BlendModes.ADD)
        .setTint(0xff9a3c)
        .setAlpha(0.58)
        .setScrollFactor(1.35)
        .setDepth(DEPTH.HALO_FG)
        .setData('phase', index * 3.4 + 0.8)
    );

    this.fgFloorPools = [0, 1].map(() =>
      this.add
        .image(0, 0, 'glow')
        .setOrigin(0.5, 0.5)
        .setBlendMode(Phaser.BlendModes.ADD)
        .setTint(0xff7a2a)
        .setAlpha(0.24)
        .setScrollFactor(1.35)
        .setDepth(DEPTH.FG - 1)
    );

    // 8. Rising ember emitter sourced from bg + fg brazier flames
    const emberSource = {
      getRandomPoint: (point) => {
        if (this._emberSources.length === 0) {
          point.x = this.viewW * 0.5;
          point.y = this.viewH * 0.7;
          return point;
        }
        const pick = this._emberSources[Math.floor(Math.random() * this._emberSources.length)];
        point.x = pick.x + (Math.random() - 0.5) * pick.spreadX;
        point.y = pick.y + (Math.random() - 0.5) * pick.spreadY;
        return point;
      },
    };

    this.embers = this.add
      .particles(0, 0, 'px2', {
        frequency: 110,
        quantity: 1,
        lifespan: { min: 1400, max: 2800 },
        speedX: { min: -16, max: 16 },
        speedY: { min: -68, max: -28 },
        scale: { start: 1.3, end: 0.2 },
        alpha: { start: 0.95, end: 0 },
        color: [0xffe08a, 0xff8a2a, 0xc0361a],
        blendMode: Phaser.BlendModes.ADD,
        maxAliveParticles: 26,
        emitZone: { type: 'random', source: emberSource },
      })
      .setDepth(DEPTH.DUST_FRONT);

    // 9. Controlled screen flash overlay
    this.flashRect = this.add
      .rectangle(0, 0, this.scale.width, this.scale.height, 0xffffff, 0)
      .setOrigin(0, 0)
      .setScrollFactor(0)
      .setBlendMode(Phaser.BlendModes.ADD)
      .setDepth(DEPTH.FLASH);

    // 10. WebGL post-FX (vignette + bloom)
    if (this.isWebGL) {
      this.vignette = this.cameras.main.filters.external.addVignette(0.5, 0.55, 0.85, 0.35);
      const [bloom] = Phaser.Actions.AddEffectBloom(this.cameras.main, {
        threshold: 0.62,
        blurRadius: 4,
        blendAmount: this.bloomBaseline,
      });
      this.bloom = bloom;
    }

    this.layout(this.scale.gameSize);
    this._startRayTweens();

    this.scale.on(Phaser.Scale.Events.RESIZE, this._onResize);
    this.input.on(Phaser.Input.Events.POINTER_MOVE, this._onPointerMove);
    this.events.once(Phaser.Scenes.Events.SHUTDOWN, this._onShutdown);

    // Attach bridge so HUD/controls can drive stage actions
    attach(this);

    // Auto-replay recent party actions shortly after load (unless reduced motion)
    if (!this.reducedMotion && Array.isArray(REPLAY_AUTO) && REPLAY_AUTO.length > 0) {
      this._schedule(() => {
        if (this._destroyed || this._queue.length > 0) return;
        this._isAutoReplaying = true;
        this.onTicker?.('REPLAYING RECENT PARTY ACTIONS...');
        for (const action of REPLAY_AUTO) {
          this.enqueue(action);
        }
      }, 700);
    }
  }

  _startRayTweens() {
    for (const tween of this._rayTweens) {
      tween.remove();
    }
    this._rayTweens.length = 0;

    if (this.reducedMotion) {
      for (const { sprite, cfg } of this.rays) {
        sprite.setAngle(cfg.baseAngle).setAlpha(cfg.baseAlpha);
      }
      return;
    }

    for (const { sprite, cfg } of this.rays) {
      sprite.setAngle(cfg.baseAngle - cfg.swing).setAlpha(cfg.baseAlpha * 0.72);
      this._rayTweens.push(
        this.tweens.add({
          targets: sprite,
          angle: cfg.baseAngle + cfg.swing,
          alpha: cfg.baseAlpha * 1.15,
          duration: cfg.duration,
          ease: 'Sine.easeInOut',
          yoyo: true,
          repeat: -1,
        })
      );
    }
  }

  layout(gameSize) {
    const W = gameSize?.width ?? this.scale.width;
    const H = gameSize?.height ?? this.scale.height;
    this.viewW = W;
    this.viewH = H;

    // Background cover-fit with 8% sway margin, anchored bottom-center
    const bgFrame = this.textures.getFrame('arena_bg_colosseum');
    const bgNatW = bgFrame ? bgFrame.width : 1280;
    const bgNatH = bgFrame ? bgFrame.height : 720;
    const coverScale = Math.max((W * 1.08) / bgNatW, (H * 1.08) / bgNatH);
    const bgDispW = bgNatW * coverScale;
    const bgDispH = bgNatH * coverScale;
    const bgX = W * 0.5;
    const bgY = H + Math.max(H * 0.04, (bgDispH - H) * 0.16);

    this.bgSharp.setPosition(bgX, bgY).setScale(coverScale);
    this.bgBlur.setPosition(bgX, bgY).setScale(coverScale);

    const bgLeft = bgX - bgDispW * 0.5;
    const bgTop = bgY - bgDispH;
    const floorY = Math.min(H * 0.87, bgTop + bgDispH * FLOOR_Y_NORM);

    // Atmosphere layers
    this.mist.setPosition(W * 0.5, H * 0.5).setDisplaySize(W * 1.08, H * 1.08);
    this.gradeCool.setPosition(W * 0.5, H * 0.5).setDisplaySize(W + 16, H + 16);

    // God rays from upper-right sunlit arches
    this.rays.forEach(({ sprite, cfg }, index) => {
      sprite.setPosition(W * (0.90 - index * 0.085), -H * 0.08);
      sprite.setDisplaySize(Math.max(120, W * cfg.widthMul), H * 1.38);
    });

    // Dust zones
    const padX = W * 0.08;
    const padY = H * 0.08;
    this._dustBackZone.setTo(-padX, -padY, W + padX * 2, H + padY * 2);
    this._dustFrontZone.setTo(-padX, -padY, W + padX * 2, H + padY * 2);

    // Side-by-side crisp pixel sizing based on eisen_golem_p1_idle frame height (110)
    const golemFrame = this.textures.getFrame('eisen_golem_p1_idle');
    const golemNatH = golemFrame ? golemFrame.height : 110;

    let px = Math.max(1, Math.round((H * 0.50) / golemNatH));
    while (px > 1 && 82 * px > W * 0.42) {
      px -= 1;
    }

    const isNarrow = W < 640;
    const heroX = W * (isNarrow ? HERO_X_NORM_MOBILE : HERO_X_NORM_DESKTOP);
    const bossX = W * (isNarrow ? BOSS_X_NORM_MOBILE : BOSS_X_NORM_DESKTOP);

    this.player.layout({ x: heroX, floorY, px });
    this.player.setEquipment(this._equipment, { silent: true });
    this.boss.layout({ x: bossX, floorY, px });
    this.vfx.setMetrics({ px, floorY, width: W, height: H });

    // Background brazier halos
    const bgHaloSize = Math.max(88, Math.min(W, H) * 0.22);
    const emberSources = [];

    BG_BRAZIER_FLAMES.forEach(([nx, ny], index) => {
      const fx = bgLeft + nx * bgDispW;
      const fy = bgTop + ny * bgDispH;
      this.bgHalos[index].setPosition(fx, fy).setDisplaySize(bgHaloSize, bgHaloSize);
      emberSources.push({ x: fx, y: fy, spreadX: 16, spreadY: 10 });
    });

    // Foreground braziers (tucked slightly outward on narrow screens so mobile center stays clear)
    const fgFrame = this.textures.getFrame('arena_fg_brazier_anim');
    const fgNatW = fgFrame ? fgFrame.width : 43;
    const fgNatH = fgFrame ? fgFrame.height : 76;
    const fgScale = Math.max(1, Math.round((H * 0.34) / fgNatH));
    const fgDispW = fgNatW * fgScale;
    const fgDispH = fgNatH * fgScale;
    const fgOffsetX = isNarrow ? fgDispW * 0.10 : Math.min(W * 0.08, fgDispW * 0.58);
    const fgY = H + H * 0.05;

    this.fgLeft.setPosition(fgOffsetX, fgY).setScale(fgScale);
    this.fgRight.setPosition(W - fgOffsetX, fgY).setScale(fgScale);

    const fgFlameSize = Math.max(110, fgDispW * 1.45);
    const fgFlameY = fgY - fgDispH * 0.78;

    this.fgHalos[0].setPosition(fgOffsetX, fgFlameY).setDisplaySize(fgFlameSize, fgFlameSize);
    this.fgHalos[1].setPosition(W - fgOffsetX, fgFlameY).setDisplaySize(fgFlameSize, fgFlameSize);

    this.fgFloorPools[0].setPosition(fgOffsetX, fgY - fgDispH * 0.08).setDisplaySize(fgDispW * 2.1, fgDispW * 0.55);
    this.fgFloorPools[1].setPosition(W - fgOffsetX, fgY - fgDispH * 0.08).setDisplaySize(fgDispW * 2.1, fgDispW * 0.55);

    emberSources.push(
      { x: fgOffsetX, y: fgFlameY, spreadX: 20, spreadY: 10 },
      { x: W - fgOffsetX, y: fgFlameY, spreadX: 20, spreadY: 10 }
    );
    this._emberSources = emberSources;

    this.flashRect.setPosition(-24, -24).setSize(W + 48, H + 48);
  }

  _handlePointerMove(pointer) {
    if (this.reducedMotion) {
      this._pointerTargetX = 0;
      this._pointerTargetY = 0;
      return;
    }
    const nx = Phaser.Math.Clamp((pointer.x / Math.max(1, this.viewW)) * 2 - 1, -1, 1);
    const ny = Phaser.Math.Clamp((pointer.y / Math.max(1, this.viewH)) * 2 - 1, -1, 1);
    this._pointerTargetX = nx * this.viewW * 0.01;
    this._pointerTargetY = ny * this.viewH * 0.005;
  }

  update(time, delta) {
    if (this._destroyed) return;

    const rawFps = this.game?.loop?.actualFps || 60;
    this._fps = Phaser.Math.Linear(this._fps, rawFps, 0.12);

    // Camera parallax + slow idle sway
    let targetX = 0;
    let targetY = 0;
    if (!this.reducedMotion) {
      const swayX = Math.sin(time * 0.00045) * this.viewW * 0.005;
      const swayY = Math.cos(time * 0.00034) * this.viewH * 0.0025;
      targetX = this._pointerTargetX + swayX;
      targetY = this._pointerTargetY + swayY;
    }

    const lerpFactor = 1 - Math.exp(-delta * 0.004);
    this._camX = Phaser.Math.Linear(this._camX, targetX, lerpFactor);
    this._camY = Phaser.Math.Linear(this._camY, targetY, lerpFactor);
    this.cameras.main.setScroll(this._camX, this._camY);

    // Subtle organic brazier firelight flicker
    for (const halo of this.bgHalos) {
      const phase = halo.getData('phase') || 0;
      const flick = 0.42 + Math.sin(time * 0.0065 + phase) * 0.06 + Math.sin(time * 0.015 + phase * 2) * 0.03;
      halo.setAlpha(flick);
    }

    for (const halo of this.fgHalos) {
      const phase = halo.getData('phase') || 0;
      const flick = 0.56 + Math.sin(time * 0.008 + phase) * 0.08 + Math.sin(time * 0.019 + phase * 1.7) * 0.04;
      halo.setAlpha(flick);
    }

    this.player.update(time, delta);
    this.boss.update(time, delta);
    this.vfx.update(delta);
  }

  // --- Juice helpers ---

  hitStop(ms = 60) {
    if (this.reducedMotion || this._destroyed) return;

    this._clearTimer(this._hitStopTimer);
    this.tweens.pauseAll();

    this._hitStopTimer = this._schedule(() => {
      this._hitStopTimer = null;
      this.tweens.resumeAll();
    }, ms);
  }

  shake(ms = 140, intensity = 0.005) {
    if (this._destroyed) return;
    const actual = this.reducedMotion ? intensity * 0.25 : intensity;
    this.cameras.main.shake(ms, actual, true);
  }

  screenFlash(color = 0xffffff, alpha = 0.22, ms = 110) {
    if (this._destroyed) return;
    const cappedAlpha = this.reducedMotion ? Math.min(alpha, 0.15) : alpha;
    this.tweens.killTweensOf(this.flashRect);
    this.flashRect.setFillStyle(color, 1).setAlpha(cappedAlpha);
    this.tweens.add({
      targets: this.flashRect,
      alpha: 0,
      duration: ms,
      ease: 'Cubic.easeOut',
    });
  }

  setBloomBaseline(value) {
    this.bloomBaseline = value;
    if (this.isWebGL && this.bloom?.parallelFilters?.blend && this.postFx.bloom) {
      this.bloom.parallelFilters.blend.amount = value;
    }
  }

  bloomPulse(deltaAmount = 0.35, ms = 260) {
    if (!this.isWebGL || !this.bloom || !this.postFx.bloom || this.reducedMotion || this._destroyed) {
      return;
    }
    const blend = this.bloom.parallelFilters.blend;
    this.tweens.killTweensOf(blend);
    blend.amount = Math.min(1.6, this.bloomBaseline + deltaAmount);
    this.tweens.add({
      targets: blend,
      amount: this.bloomBaseline,
      duration: ms,
      ease: 'Cubic.easeOut',
    });
  }

  // --- Sequential action queue ---

  enqueue(payload) {
    if (this._destroyed || !payload) return;
    this._queue.push(payload);
    this._processQueue();
  }

  async _processQueue() {
    if (this._processing || this._destroyed) return;

    if (this._queue.length === 0) {
      if (this._isAutoReplaying) {
        this._isAutoReplaying = false;
        this.onTicker?.('');
      }
      return;
    }

    this._processing = true;
    const payload = this._queue.shift();

    try {
      await this._executeAction(payload);
    } catch (err) {
      console.error('ArenaStage action failed:', err);
    }

    if (this._destroyed) {
      this._processing = false;
      return;
    }

    await this._wait(180);
    this._processing = false;
    this._processQueue();
  }

  async _executeAction(payload) {
    const type = payload.type || 'hit';
    const cosmeticId = payload.cosmetic || this.activeCosmeticId;
    const head = this.boss.getHead();

    switch (type) {
      case 'hit': {
        const damage = payload.damage ?? DEFAULT_VALUES.hit;
        let impactPromise = null;
        let impactResult = null;

        await this.player.playAttackLunge(this.boss.getCenter().x, () => {
          impactPromise = this.vfx.playAttackVfx(cosmeticId, { isCrit: false });
          this.boss.hitFlash(70);
          this.boss.knockback();
          const bossHead = this.boss.getHead();
          this.vfx.spawnDamageNumber({
            x: bossHead.x + Phaser.Math.FloatBetween(-18, 18),
            y: bossHead.y,
            text: `-${damage}`,
            color: '#fff4d0',
            isCrit: false,
            actor: payload.actor || '',
          });
          impactResult = this.onImpact?.({ ...payload, type: 'hit', damage, cosmetic: cosmeticId });
        });

        if (impactPromise) await impactPromise;
        if (impactResult?.shouldPhase2) {
          await this.boss.toPhase2();
          this.onPhaseChange?.(2);
        } else if (impactResult?.shouldKill) {
          this.onDeath?.();
          await this.boss.death();
        }
        break;
      }

      case 'crit': {
        const damage = payload.damage ?? DEFAULT_VALUES.crit;
        let impactPromise = null;
        let impactResult = null;

        await this.player.playAttackLunge(this.boss.getCenter().x, () => {
          impactPromise = this.vfx.playAttackVfx(cosmeticId, { isCrit: true });
          this.boss.hitFlash(95);
          this.boss.knockback();
          const bossHead = this.boss.getHead();
          this.vfx.spawnDamageNumber({
            x: bossHead.x + Phaser.Math.FloatBetween(-16, 16),
            y: bossHead.y - 8,
            text: `${damage}!`,
            color: '#ffd24c',
            isCrit: true,
            actor: payload.actor || '',
          });
          impactResult = this.onImpact?.({ ...payload, type: 'crit', damage, cosmetic: cosmeticId });
        });

        if (impactPromise) await impactPromise;
        if (impactResult?.shouldPhase2) {
          await this.boss.toPhase2();
          this.onPhaseChange?.(2);
        } else if (impactResult?.shouldKill) {
          this.onDeath?.();
          await this.boss.death();
        }
        break;
      }

      case 'block': {
        const blocked = payload.damage ?? DEFAULT_VALUES.block;
        const heroCenter = this.player.getCenter();
        const heroBounds = this.player.getBounds();
        const heroHead = this.player.getHead();

        this.player.playBlockStance();
        this.vfx.spawnShieldDome(heroCenter.x, heroBounds.bottom);

        await this.boss.playAttack(heroCenter.x, () => {
          this.shake(140, 0.004);
          this.vfx.spawnDamageNumber({
            x: heroCenter.x,
            y: heroHead.y,
            text: `+${blocked} BLOCK`,
            color: '#9fe6ff',
            isCrit: false,
            actor: payload.actor || '',
          });
          this.onImpact?.({ ...payload, type: 'block', damage: blocked, cosmetic: cosmeticId });
        });
        break;
      }

      case 'boss_attack': {
        const damage = payload.damage ?? DEFAULT_VALUES.bossAttack;
        const heroCenter = this.player.getCenter();
        const heroHead = this.player.getHead();

        await this.boss.playAttack(heroCenter.x, () => {
          this.player.playHitRecoil();
          this.shake(190, 0.007);
          this.screenFlash(0xff6a2a, 0.22, 130);
          this.vfx.spawnDamageNumber({
            x: heroCenter.x,
            y: heroHead.y,
            text: `-${damage}`,
            color: '#ff8a7a',
            isCrit: false,
            actor: 'GOLEM',
          });
          this.onImpact?.({ ...payload, type: 'boss_attack', damage, cosmetic: cosmeticId });
        });
        break;
      }

      case 'armor_break': {
        this.hitStop(70);
        this.boss.playArmorBreak();
        this.shake(220, 0.008);
        this.screenFlash(0xffffff, 0.24, 140);
        this.bloomPulse(0.5, 360);
        this.vfx.spawnDamageNumber({
          x: head.x,
          y: head.y,
          text: 'ARMOR BREAK!',
          color: '#ff9a3c',
          isCrit: true,
          actor: payload.actor || '',
        });
        this.onImpact?.({ ...payload, type: 'armor_break' });
        break;
      }

      case 'phase2': {
        this.onImpact?.({ ...payload, type: 'phase2' });
        await this.boss.toPhase2();
        this.onPhaseChange?.(2);
        break;
      }

      case 'kill': {
        this.screenFlash(0xffc080, 0.30, 220);
        this.shake(340, 0.011);
        this.onImpact?.({ ...payload, type: 'kill' });
        this.onDeath?.();
        await this.boss.death();
        break;
      }

      case 'reset': {
        this.boss.reset();
        this.onStateReset?.();
        await this._wait(300);
        break;
      }

      default:
        break;
    }
  }

  // --- Controls API ---

  setPostFx({ bloom, rays, tiltShift } = {}) {
    if (typeof bloom === 'boolean') {
      this.postFx.bloom = bloom;
      if (this.isWebGL && this.bloom?.parallelFilters) {
        this.bloom.parallelFilters.active = bloom;
      }
    }

    if (typeof rays === 'boolean') {
      this.postFx.rays = rays;
      for (const { sprite } of this.rays) {
        sprite.setVisible(rays);
      }
    }

    if (typeof tiltShift === 'boolean') {
      this.postFx.tiltShift = tiltShift;
      if (this.isWebGL) {
        this.bgBlur.setVisible(tiltShift);
      }
    }
  }

  getPostFx() {
    return { ...this.postFx };
  }

  setCosmetic(id) {
    if (id && COSMETICS[id]) {
      this.activeCosmeticId = id;
    }
  }

  getCosmetic() {
    return this.activeCosmeticId;
  }

  setEquipment(eq = {}) {
    if (!eq || typeof eq !== 'object') return;
    this._equipment = { ...this._equipment, ...eq };
    this.player?.setEquipment(this._equipment);
  }

  getEquipment() {
    return this.player ? this.player.getEquipment() : { ...this._equipment };
  }

  getFps() {
    return Math.round(this._fps);
  }

  setReducedMotion(flag) {
    this.reducedMotion = Boolean(flag);
    if (this.reducedMotion) {
      this._pointerTargetX = 0;
      this._pointerTargetY = 0;
    }
    this._startRayTweens();
    this.boss?._startIdle?.();
  }

  _shutdown() {
    this._destroyed = true;
    this._queue.length = 0;

    for (const id of this._timers) {
      window.clearTimeout(id);
    }
    this._timers.clear();
    this._hitStopTimer = null;

    for (const tween of this._rayTweens) {
      tween.remove();
    }
    this._rayTweens.length = 0;

    if (this.tweens) {
      this.tweens.resumeAll();
      this.tweens.timeScale = 1;
    }

    this.scale.off(Phaser.Scale.Events.RESIZE, this._onResize);
    this.input.off(Phaser.Input.Events.POINTER_MOVE, this._onPointerMove);
    this._mql?.removeEventListener?.('change', this._onMotionChange);

    this.player?.destroy();
    this.boss?.destroy();
    this.vfx?.destroy();

    detach();
  }
}

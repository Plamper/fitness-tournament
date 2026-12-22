import Phaser from 'phaser';
import {
  DEPTH,
  ARMORS,
  WEAPONS,
  SHIELDS,
  SPRITESHEETS,
  BOSS_X_NORM_DESKTOP,
  BOSS_X_NORM_MOBILE,
  DEFAULT_EQUIPMENT,
  FLOOR_Y_NORM,
  BG_BRAZIER_FLAMES,
  DEFAULT_VALUES,
  REPLAY_AUTO,
} from './config.js';
import { createProceduralTextures, makeCrisp } from './textures.js';
import { COSMETICS } from './cosmetics.js';
import { PlayerEntity } from './PlayerEntity.js';
import { BossEntity } from './BossEntity.js';
import { VfxEngine } from './VfxEngine.js';
import {
  attach,
  detach,
  getBootstrapState,
  getLastSeenEventId,
  setLastSeenEventId,
} from './bridge.js';

const REPLAYABLE_EVENT_TYPES = new Set([
  'attack',
  'crit',
  'armor_break',
  'block',
  'cleanse',
  'kill',
  'phase_break',
]);

function mapBackendEventToAction(evt) {
  if (!evt || typeof evt !== 'object') return null;
  const rawType = String(evt.eventType || '').toLowerCase();
  if (!REPLAYABLE_EVENT_TYPES.has(rawType)) return null;

  let type = 'hit';
  if (rawType === 'crit' || evt.isCrit) type = 'crit';
  else if (rawType === 'armor_break') type = 'armor_break';
  else if (rawType === 'block') type = 'block';
  else if (rawType === 'cleanse') type = 'cleanse';
  else if (rawType === 'kill') type = 'kill';
  else if (rawType === 'phase_break') type = 'phase2';

  const fxId = typeof evt.fxId === 'string' && evt.fxId in COSMETICS ? evt.fxId : undefined;
  return {
    type,
    actor: evt.actorName || undefined,
    damage: Number(evt.damage) || undefined,
    block: Number(evt.block) || undefined,
    isCrit: Boolean(evt.isCrit),
    cosmetic: fxId,
    fxId,
    eventId: evt.id,
  };
}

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

    this.party = [];
    this.myHero = null;
    this._pendingRoster = null;
    this._nametagLayer = null;
    this._nametags = new Map();
    this._floorY = 0;
    this._px = 2;
    this._heroPx = 2;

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

    // 5b. Raid Party & Boss Entities + VFX Engine (wired mutually)
    this.boss = new BossEntity(this, null);
    this.vfx = new VfxEngine(this, this.boss);
    this.boss.vfx = this.vfx;

    const bootstrapState = getBootstrapState();
    if (bootstrapState?.boss) {
      this.boss.applyAuthoritativeState(bootstrapState.boss);
    }

    const initialRoster =
      Array.isArray(this._pendingRoster) && this._pendingRoster.length > 0
        ? this._pendingRoster
        : [{ name: 'YOU', points: 0, rank: 1, isMe: true, equipment: this._equipment }];
    this._pendingRoster = null;
    this.setParty(initialRoster);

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

    // Unseen-event replay on boot when backed by real D1 state;
    // standalone prototype fallback uses REPLAY_AUTO only when #arena-bootstrap is absent.
    const bootState = getBootstrapState();
    if (bootState) {
      const runId = bootState.runId;
      const latestEventId = Number(bootState.latestEventId) || 0;
      const lastSeen = getLastSeenEventId(runId);
      const events = Array.isArray(bootState.recentEvents) ? bootState.recentEvents : [];

      if (this.reducedMotion) {
        if (runId != null && latestEventId > 0) {
          setLastSeenEventId(runId, latestEventId);
        }
        window.ArenaStage?.syncState?.(bootState);
      } else {
        const unseen = events
          .filter((evt) => Number(evt?.id) > lastSeen && REPLAYABLE_EVENT_TYPES.has(String(evt?.eventType || '').toLowerCase()))
          .sort((a, b) => Number(a.id) - Number(b.id));
        const cap = lastSeen === 0 ? 3 : 8;
        const selected = unseen.slice(-cap);

        if (selected.length > 0) {
          const actions = selected.map(mapBackendEventToAction).filter(Boolean);
          if (actions.length > 0) {
            const dmgDelta = selected.reduce(
              (sum, evt) => sum + Math.max(0, Number(evt?.damage) || 0),
              0
            );
            const blkDelta = selected.reduce(
              (sum, evt) => sum + Math.max(0, Number(evt?.block) || 0),
              0
            );
            this._schedule(() => {
              if (this._destroyed || this._queue.length > 0) return;
              this._isAutoReplaying = true;
              this.onRewind?.(dmgDelta, blkDelta);
              this.onTicker?.('REPLAYING RECENT HITS...', { showSkip: true });
              for (const action of actions) {
                this.enqueue(action);
              }
            }, 550);
          } else if (runId != null && latestEventId > 0) {
            setLastSeenEventId(runId, latestEventId);
          }
        } else if (runId != null && latestEventId > 0) {
          setLastSeenEventId(runId, latestEventId);
        }
      }
    } else if (!this.reducedMotion && Array.isArray(REPLAY_AUTO) && REPLAY_AUTO.length > 0) {
      this._schedule(() => {
        if (this._destroyed || this._queue.length > 0) return;
        this._isAutoReplaying = true;
        this.onTicker?.('REPLAYING RECENT PARTY ACTIONS...', { showSkip: true });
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
    while (px > 1 && 116 * px > W * 0.44) {
      px -= 1;
    }

    const isNarrow = W < 640;
    const bossX = W * (isNarrow ? BOSS_X_NORM_MOBILE : BOSS_X_NORM_DESKTOP);

    this._floorY = floorY;
    this._px = px;
    this._heroPx = Math.max(1, px);

    this.boss.layout({ x: bossX, floorY, px });
    this._layoutParty();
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

  _normalizeEquipment(raw, fallbackIndex = 0, isMe = false) {
    if (isMe) {
      return {
        armor: this._equipment.armor && ARMORS[this._equipment.armor] ? this._equipment.armor : DEFAULT_EQUIPMENT.armor,
        weapon: this._equipment.weapon && WEAPONS[this._equipment.weapon] ? this._equipment.weapon : DEFAULT_EQUIPMENT.weapon,
        shield: this._equipment.shield && SHIELDS[this._equipment.shield] ? this._equipment.shield : DEFAULT_EQUIPMENT.shield,
      };
    }

    const armorIds = Object.keys(ARMORS);
    const weaponIds = Object.keys(WEAPONS);
    const shieldIds = Object.keys(SHIELDS);

    const defArmor = armorIds[fallbackIndex % armorIds.length] || DEFAULT_EQUIPMENT.armor;
    const defWeapon = weaponIds[(fallbackIndex * 3 + 1) % weaponIds.length] || DEFAULT_EQUIPMENT.weapon;
    const defShield = shieldIds[(fallbackIndex * 2 + 1) % shieldIds.length] || DEFAULT_EQUIPMENT.shield;

    return {
      armor: raw?.armor && ARMORS[raw.armor] ? raw.armor : defArmor,
      weapon: raw?.weapon && WEAPONS[raw.weapon] ? raw.weapon : defWeapon,
      shield: raw?.shield && SHIELDS[raw.shield] ? raw.shield : defShield,
    };
  }

  _assignRanks() {
    const ranked = [...this.party].sort((a, b) => {
      const dp = (b.meta.points || 0) - (a.meta.points || 0);
      if (dp !== 0) return dp;
      if (a.meta.isMe !== b.meta.isMe) return a.meta.isMe ? -1 : 1;
      return String(a.meta.name).localeCompare(String(b.meta.name));
    });
    ranked.forEach((hero, idx) => {
      hero.meta.rank = idx + 1;
    });
    return ranked;
  }

  setParty(roster) {
    const list =
      Array.isArray(roster) && roster.length > 0
        ? roster.slice(0, 11)
        : [{ name: 'YOU', points: 0, rank: 1, isMe: true, equipment: this._equipment }];

    if (!this.boss || !this.textures) {
      this._pendingRoster = list;
      return;
    }

    for (const hero of this.party) {
      hero.destroy();
    }
    this.party = [];
    this.myHero = null;

    list.forEach((entry, idx) => {
      const isMe = Boolean(entry?.isMe);
      const name = String(entry?.name || (isMe ? 'YOU' : `HERO ${idx + 1}`));
      const id =
        entry?.id ??
        `${name.toLowerCase().replace(/[^a-z0-9]+/g, '_')}_${idx}`;
      const equipment = this._normalizeEquipment(entry?.equipment, idx, isMe);

      const hero = new PlayerEntity(this, {
        id,
        name,
        isMe,
        points: Number(entry?.points) || 0,
        streak: Number(entry?.streak) || 0,
        rank: Number(entry?.rank) || idx + 1,
        goalMet: Boolean(entry?.goalMet),
        isWinner: Boolean(entry?.isWinner),
        isMvp: Boolean(entry?.isMvp ?? entry?.isWinner),
        isAggro: Boolean(entry?.isAggro),
        isSlayer: Boolean(entry?.isSlayer),
        isShieldwall: Boolean(entry?.isShieldwall),
        titleLabel: entry?.titleLabel ? String(entry.titleLabel) : '',
        equipment,
      });

      this.party.push(hero);
      if (isMe && !this.myHero) {
        this.myHero = hero;
      }
    });

    if (!this.myHero && this.party.length > 0) {
      this.myHero = this.party[0];
    }

    this._assignRanks();

    if (this._floorY > 0 && this.viewW > 0) {
      this._layoutParty();
    }
    this._rebuildNametags();
  }

  _layoutParty() {
    if (this.party.length === 0) return;

    const W = this.viewW;
    const H = this.viewH;
    const px = this._px;
    const heroPx = this._heroPx;
    const floorY = this._floorY;
    const isNarrow = W < 640;

    // Position heroes left-to-right dynamically by weekly boss contribution
    // so the highest contributors stand closest to the boss.
    const ranked = this._assignRanks();
    const rawPoints = ranked.map((p) => Math.max(0, p.meta.points || 0));
    const maxPts = Math.max(1, ...rawPoints);
    const minPts = rawPoints.length > 0 ? Math.min(...rawPoints) : 0;
    const ptsSpan = Math.max(1, maxPts - minPts);

    const minX = W * (isNarrow ? 0.08 : 0.10);
    const maxX = W * (isNarrow ? 0.55 : 0.57);
    const spanX = Math.max(1, maxX - minX);

    const N = ranked.length;
    const numLanes = N <= 2 ? 1 : N <= 6 ? 2 : 3;

    const canvasRect = this.game?.canvas?.getBoundingClientRect?.();
    const cssH = canvasRect?.height > 0 ? canvasRect.height : H;
    const maxSafeY = H - 36 * (H / cssH);

    const laneTop = floorY - 15 * px;
    const laneBot = Math.min(floorY + 13 * px, maxSafeY);
    const laneYs = [];
    if (numLanes === 1) {
      laneYs.push(Math.min(floorY, maxSafeY));
    } else {
      for (let l = 0; l < numLanes; l++) {
        const t = l / (numLanes - 1);
        laneYs.push(Math.round(laneTop + t * (laneBot - laneTop)));
      }
    }

    const minSep = (isNarrow ? 16 : 22) * heroPx;
    const lanes = Array.from({ length: numLanes }, () => []);

    ranked.forEach((hero, idx) => {
      const pts = Math.max(0, hero.meta.points || 0);
      const t = maxPts === minPts ? (N > 1 ? 1 - idx / (N - 1) : 1) : (pts - minPts) / ptsSpan;
      const rawX = minX + t * spanX;
      const laneIndex = idx % numLanes;
      lanes[laneIndex].push({ hero, x: rawX, y: laneYs[laneIndex] });
    });

    for (const lane of lanes) {
      if (lane.length <= 1) continue;
      lane.sort((a, b) => a.x - b.x);
      for (let pass = 0; pass < 3; pass++) {
        for (let i = 1; i < lane.length; i++) {
          const prev = lane[i - 1];
          const curr = lane[i];
          const gap = curr.x - prev.x;
          if (gap < minSep) {
            const push = (minSep - gap) * 0.5;
            prev.x = Math.max(minX, prev.x - push);
            curr.x = Math.min(maxX, curr.x + push);
          }
        }
        for (let i = lane.length - 2; i >= 0; i--) {
          const curr = lane[i];
          const next = lane[i + 1];
          if (next.x - curr.x < minSep) {
            curr.x = Math.max(minX, next.x - minSep);
          }
        }
      }
    }

    for (const lane of lanes) {
      for (const item of lane) {
        item.hero.layout({
          x: Math.round(item.x),
          floorY: Math.round(item.y),
          px: heroPx,
        });
      }
    }

    this.party.sort((a, b) => a.baseY - b.baseY || a.baseX - b.baseX);
    this.party.forEach((hero, i) => {
      hero.setDepthBase(DEPTH.HERO + i * 0.12);
    });

    this._syncNametags();
  }

  _rebuildNametags() {
    const layer = document.getElementById('arena-nametags');
    this._nametagLayer = layer;
    this._nametags.clear();
    if (!layer) return;

    layer.textContent = '';

    const cssW = this.game?.canvas?.getBoundingClientRect?.().width || this.viewW;
    const isDense = this.party.length >= 7 && cssW < 560;
    const maxContribution = Math.max(1, ...this.party.map((h) => Math.max(0, h.meta.points || 0)));

    for (let i = 0; i < this.party.length; i++) {
      const hero = this.party[i];
      const el = document.createElement('div');
      el.className = 'arena-nametag';

      const isMvp = Boolean(hero.meta.isMvp || (hero.meta.rank === 1 && hero.meta.points > 0));
      if (hero.meta.isMe) el.classList.add('is-me');
      if (isMvp) el.classList.add('is-leader');
      if (hero.meta.isAggro) el.classList.add('is-aggro');
      if (isDense) el.classList.add('is-dense');

      const fullName = String(hero.meta.name || 'YOU');
      const row = document.createElement('span');
      row.className = 'nt-row';

      if (isMvp) {
        const crownEl = document.createElement('span');
        crownEl.className = 'nt-crown';
        crownEl.textContent = '♛';
        crownEl.setAttribute('aria-label', 'MVP');
        row.appendChild(crownEl);
      }

      const nameEl = document.createElement('span');
      nameEl.className = 'nt-name';
      nameEl.textContent = isDense ? fullName.slice(0, 6) : fullName;
      row.appendChild(nameEl);

      if (hero.meta.isSlayer) {
        const slayerEl = document.createElement('span');
        slayerEl.className = 'nt-badge nt-slayer';
        slayerEl.textContent = '⚔';
        slayerEl.title = 'Slayer';
        row.appendChild(slayerEl);
      }
      if (hero.meta.isShieldwall) {
        const shieldEl = document.createElement('span');
        shieldEl.className = 'nt-badge nt-shieldwall';
        shieldEl.textContent = '🛡';
        shieldEl.title = 'Shieldwall';
        row.appendChild(shieldEl);
      }

      const ptsEl = document.createElement('span');
      ptsEl.className = 'nt-pts';
      ptsEl.textContent = Math.max(0, Math.round(hero.meta.points || 0)).toLocaleString('en-US');
      row.appendChild(ptsEl);

      if (hero.meta.isAggro) {
        const aggroEl = document.createElement('span');
        aggroEl.className = 'nt-aggro';
        aggroEl.textContent = 'AGGRO';
        row.appendChild(aggroEl);
      }

      el.appendChild(row);

      if (!isDense && hero.meta.titleLabel) {
        const titleEl = document.createElement('span');
        titleEl.className = 'nt-title';
        titleEl.textContent = hero.meta.titleLabel;
        el.appendChild(titleEl);
      }

      const bar = document.createElement('span');
      bar.className = 'nt-bar';
      const fill = document.createElement('span');
      fill.className = 'nt-fill';
      const pct = Math.min(100, Math.max(0, ((hero.meta.points || 0) / maxContribution) * 100));
      fill.style.width = `${pct.toFixed(1)}%`;
      bar.appendChild(fill);
      el.appendChild(bar);

      const zIndex = hero.meta.isMe ? 30 : 10 + i;
      el.style.zIndex = String(zIndex);

      layer.appendChild(el);
      const w = el.offsetWidth || 64;
      const h = el.offsetHeight || 20;
      this._nametags.set(hero, {
        el,
        nameEl,
        fullName,
        dense: isDense,
        zIndex,
        w,
        h,
      });
    }

    if (document.fonts && typeof document.fonts.ready?.then === 'function') {
      document.fonts.ready.then(() => {
        if (this._destroyed) return;
        for (const entry of this._nametags.values()) {
          entry.w = entry.el.offsetWidth || entry.w;
          entry.h = entry.el.offsetHeight || entry.h;
        }
        this._syncNametags();
      });
    }

    this._syncNametags();
  }

  _syncNametags() {
    const layer = this._nametagLayer || document.getElementById('arena-nametags');
    if (!layer || this._nametags.size === 0) return;
    this._nametagLayer = layer;

    const canvas = this.game?.canvas;
    if (!canvas) return;

    const canvasRect = canvas.getBoundingClientRect();
    const layerRect = layer.getBoundingClientRect();
    if (canvasRect.width <= 0 || canvasRect.height <= 0) return;

    const scaleX = canvasRect.width / Math.max(1, this.scale.width);
    const scaleY = canvasRect.height / Math.max(1, this.scale.height);
    const offsetX = canvasRect.left - layerRect.left;
    const offsetY = canvasRect.top - layerRect.top;

    const cam = this.cameras.main;
    const scrollX = cam.scrollX;
    const scrollY = cam.scrollY;
    const isDense = this.party.length >= 7 && canvasRect.width < 560;
    const layerW = layerRect.width || canvasRect.width;
    const topSafeY = canvasRect.width < 560 ? 54 : 64;
    const edgePad = 4;

    const items = [];
    for (let i = 0; i < this.party.length; i++) {
      const hero = this.party[i];
      const entry = this._nametags.get(hero);
      if (!entry) continue;

      if (entry.dense !== isDense) {
        entry.dense = isDense;
        entry.el.classList.toggle('is-dense', isDense);
        entry.nameEl.textContent = isDense
          ? entry.fullName.slice(0, 6)
          : entry.fullName;
        entry.w = entry.el.offsetWidth || entry.w || 64;
        entry.h = entry.el.offsetHeight || entry.h || 20;
      }

      const head = hero.getHeadScreenPoint();
      const rawX = offsetX + (head.x - scrollX) * scaleX;
      const halfW = entry.w * 0.5;
      const cssX = Phaser.Math.Clamp(rawX, edgePad + halfW, Math.max(edgePad + halfW, layerW - edgePad - halfW));
      const cssY = offsetY + (head.y - scrollY) * scaleY - 6;

      items.push({
        hero,
        entry,
        idx: i,
        x: cssX,
        y: cssY,
        w: entry.w,
        h: entry.h,
      });
    }

    // Greedy 2D de-overlap: keep `isMe` and front-most / highest-ranked tags anchored cleanly,
    // and step colliding neighbor tags monotonically upward so 0 tags overlap even with 11 players on mobile.
    const ordered = [...items].sort((a, b) => {
      const meDiff = (b.hero.meta.isMe ? 1 : 0) - (a.hero.meta.isMe ? 1 : 0);
      if (meDiff !== 0) return meDiff;
      const yDiff = b.y - a.y;
      if (Math.abs(yDiff) > 4) return yDiff;
      return (b.hero.meta.points || 0) - (a.hero.meta.points || 0);
    });

    const placed = [];
    const gapX = 3;
    const gapY = 3;

    for (const item of ordered) {
      let cx = item.x;
      let bottom = item.y;
      const halfW = item.w * 0.5;
      const h = item.h;

      const overlapsAny = (testX, testBottom) => {
        const left = testX - halfW;
        const right = testX + halfW;
        const top = testBottom - h;
        const bot = testBottom;
        for (let j = 0; j < placed.length; j++) {
          const p = placed[j];
          if (
            left < p.right + gapX &&
            right > p.left - gapX &&
            top < p.bot + gapY &&
            bot > p.top - gapY
          ) {
            return p;
          }
        }
        return null;
      };

      let guard = 0;
      let blocker = overlapsAny(cx, bottom);
      while (blocker && guard < 16) {
        guard += 1;
        // Step strictly above blocker's top minus gapY so the blocker is immediately cleared.
        const nextBottom = blocker.top - gapY;
        if (nextBottom - h >= topSafeY) {
          bottom = nextBottom;
        } else {
          // Near top HUD ceiling: try shifting horizontally to an open pocket
          const shiftRight = Math.min(layerW - edgePad - halfW, blocker.right + halfW + gapX);
          const shiftLeft = Math.max(edgePad + halfW, blocker.left - halfW - gapX);
          if (!overlapsAny(shiftRight, bottom)) {
            cx = shiftRight;
            break;
          }
          if (!overlapsAny(shiftLeft, bottom)) {
            cx = shiftLeft;
            break;
          }
          bottom = Math.max(topSafeY + h, nextBottom);
          break;
        }
        blocker = overlapsAny(cx, bottom);
      }

      placed.push({
        left: cx - halfW,
        right: cx + halfW,
        top: bottom - h,
        bot: bottom,
      });

      item.entry.el.style.transform = `translate3d(${cx.toFixed(1)}px, ${bottom.toFixed(1)}px, 0) translate(-50%, -100%)`;

      const nextZ = item.hero.meta.isMe ? 30 : 10 + item.idx;
      if (item.entry.zIndex !== nextZ) {
        item.entry.zIndex = nextZ;
        item.entry.el.style.zIndex = String(nextZ);
      }
    }
  }

  _resolveActorHero(actorName) {
    if (actorName && typeof actorName === 'string') {
      const needle = actorName.trim().toLowerCase();
      if (needle) {
        const match = this.party.find(
          (h) => String(h.meta.name || '').trim().toLowerCase() === needle
        );
        if (match) return match;
      }
    }
    return this.myHero || this.party[0] || null;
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

    for (const hero of this.party) {
      hero.update(time, delta);
    }
    this.boss.update(time, delta);
    this.vfx.update(delta);
    this._syncNametags();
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

  skipReplay() {
    this._queue.length = 0;
    this._isAutoReplaying = false;
    this.onTicker?.('', { showSkip: false });

    const bootState = getBootstrapState();
    if (bootState) {
      if (bootState.runId != null && bootState.latestEventId != null) {
        setLastSeenEventId(bootState.runId, bootState.latestEventId);
      }
      window.ArenaStage?.syncState?.(bootState);
    }
  }

  syncBossState(bossData) {
    if (!bossData) return;
    this.boss?.applyAuthoritativeState?.(bossData);
  }

  async _processQueue() {
    if (this._processing || this._destroyed) return;

    if (this._queue.length === 0) {
      if (this._isAutoReplaying) {
        this._isAutoReplaying = false;
        this.onTicker?.('', { showSkip: false });
        const bootState = getBootstrapState();
        if (bootState) {
          if (bootState.runId != null && bootState.latestEventId != null) {
            setLastSeenEventId(bootState.runId, bootState.latestEventId);
          }
          window.ArenaStage?.syncState?.(bootState);
        }
      }
      return;
    }

    this._processing = true;
    const payload = this._queue.shift();

    try {
      await this._executeAction(payload);
    } catch (err) {
      console.error('ArenaStage action failed:', err);
    } finally {
      try {
        payload?._onSettled?.();
      } catch (err) {
        console.warn('ArenaStage _onSettled failed:', err);
      }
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
        const actorHero = this._resolveActorHero(payload.actor);
        let impactPromise = null;
        let impactResult = null;

        const onHitImpact = () => {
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
        };

        if (actorHero) {
          await actorHero.playAttackLunge(this.boss.getCenter().x, onHitImpact);
        } else {
          onHitImpact();
        }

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
        const actorHero = this._resolveActorHero(payload.actor);
        let impactPromise = null;
        let impactResult = null;

        const onCritImpact = () => {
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
        };

        if (actorHero) {
          await actorHero.playAttackLunge(this.boss.getCenter().x, onCritImpact);
        } else {
          onCritImpact();
        }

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
        const blocked = payload.block ?? payload.damage ?? DEFAULT_VALUES.block;
        const targetHero = this._resolveActorHero(payload.actor);
        if (!targetHero) break;
        const heroCenter = targetHero.getCenter();
        const heroBounds = targetHero.getBounds();
        const heroHead = targetHero.getHead();

        targetHero.playBlockStance();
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
          this.onImpact?.({ ...payload, type: 'block', damage: blocked, block: blocked, cosmetic: cosmeticId });
        });
        break;
      }

      case 'cleanse': {
        const healAmount = Number(payload.damage ?? payload.block) || 250;
        const targetHero = this._resolveActorHero(payload.actor);
        const cx = targetHero ? targetHero.getCenter().x : this.viewW * 0.35;
        const cy = targetHero ? targetHero.getHead().y : this._floorY - 60;
        this.screenFlash(0x52d69c, 0.14, 180);
        this.vfx.sparkEmitter?.updateConfig?.({
          speed: { min: 45, max: 130 },
          gravityY: -120,
          color: [0xa8ffd8, 0x52d69c, 0x2f9e6f],
          scale: { start: Math.max(1, this._px * 0.5), end: 0 },
          lifespan: { min: 340, max: 620 },
        });
        this.vfx.sparkEmitter?.explode?.(20, cx, cy + 28);
        this.vfx.spawnDamageNumber({
          x: cx,
          y: cy,
          text: `+${healAmount} HEAL`,
          color: '#7ef0be',
          isCrit: false,
          actor: payload.actor || '',
        });
        this.onImpact?.({ ...payload, type: 'cleanse', damage: healAmount });
        await this._wait(260);
        break;
      }

      case 'boss_attack': {
        const damage = payload.damage ?? DEFAULT_VALUES.bossAttack;
        const targetHero = this.myHero || this.party[0];
        if (!targetHero) break;
        const heroCenter = targetHero.getCenter();
        const heroHead = targetHero.getHead();

        await this.boss.playAttack(heroCenter.x, () => {
          const slamX = this.boss.sprite.x - this.boss.dispW * 0.42;
          targetHero.playHitRecoil();
          for (const hero of this.party) {
            if (hero === targetHero) continue;
            if (Math.abs(hero.baseX - slamX) <= 120) {
              hero.playHitRecoil();
            }
          }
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
    this.myHero?.setEquipment(this._equipment);
  }

  getEquipment() {
    return this.myHero ? this.myHero.getEquipment() : { ...this._equipment };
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

    for (const hero of this.party) {
      hero.destroy();
    }
    this.party = [];
    this.myHero = null;
    this._nametags.clear();
    if (this._nametagLayer) {
      this._nametagLayer.textContent = '';
      this._nametagLayer = null;
    }
    this.boss?.destroy();
    this.vfx?.destroy();

    detach();
  }
}

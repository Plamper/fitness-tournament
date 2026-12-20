import Phaser from 'phaser';
import { DEPTH, CORE_NORM_P1, CORE_NORM_P2 } from './config.js';

/**
 * Plain class (not a Container) so boss layers interleave cleanly
 * with particles, rays, debris, and hit FX across scene depths.
 */
export class BossEntity {
  constructor(scene, vfx) {
    this.scene = scene;
    this.vfx = vfx;
    this.isWebGL = scene.renderer.type === Phaser.WEBGL;

    this.phase = 1;
    this.dead = false;
    this.transitioning = false;
    this.destroyed = false;

    this.baseX = 0;
    this.baseY = 0;
    this.px = 2;
    this.dispW = 0;
    this.dispH = 0;
    this.baseScale = 1;

    this.rimBaseAlpha = 0.34;
    this.coreBaseAlpha = 0.65;
    this.coreBaseScaleX = 1;
    this.coreBaseScaleY = 1;
    this.coreSizeMul = 1;
    this.shadowBaseScaleX = 1;
    this.shadowBaseScaleY = 1;

    this._motion = {
      bob: 0,
      shift: 0,
      knock: 0,
      shadowBreath: 1,
      corePulse: 1,
    };

    this._idleTweens = [];
    this._actionTweens = [];
    this._flashTimer = null;
    this._timers = new Set();

    // Ground contact shadow (glow tinted black in WebGL; hidden in Canvas since tint is WebGL-only)
    this.shadow = scene.add
      .image(0, 0, 'glow')
      .setOrigin(0.5, 0.5)
      .setTint(0x000000)
      .setAlpha(0.58)
      .setDepth(DEPTH.SHADOW)
      .setVisible(this.isWebGL);

    // Blurred additive rim copy ONLY — the main sprite NEVER gets a filter
    this.rim = scene.add
      .image(0, 0, 'eisen_golem_p1')
      .setOrigin(0.5, 1)
      .setTint(0xff8a2a)
      .setBlendMode(Phaser.BlendModes.ADD)
      .setAlpha(this.rimBaseAlpha)
      .setDepth(DEPTH.RIM)
      .setVisible(this.isWebGL);

    if (this.isWebGL) {
      this.rim.enableFilters();
      this.rim.filters.internal.addBlur(0, 2, 2, 1).setPaddingOverride(null);
    }

    // Crisp pixel-art hero sprite — NO filters ever
    this.sprite = scene.add
      .image(0, 0, 'eisen_golem_p1')
      .setOrigin(0.5, 1)
      .setVertexRoundMode('full')
      .setDepth(DEPTH.BOSS);

    // Molten chest core glow
    this.core = scene.add
      .image(0, 0, 'glow')
      .setOrigin(0.5, 0.5)
      .setBlendMode(Phaser.BlendModes.ADD)
      .setTint(0xffa040)
      .setAlpha(this.coreBaseAlpha)
      .setDepth(DEPTH.CORE);

    // Phase 2 rising warm ember aura
    this._auraZoneRect = new Phaser.Geom.Rectangle(-40, -120, 80, 120);
    this.aura = scene.add
      .particles(0, 0, 'px2', {
        emitting: false,
        frequency: 85,
        quantity: 1,
        lifespan: { min: 900, max: 1650 },
        speedX: { min: -16, max: 16 },
        speedY: { min: -58, max: -24 },
        scale: { start: 1.5, end: 0.25 },
        alpha: { start: 0.92, end: 0 },
        color: [0xffe08a, 0xff7a2a, 0xc0201a],
        blendMode: Phaser.BlendModes.ADD,
        maxAliveParticles: 24,
        emitZone: {
          type: 'random',
          source: this._auraZoneRect,
        },
      })
      .setDepth(DEPTH.CORE);
  }

  _schedule(fn, delayMs) {
    const id = window.setTimeout(() => {
      this._timers.delete(id);
      if (!this.destroyed) {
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

  _stopIdle() {
    for (const tween of this._idleTweens) {
      tween.remove();
    }
    this._idleTweens.length = 0;
  }

  _stopActionTweens() {
    for (const tween of this._actionTweens) {
      tween.remove();
    }
    this._actionTweens.length = 0;
  }

  _trackActionTween(tween) {
    this._actionTweens.push(tween);
    return tween;
  }

  _getNativeSize(key) {
    const frame = this.scene.textures.getFrame(key);
    return {
      width: frame ? frame.width : 1,
      height: frame ? frame.height : 1,
    };
  }

  _applySizing() {
    const p1 = this._getNativeSize('eisen_golem_p1');
    const targetH = p1.height * this.px;
    const currentKey = this.phase === 2 ? 'eisen_golem_p2' : 'eisen_golem_p1';
    const cur = this._getNativeSize(currentKey);

    this.baseScale = targetH / cur.height;
    this.dispW = cur.width * this.baseScale;
    this.dispH = targetH;

    this.sprite.setScale(this.baseScale);
    this.rim.setScale(this.baseScale * 1.035);

    this.shadow.setDisplaySize(1.12 * this.dispW, 0.20 * this.dispW);
    this.shadowBaseScaleX = this.shadow.scaleX;
    this.shadowBaseScaleY = this.shadow.scaleY;

    const coreBaseDim = this.dispW * (this.phase === 2 ? 0.56 : 0.36);
    this.core.setDisplaySize(coreBaseDim, coreBaseDim);
    this.coreBaseScaleX = this.core.scaleX;
    this.coreBaseScaleY = this.core.scaleY;

    this._auraZoneRect.setTo(
      -this.dispW * 0.42,
      -this.dispH * 0.92,
      this.dispW * 0.84,
      this.dispH * 0.86
    );
    this.aura.setPosition(this.baseX, this.baseY);
  }

  _startIdle() {
    this._stopIdle();
    if (this.dead) return;

    const reduced = Boolean(this.scene.reducedMotion);

    if (reduced) {
      this._motion.bob = 0;
      this._motion.shift = 0;
      this._motion.shadowBreath = 1;
      this._motion.corePulse = 1;
      return;
    }

    // Stepped 1-art-pixel vertical bob
    this._motion.bob = 0;
    this._idleTweens.push(
      this.scene.tweens.add({
        targets: this._motion,
        bob: -this.px,
        duration: 1400,
        ease: 'Stepped',
        easeParams: [1],
        yoyo: true,
        repeat: -1,
      })
    );

    // Subtle +-1 art-pixel horizontal weight shift
    this._motion.shift = -this.px;
    this._idleTweens.push(
      this.scene.tweens.add({
        targets: this._motion,
        shift: { from: -this.px, to: this.px },
        duration: 3200,
        ease: 'Stepped',
        easeParams: [2],
        yoyo: true,
        repeat: -1,
      })
    );

    // Smooth shadow & core breathing
    this._motion.shadowBreath = 1;
    this._idleTweens.push(
      this.scene.tweens.add({
        targets: this._motion,
        shadowBreath: { from: 1, to: 0.94 },
        duration: 1400,
        ease: 'Sine.easeInOut',
        yoyo: true,
        repeat: -1,
      })
    );

    this._motion.corePulse = 0.88;
    this._idleTweens.push(
      this.scene.tweens.add({
        targets: this._motion,
        corePulse: { from: 0.88, to: 1.15 },
        duration: 1150,
        ease: 'Sine.easeInOut',
        yoyo: true,
        repeat: -1,
      })
    );
  }

  _getCoreOffset() {
    const norm = this.phase === 2 ? CORE_NORM_P2 : CORE_NORM_P1;
    const nx = norm[0];
    const ny = norm[1];
    return {
      x: (nx - 0.5) * this.dispW,
      y: (ny - 1.0) * this.dispH,
    };
  }

  _syncTransforms() {
    const sx = this.baseX + this._motion.shift + this._motion.knock;
    const sy = this.baseY + this._motion.bob;

    this.sprite.setPosition(sx, sy);

    // Keep rim glow slightly centered around the sprite silhouette
    const rimYOffset = this.dispH * 0.0175;
    this.rim.setPosition(sx, sy + rimYOffset);

    this.shadow.setPosition(this.baseX + this._motion.shift * 0.45 + this._motion.knock * 0.65, this.baseY - 2);
    this.shadow.setScale(
      this.shadowBaseScaleX * this._motion.shadowBreath,
      this.shadowBaseScaleY * this._motion.shadowBreath
    );

    const coreOff = this._getCoreOffset();
    this.core.setPosition(sx + coreOff.x, sy + coreOff.y);
    this.aura.setPosition(sx, sy);
  }

  layout({ x, floorY, px }) {
    this.baseX = x;
    this.baseY = floorY;
    this.px = px;

    this._applySizing();
    this._syncTransforms();
    this._startIdle();
  }

  getCenter() {
    return {
      x: this.sprite.x,
      y: this.sprite.y - this.dispH * 0.52,
    };
  }

  getHead() {
    return {
      x: this.sprite.x,
      y: this.sprite.y - this.dispH * 0.86,
    };
  }

  getCorePos() {
    const off = this._getCoreOffset();
    return {
      x: this.sprite.x + off.x,
      y: this.sprite.y + off.y,
    };
  }

  getBounds() {
    return this.sprite.getBounds();
  }

  getPhase() {
    return this.phase;
  }

  isDead() {
    return this.dead;
  }

  getCurrentTextureKey() {
    return this.sprite.texture.key;
  }

  hitFlash(durationMs = 70) {
    if (this.destroyed) return;

    this._clearTimer(this._flashTimer);
    this._flashTimer = null;

    if (this.isWebGL) {
      this.sprite.setTint(0xffffff).setTintMode(Phaser.TintModes.FILL);
    } else if (!this.dead) {
      this.sprite.setAlpha(0.72);
    }

    this._flashTimer = this._schedule(() => {
      this._flashTimer = null;
      if (this.transitioning) return;
      if (this.isWebGL) {
        this.sprite.clearTint();
      } else if (!this.dead) {
        this.sprite.setAlpha(1);
      }
    }, durationMs);
  }

  knockback() {
    if (this.destroyed || this.dead || this.scene.reducedMotion) return;

    this.scene.tweens.killTweensOf(this._motion, 'knock');
    this._motion.knock = 3 * this.px;
    this._syncTransforms();

    const tween = this.scene.tweens.add({
      targets: this._motion,
      knock: 0,
      duration: 210,
      ease: 'Back.easeOut',
      onUpdate: () => this._syncTransforms(),
    });
    this._trackActionTween(tween);
  }

  playArmorBreak() {
    if (this.destroyed) return;
    this.hitFlash(105);
    const center = this.getCenter();
    this.vfx?.spawnDebris?.(center.x, center.y, 18);
  }

  toPhase2() {
    if (this.phase === 2 || this.dead || this.destroyed) {
      return Promise.resolve();
    }

    this.transitioning = true;
    this.scene.hitStop?.(90);
    this.hitFlash(220);
    this.scene.shake?.(260, 0.009);

    return new Promise((resolve) => {
      this._schedule(() => {
        if (this.dead) {
          this.transitioning = false;
          resolve();
          return;
        }

        this.phase = 2;
        this.sprite.setTexture('eisen_golem_p2');
        this.rim.setTexture('eisen_golem_p2');
        this.rim.setTint(0xff5a1a);
        this.rimBaseAlpha = 0.58;
        this.rim.setAlpha(this.rimBaseAlpha);

        this.core.setTint(0xff6a1a);
        this.coreBaseAlpha = 0.92;
        this.coreSizeMul = 1.25;

        this._applySizing();
        this._syncTransforms();

        this.aura.start();
        this.aura.explode(14, 0, -this.dispH * 0.5);

        this.scene.setBloomBaseline?.(0.72);
        this.scene.bloomPulse?.(1.0, 420);

        if (this.isWebGL) {
          this.sprite.clearTint();
        } else {
          this.sprite.setAlpha(1);
        }

        this.transitioning = false;
        this._schedule(() => resolve(), 220);
      }, 220);
    });
  }

  death() {
    if (this.dead || this.destroyed) {
      return Promise.resolve();
    }

    this.dead = true;
    this.transitioning = false;
    this._stopIdle();
    this.hitFlash(140);

    const center = this.getCenter();
    this.vfx?.spawnDebris?.(center.x, center.y, 40, { isDeath: true });
    this.aura.explode(24, 0, -this.dispH * 0.5);
    this.aura.stop();

    // Slow-mo tween clock briefly; real timeout guarantees restoration
    this.scene.tweens.timeScale = 0.35;
    this._schedule(() => {
      this.scene.tweens.timeScale = 1;
    }, 500);

    return new Promise((resolve) => {
      const fadeTween = this.scene.tweens.add({
        targets: [this.sprite, this.rim, this.core, this.shadow, this.aura],
        alpha: 0,
        duration: 600,
        ease: 'Quad.easeIn',
        onComplete: () => resolve(),
      });
      // Run fade/collapse smoothly so it finishes on time even while slow-mo eases in
      fadeTween.setTimeScale(1 / 0.35);
      this._trackActionTween(fadeTween);

      const squashTween = this.scene.tweens.add({
        targets: this.sprite,
        scaleY: this.baseScale * 0.82,
        duration: 600,
        ease: 'Quad.easeOut',
      });
      squashTween.setTimeScale(1 / 0.35);
      this._trackActionTween(squashTween);

      const rimSquashTween = this.scene.tweens.add({
        targets: this.rim,
        scaleY: this.baseScale * 1.035 * 0.82,
        duration: 600,
        ease: 'Quad.easeOut',
      });
      rimSquashTween.setTimeScale(1 / 0.35);
      this._trackActionTween(rimSquashTween);
    });
  }

  reset() {
    if (this.destroyed) return;

    for (const id of this._timers) {
      window.clearTimeout(id);
    }
    this._timers.clear();
    this._flashTimer = null;

    this._stopIdle();
    this._stopActionTweens();
    this.scene.tweens.timeScale = 1;

    this.phase = 1;
    this.dead = false;
    this.transitioning = false;

    this._motion.bob = 0;
    this._motion.shift = 0;
    this._motion.knock = 0;
    this._motion.shadowBreath = 1;
    this._motion.corePulse = 1;

    this.sprite.clearTint().setTexture('eisen_golem_p1');
    this.rim.setTexture('eisen_golem_p1').setTint(0xff8a2a);
    this.rimBaseAlpha = 0.34;
    this.core.setTint(0xffa040);
    this.coreBaseAlpha = 0.65;
    this.coreSizeMul = 1;

    this.aura.stop(true);
    this.scene.setBloomBaseline?.(0.55);

    this._applySizing();
    this._syncTransforms();

    this.sprite.setAlpha(0);
    this.rim.setAlpha(0);
    this.core.setAlpha(0);
    this.shadow.setAlpha(0);
    this.aura.setAlpha(1);

    this._trackActionTween(
      this.scene.tweens.add({
        targets: this.sprite,
        alpha: 1,
        duration: 300,
        ease: 'Sine.easeOut',
      })
    );
    this._trackActionTween(
      this.scene.tweens.add({
        targets: this.rim,
        alpha: this.rimBaseAlpha,
        duration: 300,
        ease: 'Sine.easeOut',
      })
    );
    this._trackActionTween(
      this.scene.tweens.add({
        targets: this.core,
        alpha: this.coreBaseAlpha,
        duration: 300,
        ease: 'Sine.easeOut',
      })
    );
    this._trackActionTween(
      this.scene.tweens.add({
        targets: this.shadow,
        alpha: 0.58,
        duration: 300,
        ease: 'Sine.easeOut',
      })
    );

    this._startIdle();
  }

  update(time, _dtMs) {
    if (this.destroyed) return;

    this._syncTransforms();

    if (this.dead) return;

    const pulse = this._motion.corePulse;
    const flicker = 0.94 + Math.sin(time * 0.0045) * 0.06;

    this.core.setScale(
      this.coreBaseScaleX * this.coreSizeMul * pulse,
      this.coreBaseScaleY * this.coreSizeMul * pulse
    );
    this.core.setAlpha(Math.min(1, this.coreBaseAlpha * (0.85 + pulse * 0.15) * flicker));

    if (this.isWebGL && !this.transitioning) {
      const rimWave = this.phase === 2 ? 0.9 + Math.sin(time * 0.007) * 0.12 : 1;
      this.rim.setAlpha(Math.min(1, this.rimBaseAlpha * rimWave));
    }
  }

  destroy() {
    if (this.destroyed) return;
    this.destroyed = true;

    for (const id of this._timers) {
      window.clearTimeout(id);
    }
    this._timers.clear();
    this._flashTimer = null;

    this._stopIdle();
    this._stopActionTweens();

    if (this.scene?.tweens) {
      this.scene.tweens.timeScale = 1;
    }

    this.shadow.destroy();
    this.rim.destroy();
    this.sprite.destroy();
    this.core.destroy();
    this.aura.destroy();
  }
}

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
    this._baseTint = null;
    this._baseRimTint = 0xff8a2a;
    this._baseCoreTint = 0xffa040;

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
      attackX: 0,
      knock: 0,
      shadowBreath: 1,
      corePulse: 1,
    };

    this._idleTweens = [];
    this._actionTweens = [];
    this._flashTimer = null;
    this._attackDoneCleanup = null;
    this._attacking = false;
    this._timers = new Set();

    this._registerAnimations();

    // Ground contact shadow (glow tinted black in WebGL; hidden in Canvas since tint is WebGL-only)
    this.shadow = scene.add
      .image(0, 0, 'glow')
      .setOrigin(0.5, 0.5)
      .setAlpha(0.58)
      .setDepth(DEPTH.SHADOW)
      .setVisible(this.isWebGL);

    if (this.isWebGL) {
      this.shadow.setTint(0x000000);
    }

    // Blurred additive rim copy ONLY — the main sprite NEVER gets a filter
    this.rim = scene.add
      .sprite(0, 0, 'eisen_golem_p1_idle')
      .setOrigin(0.5, 1)
      .setFlipX(true)
      .setBlendMode(Phaser.BlendModes.ADD)
      .setAlpha(this.rimBaseAlpha)
      .setDepth(DEPTH.RIM)
      .setVisible(this.isWebGL);

    if (this.isWebGL) {
      this.rim.setTint(0xff8a2a);
      this.rim.enableFilters();
      this.rim.filters.internal.addBlur(0, 2, 2, 1).setPaddingOverride(null);
    }

    // Crisp pixel-art hero boss sprite — NO filters ever (flipped LEFT to face Hero)
    this.sprite = scene.add
      .sprite(0, 0, 'eisen_golem_p1_idle')
      .setOrigin(0.5, 1)
      .setFlipX(true)
      .setVertexRoundMode('full')
      .setDepth(DEPTH.BOSS)
      .play('golem_p1_idle');

    // Molten chest core glow
    this.core = scene.add
      .image(0, 0, 'glow')
      .setOrigin(0.5, 0.5)
      .setBlendMode(Phaser.BlendModes.ADD)
      .setAlpha(this.coreBaseAlpha)
      .setDepth(DEPTH.CORE);

    if (this.isWebGL) {
      this.core.setTint(0xffa040);
    }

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

  _registerAnimations() {
    const anims = this.scene.anims;
    const defs = [
      { key: 'golem_p1_idle', sheet: 'eisen_golem_p1_idle', frames: [0, 1, 2, 1], frameRate: 5.5, repeat: -1 },
      { key: 'golem_p1_attack', sheet: 'eisen_golem_p1_attack', start: 0, end: 3, frameRate: 9, repeat: 0 },
      { key: 'golem_p2_idle', sheet: 'eisen_golem_p2_idle', frames: [0, 1, 2, 1], frameRate: 6.5, repeat: -1 },
      { key: 'golem_p2_attack', sheet: 'eisen_golem_p2_attack', start: 0, end: 3, frameRate: 10, repeat: 0 },
    ];
    for (const def of defs) {
      if (!anims.exists(def.key)) {
        const frameCfg = def.frames
          ? { frames: def.frames }
          : { start: def.start, end: def.end };
        anims.create({
          key: def.key,
          frames: anims.generateFrameNumbers(def.sheet, frameCfg),
          frameRate: def.frameRate,
          repeat: def.repeat,
        });
      }
    }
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
    const p1 = this._getNativeSize('eisen_golem_p1_idle');
    const targetH = p1.height * this.px;
    const currentKey = this.phase === 2 ? 'eisen_golem_p2_idle' : 'eisen_golem_p1_idle';
    const cur = this._getNativeSize(currentKey);

    this.baseScale = targetH / Math.max(1, cur.height);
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
      this._motion.shadowBreath = 1;
      this._motion.corePulse = 1;
      return;
    }

    // Smooth shadow & core breathing (boss body uses real frame-by-frame animation)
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
    // Flip X coordinate because sprite is flipped horizontally to face LEFT
    const nx = 1 - norm[0];
    const ny = norm[1];
    return {
      x: (nx - 0.5) * this.dispW,
      y: (ny - 1.0) * this.dispH,
    };
  }

  _syncTransforms() {
    const sx = this.baseX + this._motion.attackX + this._motion.knock;
    const sy = this.baseY;

    this.sprite.setPosition(sx, sy);

    // Keep rim glow slightly centered around the sprite silhouette
    const rimYOffset = this.dispH * 0.0175;
    this.rim.setPosition(sx, sy + rimYOffset);

    this.shadow.setPosition(
      this.baseX + (this._motion.attackX + this._motion.knock) * 0.65,
      this.baseY - 2
    );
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

  setTintHex(tintHex) {
    if (!this.isWebGL || this.destroyed) return;
    if (!tintHex || typeof tintHex !== 'string') {
      this._baseTint = null;
      this._baseRimTint = this.phase >= 2 ? 0xff5a1a : 0xff8a2a;
      this._baseCoreTint = this.phase >= 2 ? 0xff6a1a : 0xffa040;
      this.sprite.clearTint();
      this.rim.setTint(this._baseRimTint);
      this.core.setTint(this._baseCoreTint);
      return;
    }

    const cleaned = tintHex.trim().replace(/^#/, '');
    if (!/^[0-9a-fA-F]{6}$/.test(cleaned)) return;
    const parsed = Number.parseInt(cleaned, 16);
    if (!Number.isFinite(parsed)) return;

    this._baseTint = parsed;
    this._baseRimTint = parsed;
    this._baseCoreTint = parsed;

    this.sprite.setTint(parsed).setTintMode(Phaser.TintModes.MULTIPLY);
    this.rim.setTint(parsed);
    this.core.setTint(parsed);
  }

  _restoreBaseTint() {
    if (!this.isWebGL || this.destroyed) return;
    if (this._baseTint != null) {
      this.sprite.setTint(this._baseTint).setTintMode(Phaser.TintModes.MULTIPLY);
    } else {
      this.sprite.clearTint();
    }
  }

  applyAuthoritativeState(bossData) {
    if (!bossData || this.destroyed) return;
    if (typeof bossData.tintHex === 'string' && bossData.tintHex.trim()) {
      this.setTintHex(bossData.tintHex);
    }

    const targetPhase = Math.max(1, Math.min(3, Number(bossData.phase) || 1));
    const isDead = bossData.status === 'defeated' || Number(bossData.hp) <= 0;

    if (targetPhase >= 2 && this.phase < 2 && !isDead) {
      this.phase = 2;
      this._motion.attackX = 0;
      this.sprite.setTexture('eisen_golem_p2_idle').setFlipX(true).play('golem_p2_idle');
      this.rim.setTexture('eisen_golem_p2_idle').setFlipX(true);
      this.rimBaseAlpha = 0.58;
      this.rim.setAlpha(this.rimBaseAlpha);
      this.coreBaseAlpha = 0.92;
      this.coreSizeMul = 1.25;
      if (this.isWebGL && this._baseTint == null) {
        this.rim.setTint(0xff5a1a);
        this.core.setTint(0xff6a1a);
      }
      this._applySizing();
      this._syncTransforms();
      this.aura.start();
    }

    if (isDead && !this.dead) {
      this.dead = true;
      this.transitioning = false;
      this._stopIdle();
      this.sprite.stop();
      this.aura.stop();
      this.sprite.setAlpha(0);
      this.rim.setAlpha(0);
      this.core.setAlpha(0);
      this.shadow.setAlpha(0);
    }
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
        this._restoreBaseTint();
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

  playAttack(targetX, onImpact) {
    if (this.dead || this.destroyed || this.transitioning) {
      return Promise.resolve();
    }

    if (this._attackDoneCleanup) {
      this._attackDoneCleanup();
      this._attackDoneCleanup = null;
    }

    this._attacking = true;
    const isP2 = this.phase === 2;
    const attackAnim = isP2 ? 'golem_p2_attack' : 'golem_p1_attack';
    const idleAnim = isP2 ? 'golem_p2_idle' : 'golem_p1_idle';
    const idleSheet = isP2 ? 'eisen_golem_p2_idle' : 'eisen_golem_p1_idle';
    const impactDelay = isP2 ? 200 : 230;

    const distToHero = this.baseX - (targetX ?? this.baseX);
    const lungeDelta = this.scene.reducedMotion
      ? 0
      : -Math.min(this.px * 26, Math.max(this.px * 12, distToHero * 0.28));

    this.scene.tweens.killTweensOf(this._motion, 'attackX');
    this.sprite.play(attackAnim);

    return new Promise((resolve) => {
      let resolved = false;
      let impactFired = false;

      const finish = () => {
        if (resolved) return;
        resolved = true;
        if (this._attackDoneCleanup) {
          this._attackDoneCleanup();
          this._attackDoneCleanup = null;
        }
        this._attacking = false;
        this._motion.attackX = 0;
        if (!this.destroyed && !this.dead && !this.transitioning) {
          this.sprite.setTexture(idleSheet).setFlipX(true).play(idleAnim);
          this._syncTransforms();
        }
        resolve();
      };

      // Lunge slightly LEFT toward the hero
      this._trackActionTween(
        this.scene.tweens.add({
          targets: this._motion,
          attackX: lungeDelta,
          duration: impactDelay,
          ease: 'Quad.easeIn',
          onUpdate: () => this._syncTransforms(),
        })
      );

      // Slam frame impact
      this._schedule(() => {
        if (this.dead || this.destroyed || impactFired) return;
        impactFired = true;

        onImpact?.();
        this.scene.shake?.(140, 0.005);
        const impactX = this.sprite.x - this.dispW * 0.42;
        this.vfx?.spawnDebris?.(impactX, this.baseY - 4 * this.px, 10);

        // Return smoothly to baseX
        this._trackActionTween(
          this.scene.tweens.add({
            targets: this._motion,
            attackX: 0,
            duration: 260,
            ease: 'Sine.easeOut',
            onUpdate: () => this._syncTransforms(),
          })
        );
      }, impactDelay);

      const completeEvent = Phaser.Animations.Events.ANIMATION_COMPLETE_KEY + attackAnim;
      const onAnimComplete = () => {
        this._attackDoneCleanup = null;
        this._schedule(finish, 80);
      };
      this.sprite.once(completeEvent, onAnimComplete);
      this._attackDoneCleanup = () => {
        this.sprite?.off?.(completeEvent, onAnimComplete);
      };

      // Safety fallback in case animation event is interrupted
      this._schedule(finish, impactDelay + 360);
    });
  }

  toPhase2() {
    if (this.phase === 2 || this.dead || this.destroyed) {
      return Promise.resolve();
    }

    if (this._attackDoneCleanup) {
      this._attackDoneCleanup();
      this._attackDoneCleanup = null;
    }

    this._attacking = false;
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
        this._motion.attackX = 0;
        this.sprite.setTexture('eisen_golem_p2_idle').setFlipX(true).play('golem_p2_idle');
        this.rim.setTexture('eisen_golem_p2_idle').setFlipX(true);
        if (this.isWebGL) {
          this.rim.setTint(this._baseTint ?? 0xff5a1a);
          this.core.setTint(this._baseTint ?? 0xff6a1a);
        }
        this.rimBaseAlpha = 0.58;
        this.rim.setAlpha(this.rimBaseAlpha);

        this.coreBaseAlpha = 0.92;
        this.coreSizeMul = 1.25;

        this._applySizing();
        this._syncTransforms();

        this.aura.start();
        this.aura.explode(14, 0, -this.dispH * 0.5);

        this.scene.setBloomBaseline?.(0.72);
        this.scene.bloomPulse?.(1.0, 420);

        if (this.isWebGL) {
          this._restoreBaseTint();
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

    if (this._attackDoneCleanup) {
      this._attackDoneCleanup();
      this._attackDoneCleanup = null;
    }

    this._attacking = false;
    this.dead = true;
    this.transitioning = false;
    this._stopIdle();
    this.sprite.stop();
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

    if (this._attackDoneCleanup) {
      this._attackDoneCleanup();
      this._attackDoneCleanup = null;
    }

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
    this._attacking = false;

    this._motion.attackX = 0;
    this._motion.knock = 0;
    this._motion.shadowBreath = 1;
    this._motion.corePulse = 1;

    if (this.isWebGL) {
      this.sprite.clearTint();
      this.rim.setTint(0xff8a2a);
      this.core.setTint(0xffa040);
    }
    this.sprite.setTexture('eisen_golem_p1_idle').setFlipX(true).play('golem_p1_idle');
    this.rim.setTexture('eisen_golem_p1_idle').setFlipX(true);
    this.rimBaseAlpha = 0.34;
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

    // Keep blurred rim silhouette synced frame-by-frame with animated boss sprite
    if (
      this.isWebGL &&
      this.sprite.frame &&
      (this.rim.texture.key !== this.sprite.texture.key ||
        this.rim.frame.name !== this.sprite.frame.name)
    ) {
      this.rim.setTexture(this.sprite.texture.key, this.sprite.frame.name).setFlipX(true);
    }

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

    if (this._attackDoneCleanup) {
      this._attackDoneCleanup();
      this._attackDoneCleanup = null;
    }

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

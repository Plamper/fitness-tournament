import Phaser from 'phaser';
import {
  DEPTH,
  ARMORS,
  WEAPONS,
  SHIELDS,
  DEFAULT_EQUIPMENT,
} from './config.js';

const IDLE_FRAME_BOB = [0, -1, -1, 0];

/**
 * Plain class (not a Container) so hero sprite, weapon, shield, shadow,
 * and sparkles interleave cleanly across scene depths.
 * Placed on the LEFT facing RIGHT toward the Boss.
 */
export class PlayerEntity {
  constructor(scene, meta = {}) {
    this.scene = scene;
    this.isWebGL = scene.renderer.type === Phaser.WEBGL;
    this.destroyed = false;

    const rawEq = meta.equipment || DEFAULT_EQUIPMENT;
    const eq = {
      armor: rawEq.armor && ARMORS[rawEq.armor] ? rawEq.armor : DEFAULT_EQUIPMENT.armor,
      weapon: rawEq.weapon && WEAPONS[rawEq.weapon] ? rawEq.weapon : DEFAULT_EQUIPMENT.weapon,
      shield: rawEq.shield && SHIELDS[rawEq.shield] ? rawEq.shield : DEFAULT_EQUIPMENT.shield,
    };

    this.meta = {
      id: meta.id ?? String(meta.name || 'you').toLowerCase(),
      name: meta.name ?? 'YOU',
      isMe: Boolean(meta.isMe ?? true),
      points: Number(meta.points) || 0,
      rank: Number(meta.rank) || 1,
      goalMet: Boolean(meta.goalMet),
      isWinner: Boolean(meta.isWinner),
      isMvp: Boolean(meta.isMvp ?? meta.isWinner),
      isAggro: Boolean(meta.isAggro),
      isSlayer: Boolean(meta.isSlayer),
      isShieldwall: Boolean(meta.isShieldwall),
      titleLabel: meta.titleLabel ? String(meta.titleLabel) : '',
      streak: Number(meta.streak) || 0,
      equipment: eq,
    };

    this.armorId = eq.armor;
    this.weaponId = eq.weapon;
    this.shieldId = eq.shield;

    this.baseX = 0;
    this.baseY = 0;
    this.px = 2;
    this.dispW = 0;
    this.dispH = 0;
    this.weaponScale = 1;
    this.shieldScale = 1;
    this.depthBase = DEPTH.HERO;

    this._isAttacking = false;
    this._motion = {
      lungeX: 0,
      recoilX: 0,
      weaponAngleOffset: 0,
      shieldOffsetX: 0,
      shieldScaleMul: 1,
    };

    this._timers = new Set();
    this._actionTweens = [];
    this._flashTimer = null;
    this._shieldFlashTimer = null;
    this._attackDoneCleanup = null;

    this._registerAnimations();

    // Ground contact shadow (tint is WebGL-only)
    this.shadow = scene.add
      .image(0, 0, 'glow')
      .setOrigin(0.5, 0.5)
      .setAlpha(0.52)
      .setDepth(DEPTH.SHADOW)
      .setVisible(this.isWebGL);

    if (this.isWebGL) {
      this.shadow.setTint(0x000000);
    }

    // Subtle emerald/gold ground highlight ring ONLY for the local player (`isMe`)
    this.meRing = this.meta.isMe
      ? scene.add.graphics().setDepth(DEPTH.SHADOW + 0.05)
      : null;

    // Subtle ember/red-orange ground halo pulse for the player holding boss aggro
    this.aggroRing = this.meta.isAggro
      ? scene.add.graphics().setDepth(DEPTH.SHADOW + 0.04)
      : null;

    const armorCfg = ARMORS[this.armorId];
    const weaponCfg = WEAPONS[this.weaponId];
    const shieldCfg = SHIELDS[this.shieldId];

    // Stagger idle start frame across party members so the raid doesn't bob in lockstep
    const startFrame = this.meta.isMe ? 0 : this._idleStartFrame(this.meta.id);

    // Crisp pixel-art hero sprite — NO filters ever
    this.sprite = scene.add
      .sprite(0, 0, armorCfg.idleKey)
      .setOrigin(0.5, 1)
      .setVertexRoundMode('full')
      .setDepth(this.depthBase)
      .play({ key: `hero_${this.armorId}_idle`, startFrame });

    // Crisp pixel-art mini weapon & shield overlays — NO filters ever
    this.weapon = scene.add
      .image(0, 0, weaponCfg.key)
      .setOrigin(weaponCfg.hiltOrigin[0], weaponCfg.hiltOrigin[1])
      .setVertexRoundMode('full')
      .setDepth(this.depthBase + 0.05);

    this.shield = scene.add
      .image(0, 0, shieldCfg.key)
      .setOrigin(0.5, 0.5)
      .setVertexRoundMode('full')
      .setDepth(this.depthBase + 0.03);

    // Equipment swap sparkle burst
    this.sparkle = scene.add
      .particles(0, 0, 'px2', {
        emitting: false,
        lifespan: { min: 260, max: 520 },
        speed: { min: 45, max: 145 },
        angle: { min: 0, max: 360 },
        scale: { start: 1.5, end: 0 },
        alpha: { start: 1, end: 0 },
        color: [0xfff4d0, 0xf3d27a, 0x43bc89],
        blendMode: Phaser.BlendModes.ADD,
        maxAliveParticles: 16,
      })
      .setDepth(DEPTH.FX);
  }

  _idleStartFrame(id) {
    const str = String(id || '');
    let hash = 0;
    for (let i = 0; i < str.length; i++) {
      hash = (hash * 31 + str.charCodeAt(i)) | 0;
    }
    return Math.abs(hash) % 4;
  }

  _registerAnimations() {
    const anims = this.scene.anims;
    for (const [id, cfg] of Object.entries(ARMORS)) {
      const idleKey = `hero_${id}_idle`;
      if (!anims.exists(idleKey)) {
        anims.create({
          key: idleKey,
          frames: anims.generateFrameNumbers(cfg.idleKey, { start: 0, end: 3 }),
          frameRate: 6,
          repeat: -1,
        });
      }

      const attackKey = `hero_${id}_attack`;
      if (!anims.exists(attackKey)) {
        anims.create({
          key: attackKey,
          frames: anims.generateFrameNumbers(cfg.attackKey, { start: 0, end: 3 }),
          frameRate: 12,
          repeat: 0,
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

  _trackActionTween(tween) {
    this._actionTweens.push(tween);
    return tween;
  }

  _stopActionTweens() {
    for (const tween of this._actionTweens) {
      tween.remove();
    }
    this._actionTweens.length = 0;
  }

  _getNativeSize(key) {
    const frame = this.scene.textures.getFrame(key);
    return {
      width: frame ? frame.width : 1,
      height: frame ? frame.height : 1,
    };
  }

  _applySizing() {
    const armorCfg = ARMORS[this.armorId];
    const weaponCfg = WEAPONS[this.weaponId];
    const shieldCfg = SHIELDS[this.shieldId];

    const heroNat = this._getNativeSize(armorCfg.idleKey);
    const scale = Math.max(1, this.px);
    this.dispW = heroNat.width * scale;
    this.dispH = heroNat.height * scale;

    this.sprite.setScale(scale);

    // Match boss ground shadow proportions cleanly
    this.shadow.setDisplaySize(1.06 * this.dispW, 0.19 * this.dispW);

    // Mini weapons and shields are already 1:1 native pixel density with the 36px heroes
    this.weaponScale = this.px * (weaponCfg.scale || 1);
    this.weapon.setScale(this.weaponScale);
    this.weapon.setOrigin(weaponCfg.hiltOrigin[0], weaponCfg.hiltOrigin[1]);

    this.shieldScale = this.px * (shieldCfg.scale || 1);
    this.shield.setScale(this.shieldScale * this._motion.shieldScaleMul);

    this._drawMeRing();
    this._drawAggroRing();
  }

  _drawAggroRing() {
    if (!this.aggroRing) return;
    const rx = Math.max(10, this.dispW * 0.72);
    const ry = Math.max(4, this.dispW * 0.20);
    const strokePx = Math.max(1, Math.round(this.px * 0.7));
    this.aggroRing.clear();
    this.aggroRing.fillStyle(0xff5a26, 0.16);
    this.aggroRing.fillEllipse(0, 0, rx * 2, ry * 2);
    this.aggroRing.lineStyle(strokePx, 0xff7a3c, 0.72);
    this.aggroRing.strokeEllipse(0, 0, rx * 2, ry * 2);
  }

  _drawMeRing() {
    if (!this.meRing) return;
    const rx = Math.max(8, this.dispW * 0.62);
    const ry = Math.max(3, this.dispW * 0.16);
    const strokePx = Math.max(1, Math.round(this.px * 0.75));
    this.meRing.clear();
    this.meRing.fillStyle(0x43bc89, 0.14);
    this.meRing.fillEllipse(0, 0, rx * 2, ry * 2);
    this.meRing.lineStyle(strokePx, 0xf3d27a, 0.55);
    this.meRing.strokeEllipse(0, 0, rx * 2 + this.px * 2, ry * 2 + this.px);
    this.meRing.lineStyle(strokePx, 0x43bc89, 0.92);
    this.meRing.strokeEllipse(0, 0, rx * 2, ry * 2);
  }

  setDepthBase(baseDepth) {
    this.depthBase = baseDepth;
    this.shadow.setDepth(DEPTH.SHADOW);
    this.aggroRing?.setDepth(DEPTH.SHADOW + 0.04);
    this.meRing?.setDepth(DEPTH.SHADOW + 0.05);
    this.shield.setDepth(baseDepth + 0.03);
    this.sprite.setDepth(baseDepth);
    this.weapon.setDepth(baseDepth + 0.05);
  }

  _getFrameBobOffset() {
    if (this.scene.reducedMotion || this._isAttacking) return 0;
    const idx = this.sprite.anims?.currentFrame?.index ?? 1;
    const step = IDLE_FRAME_BOB[(idx - 1 + IDLE_FRAME_BOB.length) % IDLE_FRAME_BOB.length] ?? 0;
    return step * Math.max(1, this.px);
  }

  _syncTransforms() {
    const sx = this.baseX + this._motion.lungeX + this._motion.recoilX;
    const sy = this.baseY;
    const bobPx = this._getFrameBobOffset();

    this.sprite.setPosition(Math.round(sx), Math.round(sy));
    this.shadow.setPosition(Math.round(sx), Math.round(sy - 2));
    this.aggroRing?.setPosition(Math.round(sx), Math.round(sy - 1));
    this.meRing?.setPosition(Math.round(sx), Math.round(sy - 1));

    const armorCfg = ARMORS[this.armorId];
    const weaponCfg = WEAPONS[this.weaponId];

    const handX = sx + armorCfg.handSocket.x * this.dispW;
    const handY = sy + armorCfg.handSocket.y * this.dispH + bobPx;
    this.weapon.setPosition(Math.round(handX), Math.round(handY));
    this.weapon.setAngle(weaponCfg.baseAngle + this._motion.weaponAngleOffset);

    const shieldX = sx + armorCfg.shieldSocket.x * this.dispW + this._motion.shieldOffsetX;
    const shieldY = sy + armorCfg.shieldSocket.y * this.dispH + bobPx;
    this.shield.setPosition(Math.round(shieldX), Math.round(shieldY));
    this.shield.setScale(this.shieldScale * this._motion.shieldScaleMul);
  }

  layout({ x, floorY, px }) {
    this.baseX = x;
    this.baseY = floorY;
    this.px = Math.max(1, px);

    this._applySizing();
    this._syncTransforms();
  }

  setEquipment({ armor, weapon, shield } = {}, { silent = false } = {}) {
    if (this.destroyed) return;

    let changed = false;

    if (armor && ARMORS[armor] && armor !== this.armorId) {
      this.armorId = armor;
      changed = true;
      const armorCfg = ARMORS[armor];
      if (!this._isAttacking) {
        this.sprite.setTexture(armorCfg.idleKey).play(`hero_${armor}_idle`);
      }
    }

    if (weapon && WEAPONS[weapon] && weapon !== this.weaponId) {
      this.weaponId = weapon;
      changed = true;
      const weaponCfg = WEAPONS[weapon];
      this.weapon.setTexture(weaponCfg.key);
      this.weapon.setOrigin(weaponCfg.hiltOrigin[0], weaponCfg.hiltOrigin[1]);
    }

    if (shield && SHIELDS[shield] && shield !== this.shieldId) {
      this.shieldId = shield;
      changed = true;
      this.shield.setTexture(SHIELDS[shield].key);
    }

    if (changed) {
      this.meta.equipment = this.getEquipment();
      this._applySizing();
      this._syncTransforms();

      if (!silent && this.dispH > 0) {
        const center = this.getCenter();
        this.sparkle.explode(10, center.x, center.y);
      }
    }
  }

  getEquipment() {
    return {
      armor: this.armorId,
      weapon: this.weaponId,
      shield: this.shieldId,
    };
  }

  getCenter() {
    return {
      x: this.sprite.x,
      y: this.sprite.y - this.dispH * 0.50,
    };
  }

  getHead() {
    return {
      x: this.sprite.x,
      y: this.sprite.y - this.dispH,
    };
  }

  getHeadScreenPoint() {
    return this.getHead();
  }

  getBounds() {
    return this.sprite.getBounds();
  }

  playAttackLunge(targetX, onImpact) {
    if (this.destroyed) {
      return Promise.resolve();
    }

    if (this._attackDoneCleanup) {
      this._attackDoneCleanup();
      this._attackDoneCleanup = null;
    }

    this._stopActionTweens();
    this._isAttacking = true;

    const scale = Math.max(1, this.px);
    const desiredX = targetX - this.dispW * 1.4;
    const minLunge = scale * 10;
    const maxLunge = Math.max(minLunge, targetX - this.baseX - this.dispW * 0.6);
    const lungeDelta = this.scene.reducedMotion
      ? 0
      : Phaser.Math.Clamp(desiredX - this.baseX, minLunge, maxLunge);

    const attackKey = `hero_${this.armorId}_attack`;
    const idleKey = `hero_${this.armorId}_idle`;
    this.sprite.play(attackKey);

    return new Promise((resolve) => {
      let impactFired = false;
      const fireImpact = () => {
        if (impactFired || this.destroyed) return;
        impactFired = true;
        onImpact?.();
      };

      // Forward lunge (150ms, Quad.easeOut)
      this._trackActionTween(
        this.scene.tweens.add({
          targets: this._motion,
          lungeX: lungeDelta,
          duration: 150,
          ease: 'Quad.easeOut',
          onUpdate: () => this._syncTransforms(),
        })
      );

      // Weapon windup (-60°) then slash follow-through (+85°) at impact (~160ms)
      this._trackActionTween(
        this.scene.tweens.add({
          targets: this._motion,
          weaponAngleOffset: -60,
          duration: 95,
          ease: 'Quad.easeOut',
          onUpdate: () => this._syncTransforms(),
          onComplete: () => {
            this._trackActionTween(
              this.scene.tweens.add({
                targets: this._motion,
                weaponAngleOffset: 85,
                duration: 65,
                ease: 'Cubic.easeIn',
                onUpdate: () => this._syncTransforms(),
              })
            );
          },
        })
      );

      this._schedule(() => {
        fireImpact();

        // Brief hold (110ms)
        this._schedule(() => {
          if (this.destroyed) {
            resolve();
            return;
          }

          // Hop back to baseX & reset weapon angle (220ms, Sine.easeInOut)
          this._trackActionTween(
            this.scene.tweens.add({
              targets: this._motion,
              lungeX: 0,
              weaponAngleOffset: 0,
              duration: 220,
              ease: 'Sine.easeInOut',
              onUpdate: () => this._syncTransforms(),
              onComplete: () => {
                if (!this.destroyed) {
                  this._isAttacking = false;
                  this.sprite
                    .setTexture(ARMORS[this.armorId].idleKey)
                    .play(`hero_${this.armorId}_idle`);
                  this._syncTransforms();
                }
                resolve();
              },
            })
          );
        }, 110);
      }, 160);

      // Guard if attack animation completes early — keep holding until return tween finishes
      const completeEvent = Phaser.Animations.Events.ANIMATION_COMPLETE_KEY + attackKey;
      const onAnimDone = () => {
        this._attackDoneCleanup = null;
        if (!this.destroyed && this._isAttacking && impactFired) {
          this.sprite.setTexture(ARMORS[this.armorId].idleKey).play(idleKey);
        }
      };
      this.sprite.once(completeEvent, onAnimDone);
      this._attackDoneCleanup = () => {
        this.sprite?.off?.(completeEvent, onAnimDone);
      };
    });
  }

  playBlockStance() {
    if (this.destroyed) return;

    this._clearTimer(this._shieldFlashTimer);
    this._shieldFlashTimer = null;

    this.scene.tweens.killTweensOf(this._motion, 'shieldOffsetX');
    this.scene.tweens.killTweensOf(this._motion, 'shieldScaleMul');

    const pushX = 10 * Math.max(1, this.px);
    this._motion.shieldOffsetX = 0;
    this._motion.shieldScaleMul = 1;

    this._trackActionTween(
      this.scene.tweens.add({
        targets: this._motion,
        shieldOffsetX: pushX,
        shieldScaleMul: 1.2,
        duration: 120,
        ease: 'Back.easeOut',
        onUpdate: () => this._syncTransforms(),
        onComplete: () => {
          this._schedule(() => {
            this._trackActionTween(
              this.scene.tweens.add({
                targets: this._motion,
                shieldOffsetX: 0,
                shieldScaleMul: 1,
                duration: 240,
                ease: 'Sine.easeInOut',
                onUpdate: () => this._syncTransforms(),
              })
            );
          }, 420);
        },
      })
    );

    if (this.isWebGL) {
      this.shield.setTint(0x9ff4ff).setTintMode(Phaser.TintModes.FILL);
      this._shieldFlashTimer = this._schedule(() => {
        this.shield.setTint(0xffffff).setTintMode(Phaser.TintModes.FILL);
        this._shieldFlashTimer = this._schedule(() => {
          this._shieldFlashTimer = null;
          this.shield.clearTint();
        }, 90);
      }, 90);
    } else {
      this.shield.setAlpha(0.85);
      this._shieldFlashTimer = this._schedule(() => {
        this._shieldFlashTimer = null;
        this.shield.setAlpha(1);
      }, 160);
    }
  }

  playHitRecoil() {
    if (this.destroyed) return;

    this._clearTimer(this._flashTimer);
    this._flashTimer = null;

    if (this.isWebGL) {
      this.sprite.setTint(0xffffff).setTintMode(Phaser.TintModes.FILL);
      this._flashTimer = this._schedule(() => {
        this._flashTimer = null;
        this.sprite.clearTint();
      }, 80);
    } else {
      this.sprite.setAlpha(0.68);
      this._flashTimer = this._schedule(() => {
        this._flashTimer = null;
        this.sprite.setAlpha(1);
      }, 80);
    }

    if (this.scene.reducedMotion) return;

    this.scene.tweens.killTweensOf(this._motion, 'recoilX');
    this._motion.recoilX = -4 * Math.max(1, this.px);
    this._syncTransforms();

    this._trackActionTween(
      this.scene.tweens.add({
        targets: this._motion,
        recoilX: 0,
        duration: 220,
        ease: 'Back.easeOut',
        onUpdate: () => this._syncTransforms(),
      })
    );
  }

  update(time, _dtMs) {
    if (this.destroyed) return;
    if (this.aggroRing && !this.scene.reducedMotion) {
      const pulse = 0.62 + Math.sin(time * 0.0055) * 0.28;
      this.aggroRing.setAlpha(pulse);
    }
    this._syncTransforms();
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
    this._shieldFlashTimer = null;

    this._stopActionTweens();

    this.shadow.destroy();
    this.aggroRing?.destroy();
    this.meRing?.destroy();
    this.sprite.destroy();
    this.weapon.destroy();
    this.shield.destroy();
    this.sparkle.destroy();
  }
}

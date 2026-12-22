import Phaser from 'phaser';
import { ArenaStage } from './ArenaStage.js';
import {
  installGlobalBridge,
  setBootstrapState,
  setGameHooks,
  setHud,
} from './bridge.js';
import { DPR_CAP } from './config.js';
import { mountDevPanel } from './devpanel.js';
import { mountLogDrawer } from './drawer.js';
import { createHud } from './hud.js';
import { mountPartySync } from './partySync.js';

function readBootstrapState() {
  const el = document.getElementById('arena-bootstrap');
  if (!el) return null;
  const raw = el.textContent?.trim();
  if (!raw) return null;
  try {
    const parsed = JSON.parse(raw);
    return parsed && typeof parsed === 'object' ? parsed : null;
  } catch (err) {
    console.warn('[ArenaStage] Failed to parse #arena-bootstrap JSON:', err);
    return null;
  }
}

function boot() {
  const canvasHost = document.getElementById('arena-canvas');
  if (!canvasHost || window.__arenaBooted) return;
  window.__arenaBooted = true;

  // Preload display font early so damage numbers render crisply on first impact.
  document.fonts?.load('16px "Press Start 2P"').catch(() => {});

  const bootstrapState = readBootstrapState();
  installGlobalBridge();
  if (bootstrapState) {
    setBootstrapState(bootstrapState);
  }

  const hud = createHud();
  setHud(hud);
  if (document.getElementById('arena-dev-panel')) {
    mountDevPanel();
  }
  mountLogDrawer();
  mountPartySync();

  let currentDpr = Math.min(window.devicePixelRatio || 1, DPR_CAP);

  const measureHost = () => {
    const rect = canvasHost.getBoundingClientRect();
    const cssW = rect.width > 0 ? rect.width : 390;
    const cssH = rect.height > 0 ? rect.height : 340;
    return {
      width: Math.max(1, Math.round(cssW * currentDpr)),
      height: Math.max(1, Math.round(cssH * currentDpr)),
    };
  };

  const initialSize = measureHost();

  const game = new Phaser.Game({
    type: Phaser.AUTO,
    parent: 'arena-canvas',
    transparent: false,
    backgroundColor: '#0b0907',
    render: {
      antialias: true,
      pixelArt: false,
      roundPixels: false,
    },
    scale: {
      mode: Phaser.Scale.FIT,
      autoCenter: Phaser.Scale.CENTER_BOTH,
      width: initialSize.width,
      height: initialSize.height,
    },
    fps: { limit: 60 },
    input: { keyboard: false },
    banner: false,
    scene: [ArenaStage],
    callbacks: {
      postBoot(bootedGame) {
        if (bootedGame.canvas) {
          bootedGame.canvas.dataset.bootId = String(Date.now());
        }
      },
    },
  });

  let lastW = initialSize.width;
  let lastH = initialSize.height;

  const applySize = (force = false) => {
    const next = measureHost();
    if (!force && next.width === lastW && next.height === lastH) return;
    lastW = next.width;
    lastH = next.height;
    game.scale.setGameSize(next.width, next.height);
  };

  setGameHooks({
    setResolution(dpr) {
      const numeric = Number(dpr);
      if (!Number.isFinite(numeric) || numeric <= 0) return;
      currentDpr = Math.min(DPR_CAP, Math.max(1, numeric >= 2 ? 2 : 1));
      applySize(true);
    },
  });

  let resizeTimer = 0;
  let resizeObserver = null;
  if (typeof ResizeObserver === 'function') {
    resizeObserver = new ResizeObserver(() => {
      window.clearTimeout(resizeTimer);
      resizeTimer = window.setTimeout(() => applySize(false), 150);
    });
    resizeObserver.observe(canvasHost);
  }

  let inViewport = true;
  const syncPauseState = () => {
    if (document.hidden || !inViewport) {
      if (!game.isPaused) game.pause();
    } else if (game.isPaused) {
      game.resume();
    }
  };

  document.addEventListener('visibilitychange', syncPauseState);

  const stageEl = document.getElementById('arena-stage');
  let intersectionObserver = null;
  if (stageEl && typeof IntersectionObserver === 'function') {
    intersectionObserver = new IntersectionObserver(
      (entries) => {
        const entry = entries[0];
        if (!entry) return;
        inViewport = entry.intersectionRatio > 0;
        syncPauseState();
      },
      { threshold: [0] },
    );
    intersectionObserver.observe(stageEl);
  }

  if (import.meta.hot) {
    import.meta.hot.dispose(() => {
      window.clearTimeout(resizeTimer);
      resizeObserver?.disconnect();
      intersectionObserver?.disconnect();
      document.removeEventListener('visibilitychange', syncPauseState);
      game.destroy(true);
      window.__arenaBooted = false;
    });
  }
}

boot();

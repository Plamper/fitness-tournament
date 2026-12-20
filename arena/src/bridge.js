const VALID_ACTIONS = new Set([
  'hit',
  'crit',
  'block',
  'armor_break',
  'phase2',
  'kill',
  'reset',
]);

let scene = null;
let hud = null;
let pendingQueue = [];
let currentCosmetic = 'default_strike';
let postFx = { bloom: true, rays: true, tiltShift: true };
let gameHooks = { setResolution: null };
let listenerInstalled = false;

function ensureGlobalApi() {
  if (!window.ArenaStage) {
    installGlobalBridge();
  }
  return window.ArenaStage;
}

export function setHud(hudApi) {
  hud = hudApi;
}

export function setGameHooks(hooks) {
  gameHooks = { ...gameHooks, ...hooks };
}

export function attach(arenaScene) {
  scene = arenaScene;

  scene.onImpact = (payload) =>
    hud?.onImpact?.(payload) || { shouldPhase2: false, shouldKill: false };
  scene.onTicker = (text) => hud?.onTicker?.(text);
  scene.onStateReset = () => hud?.reset?.();
  scene.onPhaseChange = (phase) => hud?.onPhaseChange?.(phase);
  scene.onDeath = () => hud?.onDeath?.();

  scene.setCosmetic?.(currentCosmetic);
  scene.setPostFx?.({ ...postFx });

  const api = ensureGlobalApi();
  api.isReady = true;

  if (pendingQueue.length > 0) {
    const queued = pendingQueue.splice(0);
    queued.forEach((payload) => {
      scene?.enqueue?.(payload);
    });
  }
}

export function detach() {
  if (scene) {
    scene.onImpact = null;
    scene.onTicker = null;
    scene.onStateReset = null;
    scene.onPhaseChange = null;
    scene.onDeath = null;
  }
  scene = null;
  if (window.ArenaStage) {
    window.ArenaStage.isReady = false;
  }
}

export function installGlobalBridge() {
  window.ArenaStage = {
    triggerAction(payload) {
      if (!payload || !VALID_ACTIONS.has(payload.type)) {
        console.warn('[ArenaStage] Ignoring unknown action:', payload);
        return Promise.resolve(false);
      }

      const action = { ...payload };
      if (!scene) {
        pendingQueue.push(action);
        return Promise.resolve(true);
      }

      if (typeof scene.enqueue === 'function') {
        return scene.enqueue(action);
      }
      return Promise.resolve(false);
    },

    setCosmetic(id) {
      if (typeof id !== 'string' || !id.trim()) return;
      currentCosmetic = id.trim();
      scene?.setCosmetic?.(currentCosmetic);
    },

    getCosmetic() {
      return currentCosmetic;
    },

    setPostFx(opts) {
      if (!opts || typeof opts !== 'object') return;
      const next = { ...postFx };
      if ('bloom' in opts) next.bloom = Boolean(opts.bloom);
      if ('rays' in opts) next.rays = Boolean(opts.rays);
      if ('tiltShift' in opts) next.tiltShift = Boolean(opts.tiltShift);
      postFx = next;
      scene?.setPostFx?.({ ...postFx });
    },

    getPostFx() {
      return { ...postFx };
    },

    setResolution(dpr) {
      gameHooks.setResolution?.(dpr);
    },

    getFps() {
      if (typeof scene?.getFps === 'function') {
        return scene.getFps();
      }
      return scene?.game?.loop?.actualFps ?? 0;
    },

    isReady: Boolean(scene),
  };

  if (!listenerInstalled && document.body) {
    listenerInstalled = true;
    document.body.addEventListener('arena:action', (e) => {
      window.ArenaStage.triggerAction(e.detail || {});
    });
  }
}

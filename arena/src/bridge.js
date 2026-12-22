import { ARMORS, DEFAULT_EQUIPMENT, SHIELDS, WEAPONS } from './config.js';
import { COSMETICS } from './cosmetics.js';

const STORAGE_KEY = 'ft_arena_gear_v1';

const VALID_ACTIONS = new Set([
  'hit',
  'crit',
  'block',
  'boss_attack',
  'armor_break',
  'phase2',
  'kill',
  'reset',
]);

function normalizeEquipment(raw) {
  const base = { ...DEFAULT_EQUIPMENT };
  if (!raw || typeof raw !== 'object') return base;
  if (typeof raw.armor === 'string' && raw.armor in ARMORS) base.armor = raw.armor;
  if (typeof raw.weapon === 'string' && raw.weapon in WEAPONS) base.weapon = raw.weapon;
  if (typeof raw.shield === 'string' && raw.shield in SHIELDS) base.shield = raw.shield;
  if (typeof raw.cosmetic === 'string' && raw.cosmetic in COSMETICS) {
    base.cosmetic = raw.cosmetic;
  }
  return base;
}

function loadEquipment() {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return { ...DEFAULT_EQUIPMENT };
    return normalizeEquipment(JSON.parse(raw));
  } catch {
    return { ...DEFAULT_EQUIPMENT };
  }
}

function saveEquipment(eq) {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(eq));
  } catch {
    // Ignore storage quota or privacy-mode failures.
  }
}

let scene = null;
let hud = null;
let pendingQueue = [];
let currentEquipment = loadEquipment();
let currentCosmetic = currentEquipment.cosmetic;
let equipListeners = new Set();
let postFx = { bloom: true, rays: true, tiltShift: true };
let gameHooks = { setResolution: null };
let currentParty = null;
let partySimSetter = null;
let listenerInstalled = false;

function notifyEquipChange() {
  const snapshot = { ...currentEquipment };
  equipListeners.forEach((fn) => {
    try {
      fn(snapshot);
    } catch (err) {
      console.warn('[ArenaStage] onEquipChange listener error:', err);
    }
  });
}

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

export function setPartyHooks(hooks) {
  if (hooks && typeof hooks.setSimMode === 'function') {
    partySimSetter = hooks.setSimMode;
  }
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
  scene.setEquipment?.({ ...currentEquipment });
  if (currentParty) {
    scene.setParty?.(currentParty);
  }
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
      if (typeof id !== 'string') return;
      const trimmed = id.trim();
      if (!trimmed || !(trimmed in COSMETICS)) return;
      currentCosmetic = trimmed;
      currentEquipment = { ...currentEquipment, cosmetic: currentCosmetic };
      saveEquipment(currentEquipment);
      scene?.setCosmetic?.(currentCosmetic);
      notifyEquipChange();
    },

    getCosmetic() {
      return currentCosmetic;
    },

    setEquipment(partialEq) {
      if (!partialEq || typeof partialEq !== 'object') return;
      const merged = normalizeEquipment({ ...currentEquipment, ...partialEq });
      currentEquipment = merged;
      currentCosmetic = merged.cosmetic;
      saveEquipment(currentEquipment);
      scene?.setEquipment?.({ ...currentEquipment });
      if ('cosmetic' in partialEq) {
        scene?.setCosmetic?.(currentCosmetic);
      }
      notifyEquipChange();
    },

    getEquipment() {
      return { ...currentEquipment };
    },

    setParty(roster) {
      if (!Array.isArray(roster)) return;
      currentParty = roster;
      scene?.setParty?.(currentParty);
    },

    getParty() {
      return currentParty ? [...currentParty] : null;
    },

    setPartySimMode(mode) {
      partySimSetter?.(mode);
    },

    onEquipChange(fn) {
      if (typeof fn !== 'function') return () => {};
      equipListeners.add(fn);
      return () => {
        equipListeners.delete(fn);
      };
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
    document.body.addEventListener('arena:equip', (e) => {
      window.ArenaStage.setEquipment(e.detail || {});
    });
  }
}

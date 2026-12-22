import { ARMORS, DEFAULT_EQUIPMENT, SHIELDS, WEAPONS } from './config.js';
import { COSMETICS } from './cosmetics.js';
import { mapArenaParty } from './partySync.js';

const STORAGE_KEY = 'ft_arena_gear_v1';
const LAST_EVENT_KEY_PREFIX = 'ft_arena_last_event_run_';

const VALID_ACTIONS = new Set([
  'hit',
  'crit',
  'block',
  'cleanse',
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
  const cosmeticKey =
    typeof raw.cosmetic === 'string'
      ? raw.cosmetic
      : typeof raw.fxId === 'string'
        ? raw.fxId
        : null;
  if (cosmeticKey && cosmeticKey in COSMETICS) {
    base.cosmetic = cosmeticKey;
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

function lastEventStorageKey(runId) {
  return `${LAST_EVENT_KEY_PREFIX}${runId}`;
}

export function getLastSeenEventId(runId) {
  if (runId == null || runId === '') return 0;
  try {
    const raw = window.localStorage.getItem(lastEventStorageKey(runId));
    if (!raw) return 0;
    const parsed = Number.parseInt(raw, 10);
    return Number.isFinite(parsed) && parsed > 0 ? parsed : 0;
  } catch {
    return 0;
  }
}

export function setLastSeenEventId(runId, id) {
  if (runId == null || runId === '') return;
  const numeric = Number.parseInt(String(id), 10);
  if (!Number.isFinite(numeric) || numeric < 0) return;
  try {
    const prev = getLastSeenEventId(runId);
    if (numeric > prev) {
      window.localStorage.setItem(lastEventStorageKey(runId), String(numeric));
    }
  } catch {
    // Ignore storage quota or privacy-mode failures.
  }
}

let bootstrapState = null;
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

function extractServerEquipment(state) {
  if (!state || typeof state !== 'object') return null;
  const me = Array.isArray(state.party) ? state.party.find((m) => m?.isMe) : null;
  if (me?.equipment && typeof me.equipment === 'object') {
    return me.equipment;
  }
  if (state.myLoadout && typeof state.myLoadout === 'object') {
    return state.myLoadout;
  }
  return null;
}

export function getBootstrapState() {
  return bootstrapState;
}

export function setBootstrapState(state) {
  bootstrapState = state && typeof state === 'object' ? state : null;
  if (!bootstrapState) return;

  const serverEq = extractServerEquipment(bootstrapState);
  if (serverEq) {
    currentEquipment = normalizeEquipment({ ...DEFAULT_EQUIPMENT, ...serverEq });
    currentCosmetic = currentEquipment.cosmetic;
    notifyEquipChange();
  }
}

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

function syncFromAuthoritativeState(nextState) {
  if (!nextState || typeof nextState !== 'object') return;
  bootstrapState = nextState;

  if (nextState.runId != null && nextState.latestEventId != null) {
    setLastSeenEventId(nextState.runId, nextState.latestEventId);
  }

  const serverEq = extractServerEquipment(nextState);
  if (serverEq) {
    currentEquipment = normalizeEquipment({ ...currentEquipment, ...serverEq });
    currentCosmetic = currentEquipment.cosmetic;
    scene?.setEquipment?.({ ...currentEquipment });
    scene?.setCosmetic?.(currentCosmetic);
    notifyEquipChange();
  }

  hud?.syncAuthoritativeState?.(nextState);
  scene?.syncBossState?.(nextState.boss);

  if (Array.isArray(nextState.party)) {
    window.ArenaStage.setParty(mapArenaParty(nextState.party));
  }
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
  scene.onTicker = (text, opts) => hud?.onTicker?.(text, opts);
  scene.onRewind = (damageDelta, blockDelta) => hud?.rewindForReplay?.(damageDelta, blockDelta);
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
    scene.onRewind = null;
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
      if (!payload || typeof payload !== 'object') {
        return Promise.resolve(false);
      }

      const rawType = payload.type;
      if (!VALID_ACTIONS.has(rawType)) {
        console.warn('[ArenaStage] Ignoring unknown action:', payload);
        return Promise.resolve(false);
      }

      const action = { ...payload };
      if (action.fxId && !action.cosmetic && action.fxId in COSMETICS) {
        action.cosmetic = action.fxId;
      }

      const targetState = action.state && typeof action.state === 'object' ? action.state : null;
      if (action.eventId != null) {
        const runId = targetState?.runId ?? bootstrapState?.runId;
        if (runId != null) {
          setLastSeenEventId(runId, action.eventId);
        }
      }

      if (targetState) {
        const origOnSettled = action._onSettled;
        action._onSettled = () => {
          origOnSettled?.();
          syncFromAuthoritativeState(targetState);
        };
      }

      if (!scene) {
        pendingQueue.push(action);
        return Promise.resolve(true);
      }

      if (typeof scene.enqueue === 'function') {
        return scene.enqueue(action);
      }
      return Promise.resolve(false);
    },

    syncState(state) {
      syncFromAuthoritativeState(state);
    },

    skipReplay() {
      scene?.skipReplay?.();
    },

    setCosmetic(id) {
      if (typeof id !== 'string') return;
      const trimmed = id.trim();
      if (!trimmed || !(trimmed in COSMETICS)) return;
      currentCosmetic = trimmed;
      currentEquipment = { ...currentEquipment, cosmetic: currentCosmetic };
      if (!bootstrapState) {
        saveEquipment(currentEquipment);
      }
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
      if (!bootstrapState) {
        saveEquipment(currentEquipment);
      }
      scene?.setEquipment?.({ ...currentEquipment });
      if ('cosmetic' in partialEq || 'fxId' in partialEq) {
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
    document.body.addEventListener('arena:sync', (e) => {
      const nextState = e.detail?.state;
      if (nextState) {
        syncFromAuthoritativeState(nextState);
      }
    });
    document.body.addEventListener('arena:equip', (e) => {
      window.ArenaStage.setEquipment(e.detail || {});
    });
  }
}

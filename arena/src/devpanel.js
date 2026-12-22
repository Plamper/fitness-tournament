import { REPLAY_DEV } from './config.js';

function dispatchArenaAction(target, detail) {
  target.dispatchEvent(new CustomEvent('arena:action', { detail, bubbles: true }));
}

function readPostFx(panel) {
  const result = { bloom: true, rays: true, tiltShift: true };
  panel.querySelectorAll('[data-arena-fx]').forEach((input) => {
    const key = input.dataset.arenaFx;
    if (key in result) {
      result[key] = Boolean(input.checked);
    }
  });
  return result;
}

function syncResolutionButtons(panel, activeDpr) {
  panel.querySelectorAll('[data-arena-res]').forEach((btn) => {
    const val = Number(btn.dataset.arenaRes);
    const isActive = val === activeDpr;
    btn.classList.toggle('is-active', isActive);
    btn.setAttribute('aria-pressed', String(isActive));
  });
}

function syncPartyButtons(panel, activeMode) {
  const target = String(activeMode);
  panel.querySelectorAll('[data-arena-party]').forEach((btn) => {
    const isActive = String(btn.dataset.arenaParty) === target;
    btn.classList.toggle('is-active', isActive);
    btn.setAttribute('aria-pressed', String(isActive));
  });
}

export function mountDevPanel() {
  const panel = document.getElementById('arena-dev-panel');
  const stage = document.getElementById('arena-stage');

  if (panel && !panel.dataset.arenaBound) {
    panel.dataset.arenaBound = '1';

    const getSelectedCosmetic = () => {
      const select = panel.querySelector('[data-arena-cosmetic]');
      return select?.value || window.ArenaStage?.getCosmetic?.() || 'default_strike';
    };

    const initialFx = panel.querySelectorAll('[data-arena-fx]');
    if (initialFx.length && window.ArenaStage?.getPostFx) {
      const current = window.ArenaStage.getPostFx();
      initialFx.forEach((input) => {
        const key = input.dataset.arenaFx;
        if (key in current) input.checked = Boolean(current[key]);
      });
    }

    const initialDpr = Math.min(2, Math.max(1, Math.round(window.devicePixelRatio || 1)));
    syncResolutionButtons(panel, initialDpr);
    syncPartyButtons(panel, 'live');

    panel.addEventListener('click', (evt) => {
      const actionBtn = evt.target.closest('[data-arena-action]');
      if (actionBtn && panel.contains(actionBtn)) {
        const action = actionBtn.dataset.arenaAction;
        dispatchArenaAction(actionBtn, {
          type: action,
          cosmetic: getSelectedCosmetic(),
        });
        return;
      }

      const replayBtn = evt.target.closest('[data-arena-replay]');
      if (replayBtn && panel.contains(replayBtn)) {
        REPLAY_DEV.forEach((entry) => {
          dispatchArenaAction(replayBtn, { ...entry });
        });
        return;
      }

      const resBtn = evt.target.closest('[data-arena-res]');
      if (resBtn && panel.contains(resBtn)) {
        const dpr = Number(resBtn.dataset.arenaRes);
        if (Number.isFinite(dpr) && dpr > 0) {
          const clamped = dpr >= 2 ? 2 : 1;
          window.ArenaStage?.setResolution?.(clamped);
          syncResolutionButtons(panel, clamped);
        }
        return;
      }

      const partyBtn = evt.target.closest('[data-arena-party]');
      if (partyBtn && panel.contains(partyBtn)) {
        const val = partyBtn.dataset.arenaParty;
        if (val) {
          window.ArenaStage?.setPartySimMode?.(val);
          syncPartyButtons(panel, val);
        }
      }
    });

    panel.addEventListener('change', (evt) => {
      const target = evt.target;
      if (target.matches('[data-arena-cosmetic]')) {
        window.ArenaStage?.setCosmetic?.(target.value);
        return;
      }
      if (target.matches('[data-arena-fx]')) {
        window.ArenaStage?.setPostFx?.(readPostFx(panel));
      }
    });

    const cosmeticSelect = panel.querySelector('[data-arena-cosmetic]');
    const syncCosmeticSelect = (eq) => {
      if (!cosmeticSelect) return;
      const next = eq?.cosmetic || window.ArenaStage?.getCosmetic?.();
      if (next && cosmeticSelect.value !== next) {
        cosmeticSelect.value = next;
      }
    };
    syncCosmeticSelect();
    const unsubEquip = window.ArenaStage?.onEquipChange?.(syncCosmeticSelect);

    if (import.meta.hot && typeof unsubEquip === 'function') {
      import.meta.hot.dispose(unsubEquip);
    }

    const fpsEl = panel.querySelector('[data-arena-fps]');
    if (fpsEl) {
      const isVisible = () => {
        if (panel.tagName === 'DETAILS') return panel.hasAttribute('open');
        return panel.offsetParent !== null;
      };
      const updateFps = () => {
        if (!isVisible()) return;
        const fps = window.ArenaStage?.getFps?.();
        fpsEl.textContent = Number.isFinite(fps) ? `${Math.round(fps)}` : '--';
      };
      updateFps();
      const timer = window.setInterval(updateFps, 500);
      panel.addEventListener('toggle', updateFps);

      if (import.meta.hot) {
        import.meta.hot.dispose(() => window.clearInterval(timer));
      }
    }
  }

  if (stage && !stage.dataset.arenaCardsBound) {
    stage.dataset.arenaCardsBound = '1';
    stage.addEventListener('click', (evt) => {
      const card = evt.target.closest('[data-arena-card]');
      if (!card || !stage.contains(card)) return;
      const cosmetic = card.dataset.arenaCard || 'default_strike';
      dispatchArenaAction(card, {
        type: 'hit',
        cosmetic,
        actor: 'YOU',
      });
    });
  }
}

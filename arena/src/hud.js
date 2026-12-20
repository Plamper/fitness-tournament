import { BOSS_STATS, DEFAULT_VALUES, INTENTS } from './config.js';

function createInitialState() {
  return {
    hp: BOSS_STATS.maxHp,
    maxHp: BOSS_STATS.maxHp,
    armor: BOSS_STATS.armor,
    maxArmor: BOSS_STATS.armor,
    phase: 1,
    dead: false,
    intentIdx: 0,
  };
}

function formatNumber(value) {
  return Math.max(0, Math.round(value)).toLocaleString('en-US');
}

function pulseClass(el, className, durationMs) {
  if (!el) return;
  el.classList.remove(className);
  // Force reflow so rapid consecutive hits retrigger CSS animations cleanly.
  void el.offsetWidth;
  el.classList.add(className);
  window.clearTimeout(el.__pulseTimer);
  el.__pulseTimer = window.setTimeout(() => {
    el.classList.remove(className);
  }, durationMs);
}

export function createHud() {
  const state = createInitialState();

  const getEls = () => ({
    stage: document.getElementById('arena-stage'),
    hpFill: document.querySelector('[data-arena-hp-fill]'),
    hpDrain: document.querySelector('[data-arena-hp-drain]'),
    hpText: document.querySelector('[data-arena-hp-text]'),
    hpBar: document.querySelector('.boss-hp[role="progressbar"]'),
    armorSegs: Array.from(document.querySelectorAll('[data-arena-armor] .seg')),
    armorWrap: document.querySelector('[data-arena-armor]'),
    intent: document.querySelector('[data-arena-intent]'),
    phase: document.querySelector('[data-arena-phase]'),
    banner: document.querySelector('[data-arena-banner]'),
    ticker: document.querySelector('[data-arena-ticker]'),
  });

  function renderHp() {
    const { hpFill, hpDrain, hpText, hpBar } = getEls();
    const pct = state.maxHp > 0 ? Math.max(0, Math.min(100, (state.hp / state.maxHp) * 100)) : 0;

    if (hpFill) hpFill.style.width = `${pct}%`;
    if (hpDrain) hpDrain.style.width = `${pct}%`;
    if (hpText) hpText.textContent = `${formatNumber(state.hp)} / ${formatNumber(state.maxHp)}`;
    if (hpBar) {
      hpBar.setAttribute('aria-valuemin', '0');
      hpBar.setAttribute('aria-valuemax', String(state.maxHp));
      hpBar.setAttribute('aria-valuenow', String(Math.round(state.hp)));
    }
  }

  function renderArmor() {
    const { armorSegs } = getEls();
    armorSegs.forEach((seg, index) => {
      const isIntact = index < state.armor;
      seg.classList.toggle('is-on', isIntact);
      seg.classList.toggle('is-broken', !isIntact);
    });
  }

  function renderPhaseAndIntent() {
    const { stage, intent, phase } = getEls();
    if (stage) {
      stage.classList.toggle('is-phase2', state.phase >= 2);
      stage.classList.toggle('is-dead', state.dead);
    }
    if (phase) {
      phase.textContent = state.dead ? 'DEFEATED' : state.phase >= 2 ? 'PHASE II' : 'PHASE I';
    }
    if (intent) {
      const label = intent.querySelector('span') || intent;
      label.textContent = state.phase >= 2 ? 'ENRAGED' : INTENTS[state.intentIdx % INTENTS.length];
    }
  }

  function setBanner(text) {
    const { banner } = getEls();
    if (!banner) return;
    if (text) {
      banner.textContent = text;
      banner.hidden = false;
      banner.classList.add('is-visible');
    } else {
      banner.textContent = '';
      banner.hidden = true;
      banner.classList.remove('is-visible');
    }
  }

  function onTicker(text) {
    const { ticker } = getEls();
    if (!ticker) return;
    const trimmed = typeof text === 'string' ? text.trim() : '';
    if (trimmed) {
      ticker.textContent = trimmed;
      ticker.hidden = false;
      ticker.classList.add('is-visible');
    } else {
      ticker.textContent = '';
      ticker.hidden = true;
      ticker.classList.remove('is-visible');
    }
  }

  function onPhaseChange(nextPhase) {
    state.phase = nextPhase >= 2 ? 2 : 1;
    renderPhaseAndIntent();
  }

  function onDeath() {
    state.hp = 0;
    state.dead = true;
    renderHp();
    renderPhaseAndIntent();
    setBanner('VICTORY');
  }

  function reset() {
    Object.assign(state, createInitialState());
    renderHp();
    renderArmor();
    renderPhaseAndIntent();
    setBanner('');
    onTicker('');
  }

  function onImpact(payload = {}) {
    const type = payload.type;

    switch (type) {
      case 'hit':
      case 'crit': {
        const fallback = type === 'crit' ? DEFAULT_VALUES.crit : DEFAULT_VALUES.hit;
        const rawDamage = Number(payload.damage ?? fallback);
        const damage = Number.isFinite(rawDamage) ? Math.max(0, rawDamage) : fallback;
        state.hp = Math.max(0, state.hp - damage);
        if (state.phase === 1) {
          state.intentIdx = (state.intentIdx + 1) % INTENTS.length;
        }
        renderHp();
        renderPhaseAndIntent();
        return {
          shouldPhase2: state.phase === 1 && state.hp > 0 && state.hp <= state.maxHp * 0.5,
          shouldKill: state.hp === 0 && !state.dead,
        };
      }
      case 'block': {
        const { armorWrap } = getEls();
        pulseClass(armorWrap, 'is-pulse', 420);
        return { shouldPhase2: false, shouldKill: false };
      }
      case 'boss_attack': {
        const { intent } = getEls();
        pulseClass(intent, 'is-pulse', 420);
        return { shouldPhase2: false, shouldKill: false };
      }
      case 'armor_break': {
        if (state.armor > 0) {
          state.armor -= 1;
        }
        renderArmor();
        const { armorWrap } = getEls();
        pulseClass(armorWrap, 'is-shake', 360);
        return { shouldPhase2: false, shouldKill: false };
      }
      case 'phase2': {
        onPhaseChange(2);
        return { shouldPhase2: false, shouldKill: false };
      }
      case 'kill': {
        onDeath();
        return { shouldPhase2: false, shouldKill: false };
      }
      case 'reset': {
        reset();
        return { shouldPhase2: false, shouldKill: false };
      }
      default:
        return { shouldPhase2: false, shouldKill: false };
    }
  }

  // Initialize DOM to match starting dummy state.
  renderHp();
  renderArmor();
  renderPhaseAndIntent();
  setBanner('');

  return {
    onImpact,
    onTicker,
    onPhaseChange,
    onDeath,
    reset,
    getState: () => ({ ...state }),
  };
}

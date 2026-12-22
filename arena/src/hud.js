import { getBootstrapState } from './bridge.js';
import { BOSS_STATS, DEFAULT_VALUES, INTENTS } from './config.js';

function createFallbackState() {
  return {
    bossName: BOSS_STATS.name,
    weaknessLabel: '',
    hp: BOSS_STATS.maxHp,
    maxHp: BOSS_STATS.maxHp,
    armor: BOSS_STATS.armor,
    maxArmor: BOSS_STATS.armor,
    phase: 1,
    dead: false,
    intentIdx: 0,
    intentLabel: INTENTS[0],
    teamHp: 0,
    teamMaxHp: 0,
    dailyBlock: 0,
    dailyShieldLocked: false,
    isVulnerable: false,
    isCursed: false,
    hasAuthoritative: false,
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

function setToggleBadge(el, visible) {
  if (!el) return;
  el.hidden = !visible;
  el.classList.toggle('is-active', Boolean(visible));
}

export function createHud() {
  const state = createFallbackState();
  let skipBound = false;

  const getEls = () => ({
    stage: document.getElementById('arena-stage'),
    bossName: document.querySelector('.boss-name'),
    weakness: document.querySelector('[data-arena-weakness]'),
    hpFill: document.querySelector('[data-arena-hp-fill]'),
    hpDrain: document.querySelector('[data-arena-hp-drain]'),
    hpText: document.querySelector('[data-arena-hp-text]'),
    hpBar: document.querySelector('.boss-hp[role="progressbar"]'),
    armorSegs: Array.from(document.querySelectorAll('[data-arena-armor] .seg')),
    armorWrap: document.querySelector('[data-arena-armor]'),
    intent: document.querySelector('[data-arena-intent]'),
    phase: document.querySelector('[data-arena-phase]'),
    teamHpFill: document.querySelector('[data-arena-team-hp-fill]'),
    teamHpText: document.querySelector('[data-arena-team-hp-text]'),
    dailyBlock: document.querySelector('[data-arena-daily-block]'),
    statusShield: document.querySelector('[data-arena-status-shield]'),
    statusVuln: document.querySelector('[data-arena-status-vuln]'),
    statusCursed: document.querySelector('[data-arena-status-cursed]'),
    banner: document.querySelector('[data-arena-banner]'),
    ticker: document.querySelector('[data-arena-ticker]'),
    skipBtn: document.querySelector('[data-arena-skip]'),
  });

  function bindSkipButton() {
    const { skipBtn } = getEls();
    if (!skipBtn || skipBound) return;
    skipBound = true;
    skipBtn.addEventListener('click', (evt) => {
      evt.preventDefault();
      evt.stopPropagation();
      window.ArenaStage?.skipReplay?.();
    });
  }

  function setSkipVisible(visible) {
    const { skipBtn } = getEls();
    bindSkipButton();
    if (!skipBtn) return;
    skipBtn.hidden = !visible;
    skipBtn.classList.toggle('is-visible', Boolean(visible));
  }

  function renderBossName() {
    const { bossName, weakness } = getEls();
    if (bossName && state.bossName) {
      bossName.textContent = state.bossName;
    }
    if (weakness) {
      if (state.weaknessLabel) {
        weakness.textContent = state.weaknessLabel;
        weakness.hidden = false;
      } else if (state.hasAuthoritative) {
        weakness.textContent = '';
        weakness.hidden = true;
      }
    }
  }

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

  function renderTeamAndStatus() {
    const {
      teamHpFill,
      teamHpText,
      dailyBlock,
      statusShield,
      statusVuln,
      statusCursed,
    } = getEls();

    if (teamHpFill && state.teamMaxHp > 0) {
      const teamPct = Math.max(0, Math.min(100, (state.teamHp / state.teamMaxHp) * 100));
      teamHpFill.style.width = `${teamPct}%`;
    }
    if (teamHpText && state.teamMaxHp > 0) {
      teamHpText.textContent = `${formatNumber(state.teamHp)} / ${formatNumber(state.teamMaxHp)}`;
    }
    if (dailyBlock && state.hasAuthoritative) {
      dailyBlock.textContent = formatNumber(state.dailyBlock);
    }

    if (state.hasAuthoritative) {
      setToggleBadge(statusShield, state.dailyShieldLocked);
      setToggleBadge(statusVuln, state.isVulnerable);
      setToggleBadge(statusCursed, state.isCursed);
    }
  }

  function renderPhaseAndIntent() {
    const { stage, intent, phase } = getEls();
    if (stage) {
      stage.classList.toggle('is-phase2', state.phase >= 2);
      stage.classList.toggle('is-dead', state.dead);
    }
    if (phase) {
      if (state.dead) {
        phase.textContent = 'DEFEATED';
      } else if (state.phase >= 3) {
        phase.textContent = 'PHASE III';
      } else if (state.phase === 2) {
        phase.textContent = 'PHASE II';
      } else {
        phase.textContent = 'PHASE I';
      }
    }
    if (intent) {
      const label = intent.querySelector('span') || intent;
      if (state.intentLabel) {
        label.textContent = state.intentLabel;
      } else {
        label.textContent = state.phase >= 2 ? 'ENRAGED' : INTENTS[state.intentIdx % INTENTS.length];
      }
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

  function onTicker(text, opts = {}) {
    const { ticker, skipBtn } = getEls();
    if (!ticker) return;
    const trimmed = typeof text === 'string' ? text.trim() : '';
    const showSkip = Boolean(opts.showSkip);

    if (trimmed) {
      // Preserve child [data-arena-skip] button if it lives inside .arena-ticker
      if (skipBtn && ticker.contains(skipBtn)) {
        let textSpan = ticker.querySelector('[data-arena-ticker-text]');
        if (!textSpan) {
          textSpan = document.createElement('span');
          textSpan.dataset.arenaTickerText = '1';
          ticker.insertBefore(textSpan, skipBtn);
        }
        textSpan.textContent = trimmed;
      } else {
        ticker.textContent = trimmed;
      }
      ticker.hidden = false;
      ticker.classList.add('is-visible');
      setSkipVisible(showSkip);
    } else {
      if (skipBtn && ticker.contains(skipBtn)) {
        const textSpan = ticker.querySelector('[data-arena-ticker-text]');
        if (textSpan) textSpan.textContent = '';
      } else {
        ticker.textContent = '';
      }
      ticker.hidden = true;
      ticker.classList.remove('is-visible');
      setSkipVisible(false);
    }
  }

  function onPhaseChange(nextPhase) {
    state.phase = Math.max(1, Math.min(3, Number(nextPhase) || 1));
    if (!state.hasAuthoritative) {
      state.intentLabel = state.phase >= 2 ? 'ENRAGED' : INTENTS[state.intentIdx % INTENTS.length];
    }
    renderPhaseAndIntent();
  }

  function onDeath() {
    state.hp = 0;
    state.dead = true;
    renderHp();
    renderPhaseAndIntent();
    setBanner('VICTORY');
  }

  function syncAuthoritativeState(arenaState) {
    if (!arenaState || typeof arenaState !== 'object') return;
    const boss = arenaState.boss;
    const team = arenaState.team;
    if (boss && typeof boss === 'object') {
      state.hasAuthoritative = true;
      state.bossName = boss.name || BOSS_STATS.name;
      state.weaknessLabel = boss.weaknessLabel || '';
      state.maxHp = Math.max(1, Number(boss.maxHp) || BOSS_STATS.maxHp);
      state.hp = Math.max(0, Math.min(state.maxHp, Number(boss.hp) ?? state.maxHp));
      state.armor = Math.max(0, Math.min(4, Number(boss.armorSegments ?? boss.armor) || 0));
      state.maxArmor = 4;
      state.phase = Math.max(1, Math.min(3, Number(boss.phase) || 1));
      state.dead = boss.status === 'defeated' || state.hp === 0;
      state.intentLabel = boss.intentLabel || boss.intent || '';
      state.dailyShieldLocked = Boolean(boss.dailyShieldLocked);
      state.isVulnerable = Boolean(boss.isVulnerable);
      state.isCursed = Boolean(boss.isCursed);
    }
    if (team && typeof team === 'object') {
      state.teamMaxHp = Math.max(0, Number(team.maxHp) || 0);
      state.teamHp = Math.max(0, Math.min(state.teamMaxHp, Number(team.hp) ?? 0));
      state.dailyBlock = Math.max(0, Number(team.dailyBlock) || 0);
    }

    renderBossName();
    renderHp();
    renderArmor();
    renderTeamAndStatus();
    renderPhaseAndIntent();
    setBanner(state.dead ? 'VICTORY' : '');
  }

  function rewindForReplay(damageDelta = 0, blockDelta = 0) {
    const dmg = Math.max(0, Number(damageDelta) || 0);
    const blk = Math.max(0, Number(blockDelta) || 0);
    if (dmg > 0) {
      state.hp = Math.min(state.maxHp, state.hp + dmg);
      if (state.dead && state.hp > 0) {
        state.dead = false;
        setBanner('');
      }
      renderHp();
      renderPhaseAndIntent();
    }
    if (blk > 0 && state.hasAuthoritative) {
      state.dailyBlock = Math.max(0, state.dailyBlock - blk);
      renderTeamAndStatus();
    }
  }

  function reset() {
    Object.assign(state, createFallbackState());
    renderBossName();
    renderHp();
    renderArmor();
    renderTeamAndStatus();
    renderPhaseAndIntent();
    setBanner('');
    onTicker('');
  }

  function onImpact(payload = {}) {
    const type = payload.type;
    const hasServerState = Boolean(payload.state && typeof payload.state === 'object');

    switch (type) {
      case 'hit':
      case 'crit': {
        const fallback = type === 'crit' ? DEFAULT_VALUES.crit : DEFAULT_VALUES.hit;
        const rawDamage = Number(payload.damage ?? fallback);
        const damage = Number.isFinite(rawDamage) ? Math.max(0, rawDamage) : fallback;
        state.hp = Math.max(0, state.hp - damage);
        if (!state.hasAuthoritative && state.phase === 1) {
          state.intentIdx = (state.intentIdx + 1) % INTENTS.length;
          state.intentLabel = INTENTS[state.intentIdx];
        }
        renderHp();
        renderPhaseAndIntent();
        if (hasServerState) {
          return {
            shouldPhase2: Boolean(payload.phaseChanged),
            shouldKill: Boolean(payload.killed),
          };
        }
        return {
          shouldPhase2: state.phase === 1 && state.hp > 0 && state.hp <= state.maxHp * 0.5,
          shouldKill: state.hp === 0 && !state.dead,
        };
      }
      case 'block': {
        const blk = Math.max(0, Number(payload.block ?? payload.damage) || 0);
        if (blk > 0 && state.hasAuthoritative) {
          state.dailyBlock += blk;
          renderTeamAndStatus();
        }
        const { armorWrap } = getEls();
        pulseClass(armorWrap, 'is-pulse', 420);
        return { shouldPhase2: false, shouldKill: false };
      }
      case 'cleanse': {
        const { statusCursed } = getEls();
        setToggleBadge(statusCursed, false);
        const { teamHpFill } = getEls();
        pulseClass(teamHpFill?.parentElement, 'is-pulse', 420);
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

  // Hydrate from real bootstrap state when present; otherwise fall back to standalone dummy state.
  const bootstrap = getBootstrapState();
  bindSkipButton();
  if (bootstrap) {
    syncAuthoritativeState(bootstrap);
  } else {
    renderBossName();
    renderHp();
    renderArmor();
    renderTeamAndStatus();
    renderPhaseAndIntent();
    setBanner('');
  }

  return {
    onImpact,
    onTicker,
    onPhaseChange,
    onDeath,
    syncAuthoritativeState,
    rewindForReplay,
    setSkipVisible,
    reset,
    getState: () => ({ ...state }),
  };
}

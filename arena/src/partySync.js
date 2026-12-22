import {
  ARMOR_IDS,
  DAILY_GOAL_PTS,
  PARTY_DEMO_ROSTER,
  SHIELD_IDS,
  WEAPON_IDS,
} from './config.js';
import { setPartyHooks } from './bridge.js';

const MAX_PARTY_SIZE = 11;

function hashString(str) {
  let h = 2166136261;
  const s = String(str || '');
  for (let i = 0; i < s.length; i += 1) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

export function gearForName(name) {
  const h = hashString(name);
  return {
    armor: ARMOR_IDS[h % ARMOR_IDS.length],
    weapon: WEAPON_IDS[(h >>> 4) % WEAPON_IDS.length],
    shield: SHIELD_IDS[(h >>> 8) % SHIELD_IDS.length],
  };
}

function parsePoints(text) {
  const cleaned = String(text || '')
    .replace(/,/g, '')
    .replace(/pts?/gi, '')
    .trim();
  const num = Number.parseFloat(cleaned);
  return Number.isFinite(num) ? Math.max(0, num) : 0;
}

function parseIntSafe(text, fallback = 0) {
  const match = String(text || '').match(/\d+/);
  if (!match) return fallback;
  const num = Number.parseInt(match[0], 10);
  return Number.isFinite(num) ? num : fallback;
}

function attachEquipment(member) {
  const liveEq = member.isMe ? window.ArenaStage?.getEquipment?.() : null;
  const eq = liveEq ? { ...liveEq } : gearForName(member.name);
  return { ...member, equipment: eq };
}

function capRosterWithMe(list, maxCount = MAX_PARTY_SIZE) {
  if (list.length <= maxCount) return list;
  const meIdx = list.findIndex((entry) => entry.isMe);
  if (meIdx < 0 || meIdx < maxCount) {
    return list.slice(0, maxCount);
  }
  return [...list.slice(0, maxCount - 1), list[meIdx]];
}

function buildDemoSlice(count) {
  const size = Math.max(1, Math.min(MAX_PARTY_SIZE, count));
  const slice = PARTY_DEMO_ROSTER.slice(0, size).map((entry) => ({
    name: entry.name,
    points: entry.points,
    streak: entry.streak,
    isMe: Boolean(entry.isMe),
    goalMet: entry.points >= DAILY_GOAL_PTS,
    isWinner: false,
  }));

  const ranked = [...slice].sort((a, b) => b.points - a.points);
  const topPoints = ranked.length > 0 ? ranked[0].points : 0;
  ranked.forEach((member, idx) => {
    member.rank = idx + 1;
    member.isWinner = topPoints > 0 && idx === 0;
  });

  return ranked.map(attachEquipment);
}

export function parseLiveRaceFromDom() {
  const cards = document.querySelectorAll('#dashboard-body .race-card');
  if (cards.length > 0) {
    const parsed = Array.from(cards).map((card, idx) => {
      const name = card.querySelector('.race-athlete a')?.textContent?.trim() || 'Athlete';
      const rank = parseIntSafe(card.querySelector('.race-rank')?.textContent, idx + 1);
      const isMe = card.classList.contains('is-me');
      const isWinner = Boolean(card.querySelector('.icon-crown'));
      const goalMet = Boolean(card.querySelector('.badge-ok'));
      const points = parsePoints(card.querySelector('.race-meta strong')?.textContent);
      const streak = parseIntSafe(card.querySelector('.race-meta .badge')?.textContent, 0);

      return {
        name,
        rank,
        isMe,
        isWinner,
        goalMet,
        points,
        streak,
      };
    });

    return capRosterWithMe(parsed, MAX_PARTY_SIZE).map(attachEquipment);
  }

  const chips = document.querySelectorAll('#dashboard-body .streak-chip');
  if (chips.length > 0) {
    const meName = document.querySelector('.nav-more-name')?.textContent?.trim().toLowerCase() || '';
    const parsed = Array.from(chips).map((chip, idx) => {
      const spans = chip.querySelectorAll('span');
      const nameSpan = Array.from(spans).find(
        (el) => !el.classList.contains('dot') && !el.classList.contains('inline-icon'),
      );
      const name = nameSpan?.textContent?.trim() || 'Athlete';
      const streak = parseIntSafe(chip.querySelector('.inline-icon')?.textContent, 0);
      const goalMet = chip.classList.contains('done');
      const isMe = Boolean(meName) && name.toLowerCase() === meName;

      return {
        name,
        rank: idx + 1,
        isMe,
        isWinner: false,
        goalMet,
        points: 0,
        streak,
      };
    });

    return capRosterWithMe(parsed, MAX_PARTY_SIZE).map(attachEquipment);
  }

  // Standalone preview fallback so the raid party is immediately visible.
  return buildDemoSlice(4);
}

export function buildSimRoster(mode) {
  if (mode === 'live' || mode == null || mode === '') {
    return parseLiveRaceFromDom();
  }
  const numeric = Number(mode);
  if (numeric === 4 || numeric === 8 || numeric === 11) {
    return buildDemoSlice(numeric);
  }
  return parseLiveRaceFromDom();
}

export function mountPartySync() {
  let simMode = 'live';
  try {
    const param = new URLSearchParams(window.location.search).get('party');
    const numeric = Number(param);
    if (numeric === 4 || numeric === 8 || numeric === 11) {
      simMode = numeric;
    }
  } catch {
    // Ignore malformed location search
  }

  const sync = () => {
    window.ArenaStage?.setParty?.(buildSimRoster(simMode));
    const activeVal = String(simMode);
    document.querySelectorAll('[data-arena-party]').forEach((btn) => {
      const isMatch = btn.dataset.arenaParty === activeVal;
      btn.classList.toggle('is-active', isMatch);
      btn.setAttribute('aria-pressed', isMatch ? 'true' : 'false');
    });
  };

  const setSimMode = (mode) => {
    if (mode === 'live') {
      simMode = 'live';
    } else {
      const numeric = Number(mode);
      if (numeric === 4 || numeric === 8 || numeric === 11) {
        simMode = numeric;
      } else {
        simMode = 'live';
      }
    }
    sync();
  };

  setPartyHooks({ setSimMode });
  sync();

  const onAfterSwap = (evt) => {
    if (simMode !== 'live') return;
    const targetId = evt?.detail?.target?.id;
    if (targetId === 'dashboard-body') {
      sync();
    }
  };

  if (document.body) {
    document.body.addEventListener('htmx:afterSwap', onAfterSwap);
  }

  if (import.meta.hot && document.body) {
    import.meta.hot.dispose(() => {
      document.body.removeEventListener('htmx:afterSwap', onAfterSwap);
    });
  }
}

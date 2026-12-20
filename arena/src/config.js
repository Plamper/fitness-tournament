export const DPR_CAP = 2;

export const DEPTH = {
  BG: 0,
  BG_BLUR: 1,
  MIST: 2,
  RAYS_BACK: 3,
  DUST_BACK: 4,
  HALO_BG: 5,
  SHADOW: 10,
  RIM: 11,
  BOSS: 12,
  CORE: 13,
  DEBRIS: 14,
  FX: 15,
  RAYS_FRONT: 16,
  DUST_FRONT: 20,
  FG: 22,
  HALO_FG: 23,
  NUMBERS: 30,
  FLASH: 40,
};

export const FLOOR_Y_NORM = 0.81;
export const BG_BRAZIER_FLAMES = [
  [0.084, 0.621],
  [0.290, 0.592],
  [0.712, 0.586],
  [0.914, 0.621],
];
export const CORE_NORM_P1 = [0.595, 0.393];
export const CORE_NORM_P2 = [0.596, 0.398];

export const BOSS_STATS = { name: 'IRON GOLEM', maxHp: 10000, armor: 4 };
export const DEFAULT_VALUES = { hit: 185, crit: 340, block: 120 };

export const REPLAY_AUTO = [
  { type: 'hit', damage: 185, cosmetic: 'thunder_strike', actor: 'FELIX' },
  { type: 'crit', damage: 340, cosmetic: 'crimson_slash', actor: 'OLIVER' },
];

export const REPLAY_DEV = [
  { type: 'hit', damage: 185, cosmetic: 'thunder_strike', actor: 'FELIX' },
  { type: 'crit', damage: 340, cosmetic: 'crimson_slash', actor: 'OLIVER' },
  { type: 'hit', damage: 212, cosmetic: 'frost_shatter', actor: 'SEBASTIAN' },
];

export const INTENTS = ['SLAM', 'GUARD', 'CHARGE'];
export const FONT_DISPLAY = '"Press Start 2P", monospace';

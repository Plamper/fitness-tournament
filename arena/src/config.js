export const DPR_CAP = 2;

export const DEPTH = {
  BG: 0,
  BG_BLUR: 1,
  MIST: 2,
  RAYS_BACK: 3,
  DUST_BACK: 4,
  HALO_BG: 5,
  GOAL_LINE: 8,
  SHADOW: 10,
  RIM: 11,
  BOSS: 12,
  CORE: 13,
  HERO: 14,
  HERO_GEAR: 15,
  DEBRIS: 18,
  FX: 19,
  RAYS_FRONT: 20,
  DUST_FRONT: 21,
  FG: 22,
  HALO_FG: 23,
  NUMBERS: 30,
  FLASH: 40,
};

export const FLOOR_Y_NORM = 0.81;
export const HERO_X_NORM_DESKTOP = 0.27;
export const HERO_X_NORM_MOBILE = 0.24;
export const BOSS_X_NORM_DESKTOP = 0.77;
export const BOSS_X_NORM_MOBILE = 0.77;

export const BG_BRAZIER_FLAMES = [
  [0.084, 0.621],
  [0.290, 0.592],
  [0.712, 0.586],
  [0.914, 0.621],
];

export const CORE_NORM_P1 = [0.595, 0.393];
export const CORE_NORM_P2 = [0.596, 0.398];

export const SPRITESHEETS = {
  arena_fg_brazier_anim: { key: 'arena_fg_brazier_anim', file: 'arena_fg_brazier_anim.png', frameWidth: 43, frameHeight: 76, frames: 3 },
  eisen_golem_p1_idle: { key: 'eisen_golem_p1_idle', file: 'eisen_golem_p1_idle.png', frameWidth: 114, frameHeight: 110, frames: 3 },
  eisen_golem_p1_attack: { key: 'eisen_golem_p1_attack', file: 'eisen_golem_p1_attack.png', frameWidth: 111, frameHeight: 110, frames: 4 },
  eisen_golem_p2_idle: { key: 'eisen_golem_p2_idle', file: 'eisen_golem_p2_idle.png', frameWidth: 116, frameHeight: 110, frames: 3 },
  eisen_golem_p2_attack: { key: 'eisen_golem_p2_attack', file: 'eisen_golem_p2_attack.png', frameWidth: 114, frameHeight: 110, frames: 4 },
  hero_squire_idle: { key: 'hero_squire_idle', file: 'hero_squire_idle.png', frameWidth: 20, frameHeight: 36, frames: 4 },
  hero_squire_attack: { key: 'hero_squire_attack', file: 'hero_squire_attack.png', frameWidth: 25, frameHeight: 36, frames: 4 },
  hero_paladin_idle: { key: 'hero_paladin_idle', file: 'hero_paladin_idle.png', frameWidth: 24, frameHeight: 36, frames: 4 },
  hero_paladin_attack: { key: 'hero_paladin_attack', file: 'hero_paladin_attack.png', frameWidth: 29, frameHeight: 36, frames: 4 },
  hero_vanguard_idle: { key: 'hero_vanguard_idle', file: 'hero_vanguard_idle.png', frameWidth: 21, frameHeight: 36, frames: 4 },
  hero_vanguard_attack: { key: 'hero_vanguard_attack', file: 'hero_vanguard_attack.png', frameWidth: 28, frameHeight: 36, frames: 4 },
};

export const ARMORS = {
  squire: {
    id: 'squire',
    label: 'Iron Squire',
    idleKey: 'hero_squire_idle',
    attackKey: 'hero_squire_attack',
    icon: '/assets/arena/ui_icon_armor.png',
    accent: '#43bc89',
    handSocket: { x: 0.275, y: -0.32 },
    shieldSocket: { x: -0.22, y: -0.33 },
  },
  paladin: {
    id: 'paladin',
    label: 'Sunplate Paladin',
    idleKey: 'hero_paladin_idle',
    attackKey: 'hero_paladin_attack',
    icon: '/assets/arena/ui_icon_trophy.png',
    accent: '#f3d27a',
    handSocket: { x: 0.25, y: -0.275 },
    shieldSocket: { x: -0.14, y: -0.305 },
  },
  vanguard: {
    id: 'vanguard',
    label: 'Shadow Vanguard',
    idleKey: 'hero_vanguard_idle',
    attackKey: 'hero_vanguard_attack',
    icon: '/assets/arena/ui_icon_gem.png',
    accent: '#5cd7f2',
    handSocket: { x: 0.285, y: -0.32 },
    shieldSocket: { x: -0.19, y: -0.33 },
  },
};

export const WEAPONS = {
  broadsword: {
    id: 'broadsword',
    label: 'Knight Broadsword',
    key: 'weapon_broadsword_mini',
    file: 'weapon_broadsword_mini.png',
    icon: '/assets/arena/weapon_broadsword.png',
    accent: '#9fc6e8',
    scale: 0.90,
    hiltOrigin: [0.24, 0.76],
    baseAngle: 0,
  },
  greataxe: {
    id: 'greataxe',
    label: 'Molten Greataxe',
    key: 'weapon_greataxe_mini',
    file: 'weapon_greataxe_mini.png',
    icon: '/assets/arena/weapon_greataxe.png',
    accent: '#ff9b4a',
    scale: 1.00,
    hiltOrigin: [0.24, 0.72],
    baseAngle: 0,
  },
  stormblade: {
    id: 'stormblade',
    label: 'Stormblade',
    key: 'weapon_stormblade_mini',
    file: 'weapon_stormblade_mini.png',
    icon: '/assets/arena/weapon_stormblade.png',
    accent: '#7fe8ff',
    scale: 1.12,
    hiltOrigin: [0.20, 0.80],
    baseAngle: 0,
  },
  frosthalberd: {
    id: 'frosthalberd',
    label: 'Frost Halberd',
    key: 'weapon_frosthalberd_mini',
    file: 'weapon_frosthalberd_mini.png',
    icon: '/assets/arena/weapon_frosthalberd.png',
    accent: '#bff2ff',
    scale: 1.15,
    hiltOrigin: [0.23, 0.72],
    baseAngle: 0,
  },
};

export const SHIELDS = {
  iron: {
    id: 'iron',
    label: 'Iron Kite Shield',
    key: 'shield_iron_mini',
    file: 'shield_iron_mini.png',
    icon: '/assets/arena/shield_iron.png',
    accent: '#9fc6e8',
    scale: 1.10,
  },
  sun: {
    id: 'sun',
    label: 'Sunplate Shield',
    key: 'shield_sun_mini',
    file: 'shield_sun_mini.png',
    icon: '/assets/arena/shield_sun.png',
    accent: '#f3d27a',
    scale: 1.00,
  },
  aegis: {
    id: 'aegis',
    label: 'Frost Aegis',
    key: 'shield_aegis_mini',
    file: 'shield_aegis_mini.png',
    icon: '/assets/arena/shield_aegis.png',
    accent: '#8fdcec',
    scale: 1.25,
  },
};

export const DEFAULT_EQUIPMENT = {
  armor: 'squire',
  weapon: 'broadsword',
  shield: 'iron',
  cosmetic: 'default_strike',
};

export const ARMOR_IDS = Object.keys(ARMORS);
export const WEAPON_IDS = Object.keys(WEAPONS);
export const SHIELD_IDS = Object.keys(SHIELDS);

export const DAILY_GOAL_PTS = 500;
export const BOSS_STATS = { name: 'IRON GOLEM', maxHp: 10000, armor: 4 };
export const DEFAULT_VALUES = { hit: 185, crit: 340, block: 120, bossAttack: 95 };

export const PARTY_DEMO_ROSTER = [
  { name: 'Felix', points: 540, streak: 7, isMe: true, goalMet: true, isWinner: true },
  { name: 'Oliver', points: 485, streak: 5, isMe: false, goalMet: false, isWinner: false },
  { name: 'Sebastian', points: 510, streak: 9, isMe: false, goalMet: true, isWinner: false },
  { name: 'Lukas', points: 360, streak: 3, isMe: false, goalMet: false, isWinner: false },
  { name: 'Max', points: 295, streak: 2, isMe: false, goalMet: false, isWinner: false },
  { name: 'Jonas', points: 420, streak: 6, isMe: false, goalMet: false, isWinner: false },
  { name: 'Timo', points: 180, streak: 1, isMe: false, goalMet: false, isWinner: false },
  { name: 'Lena', points: 590, streak: 11, isMe: false, goalMet: true, isWinner: false },
  { name: 'Sarah', points: 240, streak: 4, isMe: false, goalMet: false, isWinner: false },
  { name: 'Nico', points: 115, streak: 0, isMe: false, goalMet: false, isWinner: false },
  { name: 'Jan', points: 45, streak: 1, isMe: false, goalMet: false, isWinner: false },
];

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

export const DEV_MODE = (() => {
  try {
    return new URLSearchParams(window.location.search).get('dev') === '1';
  } catch {
    return false;
  }
})();

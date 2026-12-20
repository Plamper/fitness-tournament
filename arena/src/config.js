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
  HERO: 14,
  HERO_GEAR: 15,
  DEBRIS: 16,
  FX: 17,
  RAYS_FRONT: 18,
  DUST_FRONT: 20,
  FG: 22,
  HALO_FG: 23,
  NUMBERS: 30,
  FLASH: 40,
};

export const FLOOR_Y_NORM = 0.81;
export const HERO_X_NORM_DESKTOP = 0.27;
export const HERO_X_NORM_MOBILE = 0.24;
export const BOSS_X_NORM_DESKTOP = 0.72;
export const BOSS_X_NORM_MOBILE = 0.73;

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
  eisen_golem_p1_idle: { key: 'eisen_golem_p1_idle', file: 'eisen_golem_p1_idle.png', frameWidth: 82, frameHeight: 110, frames: 4 },
  eisen_golem_p1_attack: { key: 'eisen_golem_p1_attack', file: 'eisen_golem_p1_attack.png', frameWidth: 70, frameHeight: 110, frames: 4 },
  eisen_golem_p2_idle: { key: 'eisen_golem_p2_idle', file: 'eisen_golem_p2_idle.png', frameWidth: 69, frameHeight: 110, frames: 4 },
  eisen_golem_p2_attack: { key: 'eisen_golem_p2_attack', file: 'eisen_golem_p2_attack.png', frameWidth: 80, frameHeight: 110, frames: 4 },
  hero_squire_idle: { key: 'hero_squire_idle', file: 'hero_squire_idle.png', frameWidth: 53, frameHeight: 72, frames: 4 },
  hero_squire_attack: { key: 'hero_squire_attack', file: 'hero_squire_attack.png', frameWidth: 55, frameHeight: 72, frames: 4 },
  hero_paladin_idle: { key: 'hero_paladin_idle', file: 'hero_paladin_idle.png', frameWidth: 50, frameHeight: 72, frames: 4 },
  hero_paladin_attack: { key: 'hero_paladin_attack', file: 'hero_paladin_attack.png', frameWidth: 48, frameHeight: 72, frames: 4 },
  hero_vanguard_idle: { key: 'hero_vanguard_idle', file: 'hero_vanguard_idle.png', frameWidth: 55, frameHeight: 72, frames: 4 },
  hero_vanguard_attack: { key: 'hero_vanguard_attack', file: 'hero_vanguard_attack.png', frameWidth: 54, frameHeight: 72, frames: 4 },
};

export const ARMORS = {
  squire: {
    id: 'squire',
    label: 'Iron Squire',
    idleKey: 'hero_squire_idle',
    attackKey: 'hero_squire_attack',
    icon: '/assets/arena/ui_icon_armor.png',
    accent: '#43bc89',
  },
  paladin: {
    id: 'paladin',
    label: 'Sunplate Paladin',
    idleKey: 'hero_paladin_idle',
    attackKey: 'hero_paladin_attack',
    icon: '/assets/arena/ui_icon_trophy.png',
    accent: '#f3d27a',
  },
  vanguard: {
    id: 'vanguard',
    label: 'Shadow Vanguard',
    idleKey: 'hero_vanguard_idle',
    attackKey: 'hero_vanguard_attack',
    icon: '/assets/arena/ui_icon_gem.png',
    accent: '#5cd7f2',
  },
};

export const WEAPONS = {
  broadsword: {
    id: 'broadsword',
    label: 'Knight Broadsword',
    key: 'weapon_broadsword',
    file: 'weapon_broadsword.png',
    icon: '/assets/arena/weapon_broadsword.png',
    accent: '#9fc6e8',
    scale: 1.0,
    handX: 0.24,
    handY: -0.34,
    baseAngle: -16,
  },
  greataxe: {
    id: 'greataxe',
    label: 'Molten Greataxe',
    key: 'weapon_greataxe',
    file: 'weapon_greataxe.png',
    icon: '/assets/arena/weapon_greataxe.png',
    accent: '#ff9b4a',
    scale: 1.08,
    handX: 0.24,
    handY: -0.34,
    baseAngle: -14,
  },
  stormblade: {
    id: 'stormblade',
    label: 'Stormblade',
    key: 'weapon_stormblade',
    file: 'weapon_stormblade.png',
    icon: '/assets/arena/weapon_stormblade.png',
    accent: '#7fe8ff',
    scale: 1.04,
    handX: 0.24,
    handY: -0.34,
    baseAngle: -18,
  },
  frosthalberd: {
    id: 'frosthalberd',
    label: 'Frost Halberd',
    key: 'weapon_frosthalberd',
    file: 'weapon_frosthalberd.png',
    icon: '/assets/arena/weapon_frosthalberd.png',
    accent: '#bff2ff',
    scale: 1.12,
    handX: 0.22,
    handY: -0.32,
    baseAngle: -20,
  },
};

export const SHIELDS = {
  iron: {
    id: 'iron',
    label: 'Iron Kite Shield',
    key: 'shield_iron',
    file: 'shield_iron.png',
    icon: '/assets/arena/shield_iron.png',
    accent: '#9fc6e8',
    scale: 0.92,
  },
  sun: {
    id: 'sun',
    label: 'Sunplate Shield',
    key: 'shield_sun',
    file: 'shield_sun.png',
    icon: '/assets/arena/shield_sun.png',
    accent: '#f3d27a',
    scale: 0.95,
  },
  aegis: {
    id: 'aegis',
    label: 'Frost Aegis',
    key: 'shield_aegis',
    file: 'shield_aegis.png',
    icon: '/assets/arena/shield_aegis.png',
    accent: '#8fdcec',
    scale: 0.92,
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

export const BOSS_STATS = { name: 'IRON GOLEM', maxHp: 10000, armor: 4 };
export const DEFAULT_VALUES = { hit: 185, crit: 340, block: 120, bossAttack: 95 };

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

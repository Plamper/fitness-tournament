#[derive(Debug, Clone, Copy)]
pub struct BossConfig {
    pub boss_type: &'static str,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub weakness_label: &'static str,
    pub weakness_tags: &'static [&'static str],
    pub theme_bonus_mult: f64,
    pub sprite_key: &'static str,
    pub tint_hex: Option<&'static str>,
    pub team_max_hp: i64,
}

pub const BOSS_ROSTER: &[BossConfig] = &[
    BossConfig {
        boss_type: "iron_golem",
        name: "Iron Golem",
        subtitle: "Heavy Compounds & Iron",
        weakness_label: "Heavy / Compound",
        weakness_tags: &["heavy", "compound"],
        theme_bonus_mult: 1.5,
        sprite_key: "eisen_golem",
        tint_hex: None,
        team_max_hp: 1000,
    },
    BossConfig {
        boss_type: "markus_ruhlius",
        name: "Markus Ruhlius",
        subtitle: "Gladiator of Pure Mass",
        weakness_label: "Heavy / Push Variants",
        weakness_tags: &["heavy", "push_variant"],
        theme_bonus_mult: 1.6,
        sprite_key: "eisen_golem",
        tint_hex: Some("#ffb36a"),
        team_max_hp: 1000,
    },
    BossConfig {
        boss_type: "one_armed_warden",
        name: "One-Armed Warden",
        subtitle: "Unilateral Discipline",
        weakness_label: "Unilateral",
        weakness_tags: &["unilateral"],
        theme_bonus_mult: 1.65,
        sprite_key: "eisen_golem",
        tint_hex: Some("#9ad8ff"),
        team_max_hp: 1000,
    },
    BossConfig {
        boss_type: "the_hangman",
        name: "The Hangman",
        subtitle: "Isometrics & Grip",
        weakness_label: "Isometric / Grip",
        weakness_tags: &["isometric", "grip"],
        theme_bonus_mult: 1.65,
        sprite_key: "eisen_golem",
        tint_hex: Some("#c2a8ff"),
        team_max_hp: 1000,
    },
    BossConfig {
        boss_type: "root_colossus",
        name: "Root Colossus",
        subtitle: "Lower-Body Titan",
        weakness_label: "Legs",
        weakness_tags: &["legs"],
        theme_bonus_mult: 1.55,
        sprite_key: "eisen_golem",
        tint_hex: Some("#8fd89b"),
        team_max_hp: 1000,
    },
    BossConfig {
        boss_type: "siege_gate",
        name: "Siege Gate",
        subtitle: "Push Variant Fortress",
        weakness_label: "Push Variants",
        weakness_tags: &["push_variant"],
        theme_bonus_mult: 1.55,
        sprite_key: "eisen_golem",
        tint_hex: Some("#ff9a6e"),
        team_max_hp: 1000,
    },
    BossConfig {
        boss_type: "quake_elemental",
        name: "Quake Elemental",
        subtitle: "Core Stability",
        weakness_label: "Core",
        weakness_tags: &["core"],
        theme_bonus_mult: 1.6,
        sprite_key: "eisen_golem",
        tint_hex: Some("#f3d27a"),
        team_max_hp: 1000,
    },
    BossConfig {
        boss_type: "the_purist",
        name: "The Purist",
        subtitle: "Classic Bodyweight",
        weakness_label: "Classics",
        weakness_tags: &["classic"],
        theme_bonus_mult: 1.5,
        sprite_key: "eisen_golem",
        tint_hex: Some("#d8d8d8"),
        team_max_hp: 1000,
    },
];

pub fn boss_by_type(boss_type: &str) -> &'static BossConfig {
    BOSS_ROSTER
        .iter()
        .find(|b| b.boss_type == boss_type)
        .unwrap_or(&BOSS_ROSTER[0])
}

pub fn next_boss_after(current_boss_type: &str) -> &'static BossConfig {
    let idx = BOSS_ROSTER
        .iter()
        .position(|b| b.boss_type == current_boss_type)
        .unwrap_or(0);
    &BOSS_ROSTER[(idx + 1) % BOSS_ROSTER.len()]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BossIntent {
    Slam,
    Fortify,
    Curse,
    EnragedSlam,
}

impl BossIntent {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Slam => "slam",
            Self::Fortify => "fortify",
            Self::Curse => "curse",
            Self::EnragedSlam => "enraged_slam",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "fortify" => Self::Fortify,
            "curse" => Self::Curse,
            "enraged_slam" => Self::EnragedSlam,
            _ => Self::Slam,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Slam => "SLAM",
            Self::Fortify => "FORTIFY",
            Self::Curse => "CURSE",
            Self::EnragedSlam => "ENRAGED SLAM",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Slam => "Heavy midnight strike against team HP.",
            Self::Fortify => "Restores boss armor and deals a lighter strike.",
            Self::Curse => "Applies -15% damage curse until cleansed by a quest.",
            Self::EnragedSlam => "Phase 3 fury strike against team HP.",
        }
    }

    pub fn base_damage(self) -> i64 {
        match self {
            Self::Slam => 260,
            Self::Fortify => 160,
            Self::Curse => 180,
            Self::EnragedSlam => 360,
        }
    }
}

/// Deterministic daily intent roll keyed on `(run_id, ymd, phase)`.
pub fn roll_next_intent(run_id: i64, ymd: &str, phase: i64) -> BossIntent {
    let mut hash: u64 = (run_id as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    for b in ymd.bytes() {
        hash = hash
            .wrapping_mul(1_099_511_628_211)
            .wrapping_add(u64::from(b));
    }
    hash ^= (phase as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    hash ^= hash >> 30;
    hash = hash.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    hash ^= hash >> 27;

    if phase >= 3 {
        match hash % 4 {
            0 => BossIntent::Curse,
            1 => BossIntent::Fortify,
            _ => BossIntent::EnragedSlam,
        }
    } else {
        match hash % 4 {
            0 => BossIntent::Fortify,
            1 => BossIntent::Curse,
            _ => BossIntent::Slam,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_roster_starter_and_rotation() {
        assert_eq!(BOSS_ROSTER.len(), 8);
        assert_eq!(BOSS_ROSTER[0].boss_type, "iron_golem");
        assert_eq!(boss_by_type("unknown").boss_type, "iron_golem");
        assert_eq!(next_boss_after("iron_golem").boss_type, "markus_ruhlius");
        assert_eq!(next_boss_after("the_purist").boss_type, "iron_golem");
    }

    #[test]
    fn test_intent_roundtrip_and_determinism() {
        for intent in [
            BossIntent::Slam,
            BossIntent::Fortify,
            BossIntent::Curse,
            BossIntent::EnragedSlam,
        ] {
            assert_eq!(BossIntent::from_str_lossy(intent.as_str()), intent);
        }
        assert_eq!(BossIntent::Slam.base_damage(), 260);
        assert_eq!(BossIntent::Fortify.base_damage(), 160);
        assert_eq!(BossIntent::Curse.base_damage(), 180);
        assert_eq!(BossIntent::EnragedSlam.base_damage(), 360);

        let a = roll_next_intent(42, "2026-12-22", 1);
        let b = roll_next_intent(42, "2026-12-22", 1);
        assert_eq!(a, b);
    }
}

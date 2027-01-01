use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Default daily point threshold to count as meeting the daily goal and increment streak.
pub const DEFAULT_DAILY_GOAL_POINTS: f64 = 500.0;
pub const DEFAULT_ADDED_LOAD_FACTOR: f64 = 2.0;
pub const DEFAULT_HIGH_REP_MIN_REPS: f64 = 10.0;
pub const DEFAULT_HIGH_REP_MIN_MAX_RATIO: f64 = 0.5;
pub const DEFAULT_HIGH_REP_SLOPE: f64 = 0.5;
pub const DEFAULT_HIGH_REP_OFFSET: f64 = 0.05;
pub const MAX_MODIFIER_DIFFICULTY_SCALER: f64 = 2.0;
pub const DEFAULT_BASE_POINTS_ROUND_STEP: f64 = 0.5;
pub const DEFAULT_CHALLENGE_BASE_POINTS: f64 = 100.0;
pub const DEFAULT_CHALLENGE_STEP_DAYS: i64 = 10;
pub const DEFAULT_CHALLENGE_STEP_POINTS: f64 = 50.0;
pub const DEFAULT_DAILY_VARIABLE_QUESTS_COUNT: usize = 4;
pub const DEFAULT_MACHINE_REP_TIER1_MAX: f64 = 5.0;
pub const DEFAULT_MACHINE_REP_TIER1_PTS: f64 = 3.0;
pub const DEFAULT_MACHINE_REP_TIER2_MAX: f64 = 15.0;
pub const DEFAULT_MACHINE_REP_TIER2_PTS: f64 = 0.8;
pub const DEFAULT_MACHINE_LOAD_SLOPE: f64 = 0.8;
pub const DEFAULT_MACHINE_LOAD_CAP_BW: f64 = 1.25;

fn default_machine_rep_tier1_max() -> f64 {
    DEFAULT_MACHINE_REP_TIER1_MAX
}
fn default_machine_rep_tier1_pts() -> f64 {
    DEFAULT_MACHINE_REP_TIER1_PTS
}
fn default_machine_rep_tier2_max() -> f64 {
    DEFAULT_MACHINE_REP_TIER2_MAX
}
fn default_machine_rep_tier2_pts() -> f64 {
    DEFAULT_MACHINE_REP_TIER2_PTS
}
fn default_machine_load_slope() -> f64 {
    DEFAULT_MACHINE_LOAD_SLOPE
}
fn default_machine_load_cap_bw() -> f64 {
    DEFAULT_MACHINE_LOAD_CAP_BW
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScoringSettings {
    pub daily_goal_points: f64,
    pub added_load_factor: f64,
    pub high_rep_min_reps: f64,
    pub high_rep_min_max_ratio: f64,
    pub high_rep_slope: f64,
    pub high_rep_offset: f64,
    pub base_points_round_step: f64,
    pub challenge_base_points: f64,
    pub challenge_step_days: i64,
    pub challenge_step_points: f64,
    pub daily_variable_quests_count: usize,
    #[serde(default = "default_machine_rep_tier1_max")]
    pub machine_rep_tier1_max: f64,
    #[serde(default = "default_machine_rep_tier1_pts")]
    pub machine_rep_tier1_pts: f64,
    #[serde(default = "default_machine_rep_tier2_max")]
    pub machine_rep_tier2_max: f64,
    #[serde(default = "default_machine_rep_tier2_pts")]
    pub machine_rep_tier2_pts: f64,
    #[serde(default = "default_machine_load_slope")]
    pub machine_load_slope: f64,
    #[serde(default = "default_machine_load_cap_bw")]
    pub machine_load_cap_bw: f64,
}

impl Default for ScoringSettings {
    fn default() -> Self {
        Self {
            daily_goal_points: DEFAULT_DAILY_GOAL_POINTS,
            added_load_factor: DEFAULT_ADDED_LOAD_FACTOR,
            high_rep_min_reps: DEFAULT_HIGH_REP_MIN_REPS,
            high_rep_min_max_ratio: DEFAULT_HIGH_REP_MIN_MAX_RATIO,
            high_rep_slope: DEFAULT_HIGH_REP_SLOPE,
            high_rep_offset: DEFAULT_HIGH_REP_OFFSET,
            base_points_round_step: DEFAULT_BASE_POINTS_ROUND_STEP,
            challenge_base_points: DEFAULT_CHALLENGE_BASE_POINTS,
            challenge_step_days: DEFAULT_CHALLENGE_STEP_DAYS,
            challenge_step_points: DEFAULT_CHALLENGE_STEP_POINTS,
            daily_variable_quests_count: DEFAULT_DAILY_VARIABLE_QUESTS_COUNT,
            machine_rep_tier1_max: DEFAULT_MACHINE_REP_TIER1_MAX,
            machine_rep_tier1_pts: DEFAULT_MACHINE_REP_TIER1_PTS,
            machine_rep_tier2_max: DEFAULT_MACHINE_REP_TIER2_MAX,
            machine_rep_tier2_pts: DEFAULT_MACHINE_REP_TIER2_PTS,
            machine_load_slope: DEFAULT_MACHINE_LOAD_SLOPE,
            machine_load_cap_bw: DEFAULT_MACHINE_LOAD_CAP_BW,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExerciseKind {
    Core,
    Variation,
    Machine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BasePointsMode {
    Fixed,
    Dynamic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MovementCategory {
    Push,
    Pull,
    Legs,
    Core,
}

impl MovementCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Push => "push",
            Self::Pull => "pull",
            Self::Legs => "legs",
            Self::Core => "core",
        }
    }

    pub fn parse_csv(raw: &str) -> Vec<MovementCategory> {
        let mut out = Vec::new();
        for tok in raw.split(',') {
            let cat = match tok.trim().to_ascii_lowercase().as_str() {
                "push" => Some(Self::Push),
                "pull" => Some(Self::Pull),
                "legs" => Some(Self::Legs),
                "core" => Some(Self::Core),
                _ => None,
            };
            if let Some(c) = cat {
                if !out.contains(&c) {
                    out.push(c);
                }
            }
        }
        out
    }

    pub fn to_csv(cats: &[MovementCategory]) -> String {
        cats.iter()
            .map(MovementCategory::as_str)
            .collect::<Vec<_>>()
            .join(",")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExerciseConfig {
    pub id: i64,
    pub name: String,
    pub kind: ExerciseKind,
    pub base_points_mode: BasePointsMode,
    pub fixed_base_points: Option<f64>,
    pub base_exercise: Option<String>,
    pub variation_scaler: f64,
    pub secondary_base_exercise: Option<String>,
    pub secondary_weight: Option<f64>,
    pub categories: Vec<MovementCategory>,
    pub sort_order: i64,
    pub is_active: bool,
    #[serde(default)]
    pub is_isometric: bool,
    #[serde(default)]
    pub form_cue: Option<String>,
    #[serde(default)]
    pub guide_url: Option<String>,
}

impl ExerciseConfig {
    pub fn is_composite(&self) -> bool {
        self.secondary_base_exercise
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
            && self.secondary_weight.unwrap_or(0.0) > 0.0
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModifierConfig {
    pub id: i64,
    pub name: String,
    pub multiplier: f64,
    pub standalone_difficulty_cap: Option<f64>,
    pub sort_order: i64,
    pub is_active: bool,
}

impl ModifierConfig {
    pub fn display_label(&self) -> String {
        let m = self.multiplier;
        let mult_str = if (m - m.round()).abs() < 1e-6 {
            format!("{}", m.round() as i64)
        } else if (m * 10.0 - (m * 10.0).round()).abs() < 1e-6 {
            format!("{m:.1}")
        } else {
            format!("{m:.2}")
        };
        format!("{} ({mult_str}x)", self.name)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScoringConfig {
    pub settings: ScoringSettings,
    pub exercises: Vec<ExerciseConfig>,
    pub modifiers: Vec<ModifierConfig>,
}

impl Default for ScoringConfig {
    fn default() -> Self {
        let core = |id: i64,
                    name: &str,
                    mode: BasePointsMode,
                    fixed: Option<f64>,
                    cats: &[MovementCategory],
                    sort_order: i64,
                    is_isometric: bool| ExerciseConfig {
            id,
            name: name.to_string(),
            kind: ExerciseKind::Core,
            base_points_mode: mode,
            fixed_base_points: fixed,
            base_exercise: None,
            variation_scaler: 1.0,
            secondary_base_exercise: None,
            secondary_weight: None,
            categories: cats.to_vec(),
            sort_order,
            is_active: true,
            is_isometric,
            form_cue: None,
            guide_url: None,
        };

        let var = |id: i64,
                   name: &str,
                   base_ex: &str,
                   scaler: f64,
                   sec_ex: Option<&str>,
                   sec_weight: Option<f64>,
                   cats: &[MovementCategory],
                   sort_order: i64| ExerciseConfig {
            id,
            name: name.to_string(),
            kind: ExerciseKind::Variation,
            base_points_mode: BasePointsMode::Dynamic,
            fixed_base_points: None,
            base_exercise: Some(base_ex.to_string()),
            variation_scaler: scaler,
            secondary_base_exercise: sec_ex.map(ToOwned::to_owned),
            secondary_weight: sec_weight,
            categories: cats.to_vec(),
            sort_order,
            is_active: true,
            is_isometric: false,
            form_cue: None,
            guide_url: None,
        };

        let iso = |id: i64,
                   name: &str,
                   base_ex: &str,
                   scaler: f64,
                   cats: &[MovementCategory],
                   sort_order: i64,
                   form_cue: &str| ExerciseConfig {
            id,
            name: name.to_string(),
            kind: ExerciseKind::Variation,
            base_points_mode: BasePointsMode::Dynamic,
            fixed_base_points: None,
            base_exercise: Some(base_ex.to_string()),
            variation_scaler: scaler,
            secondary_base_exercise: None,
            secondary_weight: None,
            categories: cats.to_vec(),
            sort_order,
            is_active: true,
            is_isometric: true,
            form_cue: Some(form_cue.to_string()),
            guide_url: None,
        };

        let exercises = vec![
            core(
                1,
                "Push-ups",
                BasePointsMode::Dynamic,
                None,
                &[MovementCategory::Push],
                1,
                false,
            ),
            core(
                2,
                "Dips",
                BasePointsMode::Fixed,
                Some(9.5),
                &[MovementCategory::Push],
                2,
                false,
            ),
            core(
                3,
                "Pike Push-ups",
                BasePointsMode::Fixed,
                Some(9.0),
                &[MovementCategory::Push],
                3,
                false,
            ),
            core(
                4,
                "Pull-ups",
                BasePointsMode::Dynamic,
                None,
                &[MovementCategory::Pull],
                4,
                false,
            ),
            core(
                5,
                "Chin-ups",
                BasePointsMode::Fixed,
                Some(8.0),
                &[MovementCategory::Pull],
                5,
                false,
            ),
            core(
                6,
                "Squats",
                BasePointsMode::Dynamic,
                None,
                &[MovementCategory::Legs],
                6,
                false,
            ),
            core(
                7,
                "Knee Raises",
                BasePointsMode::Dynamic,
                None,
                &[MovementCategory::Core],
                7,
                false,
            ),
            core(
                8,
                "Hang (sec)",
                BasePointsMode::Dynamic,
                None,
                &[MovementCategory::Pull],
                8,
                true,
            ),
            var(
                9,
                "Archer Push-ups",
                "Push-ups",
                3.0,
                None,
                None,
                &[MovementCategory::Push],
                11,
            ),
            var(
                10,
                "Calf Raises",
                "Squats",
                0.4,
                None,
                None,
                &[MovementCategory::Legs],
                12,
            ),
            var(
                11,
                "Cossack Squat",
                "Squats",
                1.5,
                None,
                None,
                &[MovementCategory::Legs],
                13,
            ),
            var(
                12,
                "Leg Raises",
                "Knee Raises",
                2.2,
                None,
                None,
                &[MovementCategory::Core],
                14,
            ),
            var(
                13,
                "Muscle-ups",
                "Pull-ups",
                2.0,
                Some("Dips"),
                Some(1.0),
                &[MovementCategory::Pull, MovementCategory::Push],
                15,
            ),
            var(
                14,
                "Pistol Squat",
                "Squats",
                7.0,
                None,
                None,
                &[MovementCategory::Legs],
                16,
            ),
            var(
                15,
                "Pseudo Planch PU",
                "Push-ups",
                3.0,
                None,
                None,
                &[MovementCategory::Push],
                17,
            ),
            var(
                16,
                "Single-Leg Bridge",
                "Squats",
                2.0,
                None,
                None,
                &[MovementCategory::Legs],
                18,
            ),
            var(
                17,
                "Wall Handstand PU",
                "Pike Push-ups",
                3.0,
                None,
                None,
                &[MovementCategory::Push],
                19,
            ),
            var(
                18,
                "Wide Inverted Row",
                "Pull-ups",
                1.0,
                None,
                None,
                &[MovementCategory::Pull],
                20,
            ),
            ExerciseConfig {
                id: 19,
                name: "Machine Push".to_string(),
                kind: ExerciseKind::Machine,
                base_points_mode: BasePointsMode::Fixed,
                fixed_base_points: Some(1.0),
                base_exercise: Some("Push-ups".to_string()),
                variation_scaler: 1.0,
                secondary_base_exercise: None,
                secondary_weight: None,
                categories: vec![MovementCategory::Push],
                sort_order: 31,
                is_active: true,
                is_isometric: false,
                form_cue: None,
                guide_url: None,
            },
            ExerciseConfig {
                id: 20,
                name: "Machine Pull".to_string(),
                kind: ExerciseKind::Machine,
                base_points_mode: BasePointsMode::Fixed,
                fixed_base_points: Some(1.0),
                base_exercise: Some("Pull-ups".to_string()),
                variation_scaler: 1.0,
                secondary_base_exercise: None,
                secondary_weight: None,
                categories: vec![MovementCategory::Pull],
                sort_order: 32,
                is_active: true,
                is_isometric: false,
                form_cue: None,
                guide_url: None,
            },
            ExerciseConfig {
                id: 21,
                name: "Machine Legs".to_string(),
                kind: ExerciseKind::Machine,
                base_points_mode: BasePointsMode::Fixed,
                fixed_base_points: Some(1.0),
                base_exercise: Some("Squats".to_string()),
                variation_scaler: 1.0,
                secondary_base_exercise: None,
                secondary_weight: None,
                categories: vec![MovementCategory::Legs],
                sort_order: 33,
                is_active: true,
                is_isometric: false,
                form_cue: None,
                guide_url: None,
            },
            ExerciseConfig {
                id: 22,
                name: "Machine Core".to_string(),
                kind: ExerciseKind::Machine,
                base_points_mode: BasePointsMode::Fixed,
                fixed_base_points: Some(1.0),
                base_exercise: Some("Knee Raises".to_string()),
                variation_scaler: 1.0,
                secondary_base_exercise: None,
                secondary_weight: None,
                categories: vec![MovementCategory::Core],
                sort_order: 34,
                is_active: true,
                is_isometric: false,
                form_cue: None,
                guide_url: None,
            },
            iso(
                23,
                "Hollow Body Hold (sec)",
                "Knee Raises",
                0.5,
                &[MovementCategory::Core],
                21,
                "Lower back glued to the floor, ribs tucked down, arms overhead and legs straight.",
            ),
            iso(
                24,
                "L-sit (sec)",
                "Knee Raises",
                1.2,
                &[MovementCategory::Core],
                22,
                "Locked elbows, shoulders pushed down, legs straight and parallel to the floor.",
            ),
            iso(
                25,
                "Horse Stance (sec)",
                "Squats",
                1.3,
                &[MovementCategory::Legs],
                23,
                "Wide stance (2-3x shoulders), toes mostly forward, thighs parallel, knees pushed out, upright torso.",
            ),
            iso(
                26,
                "Single-Leg Bridge Hold (sec)",
                "Squats",
                1.0,
                &[MovementCategory::Legs],
                24,
                "One side counts as 1 set. Keep hips level and fully extended with glute squeezed.",
            ),
            iso(
                27,
                "Handstand Hold (sec)",
                "Pike Push-ups",
                0.25,
                &[MovementCategory::Push],
                25,
                "Chest-to-wall or freestanding, locked elbows, tall shoulders, ribs tucked.",
            ),
            iso(
                28,
                "Copenhagen Plank (sec)",
                "Knee Raises",
                0.75,
                &[MovementCategory::Core, MovementCategory::Legs],
                26,
                "One side counts as 1 set. Top leg on bench, body straight from shoulder to ankle, hips lifted.",
            ),
            iso(
                29,
                "Front Lever - Tuck (sec)",
                "Pull-ups",
                0.5,
                &[MovementCategory::Pull],
                27,
                "Straight arms, depressed shoulders, back flat and parallel to the floor with knees tucked.",
            ),
            iso(
                30,
                "Front Lever - Straddle (sec)",
                "Pull-ups",
                1.2,
                &[MovementCategory::Pull],
                28,
                "Straight arms, depressed shoulders, hips open in a straight line with legs straddled wide.",
            ),
            iso(
                31,
                "Front Lever - Full (sec)",
                "Pull-ups",
                2.0,
                &[MovementCategory::Pull],
                29,
                "Straight arms, depressed shoulders, full body horizontal in one rigid line.",
            ),
        ];

        let modifiers = vec![
            ModifierConfig {
                id: 1,
                name: "Standard".to_string(),
                multiplier: 1.0,
                standalone_difficulty_cap: None,
                sort_order: 1,
                is_active: true,
            },
            ModifierConfig {
                id: 2,
                name: "Explosive".to_string(),
                multiplier: 2.0,
                standalone_difficulty_cap: None,
                sort_order: 2,
                is_active: true,
            },
            ModifierConfig {
                id: 3,
                name: "Rings".to_string(),
                multiplier: 2.0,
                standalone_difficulty_cap: None,
                sort_order: 3,
                is_active: true,
            },
            ModifierConfig {
                id: 4,
                name: "Assisted Unilat".to_string(),
                multiplier: 3.0,
                standalone_difficulty_cap: None,
                sort_order: 4,
                is_active: true,
            },
            ModifierConfig {
                id: 5,
                name: "Unilateral".to_string(),
                multiplier: 7.0,
                standalone_difficulty_cap: None,
                sort_order: 5,
                is_active: true,
            },
        ];

        Self {
            settings: ScoringSettings::default(),
            exercises,
            modifiers,
        }
    }
}

impl ScoringConfig {
    pub fn core_exercises(&self) -> Vec<&ExerciseConfig> {
        let mut out: Vec<&ExerciseConfig> = self
            .exercises
            .iter()
            .filter(|e| e.kind == ExerciseKind::Core)
            .collect();
        out.sort_by_key(|e| (e.sort_order, e.id));
        out
    }

    pub fn active_core_exercises(&self) -> Vec<&ExerciseConfig> {
        let mut out: Vec<&ExerciseConfig> = self
            .exercises
            .iter()
            .filter(|e| e.is_active && e.kind == ExerciseKind::Core)
            .collect();
        out.sort_by_key(|e| (e.sort_order, e.id));
        out
    }

    pub fn active_variation_exercises(&self) -> Vec<&ExerciseConfig> {
        let mut out: Vec<&ExerciseConfig> = self
            .exercises
            .iter()
            .filter(|e| e.is_active && e.kind == ExerciseKind::Variation)
            .collect();
        out.sort_by_key(|e| (e.sort_order, e.id));
        out
    }

    pub fn active_non_isometric_core_exercises(&self) -> Vec<&ExerciseConfig> {
        let mut out: Vec<&ExerciseConfig> = self
            .exercises
            .iter()
            .filter(|e| e.is_active && e.kind == ExerciseKind::Core && !e.is_isometric)
            .collect();
        out.sort_by_key(|e| (e.sort_order, e.id));
        out
    }

    pub fn active_non_isometric_variation_exercises(&self) -> Vec<&ExerciseConfig> {
        let mut out: Vec<&ExerciseConfig> = self
            .exercises
            .iter()
            .filter(|e| e.is_active && e.kind == ExerciseKind::Variation && !e.is_isometric)
            .collect();
        out.sort_by_key(|e| (e.sort_order, e.id));
        out
    }

    pub fn active_isometric_exercises(&self) -> Vec<&ExerciseConfig> {
        let mut out: Vec<&ExerciseConfig> = self
            .exercises
            .iter()
            .filter(|e| {
                e.is_active
                    && e.is_isometric
                    && (e.kind == ExerciseKind::Core || e.kind == ExerciseKind::Variation)
            })
            .collect();
        out.sort_by_key(|e| (e.sort_order, e.id));
        out
    }

    pub fn active_machine_exercises(&self) -> Vec<&ExerciseConfig> {
        let mut out: Vec<&ExerciseConfig> = self
            .exercises
            .iter()
            .filter(|e| e.is_active && e.kind == ExerciseKind::Machine)
            .collect();
        out.sort_by_key(|e| (e.sort_order, e.id));
        out
    }

    pub fn active_calisthenics_exercises(&self) -> Vec<&ExerciseConfig> {
        let mut out = self.active_core_exercises();
        out.extend(self.active_variation_exercises());
        out
    }

    pub fn active_exercises(&self) -> Vec<&ExerciseConfig> {
        let mut out = self.active_calisthenics_exercises();
        out.extend(self.active_machine_exercises());
        out
    }

    pub fn active_modifiers(&self) -> Vec<&ModifierConfig> {
        let mut out: Vec<&ModifierConfig> = self.modifiers.iter().filter(|m| m.is_active).collect();
        out.sort_by_key(|m| (m.sort_order, m.id));
        out
    }

    pub fn find_exercise(&self, name: &str) -> Option<&ExerciseConfig> {
        self.exercises.iter().find(|e| e.name == name)
    }

    pub fn is_core_exercise(&self, name: &str) -> bool {
        self.find_exercise(name)
            .map(|e| e.kind == ExerciseKind::Core)
            .unwrap_or(false)
    }

    pub fn is_machine_exercise(&self, name: &str) -> bool {
        self.find_exercise(name)
            .map(|e| e.kind == ExerciseKind::Machine)
            .unwrap_or(false)
    }

    pub fn is_isometric_exercise(&self, name: &str) -> bool {
        self.find_exercise(name)
            .map(|e| e.is_isometric)
            .unwrap_or(false)
    }

    pub fn default_machine_exercise_name(&self) -> Option<&str> {
        self.active_machine_exercises()
            .into_iter()
            .next()
            .map(|e| e.name.as_str())
    }

    pub fn find_modifier(&self, raw: &str) -> Option<&ModifierConfig> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        // 1. Exact case-insensitive match on name or display_label()
        if let Some(m) = self.modifiers.iter().find(|m| {
            trimmed.eq_ignore_ascii_case(&m.name)
                || trimmed.eq_ignore_ascii_case(&m.display_label())
        }) {
            return Some(m);
        }
        // 2. Historical typo support from Prototype sheet ("Assisted Unilateral")
        let lower = trimmed.to_ascii_lowercase();
        if lower.contains("assisted unilat") {
            if let Some(m) = self
                .modifiers
                .iter()
                .find(|m| m.name.eq_ignore_ascii_case("Assisted Unilat"))
            {
                return Some(m);
            }
        }
        // 3. Longest-name substring match so e.g. "Unilateral" never shadows "Assisted Unilat"
        let mut candidates: Vec<&ModifierConfig> = self
            .modifiers
            .iter()
            .filter(|m| lower.contains(&m.name.to_ascii_lowercase()))
            .collect();
        candidates.sort_by_key(|a| std::cmp::Reverse(a.name.len()));
        candidates.into_iter().next()
    }

    pub fn default_exercise_name(&self) -> &str {
        if let Some(pu) = self
            .active_core_exercises()
            .into_iter()
            .find(|e| e.name == "Push-ups")
        {
            return &pu.name;
        }
        if let Some(first_core) = self.active_core_exercises().into_iter().next() {
            return &first_core.name;
        }
        if let Some(first_any) = self.active_exercises().into_iter().next() {
            return &first_any.name;
        }
        "Push-ups"
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AthleteMaxes {
    pub athlete_id: i64,
    pub display_name: String,
    /// Map from core exercise name -> personal max reps (None if unset / -1).
    pub maxes: HashMap<String, Option<f64>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VariableQuestRef {
    pub id: i64,
    pub name: String,
    pub sort_order: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetScoreBreakdown {
    pub base_exercise: String,
    pub variation_scaler: f64,
    pub modifier_multiplier: f64,
    pub load_scaler: f64,
    pub scaled_max: f64,
    pub high_rep_bonus_applied: bool,
    pub effective_reps: f64,
    pub base_points: f64,
    pub personal_scaler: Option<f64>,
    pub points: Option<f64>,
}

/// Round `value` to the nearest multiple of `step` (half-away-from-zero, matching Excel/Sheets `MROUND`).
pub fn mround(value: f64, step: f64) -> f64 {
    if step <= 0.0 || !value.is_finite() {
        return value;
    }
    (value / step).round() * step
}

/// Look up the base core exercise and variation scaler for any exercise name.
pub fn resolve_exercise_spec<'a>(config: &'a ScoringConfig, exercise: &str) -> (&'a str, f64) {
    if let Some(ex) = config.find_exercise(exercise) {
        match ex.kind {
            ExerciseKind::Core => (&ex.name, 1.0),
            ExerciseKind::Variation => {
                let base = ex.base_exercise.as_deref().unwrap_or("Unknown");
                (base, ex.variation_scaler)
            }
            ExerciseKind::Machine => {
                let base = ex.base_exercise.as_deref().unwrap_or("Unknown");
                (base, 1.0)
            }
        }
    } else {
        ("Unknown", 1.0)
    }
}

/// Look up the multiplier for a single modifier token (supports short names and "(2x)" suffixes).
pub fn modifier_multiplier(config: &ScoringConfig, raw: &str) -> f64 {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("Standard") {
        return 1.0;
    }
    if let Some(m) = config.find_modifier(trimmed) {
        return m.multiplier;
    }
    if trimmed.to_ascii_lowercase().contains("assisted unilat") {
        return 3.0;
    }
    1.0
}

/// Parse a comma-separated modifier string into clean modifier names.
pub fn parse_modifiers(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("Standard"))
        .map(ToOwned::to_owned)
        .collect();
    if out.is_empty() {
        out.push("Standard".to_string());
    }
    out
}

/// Compute base points for all exercises in `config` given the active tournament athletes' core maxes.
///
/// Hybrid rule:
/// - `Fixed` core exercises use `fixed_base_points`.
/// - `Dynamic` core exercises compute `MROUND(max_avg / avg, base_points_round_step)` over all positive
///   athlete maxes (`max_avg` computed over active dynamic core exercises, falling back to all dynamic
///   core exercises if none are active).
/// - Variations equal `base_exercise_points * variation_scaler`, or
///   `base_exercise_points * variation_scaler + secondary_base_points * secondary_weight` for composite variations.
pub fn compute_base_points(
    config: &ScoringConfig,
    athletes: &[AthleteMaxes],
) -> HashMap<String, f64> {
    let mut result = HashMap::new();
    let step = config.settings.base_points_round_step.max(1e-6);

    // 1. Fixed core exercises
    for ex in config
        .exercises
        .iter()
        .filter(|e| e.kind == ExerciseKind::Core && e.base_points_mode == BasePointsMode::Fixed)
    {
        result.insert(ex.name.clone(), ex.fixed_base_points.unwrap_or(1.0));
    }

    // 2. Dynamic core exercises
    let mut dynamic_avgs: Vec<(&ExerciseConfig, f64)> = Vec::new();
    for ex in config
        .exercises
        .iter()
        .filter(|e| e.kind == ExerciseKind::Core && e.base_points_mode == BasePointsMode::Dynamic)
    {
        let mut sum = 0.0;
        let mut count = 0usize;
        for athlete in athletes {
            if let Some(Some(val)) = athlete.maxes.get(&ex.name) {
                if *val > 0.0 {
                    sum += *val;
                    count += 1;
                }
            }
        }
        let avg = if count > 0 { sum / (count as f64) } else { 0.0 };
        dynamic_avgs.push((ex, avg));
    }

    let active_max_avg = dynamic_avgs
        .iter()
        .filter(|(ex, _)| ex.is_active)
        .map(|(_, avg)| *avg)
        .fold(0.0_f64, f64::max);
    let max_avg = if active_max_avg > 0.0 {
        active_max_avg
    } else {
        dynamic_avgs
            .iter()
            .map(|(_, avg)| *avg)
            .fold(0.0_f64, f64::max)
    };

    for (ex, avg) in dynamic_avgs {
        let base = if avg > 0.0 && max_avg > 0.0 {
            mround(max_avg / avg, step)
        } else {
            1.0
        };
        result.insert(ex.name.clone(), base);
    }

    // 3. Variations
    for ex in config
        .exercises
        .iter()
        .filter(|e| e.kind == ExerciseKind::Variation)
    {
        let primary_base = ex
            .base_exercise
            .as_deref()
            .and_then(|b| result.get(b).copied())
            .unwrap_or(1.0);
        let val = if ex.is_composite() {
            let sec_base = ex
                .secondary_base_exercise
                .as_deref()
                .and_then(|b| result.get(b).copied())
                .unwrap_or(0.0);
            let sec_w = ex.secondary_weight.unwrap_or(0.0);
            primary_base * ex.variation_scaler + sec_base * sec_w
        } else {
            primary_base * ex.variation_scaler
        };
        result.insert(ex.name.clone(), val);
    }

    // 4. Machine exercises store final computed points directly in effective_reps.
    for ex in config
        .exercises
        .iter()
        .filter(|e| e.kind == ExerciseKind::Machine)
    {
        result.insert(ex.name.clone(), 1.0);
    }

    result
}

/// Compute personal scaling factors `(athlete_id, exercise_name) -> Option<f64>`.
///
/// For each core exercise: `group_max(ex) / athlete_max(ex)` when `athlete_max > 0`, else `None`.
/// Variations inherit their base exercise's scaler; composite variations compute the weighted
/// average of primary and secondary scalers.
pub fn compute_personal_scalers(
    config: &ScoringConfig,
    athletes: &[AthleteMaxes],
) -> HashMap<(i64, String), Option<f64>> {
    let core_names: Vec<&str> = config
        .exercises
        .iter()
        .filter(|e| e.kind == ExerciseKind::Core)
        .map(|e| e.name.as_str())
        .collect();

    let mut group_max: HashMap<&str, f64> = HashMap::new();
    for &core_name in &core_names {
        let max_val = athletes
            .iter()
            .filter_map(|a| a.maxes.get(core_name).copied().flatten())
            .filter(|v| *v > 0.0)
            .fold(0.0_f64, f64::max);
        group_max.insert(core_name, max_val);
    }

    let mut scalers: HashMap<(i64, String), Option<f64>> = HashMap::new();

    for athlete in athletes {
        for &core_name in &core_names {
            let gmax = *group_max.get(core_name).unwrap_or(&0.0);
            let scaler = match athlete.maxes.get(core_name).copied().flatten() {
                Some(amax) if amax > 0.0 && gmax > 0.0 => Some(gmax / amax),
                _ => None,
            };
            scalers.insert((athlete.athlete_id, core_name.to_string()), scaler);
        }

        for ex in config
            .exercises
            .iter()
            .filter(|e| e.kind == ExerciseKind::Variation)
        {
            let primary_scaler = ex
                .base_exercise
                .as_deref()
                .and_then(|b| scalers.get(&(athlete.athlete_id, b.to_string())).copied())
                .flatten();

            let scaler = if ex.is_composite() {
                let sec_scaler = ex
                    .secondary_base_exercise
                    .as_deref()
                    .and_then(|b| scalers.get(&(athlete.athlete_id, b.to_string())).copied())
                    .flatten();
                let w1 = ex.variation_scaler;
                let w2 = ex.secondary_weight.unwrap_or(0.0);
                let w_sum = w1 + w2;
                match (primary_scaler, sec_scaler) {
                    (Some(s1), Some(s2)) if w_sum > 0.0 => Some((w1 * s1 + w2 * s2) / w_sum),
                    _ => None,
                }
            } else {
                primary_scaler
            };
            scalers.insert((athlete.athlete_id, ex.name.clone()), scaler);
        }

        // Machine exercises apply their anchor scaler inside compute_machine_set_points,
        // so the top-level personal_scaler stays 1.0.
        for ex in config
            .exercises
            .iter()
            .filter(|e| e.kind == ExerciseKind::Machine)
        {
            scalers.insert((athlete.athlete_id, ex.name.clone()), Some(1.0));
        }
    }

    scalers
}

/// Resolve the anchor core exercise personal scaler for a machine exercise.
///
/// Falls back to the athlete's average positive core personal scaler, then `1.0`
/// if no core maxes are set yet.
pub fn machine_anchor_personal_scaler(
    config: &ScoringConfig,
    athlete_id: i64,
    exercise: &str,
    athletes: &[AthleteMaxes],
) -> f64 {
    let scalers = compute_personal_scalers(config, athletes);
    let anchor = config
        .find_exercise(exercise)
        .and_then(|e| e.base_exercise.as_deref());
    if let Some(anchor_name) = anchor {
        if let Some(ps) = scalers
            .get(&(athlete_id, anchor_name.to_string()))
            .copied()
            .flatten()
        {
            if ps.is_finite() && ps > 0.0 {
                return ps;
            }
        }
    }

    let mut sum = 0.0;
    let mut count = 0usize;
    for ex in config
        .exercises
        .iter()
        .filter(|e| e.kind == ExerciseKind::Core)
    {
        if let Some(ps) = scalers
            .get(&(athlete_id, ex.name.clone()))
            .copied()
            .flatten()
        {
            if ps.is_finite() && ps > 0.0 {
                sum += ps;
                count += 1;
            }
        }
    }
    if count > 0 {
        sum / (count as f64)
    } else {
        1.0
    }
}

/// Hybrid A2 scoring for a single machine set.
///
/// Returns `(points, load_multiplier)`.
pub fn compute_machine_set_points(
    settings: &ScoringSettings,
    reps: f64,
    load_pct_bw: f64,
    anchor_personal_scaler: f64,
) -> (f64, f64) {
    let r = reps.max(0.0);
    let t1 = settings.machine_rep_tier1_max.max(0.0);
    let t2 = settings.machine_rep_tier2_max.max(t1);
    let effort = r.min(t1) * settings.machine_rep_tier1_pts
        + (r - t1).max(0.0).min(t2 - t1) * settings.machine_rep_tier2_pts;
    let eff_load = (load_pct_bw.max(0.0) * anchor_personal_scaler.max(1.0).sqrt())
        .min(settings.machine_load_cap_bw.max(0.0));
    let load_mult = 1.0 + settings.machine_load_slope.max(0.0) * eff_load;
    (effort * load_mult, load_mult)
}

/// Compute Effective Reps for a single logged set (port of `Logs!G`).
struct EffectiveRepsParams {
    variation_scaler: f64,
    total_mod: f64,
    scaled_max: f64,
}

fn precompute_effective_reps_params(
    config: &ScoringConfig,
    exercise: &str,
    modifiers: &[String],
    added_load_pct_bw: f64,
    athlete_base_max: Option<f64>,
) -> (EffectiveRepsParams, f64, f64) {
    let (_, variation_scaler) = resolve_exercise_spec(config, exercise);
    let active_mods: Vec<&str> = modifiers
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("Standard"))
        .collect();

    let mod_mult = if active_mods.is_empty() {
        1.0
    } else {
        active_mods
            .iter()
            .map(|m| modifier_multiplier(config, m))
            .product::<f64>()
    };

    let load_scaler = 1.0 + added_load_pct_bw.max(0.0) * config.settings.added_load_factor;
    let total_mod = mod_mult * load_scaler;

    let raw_difficulty_mod = if active_mods.len() == 1 {
        config
            .find_modifier(active_mods[0])
            .and_then(|m| m.standalone_difficulty_cap)
            .unwrap_or(mod_mult)
    } else {
        mod_mult
    };
    let difficulty_mod = raw_difficulty_mod.min(MAX_MODIFIER_DIFFICULTY_SCALER);

    let effective_scaler = variation_scaler * difficulty_mod * load_scaler;
    let base_max = athlete_base_max.filter(|m| *m > 0.0).unwrap_or(0.0);
    let scaled_max = if effective_scaler > 0.0 {
        base_max / effective_scaler
    } else {
        0.0
    };

    (
        EffectiveRepsParams {
            variation_scaler,
            total_mod,
            scaled_max,
        },
        mod_mult,
        load_scaler,
    )
}

fn effective_reps_from_params(
    settings: &ScoringSettings,
    params: &EffectiveRepsParams,
    reps: f64,
) -> (f64, bool) {
    let high_rep_bonus_applied = reps >= settings.high_rep_min_reps
        && params.scaled_max > 0.0
        && reps >= settings.high_rep_min_max_ratio * params.scaled_max;

    let base_calc = if high_rep_bonus_applied {
        let bonus_pct = ((reps / params.scaled_max) * settings.high_rep_slope
            - settings.high_rep_offset)
            .max(0.0);
        reps * (1.0 + bonus_pct)
    } else {
        reps
    };

    (base_calc * params.total_mod, high_rep_bonus_applied)
}

pub fn compute_effective_reps(
    config: &ScoringConfig,
    exercise: &str,
    reps: f64,
    modifiers: &[String],
    added_load_pct_bw: f64,
    athlete_base_max: Option<f64>,
) -> (f64, f64, f64, f64, f64, bool) {
    let (params, mod_mult, load_scaler) = precompute_effective_reps_params(
        config,
        exercise,
        modifiers,
        added_load_pct_bw,
        athlete_base_max,
    );
    let (effective_reps, high_rep_bonus_applied) =
        effective_reps_from_params(&config.settings, &params, reps);
    (
        effective_reps,
        params.variation_scaler,
        mod_mult,
        load_scaler,
        params.scaled_max,
        high_rep_bonus_applied,
    )
}

/// Full scoring breakdown for a single set (used for live HTMX preview and set insertion).
pub fn score_set(
    config: &ScoringConfig,
    athlete_id: i64,
    exercise: &str,
    reps: f64,
    modifiers: &[String],
    added_load_pct_bw: f64,
    athletes: &[AthleteMaxes],
) -> SetScoreBreakdown {
    let (base_exercise, _) = resolve_exercise_spec(config, exercise);
    if config.is_machine_exercise(exercise) {
        let anchor_ps = machine_anchor_personal_scaler(config, athlete_id, exercise, athletes);
        let (pts, load_mult) =
            compute_machine_set_points(&config.settings, reps, added_load_pct_bw, anchor_ps);
        return SetScoreBreakdown {
            base_exercise: base_exercise.to_string(),
            variation_scaler: 1.0,
            modifier_multiplier: 1.0,
            load_scaler: load_mult,
            scaled_max: 0.0,
            high_rep_bonus_applied: false,
            effective_reps: pts,
            base_points: 1.0,
            personal_scaler: Some(1.0),
            points: Some(pts),
        };
    }

    let athlete_base_max = athletes
        .iter()
        .find(|a| a.athlete_id == athlete_id)
        .and_then(|a| a.maxes.get(base_exercise).copied().flatten());

    let (
        effective_reps,
        variation_scaler,
        modifier_multiplier,
        load_scaler,
        scaled_max,
        high_rep_bonus_applied,
    ) = compute_effective_reps(
        config,
        exercise,
        reps,
        modifiers,
        added_load_pct_bw,
        athlete_base_max,
    );

    let base_points_map = compute_base_points(config, athletes);
    let scalers_map = compute_personal_scalers(config, athletes);
    let base_points = *base_points_map.get(exercise).unwrap_or(&0.0);
    let personal_scaler = scalers_map
        .get(&(athlete_id, exercise.to_string()))
        .copied()
        .flatten();
    let points = personal_scaler.map(|ps| effective_reps * base_points * ps);

    SetScoreBreakdown {
        base_exercise: base_exercise.to_string(),
        variation_scaler,
        modifier_multiplier,
        load_scaler,
        scaled_max,
        high_rep_bonus_applied,
        effective_reps,
        base_points,
        personal_scaler,
        points,
    }
}

pub const EMOM_PERCENTAGES: &[u32] = &[
    20, 25, 30, 35, 40, 45, 50, 55, 60, 65, 70, 75, 80, 85, 90, 95, 100,
];
pub const EMOM_MAX_ROUNDS: u32 = 180;

pub fn is_valid_emom_percentage(pct: u32) -> bool {
    EMOM_PERCENTAGES.contains(&pct)
}

#[derive(Debug, Clone, PartialEq)]
pub struct EmomPreview {
    pub exercise: String,
    pub base_exercise: String,
    pub pct: u32,
    pub scaled_max: f64,
    pub target_reps: u32,
    pub rounds: u32,
    pub total_reps: u32,
    pub points_per_round: f64,
    pub total_points: f64,
    pub high_rep_bonus_applied: bool,
}

/// Compute target reps per minute and total effort points for a calisthenics EMOM session.
/// Uses `scaled_max = athlete_base_max / variation_scaler` and delegates round scoring to `score_set`.
pub fn compute_emom_preview(
    config: &ScoringConfig,
    athlete_id: i64,
    exercise: &str,
    pct: u32,
    rounds: u32,
    athletes: &[AthleteMaxes],
) -> Option<EmomPreview> {
    if !is_valid_emom_percentage(pct)
        || rounds == 0
        || rounds > EMOM_MAX_ROUNDS
        || config.is_machine_exercise(exercise)
    {
        return None;
    }
    config.find_exercise(exercise)?;
    let (base_exercise, variation_scaler) = resolve_exercise_spec(config, exercise);
    if variation_scaler <= 0.0 {
        return None;
    }
    let athlete_base_max = athletes
        .iter()
        .find(|a| a.athlete_id == athlete_id)
        .and_then(|a| a.maxes.get(base_exercise).copied().flatten())
        .filter(|&m| m > 0.0)?;
    let scaled_max = athlete_base_max / variation_scaler;
    if !scaled_max.is_finite() || scaled_max <= 0.0 {
        return None;
    }
    let target_reps = ((scaled_max * (pct as f64) / 100.0).round().max(1.0)) as u32;
    let breakdown = score_set(
        config,
        athlete_id,
        exercise,
        target_reps as f64,
        &[],
        0.0,
        athletes,
    );
    let points_per_round = breakdown.points.filter(|&p| p > 0.0 && p.is_finite())?;
    let total_reps = target_reps.saturating_mul(rounds);
    let total_points = points_per_round * (rounds as f64);

    Some(EmomPreview {
        exercise: exercise.to_string(),
        base_exercise: base_exercise.to_string(),
        pct,
        scaled_max,
        target_reps,
        rounds,
        total_reps,
        points_per_round,
        total_points,
        high_rep_bonus_applied: breakdown.high_rep_bonus_applied,
    })
}

/// Points-per-Exercise display value (`MROUND(personal_scaler * base_points, base_points_round_step)`).
pub fn points_per_exercise_display(
    config: &ScoringConfig,
    base_points: f64,
    personal_scaler: f64,
) -> f64 {
    mround(
        personal_scaler * base_points,
        config.settings.base_points_round_step.max(1e-6),
    )
}

/// Convert a Gregorian `(year, month, day)` date to the Excel / Google Sheets serial number
/// (epoch `1899-12-30`, so `2026-12-16` == `46372`).
pub fn ymd_to_excel_serial(year: i32, month: u32, day: u32) -> i64 {
    fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
        let y = y - if m <= 2 { 1 } else { 0 };
        let era = if y >= 0 { y } else { y - 399 } / 400;
        let yoe = y - era * 400;
        let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146097 + doe - 719468
    }
    days_from_civil(year as i64, month as i64, day as i64) + 25569
}

/// Deterministically select `count` variable quests for a given `excel_date_serial`.
/// Mirrors Google Sheets: `SORT(Settings!H74:H81, BYROW(..., LAMBDA(r, SIN(TODAY() * ROW(r)))), TRUE)`
/// where `ROW(r)` is `74 + sort_order` (0-based `sort_order`).
pub fn select_daily_variable_quests(
    quests: &[VariableQuestRef],
    excel_date_serial: i64,
    count: usize,
) -> Vec<i64> {
    let mut scored: Vec<(f64, i64, i64)> = quests
        .iter()
        .map(|q| {
            let sheet_row = 74 + q.sort_order;
            let key = ((excel_date_serial as f64) * (sheet_row as f64)).sin();
            (key, q.sort_order, q.id)
        })
        .collect();
    scored.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    scored
        .into_iter()
        .take(count)
        .map(|(_, _, id)| id)
        .collect()
}

/// Compute points awarded for completing `day_number` (1-indexed) of `100 Days of Burpees`.
pub fn compute_challenge_day_points(settings: &ScoringSettings, day_number: i64) -> f64 {
    let step_days = settings.challenge_step_days.max(1);
    let tier = (day_number.max(0) / step_days) as f64;
    settings.challenge_base_points + tier * settings.challenge_step_points
}

/// Compute live daily goal status and displayed streak (`stored_streak + 1` if today's points >= daily goal).
pub fn compute_live_streak(
    settings: &ScoringSettings,
    stored_streak: i64,
    today_points: f64,
) -> (bool, i64) {
    let goal_met = today_points >= settings.daily_goal_points;
    let display_streak = stored_streak + if goal_met { 1 } else { 0 };
    (goal_met, display_streak)
}

pub const STREAK_REPAIR_POINTS: f64 = 5000.0;

/// Compute `(goal_met, live_streak, repaired_today)` accounting for a 1-day 5000-pt repair window.
pub fn compute_live_streak_with_repair(
    settings: &ScoringSettings,
    stored_streak: i64,
    today_points: f64,
    repairable_streak: i64,
    is_repair_day: bool,
) -> (bool, i64, bool) {
    if is_repair_day && repairable_streak > 0 && today_points >= STREAK_REPAIR_POINTS {
        return (true, repairable_streak + 2, true);
    }
    let (goal_met, live_streak) = compute_live_streak(settings, stored_streak, today_points);
    (goal_met, live_streak, false)
}

/// Classify any exercise into movement categories (used by the `Full Body Athlete` quest tracker).
pub fn exercise_categories(config: &ScoringConfig, exercise: &str) -> Vec<MovementCategory> {
    config
        .find_exercise(exercise)
        .map(|e| e.categories.clone())
        .unwrap_or_default()
}

/// Compute the minimum integer reps in a single set required to trigger the high-rep fatigue bonus.
pub fn high_rep_bonus_threshold(
    config: &ScoringConfig,
    exercise: &str,
    modifiers: &[String],
    added_load_pct_bw: f64,
    athlete_base_max: Option<f64>,
) -> Option<u32> {
    if config.is_machine_exercise(exercise) {
        return None;
    }
    let (_, _, _, _, scaled_max, _) = compute_effective_reps(
        config,
        exercise,
        1.0,
        modifiers,
        added_load_pct_bw,
        athlete_base_max,
    );
    if scaled_max <= 0.0 {
        return None;
    }
    let threshold = (config.settings.high_rep_min_max_ratio * scaled_max)
        .ceil()
        .max(config.settings.high_rep_min_reps);
    Some(threshold as u32)
}

/// Find the smallest integer reps `r in 1..=2000` in a single set that scores at least `target_points`.
pub fn reps_needed_for_points(
    config: &ScoringConfig,
    athlete_id: i64,
    exercise: &str,
    modifiers: &[String],
    added_load_pct_bw: f64,
    target_points: f64,
    athletes: &[AthleteMaxes],
) -> Option<u32> {
    if target_points <= 0.0 {
        return Some(0);
    }
    if config.is_machine_exercise(exercise) {
        let max_reps = (config.settings.machine_rep_tier2_max.ceil() as u32).max(1);
        let anchor_ps = machine_anchor_personal_scaler(config, athlete_id, exercise, athletes);
        for r in 1..=max_reps {
            let (pts, _) = compute_machine_set_points(
                &config.settings,
                r as f64,
                added_load_pct_bw,
                anchor_ps,
            );
            if pts >= target_points {
                return Some(r);
            }
        }
        return None;
    }

    let base_points_map = compute_base_points(config, athletes);
    let scalers_map = compute_personal_scalers(config, athletes);
    let base_points = *base_points_map.get(exercise).unwrap_or(&0.0);
    let personal_scaler = scalers_map
        .get(&(athlete_id, exercise.to_string()))
        .copied()
        .flatten()?;
    let pts_per_eff = base_points * personal_scaler;
    if pts_per_eff <= 0.0 {
        return None;
    }

    let (base_exercise, _) = resolve_exercise_spec(config, exercise);
    let athlete_base_max = athletes
        .iter()
        .find(|a| a.athlete_id == athlete_id)
        .and_then(|a| a.maxes.get(base_exercise).copied().flatten());
    let (params, _, _) = precompute_effective_reps_params(
        config,
        exercise,
        modifiers,
        added_load_pct_bw,
        athlete_base_max,
    );

    for r in 1..=2000_u32 {
        let (eff, _) = effective_reps_from_params(&config.settings, &params, r as f64);
        if eff * pts_per_eff >= target_points {
            return Some(r);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE_CORE_NAMES: [&str; 8] = [
        "Push-ups",
        "Dips",
        "Pike Push-ups",
        "Pull-ups",
        "Chin-ups",
        "Squats",
        "Knee Raises",
        "Hang (sec)",
    ];

    fn fixture_athletes() -> Vec<AthleteMaxes> {
        let rows: [(&str, [f64; 8]); 11] = [
            // Push-ups, Dips, Pike Push-ups, Pull-ups, Chin-ups, Squats, Knee Raises, Hang (sec)
            ("Seb", [45.0, 24.0, 13.0, 25.0, 24.0, 110.0, 32.0, 80.0]),
            ("Oliver", [52.0, 32.0, 16.0, 25.0, 28.0, 130.0, 60.0, 92.0]),
            (
                "Fabian P",
                [62.0, 22.0, 22.0, 14.0, 10.0, 132.0, 28.0, 71.0],
            ),
            ("Felix P", [58.0, 34.0, 26.0, 19.0, 16.0, 200.0, 34.0, 75.0]),
            ("Nikolai", [31.0, 9.0, 6.0, 17.0, 16.0, 101.0, 15.0, 142.0]),
            ("Leon", [50.0, 20.0, 19.0, 18.0, 20.0, 140.0, 23.0, 56.0]),
            ("Paul", [33.0, 8.0, 1.0, 4.0, 4.0, 100.0, 20.0, 40.0]),
            (
                "Fabian K",
                [40.0, 12.0, 10.0, 11.0, 11.0, 50.0, 30.0, 120.0],
            ),
            ("Alex", [-1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0]),
            ("Marduk", [26.0, 20.0, -1.0, 7.0, 5.0, 121.0, 20.0, 21.0]),
            ("Ecki", [42.0, -1.0, -1.0, 7.0, -1.0, 100.0, -1.0, -1.0]),
        ];
        rows.iter()
            .enumerate()
            .map(|(idx, (name, vals))| {
                let mut maxes = HashMap::new();
                for (c_idx, core_name) in FIXTURE_CORE_NAMES.iter().enumerate() {
                    let v = vals[c_idx];
                    maxes.insert(
                        (*core_name).to_string(),
                        if v > 0.0 { Some(v) } else { None },
                    );
                }
                AthleteMaxes {
                    athlete_id: (idx + 1) as i64,
                    display_name: (*name).to_string(),
                    maxes,
                }
            })
            .collect()
    }

    #[test]
    fn test_base_points_match_settings_sheet() {
        let cfg = ScoringConfig::default();
        let athletes = fixture_athletes();
        let bp = compute_base_points(&cfg, &athletes);
        assert_eq!(bp["Chin-ups"], 8.0);
        assert_eq!(bp["Dips"], 9.5);
        assert_eq!(bp["Pike Push-ups"], 9.0);
        assert_eq!(bp["Push-ups"], 2.5);
        assert_eq!(bp["Pull-ups"], 8.0);
        assert_eq!(bp["Squats"], 1.0);
        assert_eq!(bp["Knee Raises"], 4.0);
        assert_eq!(bp["Hang (sec)"], 1.5);
        assert_eq!(bp["Muscle-ups"], 25.5);
        assert_eq!(bp["Wall Handstand PU"], 27.0);
        assert_eq!(bp["Leg Raises"], 8.8);
    }

    #[test]
    fn test_isometric_grouping_categories_and_base_points() {
        let cfg = ScoringConfig::default();
        let athletes = fixture_athletes();
        let bp = compute_base_points(&cfg, &athletes);
        let scalers = compute_personal_scalers(&cfg, &athletes);

        let core_names: Vec<&str> = cfg
            .active_non_isometric_core_exercises()
            .into_iter()
            .map(|e| e.name.as_str())
            .collect();
        assert!(!core_names.contains(&"Hang (sec)"));
        assert!(cfg
            .active_core_exercises()
            .iter()
            .any(|e| e.name == "Hang (sec)"));

        let var_names: Vec<&str> = cfg
            .active_non_isometric_variation_exercises()
            .into_iter()
            .map(|e| e.name.as_str())
            .collect();
        let iso_names: Vec<&str> = cfg
            .active_isometric_exercises()
            .into_iter()
            .map(|e| e.name.as_str())
            .collect();
        let expected_isos = vec![
            "Hang (sec)",
            "Hollow Body Hold (sec)",
            "L-sit (sec)",
            "Horse Stance (sec)",
            "Single-Leg Bridge Hold (sec)",
            "Handstand Hold (sec)",
            "Copenhagen Plank (sec)",
            "Front Lever - Tuck (sec)",
            "Front Lever - Straddle (sec)",
            "Front Lever - Full (sec)",
        ];
        assert_eq!(iso_names, expected_isos);
        for name in &expected_isos[1..] {
            assert!(!var_names.contains(name), "{name} should be in isometrics");
            assert!(cfg.is_isometric_exercise(name));
            assert!(cfg.find_exercise(name).unwrap().form_cue.is_some());
        }
        assert!(cfg.is_isometric_exercise("Hang (sec)"));
        assert!(!cfg.is_isometric_exercise("Push-ups"));

        // Verify base points match anchor * scaler
        assert!((bp["Hollow Body Hold (sec)"] - 2.0).abs() < 1e-6);
        assert!((bp["L-sit (sec)"] - 4.8).abs() < 1e-6);
        assert!((bp["Horse Stance (sec)"] - 1.3).abs() < 1e-6);
        assert!((bp["Single-Leg Bridge Hold (sec)"] - 1.0).abs() < 1e-6);
        assert!((bp["Handstand Hold (sec)"] - 2.25).abs() < 1e-6);
        assert!((bp["Copenhagen Plank (sec)"] - 3.0).abs() < 1e-6);
        assert!((bp["Front Lever - Tuck (sec)"] - 4.0).abs() < 1e-6);
        assert!((bp["Front Lever - Straddle (sec)"] - 9.6).abs() < 1e-6);
        assert!((bp["Front Lever - Full (sec)"] - 16.0).abs() < 1e-6);

        // Handstand Hold inherits Pike Push-ups personal scaler
        assert_eq!(
            scalers[&(1, "Handstand Hold (sec)".to_string())],
            scalers[&(1, "Pike Push-ups".to_string())]
        );

        // Only Copenhagen Plank has multiple categories
        for name in &expected_isos[1..] {
            let cats = exercise_categories(&cfg, name);
            if *name == "Copenhagen Plank (sec)" {
                assert_eq!(cats, vec![MovementCategory::Core, MovementCategory::Legs]);
            } else {
                assert_eq!(cats.len(), 1, "{name} should have a single category");
            }
        }
    }

    #[test]
    fn test_points_per_exercise_matrix_and_oliver_calf_raises_normalized() {
        let cfg = ScoringConfig::default();
        let athletes = fixture_athletes();
        let bp = compute_base_points(&cfg, &athletes);
        let scalers = compute_personal_scalers(&cfg, &athletes);

        let ppe = |name: &str, ex: &str| -> Option<f64> {
            let id = athletes
                .iter()
                .find(|a| a.display_name == name)
                .unwrap()
                .athlete_id;
            scalers
                .get(&(id, ex.to_string()))
                .copied()
                .flatten()
                .map(|s| points_per_exercise_display(&cfg, bp[ex], s))
        };

        assert_eq!(ppe("Seb", "Chin-ups"), Some(9.5));
        assert_eq!(ppe("Felix P", "Dips"), Some(9.5));
        assert_eq!(ppe("Seb", "Muscle-ups"), Some(29.0));
        assert_eq!(ppe("Paul", "Wall Handstand PU"), Some(702.0));
        assert_eq!(ppe("Alex", "Push-ups"), None);
        // Normalized Oliver Calf Raises: Squats base 1.0 * 0.4 * (200/130) = 0.615 -> 0.5
        assert_eq!(ppe("Oliver", "Calf Raises"), Some(0.5));
    }

    #[test]
    fn test_effective_reps_and_2026_12_16_totals() {
        let cfg = ScoringConfig::default();
        let athletes = fixture_athletes();
        let seb_id = 1;
        let oliver_id = 2;

        // Seb: 3 sets x 11 Explosive Squats -> each set 22.0 eff reps, 40.0 pts -> 120.0 pts
        let seb_squats = score_set(
            &cfg,
            seb_id,
            "Squats",
            11.0,
            &["Explosive".to_string()],
            0.0,
            &athletes,
        );
        assert!((seb_squats.effective_reps - 22.0).abs() < 1e-6);
        assert!((seb_squats.points.unwrap() * 3.0 - 120.0).abs() < 1e-4);

        // Seb: 3 sets x 11 Standard Push-ups (11 < 0.5 * 45 => no high-rep bonus -> 3 * 11 * 2.5 * (62/45) = 113.6667)
        let seb_pu = score_set(
            &cfg,
            seb_id,
            "Push-ups",
            11.0,
            &["Standard".to_string()],
            0.0,
            &athletes,
        );
        assert!(!seb_pu.high_rep_bonus_applied);
        assert!((seb_pu.points.unwrap() * 3.0 - 113.6666667).abs() < 1e-4);

        // Seb total on 2026-12-16: 120 + 113.6666667 + 250 (Burpees) + 150 (Wall Y-Raise) = 633.6666667
        let seb_total =
            seb_squats.points.unwrap() * 3.0 + seb_pu.points.unwrap() * 3.0 + 250.0 + 150.0;
        assert!((seb_total - 633.6666667).abs() < 1e-4);

        // Oliver: 27 Dips (high-rep bonus: 27 >= 0.5 * 32 => 37.040625 eff reps), 50 Squats, 23 Wide Inverted Row
        let oliver_dips = score_set(
            &cfg,
            oliver_id,
            "Dips",
            27.0,
            &["Standard".to_string()],
            0.0,
            &athletes,
        );
        assert!(oliver_dips.high_rep_bonus_applied);
        assert!((oliver_dips.effective_reps - 37.040625).abs() < 1e-5);
        let oliver_squats = score_set(
            &cfg,
            oliver_id,
            "Squats",
            50.0,
            &["Standard".to_string()],
            0.0,
            &athletes,
        );
        let oliver_row = score_set(
            &cfg,
            oliver_id,
            "Wide Inverted Row",
            23.0,
            &["Standard".to_string()],
            0.0,
            &athletes,
        );
        let oliver_total = oliver_dips.points.unwrap()
            + oliver_squats.points.unwrap()
            + oliver_row.points.unwrap();
        assert!((oliver_total - 710.2418855).abs() < 1e-4);
    }

    #[test]
    fn test_daily_variable_quests_rotation_and_burpees() {
        let settings = ScoringSettings::default();
        assert_eq!(ymd_to_excel_serial(2026, 12, 16), 46372);
        let names = [
            "Hollow Body Hold 1min",
            "Deep Squat Sit 3min",
            "Pronated Wrist Curls",
            "Side Plank Clamshell x10",
            "Lateral Raises",
            "Hyperextension Hold",
            "Wall Y-Raise x10",
            "Ab Roller x12",
        ];
        let quests: Vec<VariableQuestRef> = names
            .iter()
            .enumerate()
            .map(|(i, n)| VariableQuestRef {
                id: (i + 1) as i64,
                name: (*n).to_string(),
                sort_order: i as i64,
            })
            .collect();
        let chosen = select_daily_variable_quests(&quests, 46372, 4);
        let chosen_names: Vec<&str> = chosen.iter().map(|id| names[(*id - 1) as usize]).collect();
        assert_eq!(
            chosen_names,
            vec![
                "Hollow Body Hold 1min",
                "Side Plank Clamshell x10",
                "Wall Y-Raise x10",
                "Ab Roller x12",
            ]
        );

        assert_eq!(compute_challenge_day_points(&settings, 1), 100.0);
        assert_eq!(compute_challenge_day_points(&settings, 9), 100.0);
        assert_eq!(compute_challenge_day_points(&settings, 10), 150.0);
        assert_eq!(compute_challenge_day_points(&settings, 20), 200.0);
        assert_eq!(compute_challenge_day_points(&settings, 33), 250.0);
    }

    #[test]
    fn test_categories_threshold_and_reps_needed() {
        let cfg = ScoringConfig::default();
        let athletes = fixture_athletes();
        assert_eq!(
            exercise_categories(&cfg, "Dips"),
            vec![MovementCategory::Push]
        );
        assert_eq!(
            exercise_categories(&cfg, "Muscle-ups"),
            vec![MovementCategory::Pull, MovementCategory::Push]
        );
        assert_eq!(
            exercise_categories(&cfg, "Pistol Squat"),
            vec![MovementCategory::Legs]
        );
        assert_eq!(
            exercise_categories(&cfg, "Leg Raises"),
            vec![MovementCategory::Core]
        );

        // Oliver has Dips max 32 -> 50% threshold = 16 reps
        let t = high_rep_bonus_threshold(&cfg, "Dips", &["Standard".to_string()], 0.0, Some(32.0));
        assert_eq!(t, Some(16));

        // Oliver needs ~36 standard Dips (single set with high-rep bonus) to score >= 500 pts
        let needed = reps_needed_for_points(
            &cfg,
            2,
            "Dips",
            &["Standard".to_string()],
            0.0,
            500.0,
            &athletes,
        );
        assert!(needed.is_some());
        let r = needed.unwrap();
        let check = score_set(
            &cfg,
            2,
            "Dips",
            r as f64,
            &["Standard".to_string()],
            0.0,
            &athletes,
        );
        assert!(check.points.unwrap() >= 500.0);
        let prev = score_set(
            &cfg,
            2,
            "Dips",
            (r - 1) as f64,
            &["Standard".to_string()],
            0.0,
            &athletes,
        );
        assert!(prev.points.unwrap() < 500.0);
    }

    #[test]
    fn test_custom_settings_and_challenge_tiers() {
        let mut cfg = ScoringConfig::default();
        cfg.settings.daily_goal_points = 750.0;
        cfg.settings.added_load_factor = 3.0;
        cfg.settings.high_rep_min_reps = 5.0;
        cfg.settings.high_rep_min_max_ratio = 0.4;
        cfg.settings.high_rep_slope = 0.6;
        cfg.settings.high_rep_offset = 0.0;
        cfg.settings.base_points_round_step = 0.25;
        cfg.settings.challenge_base_points = 200.0;
        cfg.settings.challenge_step_days = 5;
        cfg.settings.challenge_step_points = 25.0;

        assert_eq!(compute_live_streak(&cfg.settings, 3, 749.0), (false, 3));
        assert_eq!(compute_live_streak(&cfg.settings, 3, 750.0), (true, 4));
        assert_eq!(compute_challenge_day_points(&cfg.settings, 4), 200.0);
        assert_eq!(compute_challenge_day_points(&cfg.settings, 5), 225.0);

        let athletes = fixture_athletes();
        let bp = compute_base_points(&cfg, &athletes);
        // Push-ups avg ~45.9, Squats avg ~120.4 -> 120.4/45.9 = 2.623 -> nearest 0.25 is 2.5 or 2.75
        assert!((bp["Push-ups"] * 4.0 - (bp["Push-ups"] * 4.0).round()).abs() < 1e-9);

        // Added load 20% with factor 3.0 -> load_scaler = 1.6
        let b = score_set(
            &cfg,
            1,
            "Push-ups",
            10.0,
            &["Standard".to_string()],
            0.20,
            &athletes,
        );
        assert!((b.load_scaler - 1.6).abs() < 1e-9);
        assert!(!b.high_rep_bonus_applied); // scaled_max = 45/1.6 = 28.125, 0.4*28.125 = 11.25 > 10
        assert!((b.effective_reps - 16.0).abs() < 1e-9);
    }

    #[test]
    fn test_custom_exercises_composite_and_toggled_modes() {
        let mut cfg = ScoringConfig::default();
        // Switch Dips from Fixed(9.5) to Dynamic, and add a custom composite variation
        let dips = cfg.exercises.iter_mut().find(|e| e.name == "Dips").unwrap();
        dips.base_points_mode = BasePointsMode::Dynamic;
        dips.fixed_base_points = None;

        cfg.exercises.push(ExerciseConfig {
            id: 99,
            name: "Burpee Pull-up".to_string(),
            kind: ExerciseKind::Variation,
            base_points_mode: BasePointsMode::Dynamic,
            fixed_base_points: None,
            base_exercise: Some("Pull-ups".to_string()),
            variation_scaler: 1.0,
            secondary_base_exercise: Some("Push-ups".to_string()),
            secondary_weight: Some(1.0),
            categories: vec![MovementCategory::Pull, MovementCategory::Push],
            sort_order: 30,
            is_active: true,
            is_isometric: false,
            form_cue: None,
            guide_url: None,
        });

        let athletes = fixture_athletes();
        let bp = compute_base_points(&cfg, &athletes);
        // Dips now dynamic (avg ~20.11 vs Squats ~120.4 -> ~6.0)
        assert!((bp["Dips"] - 6.0).abs() < 1e-6);
        assert!((bp["Burpee Pull-up"] - (bp["Pull-ups"] + bp["Push-ups"])).abs() < 1e-6);

        let scalers = compute_personal_scalers(&cfg, &athletes);
        let pull_sc = scalers[&(1, "Pull-ups".to_string())].unwrap();
        let push_sc = scalers[&(1, "Push-ups".to_string())].unwrap();
        let bp_sc = scalers[&(1, "Burpee Pull-up".to_string())].unwrap();
        assert!((bp_sc - (pull_sc + push_sc) / 2.0).abs() < 1e-9);
    }

    #[test]
    fn test_custom_modifiers_and_longest_match_order() {
        let mut cfg = ScoringConfig::default();
        // Put Unilateral before Assisted Unilat to verify longest-match / exact-match works regardless of order
        cfg.modifiers.swap(3, 4);
        assert_eq!(modifier_multiplier(&cfg, "Assisted Unilateral"), 3.0);
        assert_eq!(modifier_multiplier(&cfg, "Unilateral (7x)"), 7.0);

        cfg.modifiers.push(ModifierConfig {
            id: 10,
            name: "Paused".to_string(),
            multiplier: 1.5,
            standalone_difficulty_cap: Some(1.2),
            sort_order: 6,
            is_active: true,
        });
        let athletes = fixture_athletes();
        // Seb Push-ups max = 45. Standalone Paused uses difficulty cap 1.2 -> scaled_max = 45/1.2 = 37.5
        let b = score_set(
            &cfg,
            1,
            "Push-ups",
            20.0,
            &["Paused".to_string()],
            0.0,
            &athletes,
        );
        assert!((b.modifier_multiplier - 1.5).abs() < 1e-9);
        assert!((b.scaled_max - 37.5).abs() < 1e-9);
        assert!(b.high_rep_bonus_applied); // 20 >= 0.5 * 37.5 (18.75)
    }

    #[test]
    fn test_disabled_exercise_excluded_from_active_but_scores_history() {
        let mut cfg = ScoringConfig::default();
        let squats = cfg
            .exercises
            .iter_mut()
            .find(|e| e.name == "Squats")
            .unwrap();
        squats.is_active = false;

        assert!(!cfg.active_exercises().iter().any(|e| e.name == "Squats"));

        let athletes = fixture_athletes();
        let bp = compute_base_points(&cfg, &athletes);
        // Active dynamic max_avg now comes from Hang (sec) (~80.2) instead of Squats (~120.4)
        assert!(bp.contains_key("Squats"));
        assert!(bp["Squats"] < 1.5);
        // Historical set still scores non-zero points
        let hist = score_set(
            &cfg,
            1,
            "Squats",
            20.0,
            &["Standard".to_string()],
            0.0,
            &athletes,
        );
        assert!(hist.points.unwrap() > 0.0);
    }

    #[test]
    fn test_mround_edge_cases() {
        assert_eq!(mround(1.25, 0.5), 1.5);
        assert_eq!(mround(-1.25, 0.5), -1.5);
        assert_eq!(mround(2.12, 0.25), 2.0);
        assert_eq!(mround(2.13, 0.25), 2.25);
        assert_eq!(mround(3.7, 0.0), 3.7);
        assert_eq!(mround(3.7, -0.5), 3.7);
        assert!(mround(f64::NAN, 0.5).is_nan());
        assert_eq!(mround(f64::INFINITY, 0.5), f64::INFINITY);
    }

    #[test]
    fn test_movement_category_csv_roundtrip_and_dedup() {
        let parsed = MovementCategory::parse_csv(" Push, pull , PUSH, unknown, , legs, Core ");
        assert_eq!(
            parsed,
            vec![
                MovementCategory::Push,
                MovementCategory::Pull,
                MovementCategory::Legs,
                MovementCategory::Core,
            ]
        );
        assert_eq!(MovementCategory::to_csv(&parsed), "push,pull,legs,core");
        assert!(MovementCategory::parse_csv(" , invalid ").is_empty());
        assert_eq!(MovementCategory::to_csv(&[]), "");
    }

    #[test]
    fn test_modifier_display_label_formatting() {
        let make = |name: &str, multiplier: f64| ModifierConfig {
            id: 1,
            name: name.to_string(),
            multiplier,
            standalone_difficulty_cap: None,
            sort_order: 1,
            is_active: true,
        };
        assert_eq!(make("Rings", 2.0).display_label(), "Rings (2x)");
        assert_eq!(make("Paused", 1.5).display_label(), "Paused (1.5x)");
        assert_eq!(make("Tempo", 1.25).display_label(), "Tempo (1.25x)");
    }

    #[test]
    fn test_parse_modifiers_normalization() {
        assert_eq!(parse_modifiers(""), vec!["Standard"]);
        assert_eq!(
            parse_modifiers("  , Standard , standard "),
            vec!["Standard"]
        );
        assert_eq!(
            parse_modifiers(" Standard, Explosive , Rings , "),
            vec!["Explosive", "Rings"]
        );
    }

    #[test]
    fn test_find_modifier_and_multiplier_fallbacks() {
        let mut cfg = ScoringConfig::default();
        assert!(cfg.find_modifier("").is_none());
        assert!(cfg.find_modifier("   ").is_none());
        assert!(cfg.find_modifier("NonExistent").is_none());
        assert_eq!(modifier_multiplier(&cfg, ""), 1.0);
        assert_eq!(modifier_multiplier(&cfg, "standard"), 1.0);
        assert_eq!(modifier_multiplier(&cfg, "NonExistent"), 1.0);
        assert_eq!(modifier_multiplier(&cfg, "explosive (2x)"), 2.0);
        assert_eq!(modifier_multiplier(&cfg, "Assisted Unilateral"), 3.0);

        // Disabled modifiers still resolve for historical sets
        let rings = cfg
            .modifiers
            .iter_mut()
            .find(|m| m.name == "Rings")
            .unwrap();
        rings.is_active = false;
        assert!(!cfg.active_modifiers().iter().any(|m| m.name == "Rings"));
        assert_eq!(modifier_multiplier(&cfg, "Rings"), 2.0);
    }

    #[test]
    fn test_exercise_config_is_composite_and_resolve_spec() {
        let mut cfg = ScoringConfig::default();
        let muscle_ups = cfg.find_exercise("Muscle-ups").unwrap();
        assert!(muscle_ups.is_composite());
        let archer = cfg.find_exercise("Archer Push-ups").unwrap();
        assert!(!archer.is_composite());

        // Blank secondary name or missing base is not composite
        cfg.exercises.push(ExerciseConfig {
            id: 50,
            name: "BlankSec".to_string(),
            kind: ExerciseKind::Variation,
            base_points_mode: BasePointsMode::Dynamic,
            fixed_base_points: None,
            base_exercise: None,
            variation_scaler: 1.5,
            secondary_base_exercise: Some("   ".to_string()),
            secondary_weight: Some(1.0),
            categories: vec![],
            sort_order: 50,
            is_active: true,
            is_isometric: false,
            form_cue: None,
            guide_url: None,
        });
        assert!(!cfg.find_exercise("BlankSec").unwrap().is_composite());
        assert_eq!(resolve_exercise_spec(&cfg, "BlankSec"), ("Unknown", 1.5));
        assert_eq!(resolve_exercise_spec(&cfg, "UnknownEx"), ("Unknown", 1.0));
        assert_eq!(resolve_exercise_spec(&cfg, "Push-ups"), ("Push-ups", 1.0));
        assert_eq!(
            resolve_exercise_spec(&cfg, "Archer Push-ups"),
            ("Push-ups", 3.0)
        );
    }

    #[test]
    fn test_default_exercise_name_fallbacks() {
        let mut cfg = ScoringConfig::default();
        assert_eq!(cfg.default_exercise_name(), "Push-ups");

        // Disable Push-ups -> falls back to next active core (Dips)
        cfg.exercises
            .iter_mut()
            .find(|e| e.name == "Push-ups")
            .unwrap()
            .is_active = false;
        assert_eq!(cfg.default_exercise_name(), "Dips");

        // Disable all cores -> falls back to first active variation
        for ex in &mut cfg.exercises {
            if ex.kind == ExerciseKind::Core {
                ex.is_active = false;
            }
        }
        assert_eq!(cfg.default_exercise_name(), "Archer Push-ups");

        // Disable everything -> hard fallback "Push-ups"
        for ex in &mut cfg.exercises {
            ex.is_active = false;
        }
        assert_eq!(cfg.default_exercise_name(), "Push-ups");
    }

    #[test]
    fn test_compute_base_points_and_scalers_empty_and_partial_maxes() {
        let cfg = ScoringConfig::default();
        // No athletes -> fixed cores keep fixed values, dynamic cores default to 1.0
        let bp_empty = compute_base_points(&cfg, &[]);
        assert_eq!(bp_empty["Dips"], 9.5);
        assert_eq!(bp_empty["Push-ups"], 1.0);
        assert_eq!(bp_empty["Archer Push-ups"], 3.0);

        // Single athlete with Pull-ups set but Dips unset -> Muscle-ups scaler must be None
        let single = vec![AthleteMaxes {
            athlete_id: 1,
            display_name: "Solo".to_string(),
            maxes: HashMap::from([
                ("Pull-ups".to_string(), Some(10.0)),
                ("Dips".to_string(), None),
                ("Squats".to_string(), Some(0.0)),
            ]),
        }];
        let scalers = compute_personal_scalers(&cfg, &single);
        assert_eq!(scalers[&(1, "Pull-ups".to_string())], Some(1.0));
        assert_eq!(scalers[&(1, "Dips".to_string())], None);
        assert_eq!(scalers[&(1, "Squats".to_string())], None);
        assert_eq!(scalers[&(1, "Muscle-ups".to_string())], None);
        assert_eq!(scalers[&(1, "Wide Inverted Row".to_string())], Some(1.0));
    }

    #[test]
    fn test_effective_reps_combinable_modifiers_unilateral_cap_and_negative_load() {
        let cfg = ScoringConfig::default();

        // Combinable: Explosive (2x) + Rings (2x) => 4x rep multiplier, difficulty capped at 2x
        let (eff, var_sc, mod_m, load_sc, scaled_max, bonus) = compute_effective_reps(
            &cfg,
            "Push-ups",
            5.0,
            &["Explosive".to_string(), "Rings".to_string()],
            -0.5, // clamped to 0.0
            Some(40.0),
        );
        assert_eq!(var_sc, 1.0);
        assert_eq!(mod_m, 4.0);
        assert_eq!(load_sc, 1.0);
        assert!((scaled_max - 20.0).abs() < 1e-9);
        assert!(!bonus);
        assert!((eff - 20.0).abs() < 1e-9);

        // Assisted Unilat (3x): rep multiplier 3x, difficulty capped at 2x -> scaled_max = 60 / 2 = 30
        let (eff_au, _, mod_au, _, scaled_au, bonus_au) = compute_effective_reps(
            &cfg,
            "Push-ups",
            10.0,
            &["Assisted Unilat".to_string()],
            0.0,
            Some(60.0),
        );
        assert_eq!(mod_au, 3.0);
        assert!((scaled_au - 30.0).abs() < 1e-9);
        assert!(!bonus_au);
        assert!((eff_au - 30.0).abs() < 1e-9);

        // Standalone Unilateral: 7x rep multiplier, difficulty capped at 2x -> scaled_max = 60 / 2 = 30
        let (eff_uni_10, _, mod_uni, _, scaled_uni, bonus_uni_10) = compute_effective_reps(
            &cfg,
            "Push-ups",
            10.0,
            &["Unilateral".to_string()],
            0.0,
            Some(60.0),
        );
        assert_eq!(mod_uni, 7.0);
        assert!((scaled_uni - 30.0).abs() < 1e-9);
        assert!(!bonus_uni_10); // 10 < 0.5 * 30 (15)
        assert!((eff_uni_10 - 70.0).abs() < 1e-9);

        // 15 >= 10 and 15 >= 0.5 * 30 -> bonus = (15/30)*0.5 - 0.05 = 0.20 -> 15 * 1.2 * 7 = 126
        let (eff_uni_15, _, _, _, _, bonus_uni_15) = compute_effective_reps(
            &cfg,
            "Push-ups",
            15.0,
            &["Unilateral".to_string()],
            0.0,
            Some(60.0),
        );
        assert!(bonus_uni_15);
        assert!((eff_uni_15 - 126.0).abs() < 1e-9);

        // Combined Unilateral + Rings: 14x rep multiplier, difficulty still capped at 2x
        let (_, _, mod_combo, _, scaled_combo, _) = compute_effective_reps(
            &cfg,
            "Push-ups",
            5.0,
            &["Unilateral".to_string(), "Rings".to_string()],
            0.0,
            Some(70.0),
        );
        assert_eq!(mod_combo, 14.0);
        assert!((scaled_combo - 35.0).abs() < 1e-9);

        // Added load still further reduces scaled_max past the 2x modifier cap:
        // Explosive + Rings (capped at 2x) * 25% BW (load_scaler 1.5) = 3.0 -> 60 / 3 = 20
        let (_, _, mod_ld, load_ld, scaled_ld, _) = compute_effective_reps(
            &cfg,
            "Push-ups",
            10.0,
            &["Explosive".to_string(), "Rings".to_string()],
            0.25,
            Some(60.0),
        );
        assert_eq!(mod_ld, 4.0);
        assert!((load_ld - 1.5).abs() < 1e-9);
        assert!((scaled_ld - 20.0).abs() < 1e-9);

        // Legacy standalone_difficulty_cap = Some(3.0) on Unilateral is still capped at 2.0
        let mut legacy_cfg = ScoringConfig::default();
        legacy_cfg
            .modifiers
            .iter_mut()
            .find(|m| m.name == "Unilateral")
            .unwrap()
            .standalone_difficulty_cap = Some(3.0);
        let (_, _, _, _, scaled_legacy, _) = compute_effective_reps(
            &legacy_cfg,
            "Push-ups",
            10.0,
            &["Unilateral".to_string()],
            0.0,
            Some(60.0),
        );
        assert!((scaled_legacy - 30.0).abs() < 1e-9);
    }

    #[test]
    fn test_high_rep_bonus_boundary_conditions() {
        let mut cfg = ScoringConfig::default();

        // Exactly reps == 9 with scaled_max == 10 (>= 0.5 * scaled_max) -> still below min_reps (10)
        let (_, _, _, _, _, bonus_9) =
            compute_effective_reps(&cfg, "Pull-ups", 9.0, &[], 0.0, Some(10.0));
        assert!(!bonus_9);

        // Exactly reps == 10 with scaled_max == 20 -> triggers bonus (1.20x)
        let (eff_10, _, _, _, _, bonus_10) =
            compute_effective_reps(&cfg, "Pull-ups", 10.0, &[], 0.0, Some(20.0));
        assert!(bonus_10);
        assert!((eff_10 - 12.0).abs() < 1e-9);

        // Unset max -> scaled_max == 0 -> no bonus
        let (eff_none, _, _, _, scaled_none, bonus_none) =
            compute_effective_reps(&cfg, "Pull-ups", 50.0, &[], 0.0, None);
        assert_eq!(scaled_none, 0.0);
        assert!(!bonus_none);
        assert!((eff_none - 50.0).abs() < 1e-9);

        // Huge offset clamps bonus_pct to >= 0 (never reduces effective reps below raw reps)
        cfg.settings.high_rep_offset = 10.0;
        let (eff_clamped, _, _, _, _, bonus_clamped) =
            compute_effective_reps(&cfg, "Pull-ups", 10.0, &[], 0.0, Some(20.0));
        assert!(bonus_clamped);
        assert!((eff_clamped - 10.0).abs() < 1e-9);
    }

    #[test]
    fn test_ymd_to_excel_serial_leap_and_year_boundaries() {
        // Leap year 2024: Feb 28 -> Feb 29 -> Mar 1
        let feb28_2024 = ymd_to_excel_serial(2024, 2, 28);
        assert_eq!(ymd_to_excel_serial(2024, 2, 29), feb28_2024 + 1);
        assert_eq!(ymd_to_excel_serial(2024, 3, 1), feb28_2024 + 2);

        // Non-leap year 2025: Feb 28 -> Mar 1
        let feb28_2025 = ymd_to_excel_serial(2025, 2, 28);
        assert_eq!(ymd_to_excel_serial(2025, 3, 1), feb28_2025 + 1);

        // Year boundary
        assert_eq!(
            ymd_to_excel_serial(2026, 1, 1),
            ymd_to_excel_serial(2025, 12, 31) + 1
        );
    }

    #[test]
    fn test_select_daily_variable_quests_edge_cases_and_order_invariance() {
        let quests: Vec<VariableQuestRef> = (0..6)
            .map(|i| VariableQuestRef {
                id: i + 10,
                name: format!("Quest {i}"),
                sort_order: i,
            })
            .collect();

        assert!(select_daily_variable_quests(&quests, 46372, 0).is_empty());
        assert_eq!(select_daily_variable_quests(&quests, 46372, 20).len(), 6);

        let mut reversed = quests.clone();
        reversed.reverse();
        assert_eq!(
            select_daily_variable_quests(&quests, 46372, 4),
            select_daily_variable_quests(&reversed, 46372, 4)
        );
        assert_ne!(
            select_daily_variable_quests(&quests, 46372, 4),
            select_daily_variable_quests(&quests, 46373, 4)
        );
    }

    #[test]
    fn test_compute_live_streak_with_repair() {
        let settings = ScoringSettings::default();
        // On repair day below 5000 pts: normal daily goal check (not yet repaired).
        assert_eq!(
            compute_live_streak_with_repair(&settings, 0, 4999.0, 12, true),
            (true, 1, false)
        );
        assert_eq!(
            compute_live_streak_with_repair(&settings, 0, 200.0, 12, true),
            (false, 0, false)
        );
        // On repair day at or above 5000 pts: restores broken streak + 2 (bridges missed day + today).
        assert_eq!(
            compute_live_streak_with_repair(&settings, 0, 5000.0, 12, true),
            (true, 14, true)
        );
        // Not a repair day: 5000 pts does not resurrect an expired streak.
        assert_eq!(
            compute_live_streak_with_repair(&settings, 0, 5000.0, 12, false),
            (true, 1, false)
        );
    }

    #[test]
    fn test_challenge_points_and_reps_needed_edge_cases() {
        let mut settings = ScoringSettings::default();
        assert_eq!(compute_challenge_day_points(&settings, -5), 100.0);
        assert_eq!(compute_challenge_day_points(&settings, 0), 100.0);
        assert_eq!(compute_challenge_day_points(&settings, 100), 600.0);
        settings.challenge_step_days = 0; // clamped to 1
        assert_eq!(compute_challenge_day_points(&settings, 3), 250.0);

        let cfg = ScoringConfig::default();
        let athletes = fixture_athletes();

        // Threshold returns None when athlete max is unset, and floors at min_reps when scaled_max is small
        assert_eq!(high_rep_bonus_threshold(&cfg, "Dips", &[], 0.0, None), None);
        assert_eq!(
            high_rep_bonus_threshold(&cfg, "Dips", &["Rings".to_string()], 0.0, Some(10.0)),
            Some(10)
        );

        // reps_needed_for_points: <= 0 target returns Some(0); unset athlete (Alex=9) returns None; huge target returns None
        assert_eq!(
            reps_needed_for_points(&cfg, 1, "Push-ups", &[], 0.0, 0.0, &athletes),
            Some(0)
        );
        assert_eq!(
            reps_needed_for_points(&cfg, 9, "Push-ups", &[], 0.0, 100.0, &athletes),
            None
        );
        assert_eq!(
            reps_needed_for_points(&cfg, 1, "Squats", &[], 0.0, 1e9, &athletes),
            None
        );
    }

    #[test]
    fn test_machine_hybrid_a2_workouts_and_invariants() {
        let cfg = ScoringConfig::default();
        let athletes = fixture_athletes();
        let bw = 80.0;

        let score_m = |aid: i64, ex: &str, reps: f64, kg: f64| -> SetScoreBreakdown {
            score_set(
                &cfg,
                aid,
                ex,
                reps,
                &["Explosive".to_string(), "Unilateral".to_string()], // ignored for machines
                kg / bw,
                &athletes,
            )
        };

        // Felix P = athlete_id 4 (Push 58, Pull 19, Squats 200, Knee Raises 34)
        let w1_sets: Vec<(&str, f64, f64)> = vec![
            ("Machine Legs", 15.0, 90.0),
            ("Machine Legs", 10.0, 140.0),
            ("Machine Legs", 10.0, 160.0),
            ("Machine Legs", 7.0, 160.0),
            ("Machine Legs", 10.0, 70.0),
            ("Machine Legs", 10.0, 80.0),
            ("Machine Legs", 10.0, 80.0),
            ("Machine Legs", 10.0, 90.0),
            ("Machine Legs", 8.0, 90.0),
            ("Machine Legs", 7.0, 90.0),
            ("Machine Legs", 10.0, 70.0),
            ("Machine Legs", 10.0, 70.0),
            ("Machine Legs", 8.0, 70.0),
            ("Machine Legs", 12.0, 165.0),
            ("Machine Legs", 12.0, 165.0),
            ("Machine Legs", 12.0, 165.0),
        ];
        let w1_total: f64 = w1_sets
            .iter()
            .map(|(ex, r, kg)| score_m(4, ex, *r, *kg).points.unwrap())
            .sum();
        assert!((w1_total - 572.1).abs() < 0.2, "got {w1_total}");

        let w2_sets: Vec<(&str, f64, f64)> = vec![
            ("Machine Pull", 10.0, 90.0),
            ("Machine Pull", 7.0, 105.0),
            ("Machine Pull", 9.0, 95.0),
            ("Machine Core", 10.0, 35.0),
            ("Machine Core", 10.0, 35.0),
            ("Machine Core", 10.0, 35.0),
            ("Machine Push", 15.0, 12.5),
        ];
        let w2_total: f64 = w2_sets
            .iter()
            .map(|(ex, r, kg)| score_m(4, ex, *r, *kg).points.unwrap())
            .sum();
        assert!((w2_total - 217.1).abs() < 0.2, "got {w2_total}");

        let w3_sets: Vec<(&str, f64, f64)> = vec![
            ("Machine Push", 9.0, 75.0),
            ("Machine Push", 6.0, 85.0),
            ("Machine Push", 6.0, 80.0),
            ("Machine Push", 9.0, 90.0),
            ("Machine Push", 6.0, 100.0),
            ("Machine Push", 6.0, 95.0),
            ("Machine Legs", 12.0, 165.0),
            ("Machine Legs", 12.0, 165.0),
            ("Machine Legs", 12.0, 165.0),
            ("Machine Core", 15.0, 86.5),
            ("Machine Core", 15.0, 86.5),
            ("Machine Core", 15.0, 86.5),
        ];
        let w3_total: f64 = w3_sets
            .iter()
            .map(|(ex, r, kg)| score_m(4, ex, *r, *kg).points.unwrap())
            .sum();
        assert!((w3_total - 450.5).abs() < 0.2, "got {w3_total}");

        // Beginner vs strong parity: Paul (Pull-ups 4, ps=6.25 -> sqrt=2.5) at 40 kg vs Seb (ps=1.0) at 80 kg vs lazy 20 kg
        let paul_40 = score_m(7, "Machine Pull", 10.0, 40.0);
        let seb_80 = score_m(1, "Machine Pull", 10.0, 80.0);
        let seb_20 = score_m(1, "Machine Pull", 10.0, 20.0);
        assert!((paul_40.points.unwrap() - 38.0).abs() < 1e-6);
        assert!((seb_80.points.unwrap() - 34.2).abs() < 1e-6);
        assert!((seb_20.points.unwrap() - 22.8).abs() < 1e-6);
        assert_eq!(paul_40.modifier_multiplier, 1.0);
        assert!(!paul_40.high_rep_bonus_applied);
        assert_eq!(paul_40.base_points, 1.0);
        assert_eq!(paul_40.personal_scaler, Some(1.0));
        assert_eq!(paul_40.effective_reps, paul_40.points.unwrap());

        // 1-rep spam and 40-rep cap / 46.0 hard ceiling
        let one_rep_seb = score_m(1, "Machine Legs", 1.0, 80.0);
        let one_rep_felix = score_m(4, "Machine Legs", 1.0, 80.0);
        assert!((one_rep_seb.points.unwrap() - 6.0).abs() < 1e-6);
        assert!((one_rep_felix.points.unwrap() - 5.4).abs() < 1e-6);
        let ego_40 = score_m(4, "Machine Legs", 40.0, 240.0);
        assert!((ego_40.points.unwrap() - 46.0).abs() < 1e-6);

        // No fatigue bonus threshold for machines; reps_needed caps at tier2_max
        assert_eq!(
            high_rep_bonus_threshold(&cfg, "Machine Legs", &[], 1.0, Some(200.0)),
            None
        );
        assert_eq!(
            reps_needed_for_points(&cfg, 4, "Machine Legs", &[], 1.0, 100.0, &athletes),
            None
        );
        assert!(
            reps_needed_for_points(&cfg, 4, "Machine Legs", &[], 1.0, 30.0, &athletes).is_some()
        );

        // Missing max fallbacks: Alex (id 9, all None -> 1.0) and Ecki (id 11, Knee Raises None -> avg core scaler)
        let alex_m = score_m(9, "Machine Pull", 10.0, 80.0);
        assert!((alex_m.points.unwrap() - 34.2).abs() < 1e-6);
        let ecki_anchor = machine_anchor_personal_scaler(&cfg, 11, "Machine Core", &athletes);
        assert!(ecki_anchor > 1.5);

        // Movement categories count toward Full Body Athlete
        assert_eq!(
            exercise_categories(&cfg, "Machine Push"),
            vec![MovementCategory::Push]
        );
        assert_eq!(
            exercise_categories(&cfg, "Machine Pull"),
            vec![MovementCategory::Pull]
        );
        assert_eq!(
            exercise_categories(&cfg, "Machine Legs"),
            vec![MovementCategory::Legs]
        );
        assert_eq!(
            exercise_categories(&cfg, "Machine Core"),
            vec![MovementCategory::Core]
        );
    }

    #[test]
    fn test_reps_needed_for_points_matches_score_set() {
        let cfg = ScoringConfig::default();
        let athletes = fixture_athletes();
        for (ex, mods, load, target) in [
            ("Push-ups", vec![], 0.0, 500.0),
            ("Calf Raises", vec![], 0.0, 4500.0),
            ("Push-ups", vec!["Unilateral".to_string()], 0.2, 500.0),
            ("Hang (sec)", vec![], 0.0, 4500.0),
            ("Machine Push", vec![], 0.75, 25.0),
        ] {
            let expected = (1..=2000_u32).find(|&r| {
                score_set(&cfg, 1, ex, r as f64, &mods, load, &athletes)
                    .points
                    .map(|p| p >= target)
                    .unwrap_or(false)
            });
            let actual = reps_needed_for_points(&cfg, 1, ex, &mods, load, target, &athletes);
            assert_eq!(actual, expected, "mismatch for {ex} target={target}");
        }
    }

    #[test]
    fn test_emom_preview_core_variation_and_guards() {
        let cfg = ScoringConfig::default();
        let athletes = fixture_athletes();

        // Core exercise: athlete 1 has Push-ups max > 0.
        let core = compute_emom_preview(&cfg, 1, "Push-ups", 50, 10, &athletes)
            .expect("core EMOM preview");
        let base_max = athletes
            .iter()
            .find(|a| a.athlete_id == 1)
            .and_then(|a| a.maxes.get("Push-ups").copied().flatten())
            .unwrap();
        let expected_reps = ((base_max * 0.5).round().max(1.0)) as u32;
        assert_eq!(core.target_reps, expected_reps);
        assert_eq!(core.total_reps, expected_reps * 10);
        let single_rd = score_set(
            &cfg,
            1,
            "Push-ups",
            expected_reps as f64,
            &[],
            0.0,
            &athletes,
        );
        assert_eq!(
            core.high_rep_bonus_applied,
            single_rd.high_rep_bonus_applied
        );
        assert!((core.points_per_round - single_rd.points.unwrap()).abs() < 1e-6);
        assert!((core.total_points - single_rd.points.unwrap() * 10.0).abs() < 1e-6);

        // Variation scales from its core base max.
        let (_, var_scaler) = resolve_exercise_spec(&cfg, "Archer Push-ups");
        let var = compute_emom_preview(&cfg, 1, "Archer Push-ups", 50, 8, &athletes)
            .expect("variation EMOM preview");
        assert_eq!(var.base_exercise, "Push-ups");
        assert!((var.scaled_max - (base_max / var_scaler)).abs() < 1e-6);
        assert_eq!(
            var.target_reps,
            ((base_max / var_scaler * 0.5).round().max(1.0)) as u32
        );

        // Guards: machine, invalid percentage, invalid rounds, unset max.
        assert!(compute_emom_preview(&cfg, 1, "Machine Push", 50, 10, &athletes).is_none());
        assert!(compute_emom_preview(&cfg, 1, "Push-ups", 52, 10, &athletes).is_none());
        assert!(compute_emom_preview(&cfg, 1, "Push-ups", 15, 10, &athletes).is_none());
        // Upper bound: 100% is valid and matches full max; 105% is rejected.
        let max_pct = compute_emom_preview(&cfg, 1, "Push-ups", 100, 10, &athletes)
            .expect("100% EMOM preview");
        assert_eq!(max_pct.target_reps, (base_max.round().max(1.0)) as u32);
        assert!(compute_emom_preview(&cfg, 1, "Push-ups", 105, 10, &athletes).is_none());
        assert!(compute_emom_preview(&cfg, 1, "Push-ups", 50, 0, &athletes).is_none());
        assert!(
            compute_emom_preview(&cfg, 1, "Push-ups", 50, EMOM_MAX_ROUNDS + 1, &athletes).is_none()
        );
        assert!(compute_emom_preview(&cfg, 9, "Push-ups", 50, 10, &athletes).is_none());
    }
}

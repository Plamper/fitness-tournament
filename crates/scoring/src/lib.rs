use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Daily point threshold to count as meeting the daily goal and increment streak.
pub const DAILY_GOAL_POINTS: f64 = 500.0;

/// Added bodyweight load multiplier factor (`load_scaler = 1.0 + added_load_pct_bw * ADDED_LOAD_FACTOR`).
pub const ADDED_LOAD_FACTOR: f64 = 2.0;

/// In the high-rep difficulty denominator, `Unilateral` alone is capped at 3x rather than 7x
/// (matching the original Google Sheet formula `IF(modifier="Unilateral", 3, mod_mult)`).
pub const UNILATERAL_DIFFICULTY_CAP: f64 = 3.0;

/// Minimum raw reps required before the high-rep fatigue bonus can trigger.
pub const HIGH_REP_MIN_REPS: f64 = 10.0;

/// Minimum fraction of scaled personal max required for the high-rep fatigue bonus.
pub const HIGH_REP_MIN_MAX_RATIO: f64 = 0.5;

/// Starting daily points for `100 Days of Burpees`, increasing by `CHALLENGE_STEP_POINTS` every 10 days.
pub const CHALLENGE_BASE_POINTS: f64 = 100.0;
pub const CHALLENGE_STEP_DAYS: i64 = 10;
pub const CHALLENGE_STEP_POINTS: f64 = 50.0;

/// All 8 core exercises tracked in athlete Profiles (order matches Profiles columns).
pub const CORE_EXERCISE_NAMES: [&str; 8] = [
    "Push-ups",
    "Dips",
    "Pike Push-ups",
    "Pull-ups",
    "Chin-ups",
    "Squats",
    "Knee Raises",
    "Hang (sec)",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BasePointsMode {
    FixedTenths(u32), // stored as tenths to keep const-friendly (e.g. 80 = 8.0)
    DynamicRelativeToGroupAvg,
}

#[derive(Debug, Clone, Copy)]
pub struct CoreExerciseSpec {
    pub name: &'static str,
    pub mode: BasePointsMode,
}

pub const CORE_EXERCISES: [CoreExerciseSpec; 8] = [
    CoreExerciseSpec {
        name: "Chin-ups",
        mode: BasePointsMode::FixedTenths(80), // 8.0
    },
    CoreExerciseSpec {
        name: "Dips",
        mode: BasePointsMode::FixedTenths(95), // 9.5
    },
    CoreExerciseSpec {
        name: "Pike Push-ups",
        mode: BasePointsMode::FixedTenths(90), // 9.0
    },
    CoreExerciseSpec {
        name: "Push-ups",
        mode: BasePointsMode::DynamicRelativeToGroupAvg,
    },
    CoreExerciseSpec {
        name: "Pull-ups",
        mode: BasePointsMode::DynamicRelativeToGroupAvg,
    },
    CoreExerciseSpec {
        name: "Squats",
        mode: BasePointsMode::DynamicRelativeToGroupAvg,
    },
    CoreExerciseSpec {
        name: "Knee Raises",
        mode: BasePointsMode::DynamicRelativeToGroupAvg,
    },
    CoreExerciseSpec {
        name: "Hang (sec)",
        mode: BasePointsMode::DynamicRelativeToGroupAvg,
    },
];

#[derive(Debug, Clone, Copy)]
pub struct VariationExerciseSpec {
    pub name: &'static str,
    pub base_exercise: &'static str,
    pub variation_scaler: f64,
    pub is_muscle_up: bool,
}

pub const VARIATION_EXERCISES: [VariationExerciseSpec; 10] = [
    VariationExerciseSpec {
        name: "Archer Push-ups",
        base_exercise: "Push-ups",
        variation_scaler: 3.0,
        is_muscle_up: false,
    },
    VariationExerciseSpec {
        name: "Calf Raises",
        base_exercise: "Squats",
        variation_scaler: 0.4,
        is_muscle_up: false,
    },
    VariationExerciseSpec {
        name: "Cossack Squat",
        base_exercise: "Squats",
        variation_scaler: 1.5,
        is_muscle_up: false,
    },
    VariationExerciseSpec {
        name: "Leg Raises",
        base_exercise: "Knee Raises",
        variation_scaler: 2.2,
        is_muscle_up: false,
    },
    VariationExerciseSpec {
        name: "Muscle-ups",
        base_exercise: "Pull-ups",
        variation_scaler: 2.0,
        is_muscle_up: true,
    },
    VariationExerciseSpec {
        name: "Pistol Squat",
        base_exercise: "Squats",
        variation_scaler: 7.0,
        is_muscle_up: false,
    },
    VariationExerciseSpec {
        name: "Pseudo Planch PU",
        base_exercise: "Push-ups",
        variation_scaler: 3.0,
        is_muscle_up: false,
    },
    VariationExerciseSpec {
        name: "Single-Leg Bridge",
        base_exercise: "Squats",
        variation_scaler: 2.0,
        is_muscle_up: false,
    },
    VariationExerciseSpec {
        name: "Wall Handstand PU",
        base_exercise: "Pike Push-ups",
        variation_scaler: 3.0,
        is_muscle_up: false,
    },
    VariationExerciseSpec {
        name: "Wide Inverted Row",
        base_exercise: "Pull-ups",
        variation_scaler: 1.0,
        is_muscle_up: false,
    },
];

/// Display order of all 18 selectable exercises (matches Settings!A5:A22).
pub const ALL_EXERCISE_NAMES: [&str; 18] = [
    "Chin-ups",
    "Dips",
    "Pike Push-ups",
    "Push-ups",
    "Pull-ups",
    "Squats",
    "Knee Raises",
    "Hang (sec)",
    "Archer Push-ups",
    "Calf Raises",
    "Cossack Squat",
    "Leg Raises",
    "Muscle-ups",
    "Pistol Squat",
    "Pseudo Planch PU",
    "Single-Leg Bridge",
    "Wall Handstand PU",
    "Wide Inverted Row",
];

#[derive(Debug, Clone, Copy)]
pub struct ModifierSpec {
    pub name: &'static str,
    pub label: &'static str,
    pub multiplier: f64,
}

pub const MODIFIERS: [ModifierSpec; 5] = [
    ModifierSpec {
        name: "Standard",
        label: "Standard (1x)",
        multiplier: 1.0,
    },
    ModifierSpec {
        name: "Explosive",
        label: "Explosive (2x)",
        multiplier: 2.0,
    },
    ModifierSpec {
        name: "Rings",
        label: "Rings (2x)",
        multiplier: 2.0,
    },
    ModifierSpec {
        name: "Assisted Unilat",
        label: "Assisted Unilat (3x)",
        multiplier: 3.0,
    },
    ModifierSpec {
        name: "Unilateral",
        label: "Unilateral (7x)",
        multiplier: 7.0,
    },
];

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
pub fn resolve_exercise_spec(exercise: &str) -> (&'static str, f64, bool) {
    for core in CORE_EXERCISES {
        if core.name == exercise {
            return (core.name, 1.0, false);
        }
    }
    for var in VARIATION_EXERCISES {
        if var.name == exercise {
            return (var.base_exercise, var.variation_scaler, var.is_muscle_up);
        }
    }
    ("Unknown", 1.0, false)
}

/// Look up the multiplier for a single modifier token (supports short names and "(2x)" suffixes).
pub fn modifier_multiplier(raw: &str) -> f64 {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("Standard") {
        return 1.0;
    }
    for m in MODIFIERS {
        if trimmed.eq_ignore_ascii_case(m.name)
            || trimmed.eq_ignore_ascii_case(m.label)
            || trimmed.contains(m.name)
        {
            return m.multiplier;
        }
    }
    // Historical typo support from Prototype sheet ("Assisted Unilateral")
    if trimmed.contains("Assisted Unilat") {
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

/// Compute base points for all 18 exercises given the active tournament athletes' core maxes.
///
/// Hybrid rule (`Settings!B5:B22`):
/// - `Chin-ups` (8.0), `Dips` (9.5), `Pike Push-ups` (9.0) are fixed.
/// - `Push-ups`, `Pull-ups`, `Squats`, `Knee Raises`, `Hang (sec)` are computed dynamically as
///   `MROUND(max_avg / avg, 0.5)` over all positive athlete maxes.
/// - Variations equal `base_exercise_points * variation_scaler`, except `Muscle-ups` which equals
///   `2 * Pull-ups_base + Dips_base`.
pub fn compute_base_points(athletes: &[AthleteMaxes]) -> HashMap<String, f64> {
    let mut result = HashMap::new();

    // 1. Fixed core exercises
    for core in CORE_EXERCISES {
        if let BasePointsMode::FixedTenths(tenths) = core.mode {
            result.insert(core.name.to_string(), (tenths as f64) / 10.0);
        }
    }

    // 2. Dynamic core exercises
    let mut dynamic_avgs: Vec<(&'static str, f64)> = Vec::new();
    for core in CORE_EXERCISES {
        if core.mode == BasePointsMode::DynamicRelativeToGroupAvg {
            let mut sum = 0.0;
            let mut count = 0usize;
            for athlete in athletes {
                if let Some(Some(val)) = athlete.maxes.get(core.name) {
                    if *val > 0.0 {
                        sum += *val;
                        count += 1;
                    }
                }
            }
            let avg = if count > 0 { sum / (count as f64) } else { 0.0 };
            dynamic_avgs.push((core.name, avg));
        }
    }

    let max_avg = dynamic_avgs
        .iter()
        .map(|(_, avg)| *avg)
        .fold(0.0_f64, f64::max);

    for (name, avg) in dynamic_avgs {
        let base = if avg > 0.0 && max_avg > 0.0 {
            mround(max_avg / avg, 0.5)
        } else {
            1.0
        };
        result.insert(name.to_string(), base);
    }

    // 3. Variations
    let pull_base = *result.get("Pull-ups").unwrap_or(&8.0);
    let dips_base = *result.get("Dips").unwrap_or(&9.5);
    for var in VARIATION_EXERCISES {
        let val = if var.is_muscle_up {
            2.0 * pull_base + dips_base
        } else {
            let b = *result.get(var.base_exercise).unwrap_or(&1.0);
            b * var.variation_scaler
        };
        result.insert(var.name.to_string(), val);
    }

    result
}

/// Compute personal scaling factors `(athlete_id, exercise_name) -> Option<f64>`.
///
/// For each core exercise: `group_max(ex) / athlete_max(ex)` when `athlete_max > 0`, else `None`.
/// Variations inherit their base exercise's scaler (Oliver's `Calf Raises` is normalized to the
/// standard `Squats` scaler). `Muscle-ups` uses `(2 * pull_scaler + dip_scaler) / 3`.
pub fn compute_personal_scalers(athletes: &[AthleteMaxes]) -> HashMap<(i64, String), Option<f64>> {
    let mut group_max: HashMap<&'static str, f64> = HashMap::new();
    for core_name in CORE_EXERCISE_NAMES {
        let max_val = athletes
            .iter()
            .filter_map(|a| a.maxes.get(core_name).copied().flatten())
            .filter(|v| *v > 0.0)
            .fold(0.0_f64, f64::max);
        group_max.insert(core_name, max_val);
    }

    let mut scalers: HashMap<(i64, String), Option<f64>> = HashMap::new();

    for athlete in athletes {
        for core_name in CORE_EXERCISE_NAMES {
            let gmax = *group_max.get(core_name).unwrap_or(&0.0);
            let scaler = match athlete.maxes.get(core_name).copied().flatten() {
                Some(amax) if amax > 0.0 && gmax > 0.0 => Some(gmax / amax),
                _ => None,
            };
            scalers.insert((athlete.athlete_id, core_name.to_string()), scaler);
        }

        for var in VARIATION_EXERCISES {
            let scaler = if var.is_muscle_up {
                let pull = scalers
                    .get(&(athlete.athlete_id, "Pull-ups".to_string()))
                    .copied()
                    .flatten();
                let dips = scalers
                    .get(&(athlete.athlete_id, "Dips".to_string()))
                    .copied()
                    .flatten();
                match (pull, dips) {
                    (Some(p), Some(d)) => Some((2.0 * p + d) / 3.0),
                    _ => None,
                }
            } else {
                scalers
                    .get(&(athlete.athlete_id, var.base_exercise.to_string()))
                    .copied()
                    .flatten()
            };
            scalers.insert((athlete.athlete_id, var.name.to_string()), scaler);
        }
    }

    scalers
}

/// Compute Effective Reps for a single logged set (port of `Logs!G`).
pub fn compute_effective_reps(
    exercise: &str,
    reps: f64,
    modifiers: &[String],
    added_load_pct_bw: f64,
    athlete_base_max: Option<f64>,
) -> (f64, f64, f64, f64, f64, bool) {
    let (_, variation_scaler, _) = resolve_exercise_spec(exercise);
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
            .map(|m| modifier_multiplier(m))
            .product::<f64>()
    };

    let load_scaler = 1.0 + added_load_pct_bw.max(0.0) * ADDED_LOAD_FACTOR;
    let total_mod = mod_mult * load_scaler;

    let difficulty_mod = if active_mods.len() == 1 && active_mods[0].eq_ignore_ascii_case("Unilateral")
    {
        UNILATERAL_DIFFICULTY_CAP
    } else {
        mod_mult
    };

    let effective_scaler = variation_scaler * difficulty_mod * load_scaler;
    let base_max = athlete_base_max.filter(|m| *m > 0.0).unwrap_or(0.0);
    let scaled_max = if effective_scaler > 0.0 {
        base_max / effective_scaler
    } else {
        0.0
    };

    let high_rep_bonus_applied =
        reps >= HIGH_REP_MIN_REPS && scaled_max > 0.0 && reps >= HIGH_REP_MIN_MAX_RATIO * scaled_max;

    let base_calc = if high_rep_bonus_applied {
        reps * (1.0 + ((reps / scaled_max) * 0.5 - 0.05))
    } else {
        reps
    };

    let effective_reps = base_calc * total_mod;
    (
        effective_reps,
        variation_scaler,
        mod_mult,
        load_scaler,
        scaled_max,
        high_rep_bonus_applied,
    )
}

/// Full scoring breakdown for a single set (used for live HTMX preview and set insertion).
pub fn score_set(
    athlete_id: i64,
    exercise: &str,
    reps: f64,
    modifiers: &[String],
    added_load_pct_bw: f64,
    athletes: &[AthleteMaxes],
) -> SetScoreBreakdown {
    let (base_exercise, _, _) = resolve_exercise_spec(exercise);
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
        exercise,
        reps,
        modifiers,
        added_load_pct_bw,
        athlete_base_max,
    );

    let base_points_map = compute_base_points(athletes);
    let scalers_map = compute_personal_scalers(athletes);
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

/// Points-per-Exercise display value (`MROUND(personal_scaler * base_points, 0.5)`).
pub fn points_per_exercise_display(base_points: f64, personal_scaler: f64) -> f64 {
    mround(personal_scaler * base_points, 0.5)
}

/// Convert a Gregorian `(year, month, day)` date to the Excel / Google Sheets serial number
/// (epoch `1899-12-30`, so `2026-12-16` == `46372`).
pub fn ymd_to_excel_serial(year: i32, month: u32, day: u32) -> i64 {
    // Howard Hinnant's days_from_civil algorithm: days since 1970-01-01
    fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
        let y = y - if m <= 2 { 1 } else { 0 };
        let era = if y >= 0 { y } else { y - 399 } / 400;
        let yoe = y - era * 400;
        let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146097 + doe - 719468
    }
    // 1899-12-30 is -25569 days from 1970-01-01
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
    scored.into_iter().take(count).map(|(_, _, id)| id).collect()
}

/// Compute points awarded for completing `day_number` (1-indexed) of `100 Days of Burpees`.
/// Days 1-9: 100 pts, Days 10-19: 150 pts, Days 20-29: 200 pts, Days 30-39: 250 pts, etc.
pub fn compute_challenge_day_points(day_number: i64) -> f64 {
    let tier = (day_number.max(0) / CHALLENGE_STEP_DAYS) as f64;
    CHALLENGE_BASE_POINTS + tier * CHALLENGE_STEP_POINTS
}

/// Compute live daily goal status and displayed streak (`stored_streak + 1` if today's points >= 500).
pub fn compute_live_streak(stored_streak: i64, today_points: f64) -> (bool, i64) {
    let goal_met = today_points >= DAILY_GOAL_POINTS;
    let display_streak = stored_streak + if goal_met { 1 } else { 0 };
    (goal_met, display_streak)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovementCategory {
    Push,
    Pull,
    Legs,
    Core,
}

/// Classify any exercise into movement categories (used by the `Full Body Athlete` quest tracker).
pub fn exercise_categories(exercise: &str) -> &'static [MovementCategory] {
    match exercise {
        "Push-ups" | "Dips" | "Pike Push-ups" | "Archer Push-ups" | "Pseudo Planch PU"
        | "Wall Handstand PU" => &[MovementCategory::Push],
        "Pull-ups" | "Chin-ups" | "Wide Inverted Row" | "Hang (sec)" => &[MovementCategory::Pull],
        "Muscle-ups" => &[MovementCategory::Pull, MovementCategory::Push],
        "Squats" | "Calf Raises" | "Cossack Squat" | "Pistol Squat" | "Single-Leg Bridge" => {
            &[MovementCategory::Legs]
        }
        "Knee Raises" | "Leg Raises" => &[MovementCategory::Core],
        _ => &[],
    }
}

/// Compute the minimum integer reps in a single set required to trigger the high-rep fatigue bonus.
pub fn high_rep_bonus_threshold(
    exercise: &str,
    modifiers: &[String],
    added_load_pct_bw: f64,
    athlete_base_max: Option<f64>,
) -> Option<u32> {
    let (_, variation_scaler, _, _, scaled_max, _) =
        compute_effective_reps(exercise, 1.0, modifiers, added_load_pct_bw, athlete_base_max);
    let _ = variation_scaler;
    if scaled_max <= 0.0 {
        return None;
    }
    let threshold = (HIGH_REP_MIN_MAX_RATIO * scaled_max)
        .ceil()
        .max(HIGH_REP_MIN_REPS);
    Some(threshold as u32)
}

/// Find the smallest integer reps `r in 1..=500` in a single set that scores at least `target_points`.
pub fn reps_needed_for_points(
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
    for r in 1..=500 {
        let b = score_set(
            athlete_id,
            exercise,
            r as f64,
            modifiers,
            added_load_pct_bw,
            athletes,
        );
        let pts = b.points?;
        if pts >= target_points {
            return Some(r);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_athletes() -> Vec<AthleteMaxes> {
        let rows: [(&str, [f64; 8]); 11] = [
            // Push-ups, Dips, Pike Push-ups, Pull-ups, Chin-ups, Squats, Knee Raises, Hang (sec)
            ("Seb", [45.0, 24.0, 13.0, 25.0, 24.0, 110.0, 32.0, 80.0]),
            ("Oliver", [52.0, 32.0, 16.0, 25.0, 28.0, 130.0, 60.0, 92.0]),
            ("Fabian P", [62.0, 22.0, 22.0, 14.0, 10.0, 132.0, 28.0, 71.0]),
            ("Felix P", [58.0, 34.0, 26.0, 19.0, 16.0, 200.0, 34.0, 75.0]),
            ("Nikolai", [31.0, 9.0, 6.0, 17.0, 16.0, 101.0, 15.0, 142.0]),
            ("Leon", [50.0, 20.0, 19.0, 18.0, 20.0, 140.0, 23.0, 56.0]),
            ("Paul", [33.0, 8.0, 1.0, 4.0, 4.0, 100.0, 20.0, 40.0]),
            ("Fabian K", [40.0, 12.0, 10.0, 11.0, 11.0, 50.0, 30.0, 120.0]),
            ("Alex", [-1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0]),
            ("Marduk", [26.0, 20.0, -1.0, 7.0, 5.0, 121.0, 20.0, 21.0]),
            ("Ecki", [42.0, -1.0, -1.0, 7.0, -1.0, 100.0, -1.0, -1.0]),
        ];
        rows.iter()
            .enumerate()
            .map(|(idx, (name, vals))| {
                let mut maxes = HashMap::new();
                for (c_idx, core_name) in CORE_EXERCISE_NAMES.iter().enumerate() {
                    let v = vals[c_idx];
                    maxes.insert(core_name.to_string(), if v > 0.0 { Some(v) } else { None });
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
        let athletes = fixture_athletes();
        let bp = compute_base_points(&athletes);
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
    fn test_points_per_exercise_matrix_and_oliver_calf_raises_normalized() {
        let athletes = fixture_athletes();
        let bp = compute_base_points(&athletes);
        let scalers = compute_personal_scalers(&athletes);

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
                .map(|s| points_per_exercise_display(bp[ex], s))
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
        let athletes = fixture_athletes();
        let seb_id = 1;
        let oliver_id = 2;

        // Seb: 3 sets x 11 Explosive Squats -> each set 22.0 eff reps, 40.0 pts -> 120.0 pts
        let seb_squats = score_set(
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
            oliver_id,
            "Squats",
            50.0,
            &["Standard".to_string()],
            0.0,
            &athletes,
        );
        let oliver_row = score_set(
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
        let chosen_names: Vec<&str> = chosen
            .iter()
            .map(|id| names[(*id - 1) as usize])
            .collect();
        assert_eq!(
            chosen_names,
            vec![
                "Hollow Body Hold 1min",
                "Side Plank Clamshell x10",
                "Wall Y-Raise x10",
                "Ab Roller x12",
            ]
        );

        assert_eq!(compute_challenge_day_points(1), 100.0);
        assert_eq!(compute_challenge_day_points(9), 100.0);
        assert_eq!(compute_challenge_day_points(10), 150.0);
        assert_eq!(compute_challenge_day_points(20), 200.0);
        assert_eq!(compute_challenge_day_points(33), 250.0);
    }

    #[test]
    fn test_categories_threshold_and_reps_needed() {
        let athletes = fixture_athletes();
        assert_eq!(exercise_categories("Dips"), &[MovementCategory::Push]);
        assert_eq!(
            exercise_categories("Muscle-ups"),
            &[MovementCategory::Pull, MovementCategory::Push]
        );
        assert_eq!(
            exercise_categories("Pistol Squat"),
            &[MovementCategory::Legs]
        );
        assert_eq!(exercise_categories("Leg Raises"), &[MovementCategory::Core]);

        // Oliver has Dips max 32 -> 50% threshold = 16 reps
        let t = high_rep_bonus_threshold("Dips", &["Standard".to_string()], 0.0, Some(32.0));
        assert_eq!(t, Some(16));

        // Oliver needs ~36 standard Dips (single set with high-rep bonus) to score >= 500 pts
        let needed = reps_needed_for_points(
            2,
            "Dips",
            &["Standard".to_string()],
            0.0,
            500.0,
            &athletes,
        );
        assert!(needed.is_some());
        let r = needed.unwrap();
        let check = score_set(2, "Dips", r as f64, &["Standard".to_string()], 0.0, &athletes);
        assert!(check.points.unwrap() >= 500.0);
        let prev = score_set(
            2,
            "Dips",
            (r - 1) as f64,
            &["Standard".to_string()],
            0.0,
            &athletes,
        );
        assert!(prev.points.unwrap() < 500.0);
    }
}

use crate::auth::AuthUser;
use crate::db::{build_points_matrix, fmt_num, get_athlete_maxes, list_athletes, MatrixRow};
use crate::routes::{render_html, NavContext};
use askama::Template;
use fitness_scoring::{
    compute_base_points, ADDED_LOAD_FACTOR, CORE_EXERCISES, DAILY_GOAL_POINTS,
    HIGH_REP_MIN_MAX_RATIO, HIGH_REP_MIN_REPS, MODIFIERS, UNILATERAL_DIFFICULTY_CAP,
    VARIATION_EXERCISES,
};
use worker::{D1Database, Response, Result};

struct RuleExerciseRow {
    name: String,
    kind: &'static str,
    base_source: String,
    variation_scaler: String,
    current_base_points: String,
}

#[derive(Template)]
#[template(path = "rules.html")]
struct RulesTemplate {
    nav: NavContext,
    daily_goal_fmt: String,
    added_load_factor: String,
    unilateral_cap: String,
    high_rep_min_reps: String,
    high_rep_min_pct: String,
    exercises: Vec<RuleExerciseRow>,
    modifiers: Vec<(&'static str, String)>,
    matrix_athletes: Vec<String>,
    matrix_rows: Vec<MatrixRow>,
}

pub async fn get_rules(db: &D1Database, user: &AuthUser) -> Result<Response> {
    let athletes = list_athletes(db, true).await?;
    let maxes = get_athlete_maxes(db, &athletes).await?;
    let bp = compute_base_points(&maxes);
    let (matrix_athletes, matrix_rows) = build_points_matrix(&athletes, &maxes);

    let mut exercises = Vec::new();
    for c in CORE_EXERCISES {
        let mode_label = match c.mode {
            fitness_scoring::BasePointsMode::FixedTenths(_) => "Fixed core".to_string(),
            fitness_scoring::BasePointsMode::DynamicRelativeToGroupAvg => {
                "Dynamic (group avg)".to_string()
            }
        };
        exercises.push(RuleExerciseRow {
            name: c.name.to_string(),
            kind: "Core",
            base_source: mode_label,
            variation_scaler: "1x".to_string(),
            current_base_points: fmt_num(bp.get(c.name).copied().unwrap_or(0.0)),
        });
    }
    for v in VARIATION_EXERCISES {
        let source = if v.is_muscle_up {
            "2 × Pull-ups + Dips".to_string()
        } else {
            format!("Base: {}", v.base_exercise)
        };
        exercises.push(RuleExerciseRow {
            name: v.name.to_string(),
            kind: "Variation",
            base_source: source,
            variation_scaler: format!("{}x", fmt_num(v.variation_scaler)),
            current_base_points: fmt_num(bp.get(v.name).copied().unwrap_or(0.0)),
        });
    }

    let tpl = RulesTemplate {
        nav: NavContext::from_user(user, "rules"),
        daily_goal_fmt: fmt_num(DAILY_GOAL_POINTS),
        added_load_factor: fmt_num(ADDED_LOAD_FACTOR),
        unilateral_cap: fmt_num(UNILATERAL_DIFFICULTY_CAP),
        high_rep_min_reps: fmt_num(HIGH_REP_MIN_REPS),
        high_rep_min_pct: fmt_num(HIGH_REP_MIN_MAX_RATIO * 100.0),
        exercises,
        modifiers: MODIFIERS
            .iter()
            .map(|m| (m.name, format!("{}x", fmt_num(m.multiplier))))
            .collect(),
        matrix_athletes,
        matrix_rows,
    };
    render_html(&tpl, 200)
}

use crate::auth::AuthUser;
use crate::db::{
    build_points_matrix, fmt_num, get_athlete_maxes, list_athletes, load_scoring_config, MatrixRow,
};
use crate::routes::{render_html, NavContext};
use askama::Template;
use fitness_scoring::{compute_base_points, BasePointsMode, ExerciseConfig, ExerciseKind};
use worker::{D1Database, Response, Result};

struct RuleExerciseRow {
    name: String,
    kind: &'static str,
    base_source: String,
    variation_scaler: String,
    current_base_points: String,
}

struct RuleMachineRow {
    name: String,
    anchor_exercise: String,
    categories_label: String,
}

#[derive(Template)]
#[template(path = "rules.html")]
struct RulesTemplate {
    nav: NavContext,
    daily_goal_fmt: String,
    round_step_fmt: String,
    added_load_factor: String,
    high_rep_min_reps: String,
    high_rep_min_pct: String,
    high_rep_slope: String,
    high_rep_offset: String,
    challenge_base_fmt: String,
    challenge_step_days: i64,
    challenge_step_pts_fmt: String,
    variable_quests_count: usize,
    fixed_core_summary: String,
    dynamic_core_count: usize,
    composite_summary: String,
    cap_summary: String,
    machine_tier1_max: String,
    machine_tier1_pts: String,
    machine_tier2_max: String,
    machine_tier2_pts: String,
    machine_load_slope: String,
    machine_load_cap_bw: String,
    machine_max_pts_fmt: String,
    machine_max_mult_fmt: String,
    machine_categories: Vec<RuleMachineRow>,
    exercises: Vec<RuleExerciseRow>,
    modifiers: Vec<(String, String)>,
    matrix_athletes: Vec<String>,
    matrix_rows: Vec<MatrixRow>,
}

fn format_core_mode_label(mode: BasePointsMode) -> String {
    match mode {
        BasePointsMode::Fixed => "Fixed core".to_string(),
        BasePointsMode::Dynamic => "Dynamic (group avg)".to_string(),
    }
}

fn format_variation_source(v: &ExerciseConfig) -> String {
    let base_name = v.base_exercise.as_deref().unwrap_or("—");
    if v.is_composite() {
        let sec_name = v.secondary_base_exercise.as_deref().unwrap_or("—");
        let sec_w = v.secondary_weight.unwrap_or(0.0);
        let w1_fmt = fmt_num(v.variation_scaler);
        let w2_fmt = fmt_num(sec_w);
        format!("{w1_fmt} × {base_name} + {w2_fmt} × {sec_name}")
    } else {
        format!("Base: {base_name}")
    }
}

pub async fn get_rules(db: &D1Database, user: &AuthUser) -> Result<Response> {
    let scoring = load_scoring_config(db).await?;
    let athletes = list_athletes(db, true).await?;
    let maxes = get_athlete_maxes(db, &athletes, &scoring).await?;
    let bp = compute_base_points(&scoring, &maxes);
    let (matrix_athletes, matrix_rows) = build_points_matrix(&athletes, &maxes, &scoring);

    let mut exercises = Vec::new();
    let mut fixed_core_parts = Vec::new();
    let mut dynamic_core_count = 0usize;
    for c in scoring.active_core_exercises() {
        match c.base_points_mode {
            BasePointsMode::Fixed => {
                let val = fmt_num(c.fixed_base_points.unwrap_or(1.0));
                fixed_core_parts.push(format!("{} ({val})", c.name));
            }
            BasePointsMode::Dynamic => {
                dynamic_core_count += 1;
            }
        }
        if !c.is_isometric {
            exercises.push(RuleExerciseRow {
                name: c.name.clone(),
                kind: "Core",
                base_source: format_core_mode_label(c.base_points_mode),
                variation_scaler: "1x".to_string(),
                current_base_points: fmt_num(bp.get(&c.name).copied().unwrap_or(0.0)),
            });
        }
    }

    let mut composite_parts = Vec::new();
    for v in scoring.active_variation_exercises() {
        if v.is_composite() {
            let base_name = v.base_exercise.as_deref().unwrap_or("—");
            let sec_name = v.secondary_base_exercise.as_deref().unwrap_or("—");
            let sec_w = v.secondary_weight.unwrap_or(0.0);
            let w1_fmt = fmt_num(v.variation_scaler);
            let w2_fmt = fmt_num(sec_w);
            let w_sum_fmt = fmt_num(v.variation_scaler + sec_w);
            composite_parts.push(format!(
                "{}: base = {w1_fmt} × {base_name} + {w2_fmt} × {sec_name}, scaler = ({w1_fmt} × {base_name}_scaler + {w2_fmt} × {sec_name}_scaler) / {w_sum_fmt}",
                v.name
            ));
        }
        if !v.is_isometric {
            exercises.push(RuleExerciseRow {
                name: v.name.clone(),
                kind: "Variation",
                base_source: format_variation_source(v),
                variation_scaler: format!("{}x", fmt_num(v.variation_scaler)),
                current_base_points: fmt_num(bp.get(&v.name).copied().unwrap_or(0.0)),
            });
        }
    }

    for iso in scoring.active_isometric_exercises() {
        let (kind, base_source, variation_scaler) = if iso.kind == ExerciseKind::Core {
            (
                "Isometric (Core)",
                format_core_mode_label(iso.base_points_mode),
                "1x".to_string(),
            )
        } else {
            (
                "Isometric",
                format_variation_source(iso),
                format!("{}x", fmt_num(iso.variation_scaler)),
            )
        };
        exercises.push(RuleExerciseRow {
            name: iso.name.clone(),
            kind,
            base_source,
            variation_scaler,
            current_base_points: fmt_num(bp.get(&iso.name).copied().unwrap_or(0.0)),
        });
    }

    let fixed_core_summary = if fixed_core_parts.is_empty() {
        "All active core exercises compute base points dynamically".to_string()
    } else {
        format!("{} have fixed base points", fixed_core_parts.join(", "))
    };
    let composite_summary = if composite_parts.is_empty() {
        "All variations inherit a single base core exercise".to_string()
    } else {
        composite_parts.join("; ")
    };

    let active_mods = scoring.active_modifiers();
    let s = &scoring.settings;
    let mod_cap = s.high_rep_modifier_difficulty_cap;
    let mut cap_parts: Vec<String> = Vec::new();
    if mod_cap > 0.0 {
        let min_pct = fmt_num((100.0 / mod_cap).round());
        cap_parts.push(format!(
            "modifier difficulty capped at {}x (≥ {min_pct}% of max before added load)",
            fmt_num(mod_cap)
        ));
    }
    for m in &active_mods {
        if let Some(cap) = m.standalone_difficulty_cap {
            if mod_cap <= 0.0 || cap < mod_cap {
                cap_parts.push(format!("{} uses {}x when standalone", m.name, fmt_num(cap)));
            }
        }
    }
    let cap_summary = if cap_parts.is_empty() {
        "no modifier difficulty caps configured".to_string()
    } else {
        cap_parts.join("; ")
    };

    let machine_max_effort = s.machine_rep_tier1_max * s.machine_rep_tier1_pts
        + (s.machine_rep_tier2_max - s.machine_rep_tier1_max).max(0.0) * s.machine_rep_tier2_pts;
    let machine_max_mult = 1.0 + s.machine_load_slope * s.machine_load_cap_bw;
    let machine_max_pts = machine_max_effort * machine_max_mult;
    let machine_categories: Vec<RuleMachineRow> = scoring
        .active_machine_exercises()
        .into_iter()
        .map(|m| RuleMachineRow {
            name: m.name.clone(),
            anchor_exercise: m.base_exercise.clone().unwrap_or_else(|| "—".to_string()),
            categories_label: m
                .categories
                .iter()
                .map(|c| c.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        })
        .collect();

    let nav = NavContext::load_for_user(db, user, "rules", Some(&scoring)).await?;
    let tpl = RulesTemplate {
        nav,
        daily_goal_fmt: fmt_num(s.daily_goal_points),
        round_step_fmt: fmt_num(s.base_points_round_step),
        added_load_factor: fmt_num(s.added_load_factor),
        high_rep_min_reps: fmt_num(s.high_rep_min_reps),
        high_rep_min_pct: fmt_num(s.high_rep_min_max_ratio * 100.0),
        high_rep_slope: fmt_num(s.high_rep_slope),
        high_rep_offset: fmt_num(s.high_rep_offset),
        challenge_base_fmt: fmt_num(s.challenge_base_points),
        challenge_step_days: s.challenge_step_days,
        challenge_step_pts_fmt: fmt_num(s.challenge_step_points),
        variable_quests_count: s.daily_variable_quests_count,
        fixed_core_summary,
        dynamic_core_count,
        composite_summary,
        cap_summary,
        machine_tier1_max: fmt_num(s.machine_rep_tier1_max),
        machine_tier1_pts: fmt_num(s.machine_rep_tier1_pts),
        machine_tier2_max: fmt_num(s.machine_rep_tier2_max),
        machine_tier2_pts: fmt_num(s.machine_rep_tier2_pts),
        machine_load_slope: fmt_num(s.machine_load_slope),
        machine_load_cap_bw: fmt_num(s.machine_load_cap_bw),
        machine_max_pts_fmt: fmt_num(machine_max_pts),
        machine_max_mult_fmt: fmt_num(machine_max_mult),
        machine_categories,
        exercises,
        modifiers: active_mods
            .into_iter()
            .map(|m| (m.name.clone(), format!("{}x", fmt_num(m.multiplier))))
            .collect(),
        matrix_athletes,
        matrix_rows,
    };
    render_html(&tpl, 200)
}

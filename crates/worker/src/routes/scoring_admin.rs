use crate::auth::AuthUser;
use crate::db::{
    fmt_num, get_athlete_maxes, list_athletes, load_scoring_config, now_utc_iso, opt_f64_js,
    opt_str_js,
};
use crate::routes::admin::require_organizer;
use crate::routes::{render_html, NavContext};
use askama::Template;
use fitness_scoring::{
    compute_base_points, BasePointsMode, ExerciseKind, MovementCategory, ScoringConfig,
};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use wasm_bindgen::JsValue;
use worker::{D1Database, D1PreparedStatement, Request, Response, Result};

#[derive(Debug, Clone)]
pub struct SettingsFormView {
    pub daily_goal_points: String,
    pub base_points_round_step: String,
    pub added_load_factor: String,
    pub high_rep_min_reps: String,
    pub high_rep_min_max_pct: String,
    pub high_rep_slope: String,
    pub high_rep_offset: String,
    pub high_rep_modifier_difficulty_cap: String,
    pub challenge_base_points: String,
    pub challenge_step_days: i64,
    pub challenge_step_points: String,
    pub daily_variable_quests_count: usize,
    pub machine_rep_tier1_max: String,
    pub machine_rep_tier1_pts: String,
    pub machine_rep_tier2_max: String,
    pub machine_rep_tier2_pts: String,
    pub machine_load_slope: String,
    pub machine_load_cap_bw: String,
}

#[derive(Debug, Clone)]
pub struct CoreExerciseAdminView {
    pub id: i64,
    pub name: String,
    pub is_fixed: bool,
    pub fixed_base_points: String,
    pub has_push: bool,
    pub has_pull: bool,
    pub has_legs: bool,
    pub has_core: bool,
    pub is_isometric: bool,
    pub form_cue: String,
    pub guide_url: String,
    pub sort_order: i64,
    pub live_base_pts_fmt: String,
    pub is_active: bool,
    pub can_delete: bool,
}

#[derive(Debug, Clone)]
pub struct VariationExerciseAdminView {
    pub id: i64,
    pub name: String,
    pub base_exercise: String,
    pub variation_scaler: String,
    pub secondary_base_exercise: String,
    pub secondary_weight: String,
    pub has_push: bool,
    pub has_pull: bool,
    pub has_legs: bool,
    pub has_core: bool,
    pub is_isometric: bool,
    pub form_cue: String,
    pub guide_url: String,
    pub sort_order: i64,
    pub live_base_pts_fmt: String,
    pub is_active: bool,
    pub can_delete: bool,
}

#[derive(Debug, Clone)]
pub struct MachineExerciseAdminView {
    pub id: i64,
    pub name: String,
    pub base_exercise: String,
    pub has_push: bool,
    pub has_pull: bool,
    pub has_legs: bool,
    pub has_core: bool,
    pub form_cue: String,
    pub guide_url: String,
    pub sort_order: i64,
    pub is_active: bool,
    pub can_delete: bool,
}

#[derive(Debug, Clone)]
pub struct ModifierAdminView {
    pub id: i64,
    pub name: String,
    pub multiplier: String,
    pub standalone_difficulty_cap: String,
    pub sort_order: i64,
    pub is_active: bool,
    pub is_builtin_standard: bool,
}

#[derive(Template)]
#[template(path = "admin_scoring.html")]
struct AdminScoringTemplate {
    nav: NavContext,
    settings: SettingsFormView,
    core_exercises: Vec<CoreExerciseAdminView>,
    variation_exercises: Vec<VariationExerciseAdminView>,
    machine_exercises: Vec<MachineExerciseAdminView>,
    core_names: Vec<String>,
    modifiers: Vec<ModifierAdminView>,
    next_core_sort_order: i64,
    next_var_sort_order: i64,
    next_machine_sort_order: i64,
    next_mod_sort_order: i64,
    flash_msg: Option<String>,
    flash_kind: String,
}

fn parse_scoring_form(body: &str) -> (HashMap<String, String>, Vec<String>) {
    let mut single = HashMap::new();
    let mut categories = Vec::new();
    for (k, v) in url::form_urlencoded::parse(body.as_bytes()).into_owned() {
        if k == "categories" {
            let trimmed = v.trim().to_ascii_lowercase();
            if !trimmed.is_empty() && !categories.contains(&trimmed) {
                categories.push(trimmed);
            }
        } else {
            single.insert(k, v);
        }
    }
    (single, categories)
}

fn parse_categories_csv(raw_cats: &[String]) -> String {
    let joined = raw_cats.join(",");
    MovementCategory::to_csv(&MovementCategory::parse_csv(&joined))
}

fn parse_pos_f64(form: &HashMap<String, String>, key: &str) -> std::result::Result<f64, String> {
    let raw = form.get(key).map(|s| s.trim()).unwrap_or("");
    match raw.parse::<f64>() {
        Ok(v) if v.is_finite() && v > 0.0 => Ok(v),
        _ => Err(format!("Field \"{key}\" must be a positive number.")),
    }
}

fn parse_nonneg_f64(form: &HashMap<String, String>, key: &str) -> std::result::Result<f64, String> {
    let raw = form.get(key).map(|s| s.trim()).unwrap_or("");
    match raw.parse::<f64>() {
        Ok(v) if v.is_finite() && v >= 0.0 => Ok(v),
        _ => Err(format!("Field \"{key}\" must be zero or positive.")),
    }
}

fn parse_opt_pos_f64(
    form: &HashMap<String, String>,
    key: &str,
) -> std::result::Result<Option<f64>, String> {
    let raw = form.get(key).map(|s| s.trim()).unwrap_or("");
    if raw.is_empty() {
        return Ok(None);
    }
    match raw.parse::<f64>() {
        Ok(v) if v.is_finite() && v > 0.0 => Ok(Some(v)),
        _ => Err(format!(
            "Field \"{key}\" must be blank or a positive number."
        )),
    }
}

fn parse_form_cue(form: &HashMap<String, String>) -> Option<String> {
    form.get("form_cue")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

fn parse_guide_url(form: &HashMap<String, String>) -> std::result::Result<Option<String>, String> {
    let raw = form.get("guide_url").map(|s| s.trim()).unwrap_or("");
    if raw.is_empty() {
        return Ok(None);
    }
    let has_http_scheme = matches!(raw.get(..7), Some(p) if p.eq_ignore_ascii_case("http://"))
        || matches!(raw.get(..8), Some(p) if p.eq_ignore_ascii_case("https://"));
    if !has_http_scheme || url::Url::parse(raw).is_err() {
        return Err("Guide URL must start with http:// or https://.".to_string());
    }
    Ok(Some(raw.to_string()))
}

fn parse_is_isometric(form: &HashMap<String, String>) -> i64 {
    if form.contains_key("is_isometric") {
        1
    } else {
        0
    }
}

fn fmt_input_f64(v: f64) -> String {
    if (v - v.round()).abs() < 1e-6 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v}")
    }
}

async fn load_referenced_exercise_names(
    db: &D1Database,
    scoring: &ScoringConfig,
) -> Result<HashSet<String>> {
    #[derive(Deserialize)]
    struct NameRow {
        name: String,
    }
    let mut blocked = HashSet::new();

    // Dependent variations and machine anchors
    for ex in &scoring.exercises {
        if ex.kind == ExerciseKind::Variation || ex.kind == ExerciseKind::Machine {
            if let Some(b) = &ex.base_exercise {
                blocked.insert(b.clone());
            }
            if ex.kind == ExerciseKind::Variation {
                if let Some(sb) = &ex.secondary_base_exercise {
                    if !sb.trim().is_empty() {
                        blocked.insert(sb.clone());
                    }
                }
            }
        }
    }

    let log_names = db
        .prepare(
            "SELECT e.name AS name \
             FROM exercises e \
             WHERE EXISTS ( \
               SELECT 1 FROM activity_logs l \
               WHERE l.entry_type = 'exercise' AND l.item_name = e.name \
             )",
        )
        .all()
        .await?
        .results::<NameRow>()?;
    for r in log_names {
        blocked.insert(r.name);
    }

    let max_names = db
        .prepare("SELECT DISTINCT exercise AS name FROM athlete_maxes WHERE max_reps IS NOT NULL")
        .all()
        .await?
        .results::<NameRow>()?;
    for r in max_names {
        blocked.insert(r.name);
    }

    let mlog_names = db
        .prepare("SELECT DISTINCT exercise AS name FROM max_logs")
        .all()
        .await?
        .results::<NameRow>()?;
    for r in mlog_names {
        blocked.insert(r.name);
    }

    Ok(blocked)
}

async fn render_scoring_admin(
    db: &D1Database,
    user: &AuthUser,
    flash_msg: Option<String>,
    flash_kind: &str,
) -> Result<Response> {
    let scoring = load_scoring_config(db).await?;
    let athletes = list_athletes(db, true).await?;
    let athlete_maxes = get_athlete_maxes(db, &athletes, &scoring).await?;
    let live_bp = compute_base_points(&scoring, &athlete_maxes);
    let referenced = load_referenced_exercise_names(db, &scoring).await?;

    let s = &scoring.settings;
    let settings = SettingsFormView {
        daily_goal_points: fmt_input_f64(s.daily_goal_points),
        base_points_round_step: fmt_input_f64(s.base_points_round_step),
        added_load_factor: fmt_input_f64(s.added_load_factor),
        high_rep_min_reps: fmt_input_f64(s.high_rep_min_reps),
        high_rep_min_max_pct: fmt_input_f64(s.high_rep_min_max_ratio * 100.0),
        high_rep_slope: fmt_input_f64(s.high_rep_slope),
        high_rep_offset: fmt_input_f64(s.high_rep_offset),
        high_rep_modifier_difficulty_cap: fmt_input_f64(s.high_rep_modifier_difficulty_cap),
        challenge_base_points: fmt_input_f64(s.challenge_base_points),
        challenge_step_days: s.challenge_step_days,
        challenge_step_points: fmt_input_f64(s.challenge_step_points),
        daily_variable_quests_count: s.daily_variable_quests_count,
        machine_rep_tier1_max: fmt_input_f64(s.machine_rep_tier1_max),
        machine_rep_tier1_pts: fmt_input_f64(s.machine_rep_tier1_pts),
        machine_rep_tier2_max: fmt_input_f64(s.machine_rep_tier2_max),
        machine_rep_tier2_pts: fmt_input_f64(s.machine_rep_tier2_pts),
        machine_load_slope: fmt_input_f64(s.machine_load_slope),
        machine_load_cap_bw: fmt_input_f64(s.machine_load_cap_bw),
    };

    let core_list = scoring.core_exercises();
    let core_names: Vec<String> = core_list.iter().map(|e| e.name.clone()).collect();
    let next_core_sort_order = core_list.iter().map(|e| e.sort_order).max().unwrap_or(0) + 1;

    let core_exercises: Vec<CoreExerciseAdminView> = core_list
        .into_iter()
        .map(|ex| CoreExerciseAdminView {
            id: ex.id,
            name: ex.name.clone(),
            is_fixed: ex.base_points_mode == BasePointsMode::Fixed,
            fixed_base_points: ex.fixed_base_points.map(fmt_input_f64).unwrap_or_default(),
            has_push: ex.categories.contains(&MovementCategory::Push),
            has_pull: ex.categories.contains(&MovementCategory::Pull),
            has_legs: ex.categories.contains(&MovementCategory::Legs),
            has_core: ex.categories.contains(&MovementCategory::Core),
            is_isometric: ex.is_isometric,
            form_cue: ex.form_cue.clone().unwrap_or_default(),
            guide_url: ex.guide_url.clone().unwrap_or_default(),
            sort_order: ex.sort_order,
            live_base_pts_fmt: fmt_num(live_bp.get(&ex.name).copied().unwrap_or(0.0)),
            is_active: ex.is_active,
            can_delete: !referenced.contains(&ex.name),
        })
        .collect();

    let mut var_list: Vec<&_> = scoring
        .exercises
        .iter()
        .filter(|e| e.kind == ExerciseKind::Variation)
        .collect();
    var_list.sort_by_key(|e| (e.sort_order, e.id));
    let next_var_sort_order = var_list.iter().map(|e| e.sort_order).max().unwrap_or(10) + 1;

    let variation_exercises: Vec<VariationExerciseAdminView> = var_list
        .into_iter()
        .map(|ex| VariationExerciseAdminView {
            id: ex.id,
            name: ex.name.clone(),
            base_exercise: ex.base_exercise.clone().unwrap_or_default(),
            variation_scaler: fmt_input_f64(ex.variation_scaler),
            secondary_base_exercise: ex.secondary_base_exercise.clone().unwrap_or_default(),
            secondary_weight: ex.secondary_weight.map(fmt_input_f64).unwrap_or_default(),
            has_push: ex.categories.contains(&MovementCategory::Push),
            has_pull: ex.categories.contains(&MovementCategory::Pull),
            has_legs: ex.categories.contains(&MovementCategory::Legs),
            has_core: ex.categories.contains(&MovementCategory::Core),
            is_isometric: ex.is_isometric,
            form_cue: ex.form_cue.clone().unwrap_or_default(),
            guide_url: ex.guide_url.clone().unwrap_or_default(),
            sort_order: ex.sort_order,
            live_base_pts_fmt: fmt_num(live_bp.get(&ex.name).copied().unwrap_or(0.0)),
            is_active: ex.is_active,
            can_delete: !referenced.contains(&ex.name),
        })
        .collect();

    let mut machine_list: Vec<&_> = scoring
        .exercises
        .iter()
        .filter(|e| e.kind == ExerciseKind::Machine)
        .collect();
    machine_list.sort_by_key(|e| (e.sort_order, e.id));
    let next_machine_sort_order = machine_list
        .iter()
        .map(|e| e.sort_order)
        .max()
        .unwrap_or(30)
        + 1;

    let machine_exercises: Vec<MachineExerciseAdminView> = machine_list
        .into_iter()
        .map(|ex| MachineExerciseAdminView {
            id: ex.id,
            name: ex.name.clone(),
            base_exercise: ex.base_exercise.clone().unwrap_or_default(),
            has_push: ex.categories.contains(&MovementCategory::Push),
            has_pull: ex.categories.contains(&MovementCategory::Pull),
            has_legs: ex.categories.contains(&MovementCategory::Legs),
            has_core: ex.categories.contains(&MovementCategory::Core),
            form_cue: ex.form_cue.clone().unwrap_or_default(),
            guide_url: ex.guide_url.clone().unwrap_or_default(),
            sort_order: ex.sort_order,
            is_active: ex.is_active,
            can_delete: !referenced.contains(&ex.name),
        })
        .collect();

    let mut mod_list: Vec<&_> = scoring.modifiers.iter().collect();
    mod_list.sort_by_key(|m| (m.sort_order, m.id));
    let next_mod_sort_order = mod_list.iter().map(|m| m.sort_order).max().unwrap_or(0) + 1;

    let modifiers: Vec<ModifierAdminView> = mod_list
        .into_iter()
        .map(|m| ModifierAdminView {
            id: m.id,
            name: m.name.clone(),
            multiplier: fmt_input_f64(m.multiplier),
            standalone_difficulty_cap: m
                .standalone_difficulty_cap
                .map(fmt_input_f64)
                .unwrap_or_default(),
            sort_order: m.sort_order,
            is_active: m.is_active,
            is_builtin_standard: m.name.eq_ignore_ascii_case("Standard"),
        })
        .collect();

    let nav = NavContext::load_for_user(db, user, "admin", Some(&scoring)).await?;
    let tpl = AdminScoringTemplate {
        nav,
        settings,
        core_exercises,
        variation_exercises,
        machine_exercises,
        core_names,
        modifiers,
        next_core_sort_order,
        next_var_sort_order,
        next_machine_sort_order,
        next_mod_sort_order,
        flash_msg,
        flash_kind: flash_kind.to_string(),
    };
    render_html(&tpl, 200)
}

pub async fn get_scoring_admin(db: &D1Database, user: &AuthUser) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    render_scoring_admin(db, user, None, "ok").await
}

pub async fn post_update_settings(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let body = req.text().await?;
    let (form, _) = parse_scoring_form(&body);

    let parsed = (|| -> std::result::Result<(), String> {
        let _ = parse_pos_f64(&form, "daily_goal_points")?;
        let _ = parse_pos_f64(&form, "base_points_round_step")?;
        let _ = parse_nonneg_f64(&form, "added_load_factor")?;
        let min_reps = parse_pos_f64(&form, "high_rep_min_reps")?;
        if min_reps < 1.0 {
            return Err("High-rep minimum reps must be at least 1.".to_string());
        }
        let min_max_pct = parse_pos_f64(&form, "high_rep_min_max_pct")?;
        if min_max_pct > 200.0 {
            return Err("High-rep min max % must be between 0 and 200.".to_string());
        }
        let _ = parse_nonneg_f64(&form, "high_rep_slope")?;
        let offset = parse_nonneg_f64(&form, "high_rep_offset")?;
        if offset >= 1.0 {
            return Err("High-rep offset must be < 1.0.".to_string());
        }
        let mod_diff_cap = parse_pos_f64(&form, "high_rep_modifier_difficulty_cap")?;
        if mod_diff_cap < 1.0 {
            return Err("High-rep modifier difficulty cap must be at least 1.".to_string());
        }
        let _ = parse_nonneg_f64(&form, "challenge_base_points")?;
        let step_days = form
            .get("challenge_step_days")
            .and_then(|s| s.trim().parse::<i64>().ok())
            .unwrap_or(0);
        if step_days < 1 {
            return Err("Challenge step days must be at least 1.".to_string());
        }
        let _ = parse_nonneg_f64(&form, "challenge_step_points")?;
        let vq_count = form
            .get("daily_variable_quests_count")
            .and_then(|s| s.trim().parse::<i64>().ok())
            .unwrap_or(0);
        if !(1..=20).contains(&vq_count) {
            return Err("Daily variable quests count must be between 1 and 20.".to_string());
        }
        let m_t1_max = parse_nonneg_f64(&form, "machine_rep_tier1_max")?;
        let _ = parse_nonneg_f64(&form, "machine_rep_tier1_pts")?;
        let m_t2_max = parse_nonneg_f64(&form, "machine_rep_tier2_max")?;
        if m_t2_max < m_t1_max {
            return Err("Machine rep tier 2 max must be >= tier 1 max.".to_string());
        }
        let _ = parse_nonneg_f64(&form, "machine_rep_tier2_pts")?;
        let _ = parse_nonneg_f64(&form, "machine_load_slope")?;
        let _ = parse_nonneg_f64(&form, "machine_load_cap_bw")?;
        Ok(())
    })();

    if let Err(msg) = parsed {
        return render_scoring_admin(db, user, Some(msg), "error").await;
    }

    let daily_goal = parse_pos_f64(&form, "daily_goal_points").unwrap();
    let round_step = parse_pos_f64(&form, "base_points_round_step").unwrap();
    let load_factor = parse_nonneg_f64(&form, "added_load_factor").unwrap();
    let min_reps = parse_pos_f64(&form, "high_rep_min_reps").unwrap();
    let min_max_ratio = parse_pos_f64(&form, "high_rep_min_max_pct").unwrap() / 100.0;
    let slope = parse_nonneg_f64(&form, "high_rep_slope").unwrap();
    let offset = parse_nonneg_f64(&form, "high_rep_offset").unwrap();
    let mod_diff_cap = parse_pos_f64(&form, "high_rep_modifier_difficulty_cap").unwrap();
    let ch_base = parse_nonneg_f64(&form, "challenge_base_points").unwrap();
    let ch_step_days = form["challenge_step_days"].trim().parse::<i64>().unwrap();
    let ch_step_pts = parse_nonneg_f64(&form, "challenge_step_points").unwrap();
    let vq_count = form["daily_variable_quests_count"]
        .trim()
        .parse::<i64>()
        .unwrap();
    let m_t1_max = parse_nonneg_f64(&form, "machine_rep_tier1_max").unwrap();
    let m_t1_pts = parse_nonneg_f64(&form, "machine_rep_tier1_pts").unwrap();
    let m_t2_max = parse_nonneg_f64(&form, "machine_rep_tier2_max").unwrap();
    let m_t2_pts = parse_nonneg_f64(&form, "machine_rep_tier2_pts").unwrap();
    let m_slope = parse_nonneg_f64(&form, "machine_load_slope").unwrap();
    let m_cap_bw = parse_nonneg_f64(&form, "machine_load_cap_bw").unwrap();
    let now_iso = now_utc_iso();

    db.prepare(
        "INSERT INTO scoring_settings (
            id, daily_goal_points, added_load_factor, high_rep_min_reps,
            high_rep_min_max_ratio, high_rep_slope, high_rep_offset,
            high_rep_modifier_difficulty_cap,
            base_points_round_step, challenge_base_points, challenge_step_days,
            challenge_step_points, daily_variable_quests_count,
            machine_rep_tier1_max, machine_rep_tier1_pts, machine_rep_tier2_max,
            machine_rep_tier2_pts, machine_load_slope, machine_load_cap_bw, updated_at
         ) VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)
         ON CONFLICT(id) DO UPDATE SET
            daily_goal_points = ?1,
            added_load_factor = ?2,
            high_rep_min_reps = ?3,
            high_rep_min_max_ratio = ?4,
            high_rep_slope = ?5,
            high_rep_offset = ?6,
            high_rep_modifier_difficulty_cap = ?7,
            base_points_round_step = ?8,
            challenge_base_points = ?9,
            challenge_step_days = ?10,
            challenge_step_points = ?11,
            daily_variable_quests_count = ?12,
            machine_rep_tier1_max = ?13,
            machine_rep_tier1_pts = ?14,
            machine_rep_tier2_max = ?15,
            machine_rep_tier2_pts = ?16,
            machine_load_slope = ?17,
            machine_load_cap_bw = ?18,
            updated_at = ?19",
    )
    .bind(&[
        JsValue::from_f64(daily_goal),
        JsValue::from_f64(load_factor),
        JsValue::from_f64(min_reps),
        JsValue::from_f64(min_max_ratio),
        JsValue::from_f64(slope),
        JsValue::from_f64(offset),
        JsValue::from_f64(mod_diff_cap),
        JsValue::from_f64(round_step),
        JsValue::from_f64(ch_base),
        JsValue::from_f64(ch_step_days as f64),
        JsValue::from_f64(ch_step_pts),
        JsValue::from_f64(vq_count as f64),
        JsValue::from_f64(m_t1_max),
        JsValue::from_f64(m_t1_pts),
        JsValue::from_f64(m_t2_max),
        JsValue::from_f64(m_t2_pts),
        JsValue::from_f64(m_slope),
        JsValue::from_f64(m_cap_bw),
        JsValue::from_str(&now_iso),
    ])?
    .run()
    .await?;

    render_scoring_admin(
        db,
        user,
        Some("Saved global scoring parameters.".to_string()),
        "ok",
    )
    .await
}

pub async fn post_add_exercise(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let body = req.text().await?;
    let (form, cats) = parse_scoring_form(&body);
    let scoring = load_scoring_config(db).await?;

    let name = form.get("name").map(|s| s.trim()).unwrap_or("");
    if name.is_empty() {
        return render_scoring_admin(
            db,
            user,
            Some("Exercise name is required.".to_string()),
            "error",
        )
        .await;
    }
    if scoring
        .exercises
        .iter()
        .any(|e| e.name.eq_ignore_ascii_case(name))
    {
        return render_scoring_admin(
            db,
            user,
            Some(format!("Exercise \"{name}\" already exists.")),
            "error",
        )
        .await;
    }

    let kind = match form.get("kind").map(String::as_str) {
        Some("variation") => "variation",
        Some("machine") => "machine",
        _ => "core",
    };
    let sort_order = form
        .get("sort_order")
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(100);
    let categories_csv = parse_categories_csv(&cats);
    let is_isometric = if kind == "machine" {
        0
    } else {
        parse_is_isometric(&form)
    };
    let form_cue = parse_form_cue(&form);
    let guide_url = match parse_guide_url(&form) {
        Ok(v) => v,
        Err(msg) => return render_scoring_admin(db, user, Some(msg), "error").await,
    };

    if kind == "core" {
        let mode = match form.get("base_points_mode").map(String::as_str) {
            Some("fixed") => "fixed",
            _ => "dynamic",
        };
        let fixed_pts = match parse_opt_pos_f64(&form, "fixed_base_points") {
            Ok(v) => v,
            Err(msg) => return render_scoring_admin(db, user, Some(msg), "error").await,
        };
        if mode == "fixed" && fixed_pts.is_none() {
            return render_scoring_admin(
                db,
                user,
                Some("Fixed base points must be > 0 when mode is Fixed.".to_string()),
                "error",
            )
            .await;
        }
        let now_iso = now_utc_iso();
        db.batch(vec![
            db.prepare(
                "INSERT INTO exercises (name, kind, base_points_mode, fixed_base_points, base_exercise, variation_scaler, secondary_base_exercise, secondary_weight, categories, sort_order, is_active, is_isometric, form_cue, guide_url) \
                 VALUES (?1, 'core', ?2, ?3, NULL, 1.0, NULL, NULL, ?4, ?5, 1, ?6, ?7, ?8)",
            )
            .bind(&[
                JsValue::from_str(name),
                JsValue::from_str(mode),
                opt_f64_js(fixed_pts),
                JsValue::from_str(&categories_csv),
                JsValue::from_f64(sort_order as f64),
                JsValue::from_f64(is_isometric as f64),
                opt_str_js(form_cue.as_deref()),
                opt_str_js(guide_url.as_deref()),
            ])?,
            db.prepare(
                "INSERT OR IGNORE INTO athlete_maxes (athlete_id, exercise, max_reps, updated_at) \
                 SELECT id, ?1, NULL, ?2 FROM athletes",
            )
            .bind(&[JsValue::from_str(name), JsValue::from_str(&now_iso)])?,
        ])
        .await?;
    } else if kind == "machine" {
        let base_ex = form.get("base_exercise").map(|s| s.trim()).unwrap_or("");
        if !scoring.is_core_exercise(base_ex) {
            return render_scoring_admin(
                db,
                user,
                Some("Machine category anchor must reference a valid core exercise.".to_string()),
                "error",
            )
            .await;
        }
        db.prepare(
            "INSERT INTO exercises (name, kind, base_points_mode, fixed_base_points, base_exercise, variation_scaler, secondary_base_exercise, secondary_weight, categories, sort_order, is_active, is_isometric, form_cue, guide_url) \
             VALUES (?1, 'machine', 'fixed', 1.0, ?2, 1.0, NULL, NULL, ?3, ?4, 1, 0, ?5, ?6)",
        )
        .bind(&[
            JsValue::from_str(name),
            JsValue::from_str(base_ex),
            JsValue::from_str(&categories_csv),
            JsValue::from_f64(sort_order as f64),
            opt_str_js(form_cue.as_deref()),
            opt_str_js(guide_url.as_deref()),
        ])?
        .run()
        .await?;
    } else {
        let base_ex = form.get("base_exercise").map(|s| s.trim()).unwrap_or("");
        if !scoring.is_core_exercise(base_ex) {
            return render_scoring_admin(
                db,
                user,
                Some("Variation must reference a valid core exercise.".to_string()),
                "error",
            )
            .await;
        }
        let scaler = match parse_pos_f64(&form, "variation_scaler") {
            Ok(v) => v,
            Err(msg) => return render_scoring_admin(db, user, Some(msg), "error").await,
        };
        let sec_raw = form
            .get("secondary_base_exercise")
            .map(|s| s.trim())
            .unwrap_or("");
        let sec_weight = match parse_opt_pos_f64(&form, "secondary_weight") {
            Ok(v) => v,
            Err(msg) => return render_scoring_admin(db, user, Some(msg), "error").await,
        };
        let (sec_ex, sec_w) = if sec_raw.is_empty() {
            (None, None)
        } else {
            if !scoring.is_core_exercise(sec_raw) {
                return render_scoring_admin(
                    db,
                    user,
                    Some("Secondary base exercise must be a valid core exercise.".to_string()),
                    "error",
                )
                .await;
            }
            let Some(w) = sec_weight else {
                return render_scoring_admin(
                    db,
                    user,
                    Some(
                        "Secondary weight must be > 0 when a secondary base exercise is selected."
                            .to_string(),
                    ),
                    "error",
                )
                .await;
            };
            (Some(sec_raw), Some(w))
        };

        db.prepare(
            "INSERT INTO exercises (name, kind, base_points_mode, fixed_base_points, base_exercise, variation_scaler, secondary_base_exercise, secondary_weight, categories, sort_order, is_active, is_isometric, form_cue, guide_url) \
             VALUES (?1, 'variation', 'dynamic', NULL, ?2, ?3, ?4, ?5, ?6, ?7, 1, ?8, ?9, ?10)",
        )
        .bind(&[
            JsValue::from_str(name),
            JsValue::from_str(base_ex),
            JsValue::from_f64(scaler),
            opt_str_js(sec_ex),
            opt_f64_js(sec_w),
            JsValue::from_str(&categories_csv),
            JsValue::from_f64(sort_order as f64),
            JsValue::from_f64(is_isometric as f64),
            opt_str_js(form_cue.as_deref()),
            opt_str_js(guide_url.as_deref()),
        ])?
        .run()
        .await?;
    }

    render_scoring_admin(db, user, Some(format!("Added exercise \"{name}\".")), "ok").await
}

pub async fn post_update_exercise(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
    id_str: &str,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let exercise_id: i64 = id_str
        .parse()
        .map_err(|_| worker::Error::RustError("Invalid exercise id".into()))?;
    let body = req.text().await?;
    let (form, cats) = parse_scoring_form(&body);
    let scoring = load_scoring_config(db).await?;

    let Some(existing) = scoring.exercises.iter().find(|e| e.id == exercise_id) else {
        return render_scoring_admin(
            db,
            user,
            Some(format!("Exercise #{exercise_id} not found.")),
            "error",
        )
        .await;
    };

    let new_name = form.get("name").map(|s| s.trim()).unwrap_or("");
    if new_name.is_empty() {
        return render_scoring_admin(
            db,
            user,
            Some("Exercise name cannot be empty.".to_string()),
            "error",
        )
        .await;
    }
    if scoring
        .exercises
        .iter()
        .any(|e| e.id != exercise_id && e.name.eq_ignore_ascii_case(new_name))
    {
        return render_scoring_admin(
            db,
            user,
            Some(format!(
                "Another exercise named \"{new_name}\" already exists."
            )),
            "error",
        )
        .await;
    }

    let sort_order = form
        .get("sort_order")
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(existing.sort_order);
    let categories_csv = parse_categories_csv(&cats);
    let renamed = existing.name != new_name;
    let is_isometric = if existing.kind == ExerciseKind::Machine {
        0
    } else {
        parse_is_isometric(&form)
    };
    let form_cue = parse_form_cue(&form);
    let guide_url = match parse_guide_url(&form) {
        Ok(v) => v,
        Err(msg) => return render_scoring_admin(db, user, Some(msg), "error").await,
    };

    let mut stmts: Vec<D1PreparedStatement> = Vec::new();
    if existing.kind == ExerciseKind::Core {
        let mode = match form.get("base_points_mode").map(String::as_str) {
            Some("fixed") => "fixed",
            _ => "dynamic",
        };
        let fixed_pts = match parse_opt_pos_f64(&form, "fixed_base_points") {
            Ok(v) => v,
            Err(msg) => return render_scoring_admin(db, user, Some(msg), "error").await,
        };
        if mode == "fixed" && fixed_pts.is_none() {
            return render_scoring_admin(
                db,
                user,
                Some("Fixed base points must be > 0 when mode is Fixed.".to_string()),
                "error",
            )
            .await;
        }
        stmts.push(
            db.prepare(
                "UPDATE exercises SET name = ?1, base_points_mode = ?2, fixed_base_points = ?3, categories = ?4, sort_order = ?5, is_isometric = ?6, form_cue = ?7, guide_url = ?8 WHERE id = ?9",
            )
            .bind(&[
                JsValue::from_str(new_name),
                JsValue::from_str(mode),
                opt_f64_js(fixed_pts),
                JsValue::from_str(&categories_csv),
                JsValue::from_f64(sort_order as f64),
                JsValue::from_f64(is_isometric as f64),
                opt_str_js(form_cue.as_deref()),
                opt_str_js(guide_url.as_deref()),
                JsValue::from_f64(exercise_id as f64),
            ])?,
        );
    } else if existing.kind == ExerciseKind::Machine {
        let base_ex = form.get("base_exercise").map(|s| s.trim()).unwrap_or("");
        if !scoring.is_core_exercise(base_ex) {
            return render_scoring_admin(
                db,
                user,
                Some("Machine category anchor must reference a valid core exercise.".to_string()),
                "error",
            )
            .await;
        }
        stmts.push(
            db.prepare(
                "UPDATE exercises SET name = ?1, base_points_mode = 'fixed', fixed_base_points = 1.0, base_exercise = ?2, variation_scaler = 1.0, secondary_base_exercise = NULL, secondary_weight = NULL, categories = ?3, sort_order = ?4, is_isometric = 0, form_cue = ?5, guide_url = ?6 WHERE id = ?7",
            )
            .bind(&[
                JsValue::from_str(new_name),
                JsValue::from_str(base_ex),
                JsValue::from_str(&categories_csv),
                JsValue::from_f64(sort_order as f64),
                opt_str_js(form_cue.as_deref()),
                opt_str_js(guide_url.as_deref()),
                JsValue::from_f64(exercise_id as f64),
            ])?,
        );
    } else {
        let base_ex = form.get("base_exercise").map(|s| s.trim()).unwrap_or("");
        if !scoring.is_core_exercise(base_ex) {
            return render_scoring_admin(
                db,
                user,
                Some("Variation must reference a valid core exercise.".to_string()),
                "error",
            )
            .await;
        }
        let scaler = match parse_pos_f64(&form, "variation_scaler") {
            Ok(v) => v,
            Err(msg) => return render_scoring_admin(db, user, Some(msg), "error").await,
        };
        let sec_raw = form
            .get("secondary_base_exercise")
            .map(|s| s.trim())
            .unwrap_or("");
        let sec_weight = match parse_opt_pos_f64(&form, "secondary_weight") {
            Ok(v) => v,
            Err(msg) => return render_scoring_admin(db, user, Some(msg), "error").await,
        };
        let (sec_ex, sec_w) = if sec_raw.is_empty() {
            (None, None)
        } else {
            if !scoring.is_core_exercise(sec_raw) {
                return render_scoring_admin(
                    db,
                    user,
                    Some("Secondary base exercise must be a valid core exercise.".to_string()),
                    "error",
                )
                .await;
            }
            let Some(w) = sec_weight else {
                return render_scoring_admin(
                    db,
                    user,
                    Some(
                        "Secondary weight must be > 0 when a secondary base exercise is selected."
                            .to_string(),
                    ),
                    "error",
                )
                .await;
            };
            (Some(sec_raw), Some(w))
        };

        stmts.push(
            db.prepare(
                "UPDATE exercises SET name = ?1, base_exercise = ?2, variation_scaler = ?3, secondary_base_exercise = ?4, secondary_weight = ?5, categories = ?6, sort_order = ?7, is_isometric = ?8, form_cue = ?9, guide_url = ?10 WHERE id = ?11",
            )
            .bind(&[
                JsValue::from_str(new_name),
                JsValue::from_str(base_ex),
                JsValue::from_f64(scaler),
                opt_str_js(sec_ex),
                opt_f64_js(sec_w),
                JsValue::from_str(&categories_csv),
                JsValue::from_f64(sort_order as f64),
                JsValue::from_f64(is_isometric as f64),
                opt_str_js(form_cue.as_deref()),
                opt_str_js(guide_url.as_deref()),
                JsValue::from_f64(exercise_id as f64),
            ])?,
        );
    }

    if renamed {
        let old_name = &existing.name;
        stmts.push(
            db.prepare("UPDATE exercises SET base_exercise = ?1 WHERE base_exercise = ?2")
                .bind(&[JsValue::from_str(new_name), JsValue::from_str(old_name)])?,
        );
        stmts.push(
            db.prepare(
                "UPDATE exercises SET secondary_base_exercise = ?1 WHERE secondary_base_exercise = ?2",
            )
            .bind(&[JsValue::from_str(new_name), JsValue::from_str(old_name)])?,
        );
        stmts.push(
            db.prepare("UPDATE athlete_maxes SET exercise = ?1 WHERE exercise = ?2")
                .bind(&[JsValue::from_str(new_name), JsValue::from_str(old_name)])?,
        );
        stmts.push(
            db.prepare("UPDATE max_logs SET exercise = ?1 WHERE exercise = ?2")
                .bind(&[JsValue::from_str(new_name), JsValue::from_str(old_name)])?,
        );
        stmts.push(
            db.prepare(
                "UPDATE activity_logs SET item_name = ?1 WHERE entry_type = 'exercise' AND item_name = ?2",
            )
            .bind(&[JsValue::from_str(new_name), JsValue::from_str(old_name)])?,
        );
    }

    db.batch(stmts).await?;
    render_scoring_admin(db, user, Some(format!("Updated \"{new_name}\".")), "ok").await
}

pub async fn post_toggle_exercise(
    db: &D1Database,
    user: &AuthUser,
    id_str: &str,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let exercise_id: i64 = id_str
        .parse()
        .map_err(|_| worker::Error::RustError("Invalid exercise id".into()))?;
    db.prepare("UPDATE exercises SET is_active = 1 - is_active WHERE id = ?1")
        .bind(&[JsValue::from_f64(exercise_id as f64)])?
        .run()
        .await?;
    render_scoring_admin(
        db,
        user,
        Some(format!("Toggled exercise #{exercise_id}.")),
        "ok",
    )
    .await
}

pub async fn post_delete_exercise(
    db: &D1Database,
    user: &AuthUser,
    id_str: &str,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let exercise_id: i64 = id_str
        .parse()
        .map_err(|_| worker::Error::RustError("Invalid exercise id".into()))?;
    let scoring = load_scoring_config(db).await?;
    let Some(ex) = scoring.exercises.iter().find(|e| e.id == exercise_id) else {
        return render_scoring_admin(
            db,
            user,
            Some(format!("Exercise #{exercise_id} not found.")),
            "error",
        )
        .await;
    };

    let referenced = load_referenced_exercise_names(db, &scoring).await?;
    if referenced.contains(&ex.name) {
        return render_scoring_admin(
            db,
            user,
            Some(format!(
                "Cannot delete \"{}\" because it is referenced by variations, logs, or personal maxes. Disable it instead.",
                ex.name
            )),
            "error",
        )
        .await;
    }

    db.batch(vec![
        db.prepare("DELETE FROM athlete_maxes WHERE exercise = ?1 AND max_reps IS NULL")
            .bind(&[JsValue::from_str(&ex.name)])?,
        db.prepare("DELETE FROM exercises WHERE id = ?1")
            .bind(&[JsValue::from_f64(exercise_id as f64)])?,
    ])
    .await?;

    render_scoring_admin(
        db,
        user,
        Some(format!("Deleted exercise \"{}\".", ex.name)),
        "ok",
    )
    .await
}

pub async fn post_add_modifier(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let body = req.text().await?;
    let (form, _) = parse_scoring_form(&body);
    let scoring = load_scoring_config(db).await?;

    let name = form.get("name").map(|s| s.trim()).unwrap_or("");
    if name.is_empty() {
        return render_scoring_admin(
            db,
            user,
            Some("Modifier name is required.".to_string()),
            "error",
        )
        .await;
    }
    if scoring
        .modifiers
        .iter()
        .any(|m| m.name.eq_ignore_ascii_case(name))
    {
        return render_scoring_admin(
            db,
            user,
            Some(format!("Modifier \"{name}\" already exists.")),
            "error",
        )
        .await;
    }

    let mult = match parse_pos_f64(&form, "multiplier") {
        Ok(v) => v,
        Err(msg) => return render_scoring_admin(db, user, Some(msg), "error").await,
    };
    let cap = match parse_opt_pos_f64(&form, "standalone_difficulty_cap") {
        Ok(v) => v,
        Err(msg) => return render_scoring_admin(db, user, Some(msg), "error").await,
    };
    let sort_order = form
        .get("sort_order")
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(100);

    db.prepare(
        "INSERT INTO scoring_modifiers (name, multiplier, standalone_difficulty_cap, sort_order, is_active) \
         VALUES (?1, ?2, ?3, ?4, 1)",
    )
    .bind(&[
        JsValue::from_str(name),
        JsValue::from_f64(mult),
        opt_f64_js(cap),
        JsValue::from_f64(sort_order as f64),
    ])?
    .run()
    .await?;

    render_scoring_admin(db, user, Some(format!("Added modifier \"{name}\".")), "ok").await
}

pub async fn post_update_modifier(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
    id_str: &str,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let mod_id: i64 = id_str
        .parse()
        .map_err(|_| worker::Error::RustError("Invalid modifier id".into()))?;
    let body = req.text().await?;
    let (form, _) = parse_scoring_form(&body);
    let scoring = load_scoring_config(db).await?;

    let Some(existing) = scoring.modifiers.iter().find(|m| m.id == mod_id) else {
        return render_scoring_admin(
            db,
            user,
            Some(format!("Modifier #{mod_id} not found.")),
            "error",
        )
        .await;
    };

    if existing.name.eq_ignore_ascii_case("Standard") {
        return render_scoring_admin(
            db,
            user,
            Some("The built-in \"Standard\" modifier cannot be edited.".to_string()),
            "error",
        )
        .await;
    }

    let name = form.get("name").map(|s| s.trim()).unwrap_or("");
    if name.is_empty() {
        return render_scoring_admin(
            db,
            user,
            Some("Modifier name cannot be empty.".to_string()),
            "error",
        )
        .await;
    }
    if scoring
        .modifiers
        .iter()
        .any(|m| m.id != mod_id && m.name.eq_ignore_ascii_case(name))
    {
        return render_scoring_admin(
            db,
            user,
            Some(format!("Another modifier named \"{name}\" already exists.")),
            "error",
        )
        .await;
    }

    let mult = match parse_pos_f64(&form, "multiplier") {
        Ok(v) => v,
        Err(msg) => return render_scoring_admin(db, user, Some(msg), "error").await,
    };
    let cap = match parse_opt_pos_f64(&form, "standalone_difficulty_cap") {
        Ok(v) => v,
        Err(msg) => return render_scoring_admin(db, user, Some(msg), "error").await,
    };
    let sort_order = form
        .get("sort_order")
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(existing.sort_order);

    db.prepare(
        "UPDATE scoring_modifiers SET name = ?1, multiplier = ?2, standalone_difficulty_cap = ?3, sort_order = ?4 WHERE id = ?5",
    )
    .bind(&[
        JsValue::from_str(name),
        JsValue::from_f64(mult),
        opt_f64_js(cap),
        JsValue::from_f64(sort_order as f64),
        JsValue::from_f64(mod_id as f64),
    ])?
    .run()
    .await?;

    render_scoring_admin(
        db,
        user,
        Some(format!("Updated modifier \"{name}\".")),
        "ok",
    )
    .await
}

pub async fn post_toggle_modifier(
    db: &D1Database,
    user: &AuthUser,
    id_str: &str,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let mod_id: i64 = id_str
        .parse()
        .map_err(|_| worker::Error::RustError("Invalid modifier id".into()))?;
    let scoring = load_scoring_config(db).await?;
    if scoring
        .modifiers
        .iter()
        .any(|m| m.id == mod_id && m.name.eq_ignore_ascii_case("Standard"))
    {
        return render_scoring_admin(
            db,
            user,
            Some("The built-in \"Standard\" modifier cannot be disabled.".to_string()),
            "error",
        )
        .await;
    }

    db.prepare("UPDATE scoring_modifiers SET is_active = 1 - is_active WHERE id = ?1")
        .bind(&[JsValue::from_f64(mod_id as f64)])?
        .run()
        .await?;
    render_scoring_admin(db, user, Some(format!("Toggled modifier #{mod_id}.")), "ok").await
}

pub async fn post_delete_modifier(
    db: &D1Database,
    user: &AuthUser,
    id_str: &str,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let mod_id: i64 = id_str
        .parse()
        .map_err(|_| worker::Error::RustError("Invalid modifier id".into()))?;
    let scoring = load_scoring_config(db).await?;
    let Some(m) = scoring.modifiers.iter().find(|m| m.id == mod_id) else {
        return render_scoring_admin(
            db,
            user,
            Some(format!("Modifier #{mod_id} not found.")),
            "error",
        )
        .await;
    };
    if m.name.eq_ignore_ascii_case("Standard") {
        return render_scoring_admin(
            db,
            user,
            Some("The built-in \"Standard\" modifier cannot be deleted.".to_string()),
            "error",
        )
        .await;
    }

    db.prepare("DELETE FROM scoring_modifiers WHERE id = ?1")
        .bind(&[JsValue::from_f64(mod_id as f64)])?
        .run()
        .await?;
    render_scoring_admin(
        db,
        user,
        Some(format!("Deleted modifier \"{}\".", m.name)),
        "ok",
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_scoring_form_and_categories_csv() {
        let (fields, cats) = parse_scoring_form(
            "name=Burpee&categories=Push&categories=PULL&categories=push&categories=invalid",
        );
        assert_eq!(fields.get("name").map(String::as_str), Some("Burpee"));
        assert_eq!(cats, vec!["push", "pull", "invalid"]);
        assert_eq!(parse_categories_csv(&cats), "push,pull");
    }

    #[test]
    fn test_numeric_form_parsers_and_fmt_input() {
        let form = HashMap::from([
            ("pos".to_string(), " 12.5 ".to_string()),
            ("zero".to_string(), "0".to_string()),
            ("neg".to_string(), "-3".to_string()),
            ("nan".to_string(), "NaN".to_string()),
            ("inf".to_string(), "inf".to_string()),
            ("blank".to_string(), "   ".to_string()),
        ]);

        assert_eq!(parse_pos_f64(&form, "pos"), Ok(12.5));
        assert!(parse_pos_f64(&form, "zero").is_err());
        assert!(parse_pos_f64(&form, "neg").is_err());
        assert!(parse_pos_f64(&form, "nan").is_err());
        assert!(parse_pos_f64(&form, "inf").is_err());
        assert!(parse_pos_f64(&form, "missing").is_err());

        assert_eq!(parse_nonneg_f64(&form, "zero"), Ok(0.0));
        assert_eq!(parse_nonneg_f64(&form, "pos"), Ok(12.5));
        assert!(parse_nonneg_f64(&form, "neg").is_err());
        assert!(parse_nonneg_f64(&form, "nan").is_err());

        assert_eq!(parse_opt_pos_f64(&form, "blank"), Ok(None));
        assert_eq!(parse_opt_pos_f64(&form, "missing"), Ok(None));
        assert_eq!(parse_opt_pos_f64(&form, "pos"), Ok(Some(12.5)));
        assert!(parse_opt_pos_f64(&form, "zero").is_err());
        assert!(parse_opt_pos_f64(&form, "neg").is_err());

        assert_eq!(fmt_input_f64(500.0), "500");
        assert_eq!(fmt_input_f64(0.25), "0.25");
    }

    #[test]
    fn test_parse_form_cue_guide_url_and_isometric() {
        let empty = HashMap::new();
        assert_eq!(parse_form_cue(&empty), None);
        assert_eq!(parse_guide_url(&empty), Ok(None));
        assert_eq!(parse_is_isometric(&empty), 0);

        let populated = HashMap::from([
            (
                "form_cue".to_string(),
                "  Keep elbows locked.  ".to_string(),
            ),
            (
                "guide_url".to_string(),
                "  HTTPS://example.com/form-guide?v=1  ".to_string(),
            ),
            ("is_isometric".to_string(), "1".to_string()),
        ]);
        assert_eq!(
            parse_form_cue(&populated),
            Some("Keep elbows locked.".to_string())
        );
        assert_eq!(
            parse_guide_url(&populated),
            Ok(Some("HTTPS://example.com/form-guide?v=1".to_string()))
        );
        assert_eq!(parse_is_isometric(&populated), 1);

        let blank_fields = HashMap::from([
            ("form_cue".to_string(), "   ".to_string()),
            ("guide_url".to_string(), "   ".to_string()),
        ]);
        assert_eq!(parse_form_cue(&blank_fields), None);
        assert_eq!(parse_guide_url(&blank_fields), Ok(None));

        for bad_url in [
            "javascript:alert(1)",
            "ftp://example.com/file",
            "example.com/no-scheme",
            "https://",
        ] {
            let bad = HashMap::from([("guide_url".to_string(), bad_url.to_string())]);
            assert!(
                parse_guide_url(&bad).is_err(),
                "expected error for guide_url={bad_url}"
            );
        }
    }
}

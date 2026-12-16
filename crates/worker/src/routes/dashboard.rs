use crate::auth::AuthUser;
use crate::db::{
    build_dashboard_data, compute_day_points_by_athlete, compute_preview, fmt_num,
    get_athlete_maxes, get_logs_for_date, is_valid_ymd, list_athletes, load_quick_repeat_pills,
    now_utc_iso, today_berlin, AthleteRow, DashboardData, QuickRepeatPill,
};
use crate::routes::{render_error, render_html, NavContext};
use askama::Template;
use fitness_scoring::{
    high_rep_bonus_threshold, parse_modifiers, reps_needed_for_points, resolve_exercise_spec,
    CORE_EXERCISE_NAMES, DAILY_GOAL_POINTS, MODIFIERS, VARIATION_EXERCISES,
};
use serde::Deserialize;
use std::collections::HashMap;
use url::Url;
use wasm_bindgen::JsValue;
use worker::{D1Database, D1PreparedStatement, Request, Response, Result};

#[derive(Debug, Clone)]
pub struct LogFormView {
    pub active_athletes: Vec<AthleteRow>,
    pub default_athlete_id: i64,
    pub can_select_any_athlete: bool,
    pub selected_exercise: String,
    pub sets: i64,
    pub reps: String,
    pub added_load_pct: i64,
    pub selected_modifiers: Vec<String>,
    pub core_exercises: Vec<&'static str>,
    pub variation_exercises: Vec<&'static str>,
    pub modifiers: Vec<(&'static str, &'static str)>,
    pub quick_repeats: Vec<QuickRepeatPill>,
}

impl LogFormView {
    pub fn has_mod(&self, name: &str) -> bool {
        self.selected_modifiers
            .iter()
            .any(|m| m.eq_ignore_ascii_case(name))
    }
}

#[derive(Debug, Clone)]
pub struct RepPreset {
    pub label: String,
    pub query_string: String,
}

#[derive(Template)]
#[template(path = "dashboard.html")]
struct DashboardTemplate {
    nav: NavContext,
    data: DashboardData,
    form: LogFormView,
    daily_goal_fmt: String,
    my_today_fmt: String,
    flash_msg: Option<String>,
    flash_kind: String,
    undo_ids: Option<String>,
}

#[derive(Template)]
#[template(path = "partials/log_form.html")]
struct LogFormPartial {
    form: LogFormView,
}

#[derive(Template)]
#[template(path = "partials/dashboard_body.html")]
struct DashboardBodyPartial {
    data: DashboardData,
    daily_goal_fmt: String,
    my_today_fmt: String,
    flash_msg: Option<String>,
    flash_kind: String,
    undo_ids: Option<String>,
}

#[derive(Template)]
#[template(path = "partials/set_preview.html")]
struct SetPreviewPartial {
    eff_reps_fmt: String,
    per_set_fmt: String,
    total_pts_fmt: String,
    sets: i64,
    high_rep_bonus: bool,
    has_max: bool,
    cur_today_fmt: String,
    proj_today_fmt: String,
    daily_goal_fmt: String,
    proj_goal_met: bool,
    already_goal_met: bool,
    reps_to_goal: Option<u32>,
    bonus_threshold: Option<u32>,
    exercise: String,
    presets: Vec<RepPreset>,
}

fn parse_form_pairs(body: &str) -> (HashMap<String, String>, Vec<String>) {
    let mut single = HashMap::new();
    let mut modifiers = Vec::new();
    for (k, v) in url::form_urlencoded::parse(body.as_bytes()).into_owned() {
        if k == "modifiers" {
            for part in parse_modifiers(&v) {
                if part != "Standard" && !modifiers.contains(&part) {
                    modifiers.push(part);
                }
            }
        } else {
            single.insert(k, v);
        }
    }
    if modifiers.is_empty() {
        modifiers.push("Standard".to_string());
    }
    (single, modifiers)
}

fn resolve_target_athlete(
    user: &AuthUser,
    requested_id: Option<i64>,
    athletes: &[AthleteRow],
) -> Option<i64> {
    if user.is_organizer {
        if let Some(id) = requested_id {
            if athletes.iter().any(|a| a.id == id) {
                return Some(id);
            }
        }
    }
    user.athlete.as_ref().map(|a| a.id).or_else(|| {
        if user.is_organizer {
            athletes.first().map(|a| a.id)
        } else {
            None
        }
    })
}

fn build_log_form_view(
    active_athletes: Vec<AthleteRow>,
    default_athlete_id: i64,
    can_select_any_athlete: bool,
    selected_exercise: String,
    sets: i64,
    reps: String,
    added_load_pct: i64,
    selected_modifiers: Vec<String>,
    quick_repeats: Vec<QuickRepeatPill>,
) -> LogFormView {
    LogFormView {
        active_athletes,
        default_athlete_id,
        can_select_any_athlete,
        selected_exercise,
        sets,
        reps,
        added_load_pct,
        selected_modifiers,
        core_exercises: CORE_EXERCISE_NAMES.to_vec(),
        variation_exercises: VARIATION_EXERCISES.iter().map(|v| v.name).collect(),
        modifiers: MODIFIERS.iter().map(|m| (m.name, m.label)).collect(),
        quick_repeats,
    }
}

pub async fn get_dashboard(req: Request, db: &D1Database, user: &AuthUser) -> Result<Response> {
    let url: Url = req.url()?;
    let requested_date = url
        .query_pairs()
        .find(|(k, _)| k == "date")
        .map(|(_, v)| v.into_owned())
        .filter(|d| is_valid_ymd(d))
        .unwrap_or_else(today_berlin);

    let my_athlete_id = user.athlete.as_ref().map(|a| a.id);
    let data = build_dashboard_data(db, &requested_date, my_athlete_id).await?;
    let default_athlete_id = my_athlete_id
        .or_else(|| data.active_athletes.first().map(|a| a.id))
        .unwrap_or(1);

    let athlete_maxes = get_athlete_maxes(db, &data.active_athletes).await?;
    let quick_repeats = load_quick_repeat_pills(db, default_athlete_id, &athlete_maxes).await?;

    let form = build_log_form_view(
        data.active_athletes.clone(),
        default_athlete_id,
        user.is_organizer,
        "Push-ups".to_string(),
        1,
        "10".to_string(),
        0,
        vec!["Standard".to_string()],
        quick_repeats,
    );

    let tpl = DashboardTemplate {
        nav: NavContext::from_user(user, "dashboard"),
        my_today_fmt: fmt_num(data.my_today_points),
        daily_goal_fmt: fmt_num(DAILY_GOAL_POINTS),
        data,
        form,
        flash_msg: None,
        flash_kind: "ok".to_string(),
        undo_ids: None,
    };
    render_html(&tpl, 200)
}

pub async fn get_log_form_partial(
    req: Request,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    let url = req.url()?;
    let params: HashMap<String, String> = url.query_pairs().into_owned().collect();

    let active_athletes = list_athletes(db, true).await?;
    let requested_id = params.get("athlete_id").and_then(|s| s.parse::<i64>().ok());
    let athlete_id = resolve_target_athlete(user, requested_id, &active_athletes)
        .or_else(|| active_athletes.first().map(|a| a.id))
        .unwrap_or(1);

    let selected_exercise = params
        .get("exercise")
        .cloned()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Push-ups".to_string());
    let sets = params
        .get("sets")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(1)
        .clamp(1, 20);
    let reps = params
        .get("reps")
        .cloned()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "10".to_string());
    let added_load_pct = params
        .get("added_load_pct")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0)
        .max(0);
    let selected_modifiers = params
        .get("modifiers")
        .map(|s| parse_modifiers(s))
        .unwrap_or_else(|| vec!["Standard".to_string()]);

    let athlete_maxes = get_athlete_maxes(db, &active_athletes).await?;
    let quick_repeats = load_quick_repeat_pills(db, athlete_id, &athlete_maxes).await?;

    let tpl = LogFormPartial {
        form: build_log_form_view(
            active_athletes,
            athlete_id,
            user.is_organizer,
            selected_exercise,
            sets,
            reps,
            added_load_pct,
            selected_modifiers,
            quick_repeats,
        ),
    };
    render_html(&tpl, 200)
}

pub async fn post_preview(mut req: Request, db: &D1Database, user: &AuthUser) -> Result<Response> {
    let body = req.text().await?;
    let (form, modifiers) = parse_form_pairs(&body);

    let athletes_rows = list_athletes(db, true).await?;
    let requested_id = form.get("athlete_id").and_then(|s| s.parse::<i64>().ok());
    let Some(athlete_id) = resolve_target_athlete(user, requested_id, &athletes_rows) else {
        return render_error(
            Some(user),
            403,
            "Profile Not Linked",
            "Ask an organizer to link your Kanidm account to an athlete profile.",
        );
    };

    let exercise = form
        .get("exercise")
        .map(String::as_str)
        .unwrap_or("Push-ups");
    let sets: i64 = form
        .get("sets")
        .and_then(|s| s.parse().ok())
        .unwrap_or(1)
        .clamp(1, 20);
    let reps: f64 = form
        .get("reps")
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0)
        .max(0.0);
    let load_pct_int: i64 = form
        .get("added_load_pct")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0)
        .max(0);
    let added_load_pct: f64 = (load_pct_int as f64) / 100.0;

    let athlete_maxes = get_athlete_maxes(db, &athletes_rows).await?;
    let (eff_reps, per_set, total, high_rep_bonus) = compute_preview(
        athlete_id,
        exercise,
        reps,
        sets,
        &modifiers,
        added_load_pct,
        &athlete_maxes,
    );

    let today = today_berlin();
    let logs_today = get_logs_for_date(db, &today).await?;
    let day_points = compute_day_points_by_athlete(&logs_today, &athlete_maxes);
    let cur_today = day_points.get(&athlete_id).copied().unwrap_or(0.0);
    let proj_today = cur_today + total.unwrap_or(0.0);
    let already_goal_met = cur_today >= DAILY_GOAL_POINTS;
    let proj_goal_met = proj_today >= DAILY_GOAL_POINTS;

    let reps_to_goal = if !already_goal_met {
        reps_needed_for_points(
            athlete_id,
            exercise,
            &modifiers,
            added_load_pct,
            DAILY_GOAL_POINTS - cur_today,
            &athlete_maxes,
        )
    } else {
        None
    };

    let (base_ex, _, _) = resolve_exercise_spec(exercise);
    let athlete_base_max = athlete_maxes
        .iter()
        .find(|a| a.athlete_id == athlete_id)
        .and_then(|a| a.maxes.get(base_ex).copied().flatten());
    let bonus_threshold =
        high_rep_bonus_threshold(exercise, &modifiers, added_load_pct, athlete_base_max);

    let mods_csv = modifiers.join(",");
    let mut presets = Vec::new();
    if let Some(base_max) = athlete_base_max {
        if base_max > 0.0 {
            for (pct_label, mult) in [("50% max", 0.5), ("75% max", 0.75), ("Max", 1.0)] {
                let target_r = (base_max * mult).round().max(1.0) as i64;
                let mut qs = url::form_urlencoded::Serializer::new(String::new());
                qs.append_pair("athlete_id", &athlete_id.to_string())
                    .append_pair("exercise", exercise)
                    .append_pair("sets", &sets.to_string())
                    .append_pair("reps", &target_r.to_string())
                    .append_pair("added_load_pct", &load_pct_int.to_string())
                    .append_pair("modifiers", &mods_csv);
                presets.push(RepPreset {
                    label: format!("{pct_label} ({target_r})"),
                    query_string: qs.finish(),
                });
            }
        }
    }

    let tpl = SetPreviewPartial {
        eff_reps_fmt: fmt_num(eff_reps * (sets as f64)),
        per_set_fmt: per_set.map(fmt_num).unwrap_or_else(|| "—".to_string()),
        total_pts_fmt: total.map(fmt_num).unwrap_or_else(|| "—".to_string()),
        sets,
        high_rep_bonus,
        has_max: per_set.is_some(),
        cur_today_fmt: fmt_num(cur_today),
        proj_today_fmt: fmt_num(proj_today),
        daily_goal_fmt: fmt_num(DAILY_GOAL_POINTS),
        proj_goal_met,
        already_goal_met,
        reps_to_goal,
        bonus_threshold,
        exercise: exercise.to_string(),
        presets,
    };
    render_html(&tpl, 200)
}

pub async fn post_log_set(mut req: Request, db: &D1Database, user: &AuthUser) -> Result<Response> {
    let body = req.text().await?;
    let (form, modifiers) = parse_form_pairs(&body);

    let athletes_rows = list_athletes(db, true).await?;
    let requested_id = form.get("athlete_id").and_then(|s| s.parse::<i64>().ok());
    let Some(athlete_id) = resolve_target_athlete(user, requested_id, &athletes_rows) else {
        return render_error(
            Some(user),
            403,
            "Profile Not Linked",
            "Your Kanidm account is not linked to an athlete profile yet. Ask an organizer to link you in /admin.",
        );
    };

    let exercise = form
        .get("exercise")
        .map(String::as_str)
        .unwrap_or("Push-ups")
        .trim();
    let sets: i64 = form
        .get("sets")
        .and_then(|s| s.parse().ok())
        .unwrap_or(1)
        .clamp(1, 20);
    let reps: f64 = form
        .get("reps")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0.0);

    if reps <= 0.0 || !reps.is_finite() {
        let today = today_berlin();
        let data = build_dashboard_data(db, &today, user.athlete.as_ref().map(|a| a.id)).await?;
        let tpl = DashboardBodyPartial {
            my_today_fmt: fmt_num(data.my_today_points),
            daily_goal_fmt: fmt_num(DAILY_GOAL_POINTS),
            data,
            flash_msg: Some("Reps must be greater than 0.".to_string()),
            flash_kind: "error".to_string(),
            undo_ids: None,
        };
        return render_html(&tpl, 200);
    }

    let added_load_pct: f64 = form
        .get("added_load_pct")
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0)
        .max(0.0)
        / 100.0;

    let athlete_maxes = get_athlete_maxes(db, &athletes_rows).await?;
    let (eff_reps_per_set, per_set_pts, total_pts, _) = compute_preview(
        athlete_id,
        exercise,
        reps,
        sets,
        &modifiers,
        added_load_pct,
        &athlete_maxes,
    );

    let modifiers_str = modifiers.join(", ");
    let now_iso = now_utc_iso();
    let today = today_berlin();

    let mut stmts: Vec<D1PreparedStatement> = Vec::with_capacity(sets as usize);
    for _ in 0..sets {
        stmts.push(
            db.prepare(
                "INSERT INTO activity_logs (logged_at, tournament_date, athlete_id, entry_type, item_name, reps, modifiers, added_load_pct, effective_reps, created_by_sub) \
                 VALUES (?1, ?2, ?3, 'exercise', ?4, ?5, ?6, ?7, ?8, ?9) RETURNING id",
            )
            .bind(&[
                JsValue::from_str(&now_iso),
                JsValue::from_str(&today),
                JsValue::from_f64(athlete_id as f64),
                JsValue::from_str(exercise),
                JsValue::from_f64(reps),
                JsValue::from_str(&modifiers_str),
                JsValue::from_f64(added_load_pct),
                JsValue::from_f64(eff_reps_per_set),
                JsValue::from_str(&user.sub),
            ])?,
        );
    }
    let results = db.batch(stmts).await?;
    #[derive(Deserialize)]
    struct IdRow {
        id: i64,
    }
    let mut inserted_ids = Vec::new();
    for r in results {
        if let Ok(rows) = r.results::<IdRow>() {
            for row in rows {
                inserted_ids.push(row.id.to_string());
            }
        }
    }
    let undo_ids = if inserted_ids.is_empty() {
        None
    } else {
        Some(inserted_ids.join(","))
    };

    let athlete_name = athletes_rows
        .iter()
        .find(|a| a.id == athlete_id)
        .map(|a| a.display_name.as_str())
        .unwrap_or("Athlete");
    let pts_note = match (per_set_pts, total_pts) {
        (Some(_), Some(t)) => format!(" (+{} pts)", fmt_num(t)),
        _ => " (set your core max in Profiles for points)".to_string(),
    };
    let flash = format!(
        "Logged {} × {} {} for {}{}",
        sets,
        fmt_num(reps),
        exercise,
        athlete_name,
        pts_note
    );

    let data = build_dashboard_data(db, &today, user.athlete.as_ref().map(|a| a.id)).await?;
    let tpl = DashboardBodyPartial {
        my_today_fmt: fmt_num(data.my_today_points),
        daily_goal_fmt: fmt_num(DAILY_GOAL_POINTS),
        data,
        flash_msg: Some(flash),
        flash_kind: "ok".to_string(),
        undo_ids,
    };
    render_html(&tpl, 200)
}

pub async fn post_undo_sets(mut req: Request, db: &D1Database, user: &AuthUser) -> Result<Response> {
    let body = req.text().await?;
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();
    let ids: Vec<i64> = form
        .get("ids")
        .map(|s| {
            s.split(',')
                .filter_map(|p| p.trim().parse::<i64>().ok())
                .collect()
        })
        .unwrap_or_default();

    let today = today_berlin();
    let now_iso = now_utc_iso();
    let my_aid = user.athlete.as_ref().map(|a| a.id);

    let mut undone = 0usize;
    if !ids.is_empty() {
        let mut stmts = Vec::new();
        for id in ids {
            if user.is_organizer {
                stmts.push(
                    db.prepare("UPDATE activity_logs SET deleted_at = ?1 WHERE id = ?2 AND deleted_at IS NULL")
                        .bind(&[JsValue::from_str(&now_iso), JsValue::from_f64(id as f64)])?,
                );
                undone += 1;
            } else if let Some(aid) = my_aid {
                stmts.push(
                    db.prepare(
                        "UPDATE activity_logs SET deleted_at = ?1 WHERE id = ?2 AND athlete_id = ?3 AND tournament_date = ?4 AND deleted_at IS NULL",
                    )
                    .bind(&[
                        JsValue::from_str(&now_iso),
                        JsValue::from_f64(id as f64),
                        JsValue::from_f64(aid as f64),
                        JsValue::from_str(&today),
                    ])?,
                );
                undone += 1;
            }
        }
        if !stmts.is_empty() {
            db.batch(stmts).await?;
        }
    }

    let data = build_dashboard_data(db, &today, my_aid).await?;
    let tpl = DashboardBodyPartial {
        my_today_fmt: fmt_num(data.my_today_points),
        daily_goal_fmt: fmt_num(DAILY_GOAL_POINTS),
        data,
        flash_msg: Some(format!("Undid {undone} logged set(s).")),
        flash_kind: "accent".to_string(),
        undo_ids: None,
    };
    render_html(&tpl, 200)
}

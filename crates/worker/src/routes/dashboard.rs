use crate::auth::AuthUser;
use crate::db::{
    build_dashboard_data, compute_preview, fmt_num, get_athlete_maxes, is_valid_ymd,
    list_athletes, now_utc_iso, today_berlin, AthleteRow, DashboardData,
};
use crate::routes::{render_error, render_html, NavContext};
use askama::Template;
use fitness_scoring::{
    CORE_EXERCISE_NAMES, DAILY_GOAL_POINTS, MODIFIERS, VARIATION_EXERCISES,
};
use std::collections::HashMap;
use url::Url;
use wasm_bindgen::JsValue;
use worker::{D1Database, D1PreparedStatement, Request, Response, Result};

#[derive(Template)]
#[template(path = "dashboard.html")]
struct DashboardTemplate {
    nav: NavContext,
    data: DashboardData,
    core_exercises: Vec<&'static str>,
    variation_exercises: Vec<&'static str>,
    modifiers: Vec<(&'static str, &'static str)>,
    default_athlete_id: i64,
    can_select_any_athlete: bool,
    daily_goal_fmt: String,
    my_today_fmt: String,
    flash_msg: Option<String>,
    flash_kind: String,
}

#[derive(Template)]
#[template(path = "partials/dashboard_body.html")]
struct DashboardBodyPartial {
    data: DashboardData,
    daily_goal_fmt: String,
    my_today_fmt: String,
    flash_msg: Option<String>,
    flash_kind: String,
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
}

fn parse_form_pairs(body: &str) -> (HashMap<String, String>, Vec<String>) {
    let mut single = HashMap::new();
    let mut modifiers = Vec::new();
    for (k, v) in url::form_urlencoded::parse(body.as_bytes()).into_owned() {
        if k == "modifiers" {
            if !v.trim().is_empty() {
                modifiers.push(v);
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

    let tpl = DashboardTemplate {
        nav: NavContext::from_user(user, "dashboard"),
        my_today_fmt: fmt_num(data.my_today_points),
        daily_goal_fmt: fmt_num(DAILY_GOAL_POINTS),
        data,
        core_exercises: CORE_EXERCISE_NAMES.to_vec(),
        variation_exercises: VARIATION_EXERCISES.iter().map(|v| v.name).collect(),
        modifiers: MODIFIERS.iter().map(|m| (m.name, m.label)).collect(),
        default_athlete_id,
        can_select_any_athlete: user.is_organizer,
        flash_msg: None,
        flash_kind: "ok".to_string(),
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
    let added_load_pct: f64 = form
        .get("added_load_pct")
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0)
        .max(0.0)
        / 100.0;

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

    let tpl = SetPreviewPartial {
        eff_reps_fmt: fmt_num(eff_reps * (sets as f64)),
        per_set_fmt: per_set.map(fmt_num).unwrap_or_else(|| "—".to_string()),
        total_pts_fmt: total.map(fmt_num).unwrap_or_else(|| "—".to_string()),
        sets,
        high_rep_bonus,
        has_max: per_set.is_some(),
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
                 VALUES (?1, ?2, ?3, 'exercise', ?4, ?5, ?6, ?7, ?8, ?9)",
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
    db.batch(stmts).await?;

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
    };
    render_html(&tpl, 200)
}

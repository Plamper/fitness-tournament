use crate::auth::AuthUser;
use crate::db::{
    build_dashboard_data, compute_day_points_by_athlete, compute_preview, fmt_num, fmt_rounded,
    get_athlete_maxes, get_logs_for_date, is_valid_ymd, list_athletes, load_quick_repeat_pills,
    load_scoring_config, now_utc_iso, opt_f64_js, today_berlin, ActivityLogRow, AthleteRow,
    DashboardData, NavDailyStatus, QuickRepeatPill,
};
use crate::routes::{
    render_daily_status_oob, render_error, render_html, render_html_with_oob, NavContext,
};
use askama::Template;
use fitness_scoring::{
    high_rep_bonus_threshold, parse_modifiers, reps_needed_for_points, resolve_exercise_spec,
    AthleteMaxes, ScoringConfig,
};
use serde::{Deserialize, Serialize};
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
    pub is_hang: bool,
    pub sets: i64,
    pub reps: String,
    pub added_load_pct: i64,
    pub selected_modifiers: Vec<String>,
    pub core_exercises: Vec<String>,
    pub variation_exercises: Vec<String>,
    pub modifiers: Vec<(String, String)>,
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
pub struct SetPreviewView {
    pub eff_reps_fmt: String,
    pub per_set_fmt: String,
    pub total_pts_fmt: String,
    pub sets: i64,
    pub high_rep_bonus: bool,
    pub has_max: bool,
    pub cur_today_fmt: String,
    pub proj_today_fmt: String,
    pub daily_goal_fmt: String,
    pub proj_goal_met: bool,
    pub already_goal_met: bool,
    pub reps_to_goal: Option<u32>,
    pub bonus_threshold: Option<u32>,
    pub beats_max_prev: Option<String>,
    pub cta_label: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RepeatPayload {
    pub athlete_id: i64,
    pub exercise: String,
    pub sets: i64,
    pub reps: String,
    pub added_load_pct: i64,
    pub modifiers: String,
}

impl RepeatPayload {
    pub fn hx_vals_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_string())
    }
}

#[derive(Debug, Clone)]
pub struct PrBannerView {
    pub athlete_id: i64,
    pub athlete_name: String,
    pub exercise: String,
    pub prev_max_fmt: String,
    pub new_max_fmt: String,
    pub delta_fmt: String,
    pub motivation: &'static str,
    pub beat_max_quest_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UndoPayload {
    pub ids: String,
    pub revert_athlete_id: Option<i64>,
    pub revert_exercise: Option<String>,
    pub revert_prev_max: Option<String>,
    pub revert_max_log_id: Option<i64>,
}

impl UndoPayload {
    pub fn hx_vals_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| format!("{{\"ids\":\"{}\"}}", self.ids))
    }
}

#[derive(Template)]
#[template(path = "dashboard.html")]
struct DashboardTemplate {
    nav: NavContext,
    data: DashboardData,
    form: LogFormView,
    preview: SetPreviewView,
    daily_goal_fmt: String,
    flash_msg: Option<String>,
    flash_kind: String,
    pr_banner: Option<PrBannerView>,
    goal_celebration: Option<String>,
    undo: Option<UndoPayload>,
    repeat: Option<RepeatPayload>,
}

#[derive(Template)]
#[template(path = "partials/log_form.html")]
struct LogFormPartial {
    form: LogFormView,
    preview: SetPreviewView,
}

#[derive(Template)]
#[template(path = "partials/dashboard_body.html")]
struct DashboardBodyPartial {
    data: DashboardData,
    daily_goal_fmt: String,
    flash_msg: Option<String>,
    flash_kind: String,
    pr_banner: Option<PrBannerView>,
    goal_celebration: Option<String>,
    undo: Option<UndoPayload>,
    repeat: Option<RepeatPayload>,
}

#[derive(Template)]
#[template(path = "partials/set_preview.html")]
struct SetPreviewPartial {
    preview: SetPreviewView,
}

#[derive(Template)]
#[template(path = "partials/quick_pills.html")]
struct QuickPillsPartial {
    quick_repeats: Vec<QuickRepeatPill>,
    oob: bool,
}

#[derive(Template)]
#[template(path = "partials/log_cta_oob.html")]
struct LogCtaOobPartial {
    cta_label: String,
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

#[allow(clippy::too_many_arguments)]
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
    scoring: &ScoringConfig,
) -> LogFormView {
    let is_hang = selected_exercise == "Hang (sec)";
    LogFormView {
        active_athletes,
        default_athlete_id,
        can_select_any_athlete,
        selected_exercise,
        is_hang,
        sets,
        reps,
        added_load_pct,
        selected_modifiers,
        core_exercises: scoring
            .active_core_exercises()
            .into_iter()
            .map(|e| e.name.clone())
            .collect(),
        variation_exercises: scoring
            .active_variation_exercises()
            .into_iter()
            .map(|e| e.name.clone())
            .collect(),
        modifiers: scoring
            .active_modifiers()
            .into_iter()
            .map(|m| (m.name.clone(), m.display_label()))
            .collect(),
        quick_repeats,
    }
}

const PR_MOTIVATIONS: [&str; 5] = [
    "New ceiling unlocked — your profile max and progression chart updated automatically.",
    "Stronger than yesterday! Your core max just leveled up.",
    "New personal best locked in — keep riding the momentum!",
    "Limit broken! Your max has been bumped automatically.",
    "Beast mode! That PR is now recorded in your max history.",
];

#[allow(clippy::too_many_arguments)]
async fn build_set_preview(
    db: &D1Database,
    athlete_id: i64,
    exercise: &str,
    sets: i64,
    reps: f64,
    load_pct_int: i64,
    modifiers: &[String],
    athlete_maxes: &[AthleteMaxes],
    logs_today_opt: Option<&[ActivityLogRow]>,
    scoring: &ScoringConfig,
) -> Result<SetPreviewView> {
    let added_load_pct = (load_pct_int.max(0) as f64) / 100.0;
    let (eff_reps, per_set, total, high_rep_bonus) = compute_preview(
        athlete_id,
        exercise,
        reps,
        sets,
        modifiers,
        added_load_pct,
        athlete_maxes,
        scoring,
    );

    let owned_logs;
    let logs_today = match logs_today_opt {
        Some(l) => l,
        None => {
            let today = today_berlin();
            owned_logs = get_logs_for_date(db, &today).await?;
            &owned_logs
        }
    };
    let day_points = compute_day_points_by_athlete(logs_today, athlete_maxes, scoring);
    let cur_today = day_points.get(&athlete_id).copied().unwrap_or(0.0);
    let proj_today = cur_today + total.unwrap_or(0.0);
    let daily_goal = scoring.settings.daily_goal_points;
    let already_goal_met = cur_today >= daily_goal;
    let proj_goal_met = proj_today >= daily_goal;

    let reps_to_goal = if !already_goal_met {
        reps_needed_for_points(
            scoring,
            athlete_id,
            exercise,
            modifiers,
            added_load_pct,
            daily_goal - cur_today,
            athlete_maxes,
        )
    } else {
        None
    };

    let (base_ex, _) = resolve_exercise_spec(scoring, exercise);
    let athlete_base_max = athlete_maxes
        .iter()
        .find(|a| a.athlete_id == athlete_id)
        .and_then(|a| a.maxes.get(base_ex).copied().flatten());
    let bonus_threshold = high_rep_bonus_threshold(
        scoring,
        exercise,
        modifiers,
        added_load_pct,
        athlete_base_max,
    );

    let beats_max_prev = if scoring.is_core_exercise(exercise) && reps > 0.0 {
        athlete_base_max
            .filter(|pm| reps > *pm + 1e-6)
            .map(fmt_rounded)
    } else {
        None
    };

    let reps_unit = if exercise == "Hang (sec)" { "s" } else { "" };
    let qty_prefix = if sets > 1 {
        format!("{sets} × {}{reps_unit}", fmt_rounded(reps))
    } else {
        format!("{}{reps_unit}", fmt_rounded(reps))
    };
    let cta_label = match total {
        Some(t) if reps > 0.0 => format!("Log {qty_prefix} {exercise} (+{} pts)", fmt_rounded(t)),
        _ if reps > 0.0 => format!("Log {qty_prefix} {exercise}"),
        _ => format!("Log {exercise}"),
    };

    Ok(SetPreviewView {
        eff_reps_fmt: fmt_rounded(eff_reps * (sets as f64)),
        per_set_fmt: per_set.map(fmt_rounded).unwrap_or_else(|| "—".to_string()),
        total_pts_fmt: total.map(fmt_rounded).unwrap_or_else(|| "—".to_string()),
        sets,
        high_rep_bonus,
        has_max: per_set.is_some(),
        cur_today_fmt: fmt_rounded(cur_today),
        proj_today_fmt: fmt_rounded(proj_today),
        daily_goal_fmt: fmt_rounded(daily_goal),
        proj_goal_met,
        already_goal_met,
        reps_to_goal,
        bonus_threshold,
        beats_max_prev,
        cta_label,
    })
}

fn render_preview_oob_bundle(
    preview: &SetPreviewView,
    include_preview_box: bool,
) -> Result<String> {
    let mut out = String::new();
    if include_preview_box {
        let box_html = SetPreviewPartial {
            preview: preview.clone(),
        }
        .render()
        .map_err(|e| worker::Error::RustError(format!("Template render error: {e}")))?;
        out.push_str("<div id=\"set-preview\" hx-swap-oob=\"innerHTML\">");
        out.push_str(&box_html);
        out.push_str("</div>\n");
    }
    let cta_html = LogCtaOobPartial {
        cta_label: preview.cta_label.clone(),
    }
    .render()
    .map_err(|e| worker::Error::RustError(format!("Template render error: {e}")))?;
    out.push_str(&cta_html);
    Ok(out)
}

pub async fn get_dashboard(req: Request, db: &D1Database, user: &AuthUser) -> Result<Response> {
    let url: Url = req.url()?;
    let requested_date = url
        .query_pairs()
        .find(|(k, _)| k == "date")
        .map(|(_, v)| v.into_owned())
        .filter(|d| is_valid_ymd(d))
        .unwrap_or_else(today_berlin);

    let scoring = load_scoring_config(db).await?;
    let my_athlete_id = user.athlete.as_ref().map(|a| a.id);
    let data = build_dashboard_data(db, &requested_date, my_athlete_id, &scoring).await?;
    let default_athlete_id = my_athlete_id
        .or_else(|| data.active_athletes.first().map(|a| a.id))
        .unwrap_or(1);

    let athlete_maxes = get_athlete_maxes(db, &data.active_athletes, &scoring).await?;
    let quick_repeats = load_quick_repeat_pills(db, default_athlete_id).await?;
    let default_exercise = scoring.default_exercise_name().to_string();
    let default_mods = vec!["Standard".to_string()];
    let preview = build_set_preview(
        db,
        default_athlete_id,
        &default_exercise,
        1,
        10.0,
        0,
        &default_mods,
        &athlete_maxes,
        None,
        &scoring,
    )
    .await?;

    let form = build_log_form_view(
        data.active_athletes.clone(),
        default_athlete_id,
        user.is_organizer,
        default_exercise,
        1,
        "10".to_string(),
        0,
        default_mods,
        quick_repeats,
        &scoring,
    );

    let nav_status = if let Some(me) = user.athlete.as_ref() {
        let today = today_berlin();
        let today_pts = if data.is_today {
            data.my_today_points
        } else {
            let today_logs = get_logs_for_date(db, &today).await?;
            compute_day_points_by_athlete(&today_logs, &athlete_maxes, &scoring)
                .get(&me.id)
                .copied()
                .unwrap_or(0.0)
        };
        let cur_streak = data
            .active_athletes
            .iter()
            .find(|a| a.id == me.id)
            .map(|a| a.current_streak)
            .unwrap_or(me.current_streak);
        Some(NavDailyStatus::from_values(today_pts, cur_streak, &scoring))
    } else {
        None
    };

    let tpl = DashboardTemplate {
        nav: NavContext::from_user_with_status(user, "dashboard", nav_status),
        daily_goal_fmt: fmt_rounded(scoring.settings.daily_goal_points),
        data,
        form,
        preview,
        flash_msg: None,
        flash_kind: "ok".to_string(),
        pr_banner: None,
        goal_celebration: None,
        undo: None,
        repeat: None,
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

    let scoring = load_scoring_config(db).await?;
    let active_athletes = list_athletes(db, true).await?;
    let requested_id = params.get("athlete_id").and_then(|s| s.parse::<i64>().ok());
    let athlete_id = resolve_target_athlete(user, requested_id, &active_athletes)
        .or_else(|| active_athletes.first().map(|a| a.id))
        .unwrap_or(1);

    let selected_exercise = params
        .get("exercise")
        .cloned()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| scoring.default_exercise_name().to_string());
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

    let athlete_maxes = get_athlete_maxes(db, &active_athletes, &scoring).await?;
    let quick_repeats = load_quick_repeat_pills(db, athlete_id).await?;
    let reps_val = reps.parse::<f64>().unwrap_or(0.0).max(0.0);
    let preview = build_set_preview(
        db,
        athlete_id,
        &selected_exercise,
        sets,
        reps_val,
        added_load_pct,
        &selected_modifiers,
        &athlete_maxes,
        None,
        &scoring,
    )
    .await?;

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
            &scoring,
        ),
        preview,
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

    let scoring = load_scoring_config(db).await?;
    let exercise = form
        .get("exercise")
        .map(String::as_str)
        .unwrap_or_else(|| scoring.default_exercise_name());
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

    let athlete_maxes = get_athlete_maxes(db, &athletes_rows, &scoring).await?;
    let preview = build_set_preview(
        db,
        athlete_id,
        exercise,
        sets,
        reps,
        load_pct_int,
        &modifiers,
        &athlete_maxes,
        None,
        &scoring,
    )
    .await?;

    let oob_html = render_preview_oob_bundle(&preview, false)?;
    let tpl = SetPreviewPartial { preview };
    render_html_with_oob(&tpl, &oob_html, 200)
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

    let scoring = load_scoring_config(db).await?;
    let exercise = form
        .get("exercise")
        .map(String::as_str)
        .unwrap_or_else(|| scoring.default_exercise_name())
        .trim();
    let sets: i64 = form
        .get("sets")
        .and_then(|s| s.parse().ok())
        .unwrap_or(1)
        .clamp(1, 20);
    let reps: f64 = form.get("reps").and_then(|s| s.parse().ok()).unwrap_or(0.0);

    if reps <= 0.0 || !reps.is_finite() {
        let today = today_berlin();
        let data =
            build_dashboard_data(db, &today, user.athlete.as_ref().map(|a| a.id), &scoring).await?;
        let tpl = DashboardBodyPartial {
            daily_goal_fmt: fmt_rounded(scoring.settings.daily_goal_points),
            data,
            flash_msg: Some("Reps must be greater than 0.".to_string()),
            flash_kind: "error".to_string(),
            pr_banner: None,
            goal_celebration: None,
            undo: None,
            repeat: None,
        };
        return render_html(&tpl, 200);
    }

    let added_load_pct: f64 = form
        .get("added_load_pct")
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0)
        .max(0.0)
        / 100.0;

    let now_iso = now_utc_iso();
    let today = today_berlin();
    let mut athlete_maxes = get_athlete_maxes(db, &athletes_rows, &scoring).await?;

    // Snapshot athlete's pre-set daily points so we can detect crossing the daily goal
    let pre_logs = get_logs_for_date(db, &today).await?;
    let pre_day_pts = compute_day_points_by_athlete(&pre_logs, &athlete_maxes, &scoring);
    let cur_today_pts = pre_day_pts.get(&athlete_id).copied().unwrap_or(0.0);

    let athlete_name = athletes_rows
        .iter()
        .find(|a| a.id == athlete_id)
        .map(|a| a.display_name.as_str())
        .unwrap_or("Athlete");

    // Auto-increase core max when logging higher reps than current personal max
    let mut revert_athlete_id: Option<i64> = None;
    let mut revert_exercise: Option<String> = None;
    let mut revert_prev_max: Option<String> = None;
    let mut revert_max_log_id: Option<i64> = None;
    let mut pr_banner: Option<PrBannerView> = None;
    let mut initial_max_note: Option<String> = None;

    if scoring.is_core_exercise(exercise) {
        let prev_max = athlete_maxes
            .iter()
            .find(|a| a.athlete_id == athlete_id)
            .and_then(|a| a.maxes.get(exercise).copied().flatten());
        let should_bump = prev_max.map(|pm| reps > pm + 1e-6).unwrap_or(true);
        if should_bump {
            #[derive(Deserialize)]
            struct MaxLogIdRow {
                id: i64,
            }
            db.prepare(
                "INSERT INTO athlete_maxes (athlete_id, exercise, max_reps, updated_at) \
                 VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT(athlete_id, exercise) DO UPDATE SET max_reps = ?3, updated_at = ?4",
            )
            .bind(&[
                JsValue::from_f64(athlete_id as f64),
                JsValue::from_str(exercise),
                JsValue::from_f64(reps),
                JsValue::from_str(&now_iso),
            ])?
            .run()
            .await?;

            let max_log_rows = db
                .prepare(
                    "INSERT INTO max_logs (athlete_id, exercise, max_reps, logged_at) \
                     VALUES (?1, ?2, ?3, ?4) RETURNING id",
                )
                .bind(&[
                    JsValue::from_f64(athlete_id as f64),
                    JsValue::from_str(exercise),
                    JsValue::from_f64(reps),
                    JsValue::from_str(&now_iso),
                ])?
                .all()
                .await?
                .results::<MaxLogIdRow>()?;

            revert_athlete_id = Some(athlete_id);
            revert_exercise = Some(exercise.to_string());
            revert_prev_max = Some(match prev_max {
                Some(pm) => pm.to_string(),
                None => String::new(),
            });
            revert_max_log_id = max_log_rows.first().map(|r| r.id);

            athlete_maxes = get_athlete_maxes(db, &athletes_rows, &scoring).await?;

            if let Some(pm) = prev_max {
                #[derive(Deserialize)]
                struct QuestIdName {
                    id: i64,
                    name: String,
                }
                #[derive(Deserialize)]
                struct CountRow {
                    cnt: i64,
                }
                let qrows = db
                    .prepare(
                        "SELECT id, name FROM quests WHERE is_active = 1 AND LOWER(name) LIKE '%beat%max%' LIMIT 1",
                    )
                    .all()
                    .await?
                    .results::<QuestIdName>()?;
                let mut beat_max_quest_id = None;
                if let Some(q) = qrows.into_iter().next() {
                    let claimed = db
                        .prepare(
                            "SELECT COUNT(*) AS cnt FROM activity_logs \
                             WHERE tournament_date = ?1 AND athlete_id = ?2 AND entry_type = 'quest' AND item_name = ?3 AND deleted_at IS NULL",
                        )
                        .bind(&[
                            JsValue::from_str(&today),
                            JsValue::from_f64(athlete_id as f64),
                            JsValue::from_str(&q.name),
                        ])?
                        .all()
                        .await?
                        .results::<CountRow>()?;
                    if claimed.first().map(|r| r.cnt).unwrap_or(0) == 0 {
                        beat_max_quest_id = Some(q.id);
                    }
                }

                let m_idx = (reps.round() as usize + athlete_id as usize) % PR_MOTIVATIONS.len();
                pr_banner = Some(PrBannerView {
                    athlete_id,
                    athlete_name: athlete_name.to_string(),
                    exercise: exercise.to_string(),
                    prev_max_fmt: fmt_rounded(pm),
                    new_max_fmt: fmt_rounded(reps),
                    delta_fmt: fmt_rounded(reps - pm),
                    motivation: PR_MOTIVATIONS[m_idx],
                    beat_max_quest_id,
                });
            } else {
                initial_max_note = Some(format!(
                    " · Initial {} max auto-set to {}",
                    exercise,
                    fmt_rounded(reps)
                ));
            }
        }
    }

    let (eff_reps_per_set, per_set_pts, total_pts, _) = compute_preview(
        athlete_id,
        exercise,
        reps,
        sets,
        &modifiers,
        added_load_pct,
        &athlete_maxes,
        &scoring,
    );

    let modifiers_str = modifiers.join(", ");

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
    let undo = if inserted_ids.is_empty() {
        None
    } else {
        Some(UndoPayload {
            ids: inserted_ids.join(","),
            revert_athlete_id,
            revert_exercise,
            revert_prev_max,
            revert_max_log_id,
        })
    };

    let pts_note = match (per_set_pts, total_pts) {
        (Some(_), Some(t)) => format!(" (+{} pts)", fmt_rounded(t)),
        _ => " (set your core max in Profiles for points)".to_string(),
    };
    let flash = format!(
        "Logged {} × {} {} for {}{}{}",
        sets,
        fmt_rounded(reps),
        exercise,
        athlete_name,
        pts_note,
        initial_max_note.unwrap_or_default()
    );

    let data =
        build_dashboard_data(db, &today, user.athlete.as_ref().map(|a| a.id), &scoring).await?;
    let post_logs = get_logs_for_date(db, &today).await?;
    let post_day_pts = compute_day_points_by_athlete(&post_logs, &athlete_maxes, &scoring);
    let new_today_pts = post_day_pts.get(&athlete_id).copied().unwrap_or(0.0);
    let daily_goal = scoring.settings.daily_goal_points;
    let daily_goal_fmt = fmt_rounded(daily_goal);
    let goal_celebration = if cur_today_pts < daily_goal && new_today_pts >= daily_goal {
        Some(format!(
            "{} crushed the {}-point daily goal ({} pts today) — streak protected!",
            athlete_name,
            daily_goal_fmt,
            fmt_rounded(new_today_pts)
        ))
    } else {
        None
    };

    let load_pct_int = (added_load_pct * 100.0).round() as i64;
    let repeat = Some(RepeatPayload {
        athlete_id,
        exercise: exercise.to_string(),
        sets,
        reps: fmt_num(reps),
        added_load_pct: load_pct_int,
        modifiers: modifiers.join(","),
    });

    let my_nav_status = user.athlete.as_ref().map(|me| {
        let my_pts = post_day_pts.get(&me.id).copied().unwrap_or(0.0);
        let cur_streak = data
            .active_athletes
            .iter()
            .find(|a| a.id == me.id)
            .map(|a| a.current_streak)
            .unwrap_or(me.current_streak);
        NavDailyStatus::from_values(my_pts, cur_streak, &scoring)
    });

    let updated_preview = build_set_preview(
        db,
        athlete_id,
        exercise,
        sets,
        reps,
        load_pct_int,
        &modifiers,
        &athlete_maxes,
        Some(&post_logs),
        &scoring,
    )
    .await?;
    let updated_quick = load_quick_repeat_pills(db, athlete_id).await?;

    let mut oob = render_daily_status_oob(my_nav_status)?;
    oob.push('\n');
    oob.push_str(
        &QuickPillsPartial {
            quick_repeats: updated_quick,
            oob: true,
        }
        .render()
        .map_err(|e| worker::Error::RustError(format!("Template render error: {e}")))?,
    );
    oob.push('\n');
    oob.push_str(&render_preview_oob_bundle(&updated_preview, true)?);

    let tpl = DashboardBodyPartial {
        daily_goal_fmt,
        data,
        flash_msg: Some(flash),
        flash_kind: "ok".to_string(),
        pr_banner,
        goal_celebration,
        undo,
        repeat,
    };
    render_html_with_oob(&tpl, &oob, 200)
}

pub async fn post_undo_sets(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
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

    let scoring = load_scoring_config(db).await?;
    let mut max_reverted = false;
    let revert_athlete_id = form
        .get("revert_athlete_id")
        .and_then(|s| s.trim().parse::<i64>().ok());
    let revert_exercise = form
        .get("revert_exercise")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && scoring.is_core_exercise(s));
    if let (Some(aid), Some(ex)) = (revert_athlete_id, revert_exercise) {
        let authorized = user.is_organizer || my_aid == Some(aid);
        if authorized {
            let prev_max = form
                .get("revert_prev_max")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .and_then(|s| s.parse::<f64>().ok());
            db.prepare(
                "UPDATE athlete_maxes SET max_reps = ?1, updated_at = ?2 WHERE athlete_id = ?3 AND exercise = ?4",
            )
            .bind(&[
                opt_f64_js(prev_max),
                JsValue::from_str(&now_iso),
                JsValue::from_f64(aid as f64),
                JsValue::from_str(ex),
            ])?
            .run()
            .await?;

            if let Some(ml_id) = form
                .get("revert_max_log_id")
                .and_then(|s| s.trim().parse::<i64>().ok())
            {
                db.prepare("DELETE FROM max_logs WHERE id = ?1 AND athlete_id = ?2")
                    .bind(&[
                        JsValue::from_f64(ml_id as f64),
                        JsValue::from_f64(aid as f64),
                    ])?
                    .run()
                    .await?;
            }
            max_reverted = true;
        }
    }

    let flash_msg = if max_reverted {
        format!("Undid {undone} logged set(s) and restored previous max.")
    } else {
        format!("Undid {undone} logged set(s).")
    };

    let data = build_dashboard_data(db, &today, my_aid, &scoring).await?;
    let athlete_maxes = get_athlete_maxes(db, &data.active_athletes, &scoring).await?;
    let post_logs = get_logs_for_date(db, &today).await?;
    let post_day_pts = compute_day_points_by_athlete(&post_logs, &athlete_maxes, &scoring);
    let my_nav_status = user.athlete.as_ref().map(|me| {
        let my_pts = post_day_pts.get(&me.id).copied().unwrap_or(0.0);
        let cur_streak = data
            .active_athletes
            .iter()
            .find(|a| a.id == me.id)
            .map(|a| a.current_streak)
            .unwrap_or(me.current_streak);
        NavDailyStatus::from_values(my_pts, cur_streak, &scoring)
    });

    let form_athlete_id = form
        .get("athlete_id")
        .and_then(|s| s.parse::<i64>().ok())
        .and_then(|req_id| resolve_target_athlete(user, Some(req_id), &data.active_athletes))
        .or(my_aid)
        .or_else(|| data.active_athletes.first().map(|a| a.id))
        .unwrap_or(1);
    let form_ex = form
        .get("exercise")
        .map(String::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| scoring.default_exercise_name());
    let form_sets = form
        .get("sets")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(1)
        .clamp(1, 20);
    let form_reps = form
        .get("reps")
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(10.0)
        .max(0.0);
    let form_load = form
        .get("added_load_pct")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0)
        .max(0);
    let (_, form_mods) = parse_form_pairs(&body);

    let updated_preview = build_set_preview(
        db,
        form_athlete_id,
        form_ex,
        form_sets,
        form_reps,
        form_load,
        &form_mods,
        &athlete_maxes,
        Some(&post_logs),
        &scoring,
    )
    .await?;
    let updated_quick = load_quick_repeat_pills(db, form_athlete_id).await?;

    let mut oob = render_daily_status_oob(my_nav_status)?;
    oob.push('\n');
    oob.push_str(
        &QuickPillsPartial {
            quick_repeats: updated_quick,
            oob: true,
        }
        .render()
        .map_err(|e| worker::Error::RustError(format!("Template render error: {e}")))?,
    );
    oob.push('\n');
    oob.push_str(&render_preview_oob_bundle(&updated_preview, true)?);

    let tpl = DashboardBodyPartial {
        daily_goal_fmt: fmt_rounded(scoring.settings.daily_goal_points),
        data,
        flash_msg: Some(flash_msg),
        flash_kind: "accent".to_string(),
        pr_banner: None,
        goal_celebration: None,
        undo: None,
        repeat: None,
    };
    render_html_with_oob(&tpl, &oob, 200)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn athlete(id: i64, name: &str) -> AthleteRow {
        AthleteRow {
            id,
            display_name: name.to_string(),
            kanidm_sub: None,
            kanidm_username: None,
            is_active: 1,
            wins: 0,
            daily_goals_met: 0,
            current_streak: 0,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        }
    }

    fn auth_user(is_organizer: bool, linked: Option<AthleteRow>) -> AuthUser {
        AuthUser {
            sub: "sub-1".to_string(),
            username: "tester".to_string(),
            display_name: "Tester".to_string(),
            groups: vec![],
            is_player: true,
            is_organizer,
            athlete: linked,
            is_dev_mode: false,
        }
    }

    #[test]
    fn test_parse_form_pairs_modifiers_and_dedup() {
        let (fields, mods) = parse_form_pairs(
            "exercise=Pull-ups&reps=12&modifiers=Standard&modifiers=Explosive,Rings&modifiers=Explosive",
        );
        assert_eq!(fields.get("exercise").map(String::as_str), Some("Pull-ups"));
        assert_eq!(fields.get("reps").map(String::as_str), Some("12"));
        assert_eq!(mods, vec!["Explosive", "Rings"]);

        let (_, default_mods) = parse_form_pairs("exercise=Squats&modifiers=Standard");
        assert_eq!(default_mods, vec!["Standard"]);
    }

    #[test]
    fn test_resolve_target_athlete_authorization() {
        let athletes = vec![athlete(1, "Seb"), athlete(2, "Oliver")];

        // Regular player always resolves to own athlete, ignoring requested_id
        let player = auth_user(false, Some(athletes[0].clone()));
        assert_eq!(resolve_target_athlete(&player, Some(2), &athletes), Some(1));

        // Unlinked regular player cannot log for anyone
        let unlinked_player = auth_user(false, None);
        assert_eq!(
            resolve_target_athlete(&unlinked_player, Some(1), &athletes),
            None
        );

        // Organizer can pick any valid athlete, or falls back to own / first athlete
        let org = auth_user(true, Some(athletes[0].clone()));
        assert_eq!(resolve_target_athlete(&org, Some(2), &athletes), Some(2));
        assert_eq!(resolve_target_athlete(&org, Some(999), &athletes), Some(1));

        let unlinked_org = auth_user(true, None);
        assert_eq!(
            resolve_target_athlete(&unlinked_org, None, &athletes),
            Some(1)
        );
    }

    #[test]
    fn test_log_form_and_payload_json_helpers() {
        let scoring = ScoringConfig::default();
        let form = build_log_form_view(
            vec![],
            1,
            false,
            "Hang (sec)".to_string(),
            1,
            "60".to_string(),
            0,
            vec!["Rings".to_string()],
            vec![],
            &scoring,
        );
        assert!(form.is_hang);
        assert!(form.has_mod("rings"));
        assert!(!form.has_mod("Explosive"));

        let repeat = RepeatPayload {
            athlete_id: 1,
            exercise: "Dips".to_string(),
            sets: 3,
            reps: "15".to_string(),
            added_load_pct: 10,
            modifiers: "Rings".to_string(),
        };
        let repeat_json: serde_json::Value = serde_json::from_str(&repeat.hx_vals_json()).unwrap();
        assert_eq!(repeat_json["exercise"], "Dips");
        assert_eq!(repeat_json["sets"], 3);

        let undo = UndoPayload {
            ids: "10,11".to_string(),
            revert_athlete_id: Some(1),
            revert_exercise: Some("Dips".to_string()),
            revert_prev_max: Some("20".to_string()),
            revert_max_log_id: Some(5),
        };
        let undo_json: serde_json::Value = serde_json::from_str(&undo.hx_vals_json()).unwrap();
        assert_eq!(undo_json["ids"], "10,11");
        assert_eq!(undo_json["revert_max_log_id"], 5);
    }
}

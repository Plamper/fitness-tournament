use crate::auth::AuthUser;
use crate::cron::reconcile_settled_day_streaks;
use crate::db::{
    compute_preview, fmt_num, fmt_pct_display, format_berlin_datetime, is_valid_ymd, list_athletes,
    load_nav_daily_status, load_scoring_config, now_utc_iso, shift_logged_at_to_berlin_date,
    today_berlin, AthleteRow,
};
use crate::history::load_maxes_for_date;
use crate::routes::admin::require_organizer;
use crate::routes::{
    render_daily_status_oob, render_error, render_html, render_html_with_oob, NavContext,
};
use askama::Template;
use fitness_scoring::parse_modifiers;
use serde::Deserialize;
use std::collections::HashMap;
use wasm_bindgen::JsValue;
use worker::{D1Database, Request, Response, Result};

const PAGE_SIZE: i64 = 50;

#[derive(Debug, Clone, Deserialize)]
struct LogQueryRow {
    id: i64,
    logged_at: String,
    tournament_date: String,
    athlete_id: i64,
    athlete_name: String,
    entry_type: String,
    item_name: String,
    reps: f64,
    modifiers: String,
    added_load_pct: f64,
    effective_reps: f64,
    #[serde(default)]
    is_retroactive: i64,
}

#[derive(Debug, Clone)]
pub struct LogRowView {
    pub id: i64,
    pub logged_at_short: String,
    pub athlete_name: String,
    pub entry_type: String,
    pub item_name: String,
    pub reps_fmt: String,
    pub modifiers: String,
    pub load_fmt: String,
    pub eff_reps_fmt: String,
    pub is_retroactive: bool,
    pub can_edit: bool,
    pub can_delete: bool,
}

#[derive(Debug, Clone)]
pub struct LogEditRowView {
    pub id: i64,
    pub tournament_date: String,
    pub athlete_id: i64,
    pub entry_type: String,
    pub item_name: String,
    pub reps_raw: String,
    pub load_pct_raw: String,
    pub selected_modifiers: Vec<String>,
}

impl LogEditRowView {
    pub fn has_mod(&self, name: &str) -> bool {
        self.selected_modifiers
            .iter()
            .any(|m| m.eq_ignore_ascii_case(name))
    }
}

#[derive(Debug, Clone)]
pub struct LogFilters {
    pub athlete_id: i64,
    pub entry_type: String,
    pub query: String,
    pub from: String,
    pub to: String,
    pub page: i64,
}

impl LogFilters {
    pub fn has_any(&self) -> bool {
        self.athlete_id > 0
            || !self.entry_type.is_empty()
            || !self.query.trim().is_empty()
            || !self.from.is_empty()
            || !self.to.is_empty()
    }
}

#[derive(Template)]
#[template(path = "logs.html")]
struct LogsTemplate {
    nav: NavContext,
    athletes: Vec<AthleteRow>,
    filters: LogFilters,
    rows: Vec<LogRowView>,
    has_prev: bool,
    has_next: bool,
    prev_page: i64,
    next_page: i64,
    range_start: i64,
    range_end: i64,
    flash_msg: Option<String>,
    flash_kind: String,
}

#[derive(Template)]
#[template(path = "partials/logs_table.html")]
struct LogsTablePartial {
    filters: LogFilters,
    rows: Vec<LogRowView>,
    has_prev: bool,
    has_next: bool,
    prev_page: i64,
    next_page: i64,
    range_start: i64,
    range_end: i64,
    flash_msg: Option<String>,
    flash_kind: String,
}

#[derive(Template)]
#[template(path = "partials/log_row.html")]
struct LogRowPartial {
    r: LogRowView,
    filters: LogFilters,
}

#[derive(Template)]
#[template(path = "partials/log_edit_row.html")]
struct LogEditRowPartial {
    row: LogEditRowView,
    athletes: Vec<AthleteRow>,
    exercise_options: Vec<String>,
    modifier_options: Vec<String>,
    filters: LogFilters,
    today: String,
}

fn map_log_row_view(r: LogQueryRow, user: &AuthUser, today: &str) -> LogRowView {
    let my_athlete_id = user.athlete.as_ref().map(|a| a.id);
    let can_delete =
        user.is_organizer || (my_athlete_id == Some(r.athlete_id) && r.tournament_date == today);
    let logged_at_short = format_berlin_datetime(&r.logged_at);
    let load_fmt = if r.added_load_pct > 0.0 {
        format!("+{}%", fmt_pct_display(r.added_load_pct * 100.0))
    } else {
        "—".to_string()
    };
    LogRowView {
        id: r.id,
        logged_at_short,
        athlete_name: r.athlete_name,
        entry_type: r.entry_type,
        item_name: r.item_name,
        reps_fmt: fmt_num(r.reps),
        modifiers: r.modifiers,
        load_fmt,
        eff_reps_fmt: fmt_num(r.effective_reps),
        is_retroactive: r.is_retroactive != 0,
        can_edit: user.is_organizer,
        can_delete,
    }
}

fn parse_edit_form(body: &str) -> (HashMap<String, String>, Vec<String>) {
    let mut fields = HashMap::new();
    let mut modifiers = Vec::new();
    for (k, v) in url::form_urlencoded::parse(body.as_bytes()).into_owned() {
        if k == "modifiers" {
            for part in parse_modifiers(&v) {
                if part != "Standard" && !modifiers.contains(&part) {
                    modifiers.push(part);
                }
            }
        } else {
            fields.insert(k, v);
        }
    }
    if modifiers.is_empty() {
        modifiers.push("Standard".to_string());
    }
    (fields, modifiers)
}

fn parse_filters(req: &Request) -> LogFilters {
    let params: HashMap<String, String> = req
        .url()
        .map(|u| u.query_pairs().into_owned().collect())
        .unwrap_or_default();

    LogFilters {
        athlete_id: params
            .get("athlete_id")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        entry_type: params.get("entry_type").cloned().unwrap_or_default(),
        query: params.get("q").cloned().unwrap_or_default(),
        from: params.get("from").cloned().unwrap_or_default(),
        to: params.get("to").cloned().unwrap_or_default(),
        page: params
            .get("page")
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(1)
            .max(1),
    }
}

async fn query_logs(
    db: &D1Database,
    user: &AuthUser,
    filters: &LogFilters,
) -> Result<(Vec<LogRowView>, bool)> {
    let mut clauses = vec!["l.deleted_at IS NULL".to_string()];
    let mut binds: Vec<JsValue> = Vec::new();
    let mut idx = 1;

    if filters.athlete_id > 0 {
        clauses.push(format!("l.athlete_id = ?{idx}"));
        binds.push(JsValue::from_f64(filters.athlete_id as f64));
        idx += 1;
    }
    if !filters.entry_type.is_empty() {
        clauses.push(format!("l.entry_type = ?{idx}"));
        binds.push(JsValue::from_str(&filters.entry_type));
        idx += 1;
    }
    if !filters.query.trim().is_empty() {
        clauses.push(format!("LOWER(l.item_name) LIKE LOWER(?{idx})"));
        binds.push(JsValue::from_str(&format!("%{}%", filters.query.trim())));
        idx += 1;
    }
    if !filters.from.is_empty() {
        clauses.push(format!("l.tournament_date >= ?{idx}"));
        binds.push(JsValue::from_str(&filters.from));
        idx += 1;
    }
    if !filters.to.is_empty() {
        clauses.push(format!("l.tournament_date <= ?{idx}"));
        binds.push(JsValue::from_str(&filters.to));
        idx += 1;
    }

    let where_sql = clauses.join(" AND ");

    let offset = (filters.page - 1) * PAGE_SIZE;
    let list_sql = format!(
        "SELECT l.id, l.logged_at, l.tournament_date, l.athlete_id, a.display_name AS athlete_name, \
                l.entry_type, l.item_name, l.reps, l.modifiers, l.added_load_pct, l.effective_reps, l.is_retroactive \
         FROM activity_logs l JOIN athletes a ON a.id = l.athlete_id \
         WHERE {where_sql} ORDER BY l.logged_at DESC, l.id DESC LIMIT ?{idx} OFFSET ?{}",
        idx + 1
    );
    let mut list_binds = binds;
    list_binds.push(JsValue::from_f64((PAGE_SIZE + 1) as f64));
    list_binds.push(JsValue::from_f64(offset as f64));

    let mut raw_rows = db
        .prepare(&list_sql)
        .bind(&list_binds)?
        .all()
        .await?
        .results::<LogQueryRow>()?;

    let has_next = raw_rows.len() > PAGE_SIZE as usize;
    raw_rows.truncate(PAGE_SIZE as usize);

    let today = today_berlin();
    let rows = raw_rows
        .into_iter()
        .map(|r| map_log_row_view(r, user, &today))
        .collect();

    Ok((rows, has_next))
}

async fn load_single_log(db: &D1Database, log_id: i64) -> Result<Option<LogQueryRow>> {
    let rows = db
        .prepare(
            "SELECT l.id, l.logged_at, l.tournament_date, l.athlete_id, a.display_name AS athlete_name, \
                    l.entry_type, l.item_name, l.reps, l.modifiers, l.added_load_pct, l.effective_reps, l.is_retroactive \
             FROM activity_logs l JOIN athletes a ON a.id = l.athlete_id \
             WHERE l.id = ?1 AND l.deleted_at IS NULL LIMIT 1",
        )
        .bind(&[JsValue::from_f64(log_id as f64)])?
        .all()
        .await?
        .results::<LogQueryRow>()?;
    Ok(rows.into_iter().next())
}

async fn render_logs_table_response(
    db: &D1Database,
    user: &AuthUser,
    filters: LogFilters,
    flash_msg: Option<String>,
    flash_kind: &str,
    refresh_nav_status: bool,
) -> Result<Response> {
    let (rows, has_next) = query_logs(db, user, &filters).await?;
    let has_prev = filters.page > 1;
    let range_start = (filters.page - 1) * PAGE_SIZE + 1;
    let range_end = range_start + rows.len() as i64 - 1;

    let tpl = LogsTablePartial {
        prev_page: (filters.page - 1).max(1),
        next_page: filters.page + 1,
        filters,
        rows,
        has_prev,
        has_next,
        range_start,
        range_end,
        flash_msg,
        flash_kind: flash_kind.to_string(),
    };
    let status_oob = if refresh_nav_status {
        let status = load_nav_daily_status(db, user.athlete.as_ref(), None).await?;
        render_daily_status_oob(status)?
    } else {
        String::new()
    };
    render_html_with_oob(&tpl, &status_oob, 200)
}

pub async fn get_logs(req: Request, db: &D1Database, user: &AuthUser) -> Result<Response> {
    let filters = parse_filters(&req);
    let athletes = list_athletes(db, false).await?;
    let (rows, has_next) = query_logs(db, user, &filters).await?;
    let has_prev = filters.page > 1;
    let range_start = (filters.page - 1) * PAGE_SIZE + 1;
    let range_end = range_start + rows.len() as i64 - 1;

    let nav = NavContext::load_for_user(db, user, "logs", None).await?;
    let tpl = LogsTemplate {
        nav,
        athletes,
        prev_page: (filters.page - 1).max(1),
        next_page: filters.page + 1,
        filters,
        rows,
        has_prev,
        has_next,
        range_start,
        range_end,
        flash_msg: None,
        flash_kind: "ok".to_string(),
    };
    render_html(&tpl, 200)
}

pub async fn get_logs_partial(req: Request, db: &D1Database, user: &AuthUser) -> Result<Response> {
    let filters = parse_filters(&req);
    render_logs_table_response(db, user, filters, None, "ok", false).await
}

pub async fn get_log_row(
    req: Request,
    db: &D1Database,
    user: &AuthUser,
    log_id_str: &str,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let log_id: i64 = log_id_str
        .parse()
        .map_err(|_| worker::Error::RustError("Invalid log id".into()))?;
    let Some(row) = load_single_log(db, log_id).await? else {
        return render_error(Some(user), 404, "Log Not Found", "Log entry not found.");
    };
    let today = today_berlin();
    let tpl = LogRowPartial {
        r: map_log_row_view(row, user, &today),
        filters: parse_filters(&req),
    };
    render_html(&tpl, 200)
}

pub async fn get_edit_log_row(
    req: Request,
    db: &D1Database,
    user: &AuthUser,
    log_id_str: &str,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let log_id: i64 = log_id_str
        .parse()
        .map_err(|_| worker::Error::RustError("Invalid log id".into()))?;
    let Some(row) = load_single_log(db, log_id).await? else {
        return render_error(Some(user), 404, "Log Not Found", "Log entry not found.");
    };

    let athletes = list_athletes(db, false).await?;
    let scoring = load_scoring_config(db).await?;
    let mut exercise_options: Vec<String> = scoring
        .active_exercises()
        .into_iter()
        .map(|e| e.name.clone())
        .collect();
    if row.entry_type == "exercise" && !exercise_options.contains(&row.item_name) {
        exercise_options.push(row.item_name.clone());
    }
    let modifier_options: Vec<String> = scoring
        .active_modifiers()
        .into_iter()
        .filter(|m| m.name != "Standard")
        .map(|m| m.name.clone())
        .collect();

    let edit_row = LogEditRowView {
        id: row.id,
        tournament_date: row.tournament_date,
        athlete_id: row.athlete_id,
        entry_type: row.entry_type,
        item_name: row.item_name,
        reps_raw: fmt_num(row.reps),
        load_pct_raw: fmt_pct_display(row.added_load_pct * 100.0),
        selected_modifiers: parse_modifiers(&row.modifiers),
    };

    let tpl = LogEditRowPartial {
        row: edit_row,
        athletes,
        exercise_options,
        modifier_options,
        filters: parse_filters(&req),
        today: today_berlin(),
    };
    render_html(&tpl, 200)
}

pub async fn post_update_log(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
    log_id_str: &str,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let log_id: i64 = log_id_str
        .parse()
        .map_err(|_| worker::Error::RustError("Invalid log id".into()))?;
    let filters = parse_filters(&req);

    let Some(old) = load_single_log(db, log_id).await? else {
        return render_logs_table_response(
            db,
            user,
            filters,
            Some(format!("Log #{log_id} was not found.")),
            "error",
            false,
        )
        .await;
    };

    let body = req.text().await?;
    let (form, modifiers) = parse_edit_form(&body);
    let today = today_berlin();

    let new_date = form
        .get("tournament_date")
        .map(|s| s.trim())
        .unwrap_or(&old.tournament_date);
    if !is_valid_ymd(new_date) || new_date > today.as_str() {
        return render_logs_table_response(
            db,
            user,
            filters,
            Some("Date must be a valid date on or before today.".to_string()),
            "error",
            false,
        )
        .await;
    }

    let all_athletes = list_athletes(db, false).await?;
    let new_athlete_id = form
        .get("athlete_id")
        .and_then(|s| s.trim().parse::<i64>().ok())
        .filter(|id| all_athletes.iter().any(|a| a.id == *id));
    let Some(new_athlete_id) = new_athlete_id else {
        return render_logs_table_response(
            db,
            user,
            filters,
            Some("Please select a valid athlete.".to_string()),
            "error",
            false,
        )
        .await;
    };

    let new_item_name = form
        .get("item_name")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or(&old.item_name);

    let new_reps = form
        .get("reps")
        .map(|s| s.trim().replace(',', "."))
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0);
    let Some(new_reps) = new_reps else {
        return render_logs_table_response(
            db,
            user,
            filters,
            Some("Reps / points must be greater than 0.".to_string()),
            "error",
            false,
        )
        .await;
    };

    let scoring = load_scoring_config(db).await?;
    let (new_modifiers_str, new_load_pct_frac, new_eff_reps) = if old.entry_type == "exercise" {
        let load_pct_val = form
            .get("added_load_pct")
            .map(|s| s.trim().replace(',', "."))
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(0.0);
        let load_frac = load_pct_val / 100.0;
        let clean_modifiers = if scoring.is_machine_exercise(new_item_name) {
            vec!["Standard".to_string()]
        } else {
            modifiers
        };
        let target_maxes = load_maxes_for_date(db, new_date, &today, &scoring).await?;
        let (eff_reps, _, _, _) = compute_preview(
            new_athlete_id,
            new_item_name,
            new_reps,
            1,
            &clean_modifiers,
            load_frac,
            &target_maxes,
            &scoring,
        );
        (clean_modifiers.join(", "), load_frac, eff_reps)
    } else {
        ("Standard".to_string(), 0.0, new_reps)
    };

    let new_logged_at = if new_date != old.tournament_date {
        shift_logged_at_to_berlin_date(&old.logged_at, new_date)
    } else {
        old.logged_at.clone()
    };

    let is_retroactive: i64 = if old.is_retroactive != 0
        || new_date < today.as_str()
        || old.tournament_date.as_str() < today.as_str()
    {
        1
    } else {
        0
    };
    let now_iso = now_utc_iso();

    db.prepare(
        "UPDATE activity_logs \
         SET logged_at = ?1, tournament_date = ?2, athlete_id = ?3, item_name = ?4, \
             reps = ?5, modifiers = ?6, added_load_pct = ?7, effective_reps = ?8, \
             is_retroactive = ?9, updated_at = ?10, updated_by_sub = ?11 \
         WHERE id = ?12 AND deleted_at IS NULL",
    )
    .bind(&[
        JsValue::from_str(&new_logged_at),
        JsValue::from_str(new_date),
        JsValue::from_f64(new_athlete_id as f64),
        JsValue::from_str(new_item_name),
        JsValue::from_f64(new_reps),
        JsValue::from_str(&new_modifiers_str),
        JsValue::from_f64(new_load_pct_frac),
        JsValue::from_f64(new_eff_reps),
        JsValue::from_f64(is_retroactive as f64),
        JsValue::from_str(&now_iso),
        JsValue::from_str(&user.sub),
        JsValue::from_f64(log_id as f64),
    ])?
    .run()
    .await?;

    let mut affected = vec![(old.athlete_id, old.tournament_date.clone())];
    if new_athlete_id != old.athlete_id || new_date != old.tournament_date {
        affected.push((new_athlete_id, new_date.to_string()));
    }
    let reconcile_note = reconcile_settled_day_streaks(db, &affected)
        .await?
        .format_note();
    let rec_suffix = reconcile_note
        .map(|n| format!(" — {n}"))
        .unwrap_or_default();
    let retro_suffix = if is_retroactive != 0 {
        " (retroactive · no day win)"
    } else {
        ""
    };

    let my_aid = user.athlete.as_ref().map(|a| a.id);
    let refresh_nav = new_date == today
        || old.tournament_date == today
        || my_aid == Some(old.athlete_id)
        || my_aid == Some(new_athlete_id);

    render_logs_table_response(
        db,
        user,
        filters,
        Some(format!("Updated log #{log_id}{retro_suffix}.{rec_suffix}")),
        "ok",
        refresh_nav,
    )
    .await
}

pub async fn delete_log(
    req: Request,
    db: &D1Database,
    user: &AuthUser,
    log_id_str: &str,
) -> Result<Response> {
    let log_id: i64 = log_id_str
        .parse()
        .map_err(|_| worker::Error::RustError("Invalid log id".into()))?;

    #[derive(Deserialize)]
    struct TargetLog {
        athlete_id: i64,
        tournament_date: String,
    }
    let found = db
        .prepare("SELECT athlete_id, tournament_date FROM activity_logs WHERE id = ?1 AND deleted_at IS NULL LIMIT 1")
        .bind(&[JsValue::from_f64(log_id as f64)])?
        .all()
        .await?
        .results::<TargetLog>()?;
    let Some(target) = found.into_iter().next() else {
        return render_error(Some(user), 404, "Log Not Found", "Log entry not found.");
    };

    let today = today_berlin();
    let is_owner_today = user.athlete.as_ref().map(|a| a.id) == Some(target.athlete_id)
        && target.tournament_date == today;
    if !user.is_organizer && !is_owner_today {
        return render_error(
            Some(user),
            403,
            "Forbidden",
            "Players can only undo their own logs from today.",
        );
    }

    let now_iso = now_utc_iso();
    let stmts = vec![
        db.prepare("UPDATE activity_logs SET deleted_at = ?1 WHERE id = ?2")
            .bind(&[
                JsValue::from_str(&now_iso),
                JsValue::from_f64(log_id as f64),
            ])?,
        db.prepare(
            "UPDATE emom_logs SET deleted_at = ?1 WHERE activity_log_id = ?2 AND deleted_at IS NULL",
        )
        .bind(&[
            JsValue::from_str(&now_iso),
            JsValue::from_f64(log_id as f64),
        ])?,
    ];
    db.batch(stmts).await?;

    let reconcile_note = if target.tournament_date < today {
        reconcile_settled_day_streaks(db, &[(target.athlete_id, target.tournament_date.clone())])
            .await?
            .format_note()
    } else {
        None
    };
    let rec_suffix = reconcile_note
        .map(|n| format!(" — {n}"))
        .unwrap_or_default();

    let filters = parse_filters(&req);
    let refresh_nav = target.tournament_date == today
        || user.athlete.as_ref().map(|a| a.id) == Some(target.athlete_id);
    render_logs_table_response(
        db,
        user,
        filters,
        Some(format!("Deleted log #{log_id}.{rec_suffix}")),
        "ok",
        refresh_nav,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_filters() -> LogFilters {
        LogFilters {
            athlete_id: 0,
            entry_type: String::new(),
            query: String::new(),
            from: String::new(),
            to: String::new(),
            page: 1,
        }
    }

    #[test]
    fn test_log_filters_has_any() {
        assert!(!empty_filters().has_any());

        let mut ws = empty_filters();
        ws.query = "   ".to_string();
        assert!(!ws.has_any());

        let mut by_athlete = empty_filters();
        by_athlete.athlete_id = 3;
        assert!(by_athlete.has_any());

        let mut by_type = empty_filters();
        by_type.entry_type = "exercise".to_string();
        assert!(by_type.has_any());

        let mut by_query = empty_filters();
        by_query.query = "Pull".to_string();
        assert!(by_query.has_any());

        let mut by_from = empty_filters();
        by_from.from = "2026-12-01".to_string();
        assert!(by_from.has_any());

        let mut by_to = empty_filters();
        by_to.to = "2026-12-23".to_string();
        assert!(by_to.has_any());
    }
}

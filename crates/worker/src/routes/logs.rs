use crate::auth::AuthUser;
use crate::db::{
    fmt_num, list_athletes, load_nav_daily_status, now_utc_iso, today_berlin, AthleteRow,
};
use crate::routes::{
    render_daily_status_oob, render_error, render_html, render_html_with_oob, NavContext,
};
use askama::Template;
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
    pub can_delete: bool,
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
    total_count: i64,
    flash_msg: Option<String>,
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
    total_count: i64,
    flash_msg: Option<String>,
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
) -> Result<(Vec<LogRowView>, i64)> {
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

    #[derive(Deserialize)]
    struct CountRow {
        cnt: i64,
    }
    let count_sql = format!("SELECT COUNT(*) AS cnt FROM activity_logs l WHERE {where_sql}");
    let total_count = db
        .prepare(&count_sql)
        .bind(&binds)?
        .all()
        .await?
        .results::<CountRow>()?
        .first()
        .map(|r| r.cnt)
        .unwrap_or(0);

    let offset = (filters.page - 1) * PAGE_SIZE;
    let list_sql = format!(
        "SELECT l.id, l.logged_at, l.tournament_date, l.athlete_id, a.display_name AS athlete_name, \
                l.entry_type, l.item_name, l.reps, l.modifiers, l.added_load_pct, l.effective_reps \
         FROM activity_logs l JOIN athletes a ON a.id = l.athlete_id \
         WHERE {where_sql} ORDER BY l.logged_at DESC, l.id DESC LIMIT ?{idx} OFFSET ?{}",
        idx + 1
    );
    let mut list_binds = binds;
    list_binds.push(JsValue::from_f64(PAGE_SIZE as f64));
    list_binds.push(JsValue::from_f64(offset as f64));

    let raw_rows = db
        .prepare(&list_sql)
        .bind(&list_binds)?
        .all()
        .await?
        .results::<LogQueryRow>()?;

    let today = today_berlin();
    let my_athlete_id = user.athlete.as_ref().map(|a| a.id);

    let rows = raw_rows
        .into_iter()
        .map(|r| {
            let can_delete = user.is_organizer
                || (my_athlete_id == Some(r.athlete_id) && r.tournament_date == today);
            let logged_at_short = r
                .logged_at
                .replace('T', " ")
                .chars()
                .take(16)
                .collect::<String>();
            let load_fmt = if r.added_load_pct > 0.0 {
                format!("+{}%", fmt_num(r.added_load_pct * 100.0))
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
                can_delete,
            }
        })
        .collect();

    Ok((rows, total_count))
}

pub async fn get_logs(req: Request, db: &D1Database, user: &AuthUser) -> Result<Response> {
    let filters = parse_filters(&req);
    let athletes = list_athletes(db, false).await?;
    let (rows, total_count) = query_logs(db, user, &filters).await?;
    let has_prev = filters.page > 1;
    let has_next = (filters.page * PAGE_SIZE) < total_count;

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
        total_count,
        flash_msg: None,
    };
    render_html(&tpl, 200)
}

pub async fn get_logs_partial(req: Request, db: &D1Database, user: &AuthUser) -> Result<Response> {
    let filters = parse_filters(&req);
    let (rows, total_count) = query_logs(db, user, &filters).await?;
    let has_prev = filters.page > 1;
    let has_next = (filters.page * PAGE_SIZE) < total_count;

    let tpl = LogsTablePartial {
        prev_page: (filters.page - 1).max(1),
        next_page: filters.page + 1,
        filters,
        rows,
        has_prev,
        has_next,
        total_count,
        flash_msg: None,
    };
    render_html(&tpl, 200)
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
    let is_owner_today =
        user.athlete.as_ref().map(|a| a.id) == Some(target.athlete_id) && target.tournament_date == today;
    if !user.is_organizer && !is_owner_today {
        return render_error(
            Some(user),
            403,
            "Forbidden",
            "Players can only undo their own logs from today.",
        );
    }

    let now_iso = now_utc_iso();
    db.prepare("UPDATE activity_logs SET deleted_at = ?1 WHERE id = ?2")
        .bind(&[JsValue::from_str(&now_iso), JsValue::from_f64(log_id as f64)])?
        .run()
        .await?;

    let filters = parse_filters(&req);
    let (rows, total_count) = query_logs(db, user, &filters).await?;
    let has_prev = filters.page > 1;
    let has_next = (filters.page * PAGE_SIZE) < total_count;

    let tpl = LogsTablePartial {
        prev_page: (filters.page - 1).max(1),
        next_page: filters.page + 1,
        filters,
        rows,
        has_prev,
        has_next,
        total_count,
        flash_msg: Some(format!("Deleted log #{log_id}.")),
    };
    let status_oob = if target.tournament_date == today {
        let status = load_nav_daily_status(db, user.athlete.as_ref(), None).await?;
        render_daily_status_oob(status)?
    } else {
        String::new()
    };
    render_html_with_oob(&tpl, &status_oob, 200)
}

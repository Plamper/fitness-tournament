use chrono::{DateTime, Duration, NaiveDate, Utc};
use chrono_tz::Europe::Berlin;
use fitness_scoring::{
    compute_base_points, compute_live_streak, compute_personal_scalers, parse_modifiers,
    points_per_exercise_display, score_set, ymd_to_excel_serial, ALL_EXERCISE_NAMES,
    AthleteMaxes, CORE_EXERCISE_NAMES, DAILY_GOAL_POINTS,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use wasm_bindgen::JsValue;
use worker::{D1Database, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AthleteRow {
    pub id: i64,
    pub display_name: String,
    pub kanidm_sub: Option<String>,
    pub kanidm_username: Option<String>,
    pub is_active: i64,
    pub wins: i64,
    pub daily_goals_met: i64,
    pub current_streak: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AthleteMaxRow {
    pub athlete_id: i64,
    pub exercise: String,
    pub max_reps: Option<f64>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize)]
pub struct ActivityLogRow {
    pub id: i64,
    pub logged_at: String,
    pub tournament_date: String,
    pub athlete_id: i64,
    pub entry_type: String,
    pub item_name: String,
    pub reps: f64,
    pub modifiers: String,
    pub added_load_pct: f64,
    pub effective_reps: f64,
    pub created_by_sub: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuestRow {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub points: i64,
    pub guide_url: Option<String>,
    pub quest_type: String,
    pub repeatable: i64,
    pub sort_order: i64,
    pub is_active: i64,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize)]
pub struct SessionRow {
    pub id_hash: String,
    pub kanidm_sub: String,
    pub kanidm_username: String,
    pub display_name: String,
    pub groups_json: String,
    pub expires_at: String,
}

#[derive(Debug, Clone)]
pub struct LeaderboardEntry {
    pub rank: usize,
    pub athlete_id: i64,
    pub display_name: String,
    pub points_fmt: String,
    pub goal_met: bool,
    pub is_me: bool,
    pub is_winner: bool,
    pub bar_pct: f64,
    pub gap_label: String,
    pub live_streak: i64,
    pub exercise_chips: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct FeedItem {
    pub time_hhmm: String,
    pub athlete_name: String,
    pub summary: String,
    pub points_fmt: String,
}

#[derive(Debug, Clone)]
pub struct QuickRepeatPill {
    pub label: String,
    pub points_fmt: String,
    pub query_string: String,
}

#[derive(Debug, Clone)]
pub struct StreakEntry {
    pub athlete_id: i64,
    pub display_name: String,
    pub goal_met: bool,
    pub live_streak: i64,
}

#[derive(Debug, Clone)]
pub struct MatrixRow {
    pub exercise: String,
    pub base_points_fmt: String,
    pub cells: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct DashboardData {
    pub date: String,
    pub prev_date: String,
    pub next_date: String,
    pub has_next_date: bool,
    pub is_today: bool,
    pub active_athletes: Vec<AthleteRow>,
    pub leaderboard: Vec<LeaderboardEntry>,
    pub streaks: Vec<StreakEntry>,
    pub feed: Vec<FeedItem>,
    pub goal_line_pct: f64,
    pub my_today_points: f64,
    pub my_goal_pct: f64,
    pub my_goal_met: bool,
}

pub fn now_utc_iso() -> String {
    Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

pub fn today_berlin() -> String {
    Utc::now()
        .with_timezone(&Berlin)
        .format("%Y-%m-%d")
        .to_string()
}

pub fn yesterday_berlin() -> String {
    (Utc::now().with_timezone(&Berlin) - Duration::days(1))
        .format("%Y-%m-%d")
        .to_string()
}

pub fn prev_ymd(ymd: &str) -> String {
    NaiveDate::parse_from_str(ymd, "%Y-%m-%d")
        .map(|d| (d - Duration::days(1)).format("%Y-%m-%d").to_string())
        .unwrap_or_else(|_| ymd.to_string())
}

pub fn next_ymd(ymd: &str) -> String {
    NaiveDate::parse_from_str(ymd, "%Y-%m-%d")
        .map(|d| (d + Duration::days(1)).format("%Y-%m-%d").to_string())
        .unwrap_or_else(|_| ymd.to_string())
}

pub fn format_berlin_hhmm(iso_utc: &str) -> String {
    DateTime::parse_from_rfc3339(iso_utc)
        .map(|dt| dt.with_timezone(&Berlin).format("%H:%M").to_string())
        .unwrap_or_else(|_| iso_utc.get(11..16).unwrap_or("—").to_string())
}

#[allow(dead_code)]
pub fn date_to_excel_serial(ymd: &str) -> Option<i64> {
    let d = NaiveDate::parse_from_str(ymd, "%Y-%m-%d").ok()?;
    use chrono::Datelike;
    Some(ymd_to_excel_serial(d.year(), d.month(), d.day()))
}

pub fn is_valid_ymd(ymd: &str) -> bool {
    NaiveDate::parse_from_str(ymd, "%Y-%m-%d").is_ok()
}

pub fn fmt_num(v: f64) -> String {
    if (v - v.round()).abs() < 1e-6 {
        format!("{}", v.round() as i64)
    } else if (v * 10.0 - (v * 10.0).round()).abs() < 1e-6 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}

#[allow(dead_code)]
pub fn opt_str_js(val: Option<&str>) -> JsValue {
    match val {
        Some(s) => JsValue::from_str(s),
        None => JsValue::NULL,
    }
}

#[allow(dead_code)]
pub fn opt_f64_js(val: Option<f64>) -> JsValue {
    match val {
        Some(v) => JsValue::from_f64(v),
        None => JsValue::NULL,
    }
}

pub async fn list_athletes(db: &D1Database, active_only: bool) -> Result<Vec<AthleteRow>> {
    let sql = if active_only {
        "SELECT id, display_name, kanidm_sub, kanidm_username, is_active, wins, daily_goals_met, current_streak, created_at FROM athletes WHERE is_active = 1 ORDER BY id ASC"
    } else {
        "SELECT id, display_name, kanidm_sub, kanidm_username, is_active, wins, daily_goals_met, current_streak, created_at FROM athletes ORDER BY id ASC"
    };
    db.prepare(sql).all().await?.results::<AthleteRow>()
}

pub async fn get_athlete_maxes(db: &D1Database, athletes: &[AthleteRow]) -> Result<Vec<AthleteMaxes>> {
    let rows = db
        .prepare("SELECT athlete_id, exercise, max_reps FROM athlete_maxes")
        .all()
        .await?
        .results::<AthleteMaxRow>()?;

    let mut by_athlete: HashMap<i64, HashMap<String, Option<f64>>> = HashMap::new();
    for r in rows {
        by_athlete
            .entry(r.athlete_id)
            .or_default()
            .insert(r.exercise, r.max_reps);
    }

    Ok(athletes
        .iter()
        .map(|a| {
            let mut maxes = by_athlete.remove(&a.id).unwrap_or_default();
            for core in CORE_EXERCISE_NAMES {
                maxes.entry(core.to_string()).or_insert(None);
            }
            AthleteMaxes {
                athlete_id: a.id,
                display_name: a.display_name.clone(),
                maxes,
            }
        })
        .collect())
}

pub async fn get_logs_for_date(db: &D1Database, ymd: &str) -> Result<Vec<ActivityLogRow>> {
    db.prepare(
        "SELECT id, logged_at, tournament_date, athlete_id, entry_type, item_name, reps, modifiers, added_load_pct, effective_reps, created_by_sub \
         FROM activity_logs WHERE tournament_date = ?1 AND deleted_at IS NULL ORDER BY logged_at DESC, id DESC",
    )
    .bind(&[JsValue::from_str(ymd)])?
    .all()
    .await?
    .results::<ActivityLogRow>()
}

pub fn compute_day_points_by_athlete(
    logs: &[ActivityLogRow],
    athlete_maxes: &[AthleteMaxes],
) -> HashMap<i64, f64> {
    let base_points = compute_base_points(athlete_maxes);
    let scalers = compute_personal_scalers(athlete_maxes);
    let mut totals: HashMap<i64, f64> = HashMap::new();

    for log in logs {
        let pts = match log.entry_type.as_str() {
            "quest" | "challenge" => log.reps,
            _ => {
                let bp = base_points.get(&log.item_name).copied().unwrap_or(0.0);
                let sc = scalers
                    .get(&(log.athlete_id, log.item_name.clone()))
                    .copied()
                    .flatten()
                    .unwrap_or(0.0);
                log.effective_reps * bp * sc
            }
        };
        if pts > 0.0 {
            *totals.entry(log.athlete_id).or_insert(0.0) += pts;
        }
    }
    totals
}

pub fn build_points_matrix(
    active_athletes: &[AthleteRow],
    athlete_maxes: &[AthleteMaxes],
) -> (Vec<String>, Vec<MatrixRow>) {
    let base_points = compute_base_points(athlete_maxes);
    let scalers = compute_personal_scalers(athlete_maxes);
    let matrix_athletes: Vec<String> = active_athletes
        .iter()
        .map(|a| a.display_name.clone())
        .collect();
    let matrix_rows: Vec<MatrixRow> = ALL_EXERCISE_NAMES
        .iter()
        .map(|ex| {
            let bp = base_points.get(*ex).copied().unwrap_or(0.0);
            let cells = active_athletes
                .iter()
                .map(|a| {
                    match scalers
                        .get(&(a.id, (*ex).to_string()))
                        .copied()
                        .flatten()
                    {
                        Some(sc) => fmt_num(points_per_exercise_display(bp, sc)),
                        None => "—".to_string(),
                    }
                })
                .collect();
            MatrixRow {
                exercise: (*ex).to_string(),
                base_points_fmt: fmt_num(bp),
                cells,
            }
        })
        .collect();
    (matrix_athletes, matrix_rows)
}

pub async fn load_quick_repeat_pills(
    db: &D1Database,
    athlete_id: i64,
    athlete_maxes: &[AthleteMaxes],
) -> Result<Vec<QuickRepeatPill>> {
    #[derive(Deserialize)]
    struct RecentRow {
        item_name: String,
        reps: f64,
        modifiers: String,
        added_load_pct: f64,
    }
    let rows = db
        .prepare(
            "SELECT item_name, reps, modifiers, added_load_pct \
             FROM activity_logs \
             WHERE athlete_id = ?1 AND entry_type = 'exercise' AND deleted_at IS NULL \
             ORDER BY logged_at DESC, id DESC LIMIT 40",
        )
        .bind(&[JsValue::from_f64(athlete_id as f64)])?
        .all()
        .await?
        .results::<RecentRow>()?;

    let mut seen: HashSet<String> = HashSet::new();
    let mut pills = Vec::new();
    for r in rows {
        let reps_fmt = fmt_num(r.reps);
        let load_pct_int = (r.added_load_pct * 100.0).round() as i64;
        let mods = parse_modifiers(&r.modifiers);
        let mods_csv = mods.join(",");
        let dedup_key = format!("{}|{}|{}|{}", r.item_name, reps_fmt, mods_csv, load_pct_int);
        if !seen.insert(dedup_key) {
            continue;
        }
        let breakdown = score_set(
            athlete_id,
            &r.item_name,
            r.reps,
            &mods,
            r.added_load_pct,
            athlete_maxes,
        );
        let mod_short = if mods_csv == "Standard" {
            String::new()
        } else {
            format!("{} ", mods.join(" + "))
        };
        let load_short = if load_pct_int > 0 {
            format!(" +{load_pct_int}%")
        } else {
            String::new()
        };
        let label = format!("{reps_fmt} × {mod_short}{}{load_short}", r.item_name);
        let points_fmt = breakdown
            .points
            .map(|p| format!("+{} pts", fmt_num(p)))
            .unwrap_or_else(|| "no max".to_string());

        let mut qs = url::form_urlencoded::Serializer::new(String::new());
        qs.append_pair("athlete_id", &athlete_id.to_string())
            .append_pair("exercise", &r.item_name)
            .append_pair("sets", "1")
            .append_pair("reps", &reps_fmt)
            .append_pair("added_load_pct", &load_pct_int.to_string())
            .append_pair("modifiers", &mods_csv);

        pills.push(QuickRepeatPill {
            label,
            points_fmt,
            query_string: qs.finish(),
        });
        if pills.len() >= 4 {
            break;
        }
    }
    Ok(pills)
}

pub async fn build_dashboard_data(
    db: &D1Database,
    date: &str,
    my_athlete_id: Option<i64>,
) -> Result<DashboardData> {
    let active_athletes = list_athletes(db, true).await?;
    let athlete_maxes = get_athlete_maxes(db, &active_athletes).await?;
    let logs = get_logs_for_date(db, date).await?;
    let points_by_id = compute_day_points_by_athlete(&logs, &athlete_maxes);

    let today = today_berlin();
    let is_today = date == today;
    let prev_date = prev_ymd(date);
    let next_date = next_ymd(date);
    let has_next_date = date < today.as_str();

    // Per-athlete exercise/quest chips for the day
    let mut chips_by_aid: HashMap<i64, BTreeMap<String, f64>> = HashMap::new();
    for log in &logs {
        let label = match log.entry_type.as_str() {
            "quest" => format!("Q: {}", log.item_name),
            "challenge" => "Burpees".to_string(),
            _ => log.item_name.clone(),
        };
        let val = if log.entry_type == "exercise" {
            log.reps
        } else {
            1.0
        };
        *chips_by_aid
            .entry(log.athlete_id)
            .or_default()
            .entry(label)
            .or_insert(0.0) += val;
    }

    // Live streaks map
    let mut live_streak_by_id: HashMap<i64, i64> = HashMap::new();
    let mut streaks: Vec<StreakEntry> = active_athletes
        .iter()
        .map(|a| {
            let pts = points_by_id.get(&a.id).copied().unwrap_or(0.0);
            let (goal_met, live_streak) = if is_today {
                compute_live_streak(a.current_streak, pts)
            } else {
                (pts >= DAILY_GOAL_POINTS, a.current_streak)
            };
            live_streak_by_id.insert(a.id, live_streak);
            StreakEntry {
                athlete_id: a.id,
                display_name: a.display_name.clone(),
                goal_met,
                live_streak,
            }
        })
        .collect();
    streaks.sort_by(|a, b| {
        b.live_streak
            .cmp(&a.live_streak)
            .then_with(|| b.goal_met.cmp(&a.goal_met))
            .then_with(|| a.athlete_id.cmp(&b.athlete_id))
    });

    // Leaderboard (athletes with > 0 points today, sorted descending)
    let mut lb_items: Vec<(&AthleteRow, f64)> = active_athletes
        .iter()
        .filter_map(|a| {
            let pts = points_by_id.get(&a.id).copied().unwrap_or(0.0);
            if pts > 0.0 {
                Some((a, pts))
            } else {
                None
            }
        })
        .collect();
    lb_items.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.id.cmp(&b.0.id)));

    let leader_points = lb_items.first().map(|(_, p)| *p).unwrap_or(0.0);
    let scale_max = leader_points.max(DAILY_GOAL_POINTS);
    let goal_line_pct = (DAILY_GOAL_POINTS / scale_max) * 100.0;

    let leaderboard: Vec<LeaderboardEntry> = lb_items
        .iter()
        .enumerate()
        .map(|(idx, (a, pts))| {
            let gap = leader_points - *pts;
            let gap_label = if idx == 0 {
                "Leader".to_string()
            } else {
                format!("-{} pts", fmt_num(gap))
            };
            let chips = chips_by_aid
                .get(&a.id)
                .map(|m| {
                    m.iter()
                        .map(|(k, v)| {
                            if k.starts_with("Q: ") || k == "Burpees" {
                                k.clone()
                            } else {
                                format!("{k} {}", fmt_num(*v))
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();

            LeaderboardEntry {
                rank: idx + 1,
                athlete_id: a.id,
                display_name: a.display_name.clone(),
                points_fmt: fmt_num(*pts),
                goal_met: *pts >= DAILY_GOAL_POINTS,
                is_me: my_athlete_id == Some(a.id),
                is_winner: !is_today && idx == 0 && *pts > 0.0,
                bar_pct: ((*pts / scale_max) * 100.0).min(100.0),
                gap_label,
                live_streak: live_streak_by_id.get(&a.id).copied().unwrap_or(0),
                exercise_chips: chips,
            }
        })
        .collect();

    // Live terminal feed (latest 10 entries for date)
    let base_points = compute_base_points(&athlete_maxes);
    let scalers = compute_personal_scalers(&athlete_maxes);
    let name_by_id: HashMap<i64, &str> = active_athletes
        .iter()
        .map(|a| (a.id, a.display_name.as_str()))
        .collect();

    let feed: Vec<FeedItem> = logs
        .iter()
        .take(10)
        .map(|log| {
            let pts = match log.entry_type.as_str() {
                "quest" | "challenge" => log.reps,
                _ => {
                    let bp = base_points.get(&log.item_name).copied().unwrap_or(0.0);
                    let sc = scalers
                        .get(&(log.athlete_id, log.item_name.clone()))
                        .copied()
                        .flatten()
                        .unwrap_or(0.0);
                    log.effective_reps * bp * sc
                }
            };
            let summary = match log.entry_type.as_str() {
                "quest" => format!("Quest: {}", log.item_name),
                "challenge" => format!("Challenge: {}", log.item_name),
                _ => {
                    let mod_note = if log.modifiers != "Standard" && !log.modifiers.is_empty() {
                        format!(" ({})", log.modifiers)
                    } else {
                        String::new()
                    };
                    let load_note = if log.added_load_pct > 0.0 {
                        format!(" +{}%", fmt_num(log.added_load_pct * 100.0))
                    } else {
                        String::new()
                    };
                    format!("{} {}{}{}", fmt_num(log.reps), log.item_name, mod_note, load_note)
                }
            };
            FeedItem {
                time_hhmm: format_berlin_hhmm(&log.logged_at),
                athlete_name: name_by_id
                    .get(&log.athlete_id)
                    .copied()
                    .unwrap_or("Athlete")
                    .to_string(),
                summary,
                points_fmt: format!("+{}", fmt_num(pts)),
            }
        })
        .collect();

    let my_today_points = my_athlete_id
        .and_then(|id| points_by_id.get(&id).copied())
        .unwrap_or(0.0);
    let my_goal_pct = ((my_today_points / DAILY_GOAL_POINTS) * 100.0).min(100.0);
    let my_goal_met = my_today_points >= DAILY_GOAL_POINTS;

    Ok(DashboardData {
        date: date.to_string(),
        prev_date,
        next_date,
        has_next_date,
        is_today,
        active_athletes,
        leaderboard,
        streaks,
        feed,
        goal_line_pct,
        my_today_points,
        my_goal_pct,
        my_goal_met,
    })
}

pub fn compute_preview(
    athlete_id: i64,
    exercise: &str,
    reps: f64,
    sets: i64,
    modifiers: &[String],
    added_load_pct_bw: f64,
    athletes: &[AthleteMaxes],
) -> (f64, Option<f64>, Option<f64>, bool) {
    let breakdown = score_set(
        athlete_id,
        exercise,
        reps,
        modifiers,
        added_load_pct_bw,
        athletes,
    );
    let per_set = breakdown.points;
    let total = per_set.map(|p| p * (sets.max(1) as f64));
    (
        breakdown.effective_reps,
        per_set,
        total,
        breakdown.high_rep_bonus_applied,
    )
}

pub fn session_expiry_iso(days: i64) -> String {
    let exp: DateTime<Utc> = Utc::now() + Duration::days(days);
    exp.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

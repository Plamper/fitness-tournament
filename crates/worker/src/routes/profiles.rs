use crate::auth::AuthUser;
use crate::charts::{heatmap_start_date, render_activity_heatmap_svg, render_sparkline_svg};
use crate::db::{
    fmt_num, fmt_rounded, format_berlin_date, get_athlete_maxes, list_athletes,
    load_scoring_config, now_utc_iso, opt_f64_js, today_berlin, AthleteRow,
};
use crate::history::{
    compute_active_streak_adjusted_dates, compute_best_streak, load_all_max_logs,
    load_first_activity_dates, load_last_settled_date, merge_rollover_snapshots,
    score_logs_with_historical_maxes, CompactHistLog,
};
use crate::routes::{render_error, render_html, NavContext};
use askama::Template;
use chrono::{Duration, NaiveDate};
use fitness_scoring::{
    compute_base_points, compute_live_streak_with_repair, compute_personal_scalers,
    points_per_exercise_display, AthleteMaxes,
};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use wasm_bindgen::JsValue;
use worker::{D1Database, D1PreparedStatement, Request, Response, Result};

#[derive(Debug, Clone)]
pub struct RibbonDay {
    pub date: String,
    pub status: &'static str, // "empty" | "partial" | "done" | "win"
    pub points_fmt: String,
}

#[derive(Debug, Clone)]
pub struct RosterCardView {
    pub id: i64,
    pub display_name: String,
    pub is_me: bool,
    pub wins: i64,
    pub daily_goals_met: i64,
    pub current_streak: i64,
    pub pts_30d_fmt: String,
    pub ribbon: Vec<RibbonDay>,
}

#[derive(Debug, Clone)]
pub struct ProfileMaxCellView {
    pub display: String,
    pub sort_value: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ProfileRowView {
    pub id: i64,
    pub display_name: String,
    pub wins: i64,
    pub daily_goals_met: i64,
    pub current_streak: i64,
    pub max_cells: Vec<ProfileMaxCellView>,
}

#[derive(Debug, Clone, Deserialize)]
struct MaxLogDbRow {
    display_name: String,
    exercise: String,
    max_reps: f64,
    logged_at: String,
}

#[derive(Debug, Clone)]
pub struct MaxLogView {
    pub display_name: String,
    pub exercise: String,
    pub max_reps_fmt: String,
    pub logged_at_short: String,
}

#[derive(Debug, Clone)]
pub struct SparkCardView {
    pub exercise_id: i64,
    pub exercise: String,
    pub current_fmt: String,
    pub input_value: String,
    pub delta_label: String,
    pub sparkline_svg: String,
}

#[derive(Debug, Clone)]
pub struct CheatSheetRow {
    pub exercise: String,
    pub base_pts_fmt: String,
    pub scaler_fmt: String,
    pub pts_per_rep_fmt: String,
}

#[derive(Template)]
#[template(path = "profiles.html")]
struct ProfilesTemplate {
    nav: NavContext,
    my_athlete_id: Option<i64>,
    roster: Vec<RosterCardView>,
    core_exercises: Vec<String>,
    profiles: Vec<ProfileRowView>,
    max_logs: Vec<MaxLogView>,
}

#[derive(Template)]
#[template(path = "profile_detail.html")]
struct ProfileDetailTemplate {
    nav: NavContext,
    athlete: AthleteRow,
    live_streak: i64,
    best_streak: i64,
    total_sets: usize,
    pts_30d_fmt: String,
    heatmap_svg: String,
    daily_goal_fmt: String,
    half_goal_fmt: String,
    below_half_fmt: String,
    below_goal_fmt: String,
    spark_cards: Vec<SparkCardView>,
    cheat_sheet: Vec<CheatSheetRow>,
    can_edit: bool,
    beaten_exercises: Vec<String>,
    beat_max_quest_id: Option<i64>,
    beat_max_quest_name: String,
    beat_max_quest_points: i64,
    flash_msg: Option<String>,
    flash_kind: String,
}

#[derive(Deserialize)]
struct RolloverWinnerRow {
    tournament_date: String,
    winner_athlete_ids: String,
    winner_points: f64,
    scores_snapshot_json: String,
    #[serde(default)]
    streak_processed_at: Option<String>,
}

/// Extract frozen `(tournament_date, scores_snapshot_json)` pairs only from rollovers
/// whose midnight streak settlement has completed (`streak_processed_at.is_some()`),
/// so interim 21:30 daily-win snapshots never overwrite live post-21:30 logs.
fn settled_snapshot_pairs(rollovers: &[RolloverWinnerRow]) -> Vec<(String, String)> {
    rollovers
        .iter()
        .filter(|r| r.streak_processed_at.is_some())
        .map(|r| (r.tournament_date.clone(), r.scores_snapshot_json.clone()))
        .collect()
}

const HEATMAP_WEEKS: usize = 16;

/// Returns true for synthetic cutover watermark rows inserted by `scripts/import-xlsx.py`
/// (`winner_athlete_ids = '[]'`, `winner_points = 0`, `scores_snapshot_json = '{"imported": true}'`).
/// Real rollover rows (including quiet days with 0 points) store a JSON array snapshot and remain authoritative.
fn is_imported_placeholder_rollover(
    winner_ids: &[i64],
    winner_points: f64,
    snapshot_json: &str,
) -> bool {
    if !winner_ids.is_empty() || winner_points > 0.0 {
        return false;
    }
    serde_json::from_str::<serde_json::Value>(snapshot_json)
        .ok()
        .and_then(|v| v.get("imported").and_then(|b| b.as_bool()))
        .unwrap_or(false)
}

/// Parse authoritative `daily_rollovers` rows into `(recorded_dates, win_dates_by_aid)`.
/// Imported placeholder rows are ignored so callers can infer pre-import winners from `activity_logs`.
fn parse_recorded_rollovers(
    rollovers: Vec<RolloverWinnerRow>,
) -> (HashSet<String>, HashMap<i64, HashSet<String>>) {
    let mut recorded_dates: HashSet<String> = HashSet::new();
    let mut win_dates_by_aid: HashMap<i64, HashSet<String>> = HashMap::new();
    for r in rollovers {
        let ids: Vec<i64> = serde_json::from_str(&r.winner_athlete_ids).unwrap_or_default();
        if is_imported_placeholder_rollover(&ids, r.winner_points, &r.scores_snapshot_json) {
            continue;
        }
        recorded_dates.insert(r.tournament_date.clone());
        for id in ids {
            win_dates_by_aid
                .entry(id)
                .or_default()
                .insert(r.tournament_date.clone());
        }
    }
    (recorded_dates, win_dates_by_aid)
}

/// For past dates (`date < today_str`) without an authoritative rollover row, infer daily
/// winner(s) from computed per-day points (matching `cron.rs` tie handling).
fn merge_inferred_past_wins(
    daily_pts_by_date: &HashMap<String, HashMap<i64, f64>>,
    recorded_dates: &HashSet<String>,
    today_str: &str,
    win_dates_by_aid: &mut HashMap<i64, HashSet<String>>,
) {
    for (date, scores) in daily_pts_by_date {
        if date.as_str() >= today_str || recorded_dates.contains(date) {
            continue;
        }
        let max_pts = scores.values().copied().fold(0.0_f64, f64::max);
        if max_pts <= 0.0 {
            continue;
        }
        for (&aid, &pts) in scores {
            if (pts - max_pts).abs() < 1e-6 {
                win_dates_by_aid
                    .entry(aid)
                    .or_default()
                    .insert(date.clone());
            }
        }
    }
}

pub async fn get_profiles(_req: Request, db: &D1Database, user: &AuthUser) -> Result<Response> {
    let scoring = load_scoring_config(db).await?;
    let all_athletes = list_athletes(db, false).await?;
    let active_athletes: Vec<AthleteRow> = all_athletes
        .iter()
        .filter(|a| a.is_active == 1)
        .cloned()
        .collect();
    let all_maxes = get_athlete_maxes(db, &all_athletes, &scoring).await?;
    let active_ids: HashSet<i64> = active_athletes.iter().map(|a| a.id).collect();
    let active_maxes: Vec<AthleteMaxes> = all_maxes
        .iter()
        .filter(|m| active_ids.contains(&m.athlete_id))
        .cloned()
        .collect();
    let maxes_map: HashMap<i64, &HashMap<String, Option<f64>>> = active_maxes
        .iter()
        .map(|m| (m.athlete_id, &m.maxes))
        .collect();

    let today_str = today_berlin();
    let today_date = NaiveDate::parse_from_str(&today_str, "%Y-%m-%d")
        .unwrap_or_else(|_| NaiveDate::from_ymd_opt(2026, 12, 16).unwrap());
    let since_30d = (today_date - Duration::days(29))
        .format("%Y-%m-%d")
        .to_string();

    let recent_logs = db
        .prepare(
            "SELECT tournament_date, athlete_id, entry_type, item_name, reps, effective_reps, is_retroactive \
             FROM activity_logs WHERE tournament_date >= ?1 AND deleted_at IS NULL",
        )
        .bind(&[JsValue::from_str(&since_30d)])?
        .all()
        .await?
        .results::<CompactHistLog>()?;

    let all_max_logs = load_all_max_logs(db).await?;
    let first_activity_by_aid = load_first_activity_dates(db).await?;
    let last_settled_date = load_last_settled_date(db, today_date, &today_str).await?;
    let daily_goal = scoring.settings.daily_goal_points;

    let hist_bundle = score_logs_with_historical_maxes(
        &recent_logs,
        &active_maxes,
        &all_maxes,
        &all_max_logs,
        &first_activity_by_aid,
        &scoring,
        &today_str,
    );

    let rollovers = db
        .prepare(
            "SELECT tournament_date, winner_athlete_ids, winner_points, scores_snapshot_json, streak_processed_at \
             FROM daily_rollovers WHERE tournament_date >= ?1 \
             AND (win_processed_at IS NOT NULL OR streak_processed_at IS NOT NULL)",
        )
        .bind(&[JsValue::from_str(&since_30d)])?
        .all()
        .await?
        .results::<RolloverWinnerRow>()?;
    let snapshot_pairs = settled_snapshot_pairs(&rollovers);
    let summaries_by_aid = merge_rollover_snapshots(
        &hist_bundle.points_by_athlete_date,
        &snapshot_pairs,
        daily_goal,
    );

    let (recorded_dates, mut win_dates_by_aid) = parse_recorded_rollovers(rollovers);
    merge_inferred_past_wins(
        &hist_bundle.win_eligible_by_date,
        &recorded_dates,
        &today_str,
        &mut win_dates_by_aid,
    );

    let mut total_30d_by_aid: HashMap<i64, f64> = HashMap::new();
    for (&aid, dmap) in &summaries_by_aid {
        let sum: f64 = dmap
            .iter()
            .filter(|(d, _)| d.as_str() >= since_30d.as_str())
            .map(|(_, s)| s.points)
            .sum();
        total_30d_by_aid.insert(aid, sum);
    }

    let my_athlete_id = user.athlete.as_ref().map(|a| a.id);
    let mut live_streak_by_aid: HashMap<i64, i64> = HashMap::new();
    let mut roster: Vec<RosterCardView> = active_athletes
        .iter()
        .map(|a| {
            let dmap = summaries_by_aid.get(&a.id);
            let wset = win_dates_by_aid.get(&a.id);
            let today_pts = dmap
                .and_then(|m| m.get(&today_str))
                .map(|s| s.points)
                .unwrap_or(0.0);
            let is_repair_day = a.repair_expires_date.as_deref() == Some(today_str.as_str());
            let (_, live_streak, repaired_today) = compute_live_streak_with_repair(
                &scoring.settings,
                a.current_streak,
                today_pts,
                a.repairable_streak,
                is_repair_day,
            );
            let adjusted = if repaired_today {
                compute_active_streak_adjusted_dates(live_streak, today_date, dmap)
            } else {
                compute_active_streak_adjusted_dates(a.current_streak, last_settled_date, dmap)
            };
            live_streak_by_aid.insert(a.id, live_streak);

            let mut ribbon = Vec::with_capacity(14);
            for offset in (0..14).rev() {
                let d = (today_date - Duration::days(offset))
                    .format("%Y-%m-%d")
                    .to_string();
                let summary = dmap.and_then(|m| m.get(&d));
                let pts = summary.map(|s| s.points).unwrap_or(0.0);
                let goal_met = summary.map(|s| s.goal_met).unwrap_or(false);
                let is_win = wset.map(|s| s.contains(&d)).unwrap_or(false);
                let is_adjusted = !goal_met && adjusted.contains(&d);
                let status = if is_win {
                    "win"
                } else if goal_met {
                    "done"
                } else if is_adjusted {
                    "adjusted"
                } else if pts > 0.0 {
                    "partial"
                } else {
                    "empty"
                };
                ribbon.push(RibbonDay {
                    date: d,
                    status,
                    points_fmt: fmt_rounded(pts),
                });
            }
            RosterCardView {
                id: a.id,
                display_name: a.display_name.clone(),
                is_me: my_athlete_id == Some(a.id),
                wins: a.wins,
                daily_goals_met: a.daily_goals_met,
                current_streak: live_streak,
                pts_30d_fmt: fmt_rounded(total_30d_by_aid.get(&a.id).copied().unwrap_or(0.0)),
                ribbon,
            }
        })
        .collect();
    roster.sort_by(|a, b| {
        b.current_streak
            .cmp(&a.current_streak)
            .then_with(|| b.wins.cmp(&a.wins))
            .then_with(|| a.id.cmp(&b.id))
    });

    let active_core_names: Vec<String> = scoring
        .active_core_exercises()
        .into_iter()
        .map(|e| e.name.clone())
        .collect();

    let profiles: Vec<ProfileRowView> = active_athletes
        .iter()
        .map(|a| {
            let am = maxes_map.get(&a.id);
            let max_cells = active_core_names
                .iter()
                .map(
                    |ex| match am.and_then(|m| m.get(ex.as_str()).copied().flatten()) {
                        Some(v) => ProfileMaxCellView {
                            display: fmt_rounded(v),
                            sort_value: Some(format!("{v}")),
                        },
                        None => ProfileMaxCellView {
                            display: "—".to_string(),
                            sort_value: None,
                        },
                    },
                )
                .collect();
            ProfileRowView {
                id: a.id,
                display_name: a.display_name.clone(),
                wins: a.wins,
                daily_goals_met: a.daily_goals_met,
                current_streak: live_streak_by_aid
                    .get(&a.id)
                    .copied()
                    .unwrap_or(a.current_streak),
                max_cells,
            }
        })
        .collect();

    let max_log_rows = db
        .prepare(
            "SELECT a.display_name, m.exercise, m.max_reps, m.logged_at \
             FROM max_logs m JOIN athletes a ON a.id = m.athlete_id \
             ORDER BY m.logged_at DESC, m.id DESC LIMIT 30",
        )
        .all()
        .await?
        .results::<MaxLogDbRow>()?;
    let max_logs: Vec<MaxLogView> = max_log_rows
        .into_iter()
        .map(|r| MaxLogView {
            display_name: r.display_name,
            exercise: r.exercise,
            max_reps_fmt: if r.max_reps <= 0.0 {
                "cleared".to_string()
            } else {
                fmt_rounded(r.max_reps)
            },
            logged_at_short: format_berlin_date(&r.logged_at),
        })
        .collect();

    let nav = NavContext::load_for_user(db, user, "profiles", Some(&scoring)).await?;
    let tpl = ProfilesTemplate {
        nav,
        my_athlete_id,
        roster,
        core_exercises: active_core_names,
        profiles,
        max_logs,
    };
    render_html(&tpl, 200)
}

async fn render_profile_detail(
    db: &D1Database,
    user: &AuthUser,
    athlete_id: i64,
    beaten_exercises: Vec<String>,
    flash_msg: Option<String>,
    flash_kind: &str,
) -> Result<Response> {
    let scoring = load_scoring_config(db).await?;
    let all_athletes = list_athletes(db, false).await?;
    let active_athletes: Vec<AthleteRow> = all_athletes
        .iter()
        .filter(|a| a.is_active == 1)
        .cloned()
        .collect();
    let Some(athlete) = active_athletes.iter().find(|a| a.id == athlete_id).cloned() else {
        return render_error(Some(user), 404, "Not Found", "Athlete profile not found.");
    };

    let all_maxes = get_athlete_maxes(db, &all_athletes, &scoring).await?;
    let active_ids: HashSet<i64> = active_athletes.iter().map(|a| a.id).collect();
    let active_maxes: Vec<AthleteMaxes> = all_maxes
        .iter()
        .filter(|m| active_ids.contains(&m.athlete_id))
        .cloned()
        .collect();
    let base_points = compute_base_points(&scoring, &active_maxes);
    let scalers = compute_personal_scalers(&scoring, &active_maxes);
    let daily_goal = scoring.settings.daily_goal_points;
    let this_maxes = active_maxes
        .iter()
        .find(|m| m.athlete_id == athlete_id)
        .map(|m| &m.maxes);

    // Load all logs for this athlete + all max_logs (reused for historical replay & sparklines)
    let logs = db
        .prepare(
            "SELECT tournament_date, athlete_id, entry_type, item_name, reps, effective_reps, is_retroactive \
             FROM activity_logs WHERE athlete_id = ?1 AND deleted_at IS NULL ORDER BY tournament_date ASC",
        )
        .bind(&[JsValue::from_f64(athlete_id as f64)])?
        .all()
        .await?
        .results::<CompactHistLog>()?;

    let total_sets = logs.iter().filter(|l| l.entry_type == "exercise").count();
    let all_max_logs = load_all_max_logs(db).await?;
    let first_activity_by_aid = load_first_activity_dates(db).await?;

    let today_str = today_berlin();
    let today_date = NaiveDate::parse_from_str(&today_str, "%Y-%m-%d")
        .unwrap_or_else(|_| NaiveDate::from_ymd_opt(2026, 12, 16).unwrap());
    let last_settled_date = load_last_settled_date(db, today_date, &today_str).await?;

    let hist_bundle = score_logs_with_historical_maxes(
        &logs,
        &active_maxes,
        &all_maxes,
        &all_max_logs,
        &first_activity_by_aid,
        &scoring,
        &today_str,
    );

    // Load authoritative rollovers (for frozen scores/goal status + official day winners)
    let all_rollovers = db
        .prepare(
            "SELECT tournament_date, winner_athlete_ids, winner_points, scores_snapshot_json, streak_processed_at \
             FROM daily_rollovers \
             WHERE (win_processed_at IS NOT NULL OR streak_processed_at IS NOT NULL) \
             ORDER BY tournament_date ASC",
        )
        .all()
        .await?
        .results::<RolloverWinnerRow>()?;
    let snapshot_pairs = settled_snapshot_pairs(&all_rollovers);
    let summaries_by_aid = merge_rollover_snapshots(
        &hist_bundle.points_by_athlete_date,
        &snapshot_pairs,
        daily_goal,
    );
    let athlete_summaries = summaries_by_aid.get(&athlete_id);

    let mut daily_points: HashMap<String, f64> = HashMap::new();
    let mut goal_met_dates: HashSet<String> = HashSet::new();
    if let Some(map) = athlete_summaries {
        for (d, s) in map {
            daily_points.insert(d.clone(), s.points);
            if s.goal_met {
                goal_met_dates.insert(d.clone());
            }
        }
    }

    let today_pts = daily_points.get(&today_str).copied().unwrap_or(0.0);
    let is_repair_day = athlete.repair_expires_date.as_deref() == Some(today_str.as_str());
    let (_, live_streak, repaired_today) = compute_live_streak_with_repair(
        &scoring.settings,
        athlete.current_streak,
        today_pts,
        athlete.repairable_streak,
        is_repair_day,
    );
    let adjusted_dates = if repaired_today {
        compute_active_streak_adjusted_dates(live_streak, today_date, athlete_summaries)
    } else {
        compute_active_streak_adjusted_dates(
            athlete.current_streak,
            last_settled_date,
            athlete_summaries,
        )
    };
    // Keep `adjusted_dates` for heatmap display, but pass an empty set to `compute_best_streak`
    // with `live_streak.max(athlete.best_streak)` as the floor so a pre-streak logged day right
    // before `active_start` is never glued onto the front of an admin-settled streak, while
    // broken historical streaks recorded on `athletes.best_streak` are preserved.
    let best_streak = compute_best_streak(
        athlete_summaries,
        &HashSet::new(),
        live_streak.max(athlete.best_streak),
    );

    let since_30d = (today_date - Duration::days(29))
        .format("%Y-%m-%d")
        .to_string();
    let pts_30d: f64 = daily_points
        .iter()
        .filter(|(d, _)| d.as_str() >= since_30d.as_str())
        .map(|(_, p)| *p)
        .sum();

    // Win dates for the 16-week heatmap: prefer authoritative `daily_rollovers`,
    // and infer pre-import past winners from non-retroactive `activity_logs` where no rollover exists.
    let heatmap_start_ymd = heatmap_start_date(today_date, HEATMAP_WEEKS)
        .format("%Y-%m-%d")
        .to_string();
    let heatmap_rollovers: Vec<RolloverWinnerRow> = all_rollovers
        .into_iter()
        .filter(|r| r.tournament_date.as_str() >= heatmap_start_ymd.as_str())
        .collect();
    let (recorded_dates, mut win_dates_by_aid) = parse_recorded_rollovers(heatmap_rollovers);

    let candidate_dates: HashSet<String> = hist_bundle
        .win_eligible_by_date
        .iter()
        .filter(|(d, scores)| {
            scores.get(&athlete_id).copied().unwrap_or(0.0) > 0.0
                && d.as_str() >= heatmap_start_ymd.as_str()
                && d.as_str() < today_str.as_str()
                && !recorded_dates.contains(d.as_str())
        })
        .map(|(d, _)| d.clone())
        .collect();

    if !candidate_dates.is_empty() {
        let min_candidate = candidate_dates.iter().min().unwrap().as_str();
        let max_candidate = candidate_dates.iter().max().unwrap().as_str();
        let window_logs = db
            .prepare(
                "SELECT tournament_date, athlete_id, entry_type, item_name, \
                        SUM(reps) AS reps, SUM(effective_reps) AS effective_reps, 0 AS is_retroactive \
                 FROM activity_logs \
                 WHERE tournament_date >= ?1 AND tournament_date <= ?2 AND deleted_at IS NULL AND is_retroactive = 0 \
                 GROUP BY tournament_date, athlete_id, entry_type, item_name",
            )
            .bind(&[
                JsValue::from_str(min_candidate),
                JsValue::from_str(max_candidate),
            ])?
            .all()
            .await?
            .results::<CompactHistLog>()?;

        let filtered_window: Vec<CompactHistLog> = window_logs
            .into_iter()
            .filter(|l| candidate_dates.contains(&l.tournament_date))
            .collect();
        let window_hist = score_logs_with_historical_maxes(
            &filtered_window,
            &active_maxes,
            &all_maxes,
            &all_max_logs,
            &first_activity_by_aid,
            &scoring,
            &today_str,
        );
        merge_inferred_past_wins(
            &window_hist.win_eligible_by_date,
            &recorded_dates,
            &today_str,
            &mut win_dates_by_aid,
        );
    }

    let win_dates = win_dates_by_aid.remove(&athlete_id).unwrap_or_default();
    let heatmap_svg = render_activity_heatmap_svg(
        &daily_points,
        &goal_met_dates,
        &adjusted_dates,
        &win_dates,
        today_date,
        HEATMAP_WEEKS,
        daily_goal,
    );

    // Core max progression sparklines (derived from already-loaded `all_max_logs`)
    let mut series_by_ex: BTreeMap<String, Vec<(String, f64)>> = BTreeMap::new();
    for m in &all_max_logs {
        if m.athlete_id == athlete_id && m.max_reps > 0.0 && m.max_reps.is_finite() {
            let short_date = format_berlin_date(&m.logged_at);
            series_by_ex
                .entry(m.exercise.clone())
                .or_default()
                .push((short_date, m.max_reps));
        }
    }

    let spark_cards: Vec<SparkCardView> = scoring
        .active_core_exercises()
        .into_iter()
        .map(|ex| {
            let current = this_maxes.and_then(|m| m.get(&ex.name).copied().flatten());
            let mut pts = series_by_ex.get(&ex.name).cloned().unwrap_or_default();
            if pts.is_empty() {
                if let Some(c) = current {
                    pts.push((today_str.clone(), c));
                }
            }
            let delta_label = if pts.len() >= 2 {
                let first = pts.first().unwrap().1;
                let last = pts.last().unwrap().1;
                let diff = last - first;
                if diff > 0.0 {
                    format!(
                        "{} → {} (+{})",
                        fmt_rounded(first),
                        fmt_rounded(last),
                        fmt_rounded(diff)
                    )
                } else if diff < 0.0 {
                    format!(
                        "{} → {} ({})",
                        fmt_rounded(first),
                        fmt_rounded(last),
                        fmt_rounded(diff)
                    )
                } else {
                    format!("{} (steady)", fmt_rounded(last))
                }
            } else {
                String::new()
            };
            SparkCardView {
                exercise_id: ex.id,
                exercise: ex.name.clone(),
                current_fmt: current
                    .map(fmt_rounded)
                    .unwrap_or_else(|| "unset".to_string()),
                input_value: current.map(fmt_num).unwrap_or_default(),
                delta_label,
                sparkline_svg: render_sparkline_svg(&pts),
            }
        })
        .collect();

    // Personal "Points per Rep" cheat sheet sorted descending
    let mut cheat_items: Vec<(f64, CheatSheetRow)> = scoring
        .active_calisthenics_exercises()
        .into_iter()
        .map(|ex| {
            let bp = base_points.get(&ex.name).copied().unwrap_or(0.0);
            let sc = scalers
                .get(&(athlete_id, ex.name.clone()))
                .copied()
                .flatten();
            let ppr = sc
                .map(|s| points_per_exercise_display(&scoring, bp, s))
                .unwrap_or(-1.0);
            (
                ppr,
                CheatSheetRow {
                    exercise: ex.name.clone(),
                    base_pts_fmt: fmt_num(bp),
                    scaler_fmt: sc
                        .map(|s| format!("{s:.2}x"))
                        .unwrap_or_else(|| "—".to_string()),
                    pts_per_rep_fmt: if ppr >= 0.0 {
                        fmt_num(ppr)
                    } else {
                        "—".to_string()
                    },
                },
            )
        })
        .collect();
    cheat_items.sort_by(|a, b| b.0.total_cmp(&a.0));
    let cheat_sheet = cheat_items.into_iter().map(|(_, row)| row).collect();

    let can_edit = user.is_organizer || user.athlete.as_ref().map(|a| a.id) == Some(athlete_id);

    #[derive(Deserialize)]
    struct BeatMaxQuestRow {
        id: i64,
        name: String,
        points: i64,
    }
    let beat_max_quest = db
        .prepare(
            "SELECT id, name, points FROM quests WHERE is_active = 1 AND LOWER(name) LIKE '%beat%max%' LIMIT 1",
        )
        .all()
        .await?
        .results::<BeatMaxQuestRow>()?
        .into_iter()
        .next();
    let (beat_max_quest_id, beat_max_quest_name, beat_max_quest_points) = match beat_max_quest {
        Some(q) => (Some(q.id), q.name, q.points),
        None => (None, "Beat a Max".to_string(), 1000),
    };

    let half_goal = daily_goal * 0.5;
    let nav = NavContext::load_for_user(db, user, "profiles", Some(&scoring)).await?;
    let tpl = ProfileDetailTemplate {
        nav,
        athlete,
        live_streak,
        best_streak,
        total_sets,
        pts_30d_fmt: fmt_rounded(pts_30d),
        heatmap_svg,
        daily_goal_fmt: fmt_rounded(daily_goal),
        half_goal_fmt: fmt_rounded(half_goal),
        below_half_fmt: fmt_rounded((half_goal - 1.0).max(1.0)),
        below_goal_fmt: fmt_rounded((daily_goal - 1.0).max(1.0)),
        spark_cards,
        cheat_sheet,
        can_edit,
        beaten_exercises,
        beat_max_quest_id,
        beat_max_quest_name,
        beat_max_quest_points,
        flash_msg,
        flash_kind: flash_kind.to_string(),
    };
    render_html(&tpl, 200)
}

pub async fn get_profile_detail(
    db: &D1Database,
    user: &AuthUser,
    id_str: &str,
) -> Result<Response> {
    let athlete_id: i64 = id_str
        .parse()
        .map_err(|_| worker::Error::RustError("Invalid athlete id".into()))?;
    render_profile_detail(db, user, athlete_id, vec![], None, "ok").await
}

pub async fn post_update_maxes(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    let body = req.text().await?;
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();

    let target_id: i64 = form
        .get("athlete_id")
        .and_then(|s| s.parse().ok())
        .or_else(|| user.athlete.as_ref().map(|a| a.id))
        .unwrap_or(0);

    let is_own = user.athlete.as_ref().map(|a| a.id) == Some(target_id);
    if !user.is_organizer && !is_own {
        return render_error(
            Some(user),
            403,
            "Forbidden",
            "You can only update your own max reps.",
        );
    }

    let scoring = load_scoring_config(db).await?;
    let athletes = list_athletes(db, true).await?;
    let Some(athlete) = athletes.iter().find(|a| a.id == target_id) else {
        return render_error(Some(user), 404, "Not Found", "Athlete not found.");
    };

    let current_maxes = get_athlete_maxes(db, std::slice::from_ref(athlete), &scoring).await?;
    let prev_map = &current_maxes[0].maxes;

    let now_iso = now_utc_iso();
    let mut stmts: Vec<D1PreparedStatement> = Vec::new();
    let mut beaten = Vec::new();
    let mut updated_count = 0usize;

    for ex in scoring.active_core_exercises() {
        let key = format!("max_{}", ex.id);
        let raw = form.get(&key).map(|s| s.trim()).unwrap_or("");
        let new_val: Option<f64> = if raw.is_empty() {
            None
        } else {
            match raw.parse::<f64>() {
                Ok(v) if v > 0.0 && v.is_finite() => Some(v),
                _ => {
                    return render_profile_detail(
                        db,
                        user,
                        target_id,
                        vec![],
                        Some(format!(
                            "Invalid max value for {}. Leave blank or enter a positive number.",
                            ex.name
                        )),
                        "error",
                    )
                    .await;
                }
            }
        };

        let old_val = prev_map.get(&ex.name).copied().flatten();
        let changed = match (old_val, new_val) {
            (None, None) => false,
            (Some(a), Some(b)) => (a - b).abs() > 1e-6,
            _ => true,
        };

        if changed {
            updated_count += 1;
            stmts.push(
                db.prepare(
                    "INSERT INTO athlete_maxes (athlete_id, exercise, max_reps, updated_at) \
                     VALUES (?1, ?2, ?3, ?4) \
                     ON CONFLICT(athlete_id, exercise) DO UPDATE SET max_reps = ?3, updated_at = ?4",
                )
                .bind(&[
                    JsValue::from_f64(target_id as f64),
                    JsValue::from_str(&ex.name),
                    opt_f64_js(new_val),
                    JsValue::from_str(&now_iso),
                ])?,
            );

            let log_val = new_val.unwrap_or(0.0);
            stmts.push(
                db.prepare(
                    "INSERT INTO max_logs (athlete_id, exercise, max_reps, logged_at) VALUES (?1, ?2, ?3, ?4)",
                )
                .bind(&[
                    JsValue::from_f64(target_id as f64),
                    JsValue::from_str(&ex.name),
                    JsValue::from_f64(log_val),
                    JsValue::from_str(&now_iso),
                ])?,
            );
            if let (Some(ov), Some(nv)) = (old_val, new_val) {
                if nv > ov {
                    beaten.push(format!(
                        "{} ({} → {})",
                        ex.name,
                        fmt_rounded(ov),
                        fmt_rounded(nv)
                    ));
                }
            }
        }
    }

    if !stmts.is_empty() {
        db.batch(stmts).await?;
    }

    let flash = if updated_count == 0 {
        "No changes detected.".to_string()
    } else {
        format!(
            "Updated {} max(es) for {}.",
            updated_count, athlete.display_name
        )
    };

    render_profile_detail(db, user, target_id, beaten, Some(flash), "ok").await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_recorded_rollovers_ignores_imported_watermark() {
        let rollovers = vec![
            RolloverWinnerRow {
                tournament_date: "2026-12-15".into(),
                winner_athlete_ids: "[]".into(),
                winner_points: 0.0,
                scores_snapshot_json: r#"{"imported": true}"#.into(),
                streak_processed_at: None,
            },
            RolloverWinnerRow {
                tournament_date: "2026-12-16".into(),
                winner_athlete_ids: "[2]".into(),
                winner_points: 710.0,
                scores_snapshot_json: r#"[{"athlete_id":2,"points":710.0,"winner":true}]"#.into(),
                streak_processed_at: Some("2026-12-17T00:05:00Z".into()),
            },
            RolloverWinnerRow {
                tournament_date: "2026-12-17".into(),
                winner_athlete_ids: "[]".into(),
                winner_points: 0.0,
                scores_snapshot_json: r#"[{"athlete_id":1,"points":0.0,"winner":false}]"#.into(),
                streak_processed_at: Some("2026-12-18T00:05:00Z".into()),
            },
        ];

        let (recorded, wins) = parse_recorded_rollovers(rollovers);
        assert!(!recorded.contains("2026-12-15"));
        assert!(recorded.contains("2026-12-16"));
        assert!(recorded.contains("2026-12-17"));
        assert!(wins.get(&2).unwrap().contains("2026-12-16"));
        assert!(!wins.contains_key(&1));
    }

    #[test]
    fn test_settled_snapshot_pairs_excludes_unsettled_2130_row_while_preserving_win() {
        let rollovers = vec![
            RolloverWinnerRow {
                tournament_date: "2026-12-17".into(),
                winner_athlete_ids: "[]".into(),
                winner_points: 0.0,
                scores_snapshot_json:
                    r#"[{"athlete_id":1,"display_name":"Seb","points":520.0,"goal_met":true,"winner":false}]"#
                        .into(),
                streak_processed_at: Some("2026-12-18T00:05:00Z".into()),
            },
            RolloverWinnerRow {
                tournament_date: "2026-12-18".into(),
                winner_athlete_ids: "[1]".into(),
                winner_points: 300.0,
                scores_snapshot_json:
                    r#"[{"athlete_id":1,"display_name":"Seb","points":300.0,"goal_met":false,"winner":true}]"#
                        .into(),
                streak_processed_at: None,
            },
        ];

        let pairs = settled_snapshot_pairs(&rollovers);
        let live_points = HashMap::from([
            ((1_i64, "2026-12-17".to_string()), 510.0),
            ((1_i64, "2026-12-18".to_string()), 600.0),
        ]);
        let summaries = merge_rollover_snapshots(&live_points, &pairs, 500.0);

        let seb_days = summaries.get(&1).unwrap();
        assert!((seb_days["2026-12-17"].points - 520.0).abs() < 1e-6);
        assert!(seb_days["2026-12-17"].goal_met);
        assert!(
            (seb_days["2026-12-18"].points - 600.0).abs() < 1e-6,
            "unsettled 21:30 snapshot must not overwrite live 600.0 points (got {})",
            seb_days["2026-12-18"].points
        );
        assert!(seb_days["2026-12-18"].goal_met);

        let (recorded, wins) = parse_recorded_rollovers(rollovers);
        assert!(recorded.contains("2026-12-18"));
        assert!(wins.get(&1).unwrap().contains("2026-12-18"));
    }

    #[test]
    fn test_merge_inferred_past_wins_respects_recorded_today_and_ties() {
        let mut daily_pts_by_date: HashMap<String, HashMap<i64, f64>> = HashMap::new();
        // Pre-import day with clear winner (athlete 1)
        daily_pts_by_date.insert("2026-12-14".into(), HashMap::from([(1, 900.0), (2, 700.0)]));
        // Imported watermark date (not in recorded_dates) with tie between 1 and 3
        daily_pts_by_date.insert(
            "2026-12-15".into(),
            HashMap::from([(1, 800.0), (3, 800.0), (2, 500.0)]),
        );
        // Authoritative rollover date: should NOT be overwritten even if recomputed scores differ
        daily_pts_by_date.insert("2026-12-16".into(), HashMap::from([(1, 999.0), (2, 710.0)]));
        // Today: live day must NEVER be marked as a win
        daily_pts_by_date.insert("2026-12-17".into(), HashMap::from([(1, 1200.0)]));

        let recorded_dates = HashSet::from(["2026-12-16".to_string()]);
        let mut win_dates_by_aid: HashMap<i64, HashSet<String>> =
            HashMap::from([(2, HashSet::from(["2026-12-16".to_string()]))]);

        merge_inferred_past_wins(
            &daily_pts_by_date,
            &recorded_dates,
            "2026-12-17",
            &mut win_dates_by_aid,
        );

        let w1 = win_dates_by_aid.get(&1).unwrap();
        assert!(w1.contains("2026-12-14"));
        assert!(w1.contains("2026-12-15"));
        assert!(!w1.contains("2026-12-16"));
        assert!(!w1.contains("2026-12-17"));

        let w2 = win_dates_by_aid.get(&2).unwrap();
        assert!(w2.contains("2026-12-16"));
        assert_eq!(w2.len(), 1);

        let w3 = win_dates_by_aid.get(&3).unwrap();
        assert!(w3.contains("2026-12-15"));
        assert_eq!(w3.len(), 1);
    }
}

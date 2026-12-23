use crate::db::{
    compute_day_points_by_athlete, compute_win_eligible_day_points_by_athlete, get_athlete_maxes,
    get_logs_for_date, list_athletes, load_scoring_config, next_ymd, now_utc_iso, opt_str_js,
    today_berlin, yesterday_berlin, ActivityLogRow, AthleteRow,
};
use crate::history::{
    load_all_max_logs, load_first_activity_dates, load_maxes_for_date, maxes_for_date, MaxLogEvent,
};
use crate::push::{
    build_sniper_copy, build_streak_reminder_copy, build_winner_copy, detect_sniper_targets,
    enqueue_push_jobs, list_subscriptions_for_athletes, load_notification_template_for_kind,
    load_notification_templates, load_vapid_config, NotificationCopy, NotificationKind,
    NotificationTemplates, PushJob, SNIPER_MAX_GAP_POINTS, SNIPER_NOTIFICATION_TTL_SECS,
};
use chrono::{DateTime, NaiveDate, Timelike, Utc};
use chrono_tz::Europe::Berlin;
use fitness_scoring::{AthleteMaxes, ScoringConfig, STREAK_REPAIR_POINTS};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use wasm_bindgen::JsValue;
use worker::{D1Database, D1PreparedStatement, Env, Result};

pub const CRON_MIDNIGHT_STREAKS: &str = "5 * * * *";
pub const CRON_DAILY_WIN: &str = "30 19,20,21 * * *";

const DAILY_NOTIFICATION_TTL_SECS: u32 = 3 * 3600;

#[derive(Debug, Clone, PartialEq)]
struct RolloverStreakTransition {
    new_streak: i64,
    new_repairable_streak: i64,
    new_repair_expires_date: Option<String>,
    repaired_from_streak: Option<i64>,
}

fn compute_athlete_rollover_streak(
    current_streak: i64,
    repairable_streak: i64,
    repair_expires_date: Option<&str>,
    tournament_date: &str,
    next_date: &str,
    points: f64,
    daily_goal: f64,
) -> RolloverStreakTransition {
    if repairable_streak > 0
        && repair_expires_date == Some(tournament_date)
        && points >= STREAK_REPAIR_POINTS
    {
        return RolloverStreakTransition {
            new_streak: repairable_streak + 2,
            new_repairable_streak: 0,
            new_repair_expires_date: None,
            repaired_from_streak: Some(repairable_streak),
        };
    }
    if points >= daily_goal {
        return RolloverStreakTransition {
            new_streak: current_streak + 1,
            new_repairable_streak: 0,
            new_repair_expires_date: None,
            repaired_from_streak: None,
        };
    }
    if current_streak > 0 {
        return RolloverStreakTransition {
            new_streak: 0,
            new_repairable_streak: current_streak,
            new_repair_expires_date: Some(next_date.to_string()),
            repaired_from_streak: None,
        };
    }
    RolloverStreakTransition {
        new_streak: 0,
        new_repairable_streak: 0,
        new_repair_expires_date: None,
        repaired_from_streak: None,
    }
}

#[derive(Debug, Clone, PartialEq)]
struct AthleteRolloverOutcome {
    athlete_id: i64,
    display_name: String,
    current_streak: i64,
    new_streak: i64,
    new_repairable_streak: i64,
    new_repair_expires_date: Option<String>,
    repaired_from_streak: Option<i64>,
    points: f64,
    goal_met: bool,
    is_winner: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct RolloverPlan {
    max_points: f64,
    winner_ids: Vec<i64>,
    winner_names: Vec<String>,
    goals_met_count: usize,
    outcomes: Vec<AthleteRolloverOutcome>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PlannedNotification {
    athlete_id: i64,
    copy: NotificationCopy,
}

pub fn is_berlin_win_cutoff_reached(now_utc: DateTime<Utc>) -> bool {
    let berlin = now_utc.with_timezone(&Berlin);
    let hour = berlin.hour();
    let minute = berlin.minute();
    hour > 21 || (hour == 21 && minute >= 30)
}

pub fn is_berlin_sniper_window(now_utc: DateTime<Utc>) -> bool {
    let berlin = now_utc.with_timezone(&Berlin);
    berlin.hour() == 21 && berlin.minute() < 30
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SnapshotEntry {
    pub athlete_id: i64,
    pub display_name: String,
    pub points: f64,
    pub goal_met: bool,
    pub winner: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streak_before: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streak_after: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repaired_from_streak: Option<i64>,
}

/// Returns true if `scores_snapshot_json` is a synthetic pre-import watermark (`{"imported": true}`).
pub fn is_imported_watermark_json(snapshot_json: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(snapshot_json)
        .ok()
        .and_then(|v| v.get("imported").and_then(|b| b.as_bool()))
        .unwrap_or(false)
}

fn compute_rollover_plan_with_win_points_for_date(
    athletes: &[AthleteRow],
    goal_points_by_id: &HashMap<i64, f64>,
    win_points_by_id: &HashMap<i64, f64>,
    daily_goal: f64,
    tournament_date: &str,
) -> RolloverPlan {
    let max_points = athletes
        .iter()
        .map(|a| win_points_by_id.get(&a.id).copied().unwrap_or(0.0))
        .fold(0.0_f64, f64::max);

    let winner_ids: Vec<i64> = if max_points > 0.0 {
        athletes
            .iter()
            .filter(|a| {
                (win_points_by_id.get(&a.id).copied().unwrap_or(0.0) - max_points).abs() < 1e-6
            })
            .map(|a| a.id)
            .collect()
    } else {
        vec![]
    };

    let winner_names: Vec<String> = athletes
        .iter()
        .filter(|a| winner_ids.contains(&a.id))
        .map(|a| a.display_name.clone())
        .collect();

    let next_date = next_ymd(tournament_date);
    let mut goals_met_count = 0usize;
    let mut outcomes = Vec::with_capacity(athletes.len());

    for a in athletes {
        let pts = goal_points_by_id.get(&a.id).copied().unwrap_or(0.0);
        let goal_met = pts >= daily_goal;
        if goal_met {
            goals_met_count += 1;
        }
        let tr = compute_athlete_rollover_streak(
            a.current_streak,
            a.repairable_streak,
            a.repair_expires_date.as_deref(),
            tournament_date,
            &next_date,
            pts,
            daily_goal,
        );
        let is_winner = winner_ids.contains(&a.id);
        outcomes.push(AthleteRolloverOutcome {
            athlete_id: a.id,
            display_name: a.display_name.clone(),
            current_streak: a.current_streak,
            new_streak: tr.new_streak,
            new_repairable_streak: tr.new_repairable_streak,
            new_repair_expires_date: tr.new_repair_expires_date,
            repaired_from_streak: tr.repaired_from_streak,
            points: pts,
            goal_met,
            is_winner,
        });
    }

    RolloverPlan {
        max_points,
        winner_ids,
        winner_names,
        goals_met_count,
        outcomes,
    }
}

#[cfg(test)]
fn compute_rollover_plan_with_win_points(
    athletes: &[AthleteRow],
    goal_points_by_id: &HashMap<i64, f64>,
    win_points_by_id: &HashMap<i64, f64>,
    daily_goal: f64,
) -> RolloverPlan {
    compute_rollover_plan_with_win_points_for_date(
        athletes,
        goal_points_by_id,
        win_points_by_id,
        daily_goal,
        "2026-12-20",
    )
}

#[cfg(test)]
fn compute_rollover_plan(
    athletes: &[AthleteRow],
    points_by_id: &HashMap<i64, f64>,
    daily_goal: f64,
) -> RolloverPlan {
    compute_rollover_plan_with_win_points(athletes, points_by_id, points_by_id, daily_goal)
}

/// Build per-athlete 21:30 push notification plans:
/// - Winners get a winner notification (combined with streak reminder if also `< daily_goal`).
/// - Non-winners with `< daily_goal` get a rotating streak reminder.
fn build_daily_win_notifications(
    plan: &RolloverPlan,
    tournament_date: &str,
    daily_goal: f64,
    templates: &NotificationTemplates,
) -> Vec<PlannedNotification> {
    let mut out = Vec::new();
    for o in &plan.outcomes {
        if o.is_winner {
            let co_winners: Vec<String> = plan
                .outcomes
                .iter()
                .filter(|other| other.is_winner && other.athlete_id != o.athlete_id)
                .map(|other| other.display_name.clone())
                .collect();
            let copy = build_winner_copy(
                tournament_date,
                o.athlete_id,
                o.points,
                daily_goal,
                o.current_streak,
                &co_winners,
                o.goal_met,
                templates,
            );
            out.push(PlannedNotification {
                athlete_id: o.athlete_id,
                copy,
            });
        } else if !o.goal_met {
            let copy = build_streak_reminder_copy(
                tournament_date,
                o.athlete_id,
                o.points,
                daily_goal,
                o.current_streak,
                templates,
            );
            out.push(PlannedNotification {
                athlete_id: o.athlete_id,
                copy,
            });
        }
    }
    out
}

#[derive(Debug, Serialize)]
pub struct DailyWinSummary {
    pub tournament_date: String,
    pub already_processed: bool,
    pub winner_names: Vec<String>,
    pub winner_points: f64,
    pub notifications_queued: usize,
}

#[derive(Debug, Serialize)]
pub struct RolloverSummary {
    pub tournament_date: String,
    pub already_processed: bool,
    pub win_was_already_settled: bool,
    pub winner_names: Vec<String>,
    pub winner_points: f64,
    pub goals_met_count: usize,
}

#[derive(Deserialize)]
struct RolloverStatusRow {
    #[allow(dead_code)]
    tournament_date: String,
    winner_athlete_ids: String,
    win_processed_at: Option<String>,
    streak_processed_at: Option<String>,
    sniper_processed_at: Option<String>,
}

async fn load_rollover_status(
    db: &D1Database,
    tournament_date: &str,
) -> Result<Option<RolloverStatusRow>> {
    let rows = db
        .prepare(
            "SELECT tournament_date, winner_athlete_ids, win_processed_at, streak_processed_at, sniper_processed_at \
             FROM daily_rollovers WHERE tournament_date = ?1 LIMIT 1",
        )
        .bind(&[JsValue::from_str(tournament_date)])?
        .all()
        .await?
        .results::<RolloverStatusRow>()?;
    Ok(rows.into_iter().next())
}

fn snapshot_json_for_plan(plan: &RolloverPlan, include_streaks: bool) -> Result<String> {
    let snapshot: Vec<SnapshotEntry> = plan
        .outcomes
        .iter()
        .map(|o| SnapshotEntry {
            athlete_id: o.athlete_id,
            display_name: o.display_name.clone(),
            points: o.points,
            goal_met: o.goal_met,
            winner: o.is_winner,
            streak_before: include_streaks.then_some(o.current_streak),
            streak_after: include_streaks.then_some(o.new_streak),
            repaired_from_streak: include_streaks.then_some(o.repaired_from_streak).flatten(),
        })
        .collect();
    serde_json::to_string(&snapshot).map_err(|e| worker::Error::RustError(e.to_string()))
}

async fn prepare_rollover_plan_for_date(
    db: &D1Database,
    tournament_date: &str,
) -> Result<(f64, RolloverPlan)> {
    let scoring = load_scoring_config(db).await?;
    let today = today_berlin();
    let maxes = load_maxes_for_date(db, tournament_date, &today, &scoring).await?;
    let logs = get_logs_for_date(db, tournament_date).await?;
    let goal_points_by_id = compute_day_points_by_athlete(&logs, &maxes, &scoring);
    let win_points_by_id = compute_win_eligible_day_points_by_athlete(&logs, &maxes, &scoring);
    let athletes = if tournament_date < today.as_str() {
        list_athletes(db, false)
            .await?
            .into_iter()
            .filter(|a| {
                a.is_active == 1 || goal_points_by_id.get(&a.id).copied().unwrap_or(0.0) > 0.0
            })
            .collect()
    } else {
        list_athletes(db, true).await?
    };
    let daily_goal = scoring.settings.daily_goal_points;
    let plan = compute_rollover_plan_with_win_points_for_date(
        &athletes,
        &goal_points_by_id,
        &win_points_by_id,
        daily_goal,
        tournament_date,
    );
    Ok((daily_goal, plan))
}

/// Idempotently settle the 21:30 daily win for `tournament_date` and optionally enqueue
/// PWA Web Push notifications (winner + streak reminders for everyone `< daily_goal`).
pub async fn run_daily_win_for_date(
    env_opt: Option<&Env>,
    db: &D1Database,
    tournament_date: &str,
    send_notifications: bool,
) -> Result<DailyWinSummary> {
    if let Some(existing) = load_rollover_status(db, tournament_date).await? {
        if existing.win_processed_at.is_some() {
            return Ok(DailyWinSummary {
                tournament_date: tournament_date.to_string(),
                already_processed: true,
                winner_names: vec![],
                winner_points: 0.0,
                notifications_queued: 0,
            });
        }
    }

    let (daily_goal, plan) = prepare_rollover_plan_for_date(db, tournament_date).await?;

    let mut stmts: Vec<D1PreparedStatement> = Vec::new();
    for &wid in &plan.winner_ids {
        stmts.push(
            db.prepare("UPDATE athletes SET wins = wins + 1 WHERE id = ?1")
                .bind(&[JsValue::from_f64(wid as f64)])?,
        );
    }

    let winner_ids_json = serde_json::to_string(&plan.winner_ids)
        .map_err(|e| worker::Error::RustError(e.to_string()))?;
    let snapshot_json = snapshot_json_for_plan(&plan, false)?;
    let processed_at = now_utc_iso();

    stmts.push(
        db.prepare(
            "INSERT INTO daily_rollovers \
             (tournament_date, winner_athlete_ids, winner_points, scores_snapshot_json, processed_at, win_processed_at, streak_processed_at, win_scores_snapshot_json) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?5, NULL, ?4) \
             ON CONFLICT(tournament_date) DO UPDATE SET \
               winner_athlete_ids = excluded.winner_athlete_ids, \
               winner_points = excluded.winner_points, \
               scores_snapshot_json = CASE WHEN daily_rollovers.streak_processed_at IS NULL THEN excluded.scores_snapshot_json ELSE daily_rollovers.scores_snapshot_json END, \
               processed_at = CASE WHEN daily_rollovers.streak_processed_at IS NULL THEN excluded.processed_at ELSE daily_rollovers.processed_at END, \
               win_processed_at = excluded.win_processed_at, \
               win_scores_snapshot_json = excluded.win_scores_snapshot_json",
        )
        .bind(&[
            JsValue::from_str(tournament_date),
            JsValue::from_str(&winner_ids_json),
            JsValue::from_f64(plan.max_points),
            JsValue::from_str(&snapshot_json),
            JsValue::from_str(&processed_at),
        ])?,
    );

    db.batch(stmts).await?;

    let mut notifications_queued = 0usize;
    if send_notifications {
        if let Some(env) = env_opt {
            if load_vapid_config(env).is_none() {
                worker::console_log!(
                    "Daily win settled for {}, skipping push dispatch (VAPID secrets not configured)",
                    tournament_date
                );
            } else {
                let templates = load_notification_templates(db).await.unwrap_or_default();
                let planned =
                    build_daily_win_notifications(&plan, tournament_date, daily_goal, &templates);
                let target_ids: Vec<i64> = planned.iter().map(|p| p.athlete_id).collect();
                let copy_by_aid: HashMap<i64, NotificationCopy> = planned
                    .into_iter()
                    .map(|p| (p.athlete_id, p.copy))
                    .collect();

                match list_subscriptions_for_athletes(db, &target_ids).await {
                    Ok(subs) => {
                        let jobs: Vec<PushJob> = subs
                            .into_iter()
                            .filter_map(|sub| {
                                let copy = copy_by_aid.get(&sub.athlete_id)?;
                                Some(PushJob {
                                    subscription_id: sub.id,
                                    athlete_id: sub.athlete_id,
                                    endpoint: sub.endpoint,
                                    p256dh: sub.p256dh,
                                    auth: sub.auth,
                                    title: copy.title.clone(),
                                    body: copy.body.clone(),
                                    url: copy.url.clone(),
                                    tag: copy.tag.clone(),
                                    ttl_secs: DAILY_NOTIFICATION_TTL_SECS,
                                    urgency: copy.urgency.to_string(),
                                    badge: copy.badge,
                                })
                            })
                            .collect();

                        match enqueue_push_jobs(env, jobs).await {
                            Ok(n) => notifications_queued = n,
                            Err(err) => {
                                worker::console_error!(
                                    "Failed to enqueue daily win push notifications for {}: {:?}",
                                    tournament_date,
                                    err
                                );
                            }
                        }
                    }
                    Err(err) => {
                        worker::console_error!(
                            "Failed to load push subscriptions for {}: {:?}",
                            tournament_date,
                            err
                        );
                    }
                }
            }
        }
    }

    Ok(DailyWinSummary {
        tournament_date: tournament_date.to_string(),
        already_processed: false,
        winner_names: plan.winner_names,
        winner_points: plan.max_points,
        notifications_queued,
    })
}

/// Idempotently compute midnight daily goals met and streaks for `tournament_date`.
/// Preserves the 21:30 daily winner if `win_processed_at` was already set; falls back
/// to settling the daily win too if the 21:30 job was missed for that date.
pub async fn run_streak_rollover_for_date(
    db: &D1Database,
    tournament_date: &str,
) -> Result<RolloverSummary> {
    let existing = load_rollover_status(db, tournament_date).await?;
    if existing
        .as_ref()
        .and_then(|r| r.streak_processed_at.as_deref())
        .is_some()
    {
        return Ok(RolloverSummary {
            tournament_date: tournament_date.to_string(),
            already_processed: true,
            win_was_already_settled: true,
            winner_names: vec![],
            winner_points: 0.0,
            goals_met_count: 0,
        });
    }

    let win_already_settled = existing
        .as_ref()
        .and_then(|r| r.win_processed_at.as_deref())
        .is_some();

    let (_, mut plan) = prepare_rollover_plan_for_date(db, tournament_date).await?;

    if win_already_settled {
        let settled_winner_ids: Vec<i64> = existing
            .as_ref()
            .and_then(|r| serde_json::from_str(&r.winner_athlete_ids).ok())
            .unwrap_or_default();
        for o in &mut plan.outcomes {
            o.is_winner = settled_winner_ids.contains(&o.athlete_id);
        }
    }

    let mut stmts: Vec<D1PreparedStatement> = Vec::new();
    let processed_at = now_utc_iso();
    let snapshot_json = snapshot_json_for_plan(&plan, true)?;

    if win_already_settled {
        for o in &plan.outcomes {
            if o.goal_met {
                stmts.push(
                    db.prepare(
                        "UPDATE athletes SET daily_goals_met = daily_goals_met + 1, current_streak = ?1, best_streak = MAX(best_streak, ?1), repairable_streak = ?2, repair_expires_date = ?3 WHERE id = ?4",
                    )
                    .bind(&[
                        JsValue::from_f64(o.new_streak as f64),
                        JsValue::from_f64(o.new_repairable_streak as f64),
                        opt_str_js(o.new_repair_expires_date.as_deref()),
                        JsValue::from_f64(o.athlete_id as f64),
                    ])?,
                );
            } else {
                stmts.push(
                    db.prepare(
                        "UPDATE athletes SET current_streak = 0, repairable_streak = ?1, repair_expires_date = ?2 WHERE id = ?3",
                    )
                    .bind(&[
                        JsValue::from_f64(o.new_repairable_streak as f64),
                        opt_str_js(o.new_repair_expires_date.as_deref()),
                        JsValue::from_f64(o.athlete_id as f64),
                    ])?,
                );
            }
        }

        stmts.push(
            db.prepare(
                "UPDATE daily_rollovers SET scores_snapshot_json = ?1, processed_at = ?2, streak_processed_at = ?2 WHERE tournament_date = ?3",
            )
            .bind(&[
                JsValue::from_str(&snapshot_json),
                JsValue::from_str(&processed_at),
                JsValue::from_str(tournament_date),
            ])?,
        );
    } else {
        for o in &plan.outcomes {
            let win_inc = if o.is_winner { 1 } else { 0 };
            if o.goal_met {
                stmts.push(
                    db.prepare(
                        "UPDATE athletes SET wins = wins + ?1, daily_goals_met = daily_goals_met + 1, current_streak = ?2, best_streak = MAX(best_streak, ?2), repairable_streak = ?3, repair_expires_date = ?4 WHERE id = ?5",
                    )
                    .bind(&[
                        JsValue::from_f64(win_inc as f64),
                        JsValue::from_f64(o.new_streak as f64),
                        JsValue::from_f64(o.new_repairable_streak as f64),
                        opt_str_js(o.new_repair_expires_date.as_deref()),
                        JsValue::from_f64(o.athlete_id as f64),
                    ])?,
                );
            } else {
                stmts.push(
                    db.prepare(
                        "UPDATE athletes SET wins = wins + ?1, current_streak = 0, repairable_streak = ?2, repair_expires_date = ?3 WHERE id = ?4",
                    )
                    .bind(&[
                        JsValue::from_f64(win_inc as f64),
                        JsValue::from_f64(o.new_repairable_streak as f64),
                        opt_str_js(o.new_repair_expires_date.as_deref()),
                        JsValue::from_f64(o.athlete_id as f64),
                    ])?,
                );
            }
        }

        let winner_ids_json = serde_json::to_string(&plan.winner_ids)
            .map_err(|e| worker::Error::RustError(e.to_string()))?;

        stmts.push(
            db.prepare(
                "INSERT INTO daily_rollovers \
                 (tournament_date, winner_athlete_ids, winner_points, scores_snapshot_json, processed_at, win_processed_at, streak_processed_at, win_scores_snapshot_json) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?5, ?4) \
                 ON CONFLICT(tournament_date) DO UPDATE SET \
                   winner_athlete_ids = excluded.winner_athlete_ids, \
                   winner_points = excluded.winner_points, \
                   scores_snapshot_json = excluded.scores_snapshot_json, \
                   processed_at = excluded.processed_at, \
                   win_processed_at = excluded.win_processed_at, \
                   streak_processed_at = excluded.streak_processed_at, \
                   win_scores_snapshot_json = excluded.win_scores_snapshot_json",
            )
            .bind(&[
                JsValue::from_str(tournament_date),
                JsValue::from_str(&winner_ids_json),
                JsValue::from_f64(plan.max_points),
                JsValue::from_str(&snapshot_json),
                JsValue::from_str(&processed_at),
            ])?,
        );
    }

    // Also prune expired sessions opportunistically
    stmts.push(
        db.prepare("DELETE FROM sessions WHERE expires_at <= ?1")
            .bind(&[JsValue::from_str(&processed_at)])?,
    );

    db.batch(stmts).await?;

    Ok(RolloverSummary {
        tournament_date: tournament_date.to_string(),
        already_processed: false,
        win_was_already_settled: win_already_settled,
        winner_names: if win_already_settled {
            vec![]
        } else {
            plan.winner_names
        },
        winner_points: if win_already_settled {
            0.0
        } else {
            plan.max_points
        },
        goals_met_count: plan.goals_met_count,
    })
}

pub async fn run_scheduled_daily_win(env: &Env, db: &D1Database) -> Result<()> {
    let now = Utc::now();
    if !is_berlin_win_cutoff_reached(now) {
        worker::console_log!(
            "Daily win cron skipped (Berlin local time before 21:30): {}",
            now.with_timezone(&Berlin).format("%Y-%m-%d %H:%M")
        );
        return Ok(());
    }
    let target = today_berlin();
    let summary = run_daily_win_for_date(Some(env), db, &target, true).await?;
    worker::console_log!(
        "Daily win check for {}: already_processed={}, winners={:?}, points={:.2}, push_queued={}",
        summary.tournament_date,
        summary.already_processed,
        summary.winner_names,
        summary.winner_points,
        summary.notifications_queued
    );
    Ok(())
}

pub async fn run_scheduled_streak_rollover(db: &D1Database) -> Result<()> {
    let target = yesterday_berlin();
    let summary = run_streak_rollover_for_date(db, &target).await?;
    worker::console_log!(
        "Midnight rollover check for {}: already_processed={}, win_pre_settled={}, fallback_winners={:?}, goals_met={}",
        summary.tournament_date,
        summary.already_processed,
        summary.win_was_already_settled,
        summary.winner_names,
        summary.goals_met_count
    );
    Ok(())
}

fn most_logged_calisthenics_exercise_for_athlete(
    logs: &[ActivityLogRow],
    athlete_id: i64,
    scoring: &ScoringConfig,
) -> Option<String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for log in logs {
        if log.athlete_id != athlete_id || log.entry_type != "exercise" || log.is_retroactive != 0 {
            continue;
        }
        let is_active_cali = scoring.exercises.iter().any(|e| {
            e.is_active && e.name == log.item_name && !scoring.is_machine_exercise(&e.name)
        });
        if is_active_cali {
            *counts.entry(log.item_name.as_str()).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(name, _)| name.to_string())
}

async fn mark_sniper_processed(db: &D1Database, tournament_date: &str) -> Result<()> {
    let processed_at = now_utc_iso();
    db.prepare(
        "INSERT INTO daily_rollovers \
         (tournament_date, winner_athlete_ids, winner_points, scores_snapshot_json, processed_at, win_processed_at, streak_processed_at, win_scores_snapshot_json, sniper_processed_at) \
         VALUES (?1, '[]', 0, '{\"sniper_only\":true}', ?2, NULL, NULL, NULL, ?2) \
         ON CONFLICT(tournament_date) DO UPDATE SET sniper_processed_at = excluded.sniper_processed_at",
    )
    .bind(&[JsValue::from_str(tournament_date), JsValue::from_str(&processed_at)])?
    .run()
    .await?;
    Ok(())
}

/// Dispatch the 21:05 Berlin pre-cutoff sniper push to #2 and #3 trailing #1 by `<= 500` pts.
/// Reuses the existing hourly `"5 * * * *"` cron trigger and writes `sniper_processed_at`
/// once per day for DST/retry idempotency.
pub async fn run_scheduled_sniper_push(env: &Env, db: &D1Database) -> Result<usize> {
    let now = Utc::now();
    if !is_berlin_sniper_window(now) {
        return Ok(0);
    }
    if load_vapid_config(env).is_none() {
        return Ok(0);
    }

    let today = today_berlin();
    if let Some(existing) = load_rollover_status(db, &today).await? {
        if existing.win_processed_at.is_some() || existing.sniper_processed_at.is_some() {
            return Ok(0);
        }
    }

    let scoring = load_scoring_config(db).await?;
    let active_athletes = list_athletes(db, true).await?;
    let athlete_maxes = get_athlete_maxes(db, &active_athletes, &scoring).await?;
    let logs = get_logs_for_date(db, &today).await?;
    let win_points_by_id =
        compute_win_eligible_day_points_by_athlete(&logs, &athlete_maxes, &scoring);
    let total_points_by_id = compute_day_points_by_athlete(&logs, &athlete_maxes, &scoring);

    let targets = detect_sniper_targets(&win_points_by_id, SNIPER_MAX_GAP_POINTS);
    if targets.is_empty() {
        mark_sniper_processed(db, &today).await?;
        worker::console_log!("Sniper push check for {}: no targets within 500 pts", today);
        return Ok(0);
    }

    let leader_id = win_points_by_id
        .iter()
        .filter(|(_, &pts)| pts > 1e-6)
        .max_by(|a, b| a.1.total_cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(&id, _)| id);
    let leader_name = leader_id
        .and_then(|lid| active_athletes.iter().find(|a| a.id == lid))
        .map(|a| a.display_name.as_str())
        .unwrap_or("the leader");

    let target_ids: Vec<i64> = targets.iter().map(|t| t.athlete_id).collect();
    let subs = list_subscriptions_for_athletes(db, &target_ids).await?;
    if subs.is_empty() {
        mark_sniper_processed(db, &today).await?;
        return Ok(0);
    }

    let templates = load_notification_template_for_kind(db, NotificationKind::Sniper)
        .await
        .unwrap_or_default();
    let standard_mods = vec!["Standard".to_string()];
    let daily_goal = scoring.settings.daily_goal_points;
    let copy_by_aid: HashMap<i64, NotificationCopy> = targets
        .iter()
        .map(|t| {
            let total_pts = total_points_by_id
                .get(&t.athlete_id)
                .copied()
                .unwrap_or(0.0);
            let goal_met = total_pts >= daily_goal;
            let needed = (t.gap_points.floor() + 1.0).max(1.0);
            let fav_ex =
                most_logged_calisthenics_exercise_for_athlete(&logs, t.athlete_id, &scoring);
            let hint_owned = fav_ex.and_then(|ex| {
                let reps = fitness_scoring::reps_needed_for_points(
                    &scoring,
                    t.athlete_id,
                    &ex,
                    &standard_mods,
                    0.0,
                    needed,
                    &athlete_maxes,
                )?;
                (reps <= 500).then_some((ex, reps))
            });
            let hint_ref = hint_owned.as_ref().map(|(ex, r)| (ex.as_str(), *r));
            let copy = build_sniper_copy(&today, t, leader_name, goal_met, hint_ref, &templates);
            (t.athlete_id, copy)
        })
        .collect();

    let jobs: Vec<PushJob> = subs
        .into_iter()
        .filter_map(|sub| {
            let copy = copy_by_aid.get(&sub.athlete_id)?;
            Some(PushJob {
                subscription_id: sub.id,
                athlete_id: sub.athlete_id,
                endpoint: sub.endpoint,
                p256dh: sub.p256dh,
                auth: sub.auth,
                title: copy.title.clone(),
                body: copy.body.clone(),
                url: copy.url.clone(),
                tag: copy.tag.clone(),
                ttl_secs: SNIPER_NOTIFICATION_TTL_SECS,
                urgency: copy.urgency.to_string(),
                badge: copy.badge,
            })
        })
        .collect();

    mark_sniper_processed(db, &today).await?;
    let queued = enqueue_push_jobs(env, jobs).await?;
    worker::console_log!(
        "Sniper push dispatched for {}: targets={}, push_queued={}",
        today,
        targets.len(),
        queued
    );
    Ok(queued)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconcileAthleteDelta {
    pub athlete_id: i64,
    pub display_name: String,
    pub goals_delta: i64,
    pub old_streak: i64,
    pub new_streak: i64,
    pub streak_updated: bool,
    pub baseline_unknown: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ReconcileReport {
    pub unsettled_past_dates: Vec<String>,
    pub athlete_deltas: Vec<ReconcileAthleteDelta>,
}

impl ReconcileReport {
    pub fn format_note(&self) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();
        for d in &self.athlete_deltas {
            if d.goals_delta != 0 || d.streak_updated {
                let goal_str = if d.goals_delta > 0 {
                    format!("+{} goal", d.goals_delta)
                } else if d.goals_delta < 0 {
                    format!("{} goal", d.goals_delta)
                } else {
                    "goals unchanged".to_string()
                };
                if d.streak_updated {
                    let warn = if d.baseline_unknown {
                        " (pre-migration baseline missing — verify streak in /admin)"
                    } else {
                        ""
                    };
                    parts.push(format!(
                        "{}: {}, streak {} → {}{}",
                        d.display_name, goal_str, d.old_streak, d.new_streak, warn
                    ));
                } else {
                    parts.push(format!("{}: {}", d.display_name, goal_str));
                }
            }
        }
        if !self.unsettled_past_dates.is_empty() {
            parts.push(format!(
                "pre-import date(s) {} updated in logs & heatmap (adjust historical streak/goals in /admin if needed)",
                self.unsettled_past_dates.join(", ")
            ));
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(" · "))
        }
    }
}

#[derive(Debug, Clone)]
struct TimelineReconcileOutput {
    updated_snapshots: Vec<(String, Vec<SnapshotEntry>)>,
    athlete_updates: Vec<(i64, i64, i64)>, // (athlete_id, new_daily_goals_met, new_current_streak)
    athlete_repair_updates: Vec<(i64, i64, Option<String>)>,
    athlete_deltas: Vec<ReconcileAthleteDelta>,
}

fn are_consecutive_ymd(prev_ymd: &str, cur_ymd: &str) -> bool {
    let Ok(p) = NaiveDate::parse_from_str(prev_ymd, "%Y-%m-%d") else {
        return false;
    };
    let Ok(c) = NaiveDate::parse_from_str(cur_ymd, "%Y-%m-%d") else {
        return false;
    };
    (c - p).num_days() == 1
}

/// Pure reconciliation of settled `daily_rollovers` snapshots after retroactive edits/deletes.
/// Surgically updates only affected `(athlete_id, date)` scores and replays streaks forward
/// without ever modifying `winner` flags or `athletes.wins`.
fn reconcile_snapshot_timeline_with_yesterday(
    mut timeline: Vec<(String, Vec<SnapshotEntry>)>,
    prev_settled_date: Option<&str>,
    prev_settled_entries: Option<&[SnapshotEntry]>,
    athlete_state: &HashMap<i64, (String, i64, i64)>, // id -> (display_name, daily_goals_met, current_streak)
    recomputed_points: &HashMap<(i64, String), f64>,
    daily_goal: f64,
    yesterday_ymd: Option<&str>,
) -> TimelineReconcileOutput {
    let mut first_affected_date: HashMap<i64, String> = HashMap::new();
    for (aid, date) in recomputed_points.keys() {
        first_affected_date
            .entry(*aid)
            .and_modify(|existing| {
                if date < existing {
                    *existing = date.clone();
                }
            })
            .or_insert_with(|| date.clone());
    }

    let mut goals_delta_by_aid: HashMap<i64, i64> = HashMap::new();
    let mut streak_flipped_aids: HashSet<i64> = HashSet::new();
    let mut old_goal_on_first_date: HashMap<i64, bool> = HashMap::new();
    let mut dirty_dates: HashSet<String> = HashSet::new();

    // Pass 1: Surgically update affected (athlete_id, date) points & goal_met (never winner!).
    for (date, entries) in &mut timeline {
        for (&(aid, ref d), &new_pts) in recomputed_points {
            if d != date {
                continue;
            }
            let new_goal_met = new_pts >= daily_goal;
            let new_repair_hit = new_pts >= STREAK_REPAIR_POINTS;
            let (display_name, _, _) = athlete_state
                .get(&aid)
                .cloned()
                .unwrap_or_else(|| (format!("Athlete #{aid}"), 0, 0));

            let (old_goal_met, old_repair_hit) =
                if let Some(entry) = entries.iter_mut().find(|e| e.athlete_id == aid) {
                    let prev_goal = entry.goal_met;
                    let prev_rep = entry.points >= STREAK_REPAIR_POINTS;
                    entry.points = new_pts;
                    entry.goal_met = new_goal_met;
                    (prev_goal, prev_rep)
                } else {
                    entries.push(SnapshotEntry {
                        athlete_id: aid,
                        display_name,
                        points: new_pts,
                        goal_met: new_goal_met,
                        winner: false,
                        streak_before: None,
                        streak_after: None,
                        repaired_from_streak: None,
                    });
                    (false, false)
                };

            if first_affected_date.get(&aid).map(String::as_str) == Some(date.as_str()) {
                old_goal_on_first_date.insert(aid, old_goal_met);
            }

            if old_goal_met != new_goal_met {
                streak_flipped_aids.insert(aid);
                *goals_delta_by_aid.entry(aid).or_insert(0) += if new_goal_met { 1 } else { -1 };
            } else if old_repair_hit != new_repair_hit {
                streak_flipped_aids.insert(aid);
            }
            dirty_dates.insert(date.clone());
        }
    }

    // Pass 2: Replay streak_before / streak_after / repair window forward for flipped athletes.
    let mut athlete_updates: Vec<(i64, i64, i64)> = Vec::new();
    let mut athlete_repair_updates: Vec<(i64, i64, Option<String>)> = Vec::new();
    let mut athlete_deltas: Vec<ReconcileAthleteDelta> = Vec::new();

    let mut flipped_sorted: Vec<i64> = streak_flipped_aids.into_iter().collect();
    flipped_sorted.sort_unstable();

    let latest_is_yesterday = yesterday_ymd
        .and_then(|y| timeline.last().map(|(d, _)| d.as_str() == y))
        .unwrap_or(false);

    for aid in flipped_sorted {
        let Some(start_date) = first_affected_date.get(&aid) else {
            continue;
        };
        let (display_name, old_goals, old_streak) = athlete_state
            .get(&aid)
            .cloned()
            .unwrap_or_else(|| (format!("Athlete #{aid}"), 0, 0));
        let goals_delta = goals_delta_by_aid.get(&aid).copied().unwrap_or(0);
        let new_goals = (old_goals + goals_delta).max(0);

        let Some(start_idx) = timeline.iter().position(|(d, _)| d == start_date) else {
            continue;
        };

        let mut baseline_unknown = false;
        let recorded_before = timeline[start_idx]
            .1
            .iter()
            .find(|e| e.athlete_id == aid)
            .and_then(|e| e.streak_before);

        let prev_entry_info = if start_idx > 0 {
            let (prev_d, prev_entries) = &timeline[start_idx - 1];
            if are_consecutive_ymd(prev_d, start_date) {
                prev_entries
                    .iter()
                    .find(|e| e.athlete_id == aid)
                    .map(|e| (e.streak_after, e.goal_met, e.streak_before))
            } else {
                Some((Some(0), false, Some(0)))
            }
        } else if let (Some(prev_d), Some(prev_entries)) = (prev_settled_date, prev_settled_entries)
        {
            if are_consecutive_ymd(prev_d, start_date) {
                prev_entries
                    .iter()
                    .find(|e| e.athlete_id == aid)
                    .map(|e| (e.streak_after, e.goal_met, e.streak_before))
            } else {
                Some((Some(0), false, Some(0)))
            }
        } else {
            None
        };

        let prev_day_after = prev_entry_info.and_then(|(sa, _, _)| sa);
        let mut pending_repair: Option<i64> = prev_entry_info.and_then(|(sa, gm, sb)| {
            if !gm && sa == Some(0) {
                sb.filter(|&s| s > 0)
            } else {
                None
            }
        });

        let mut running_streak = if let Some(b) = recorded_before {
            b.max(0)
        } else if let Some(pa) = prev_day_after {
            pa.max(0)
        } else if start_idx + 1 == timeline.len()
            && old_goal_on_first_date.get(&aid).copied().unwrap_or(false)
        {
            (old_streak - 1).max(0)
        } else {
            baseline_unknown = true;
            0
        };

        let mut prev_replayed_date: Option<String> = None;
        for (date, entries) in timeline.iter_mut().skip(start_idx) {
            if let Some(ref pd) = prev_replayed_date {
                if !are_consecutive_ymd(pd, date) {
                    running_streak = 0;
                    pending_repair = None;
                }
            }
            let streak_before = running_streak;
            let (goal_met, after) =
                if let Some(entry) = entries.iter_mut().find(|e| e.athlete_id == aid) {
                    let (after, repaired_from) = match pending_repair {
                        Some(broken) if entry.points >= STREAK_REPAIR_POINTS => {
                            (broken + 2, Some(broken))
                        }
                        _ if entry.goal_met => (streak_before + 1, None),
                        _ => (0, None),
                    };
                    entry.streak_before = Some(streak_before);
                    entry.streak_after = Some(after);
                    entry.repaired_from_streak = repaired_from;
                    (entry.goal_met, after)
                } else {
                    entries.push(SnapshotEntry {
                        athlete_id: aid,
                        display_name: display_name.clone(),
                        points: 0.0,
                        goal_met: false,
                        winner: false,
                        streak_before: Some(streak_before),
                        streak_after: Some(0),
                        repaired_from_streak: None,
                    });
                    (false, 0)
                };
            pending_repair = if !goal_met && after == 0 && streak_before > 0 {
                Some(streak_before)
            } else {
                None
            };
            running_streak = after;
            dirty_dates.insert(date.clone());
            prev_replayed_date = Some(date.clone());
        }

        let new_streak = running_streak;
        athlete_updates.push((aid, new_goals, new_streak));
        if latest_is_yesterday {
            let expires = pending_repair.and_then(|_| timeline.last().map(|(d, _)| next_ymd(d)));
            athlete_repair_updates.push((aid, pending_repair.unwrap_or(0), expires));
        }
        athlete_deltas.push(ReconcileAthleteDelta {
            athlete_id: aid,
            display_name,
            goals_delta,
            old_streak,
            new_streak,
            streak_updated: new_streak != old_streak || baseline_unknown,
            baseline_unknown,
        });
    }

    let updated_snapshots: Vec<(String, Vec<SnapshotEntry>)> = timeline
        .into_iter()
        .filter(|(d, _)| dirty_dates.contains(d))
        .collect();

    TimelineReconcileOutput {
        updated_snapshots,
        athlete_updates,
        athlete_repair_updates,
        athlete_deltas,
    }
}

#[cfg(test)]
fn reconcile_snapshot_timeline(
    timeline: Vec<(String, Vec<SnapshotEntry>)>,
    prev_settled_date: Option<&str>,
    prev_settled_entries: Option<&[SnapshotEntry]>,
    athlete_state: &HashMap<i64, (String, i64, i64)>,
    recomputed_points: &HashMap<(i64, String), f64>,
    daily_goal: f64,
) -> TimelineReconcileOutput {
    reconcile_snapshot_timeline_with_yesterday(
        timeline,
        prev_settled_date,
        prev_settled_entries,
        athlete_state,
        recomputed_points,
        daily_goal,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn recompute_points_for_settled_dates(
    logs_by_date: &BTreeMap<String, Vec<ActivityLogRow>>,
    dates_to_score: &BTreeMap<String, Vec<i64>>,
    today_ymd: &str,
    active_current_maxes: &[AthleteMaxes],
    all_current_maxes: &[AthleteMaxes],
    max_logs: &[MaxLogEvent],
    first_activity_by_aid: &HashMap<i64, String>,
    scoring: &ScoringConfig,
) -> HashMap<(i64, String), f64> {
    let mut recomputed_points: HashMap<(i64, String), f64> = HashMap::new();
    for (date, aids) in dates_to_score {
        let logs = logs_by_date.get(date).map(Vec::as_slice).unwrap_or(&[]);
        let date_maxes = maxes_for_date(
            date,
            today_ymd,
            active_current_maxes,
            all_current_maxes,
            max_logs,
            first_activity_by_aid,
        );
        let pts_map = compute_day_points_by_athlete(logs, &date_maxes, scoring);
        for &aid in aids {
            recomputed_points.insert(
                (aid, date.clone()),
                pts_map.get(&aid).copied().unwrap_or(0.0),
            );
        }
    }
    recomputed_points
}

/// Reconcile `daily_rollovers` snapshots, `athletes.daily_goals_met`, and `athletes.current_streak`
/// after an organizer retroactively adds, edits, or deletes logs on past date(s).
/// Strictly NEVER modifies `athletes.wins` or `daily_rollovers.winner_athlete_ids`.
pub async fn reconcile_settled_day_streaks(
    db: &D1Database,
    affected: &[(i64, String)],
) -> Result<ReconcileReport> {
    let today = today_berlin();
    let past_pairs: BTreeSet<(i64, String)> = affected
        .iter()
        .filter(|(_, d)| d.as_str() < today.as_str())
        .cloned()
        .collect();
    if past_pairs.is_empty() {
        return Ok(ReconcileReport::default());
    }

    let min_date = past_pairs
        .iter()
        .map(|(_, d)| d.as_str())
        .min()
        .unwrap()
        .to_string();

    #[derive(Deserialize)]
    struct SettledRow {
        tournament_date: String,
        scores_snapshot_json: String,
    }

    let settled_rows = db
        .prepare(
            "SELECT tournament_date, scores_snapshot_json \
             FROM daily_rollovers \
             WHERE tournament_date >= ?1 AND tournament_date < ?2 AND streak_processed_at IS NOT NULL \
             ORDER BY tournament_date ASC",
        )
        .bind(&[JsValue::from_str(&min_date), JsValue::from_str(&today)])?
        .all()
        .await?
        .results::<SettledRow>()?;

    let mut timeline: Vec<(String, Vec<SnapshotEntry>)> = Vec::new();
    let mut settled_date_set: HashSet<String> = HashSet::new();
    for r in settled_rows {
        if is_imported_watermark_json(&r.scores_snapshot_json) {
            continue;
        }
        let entries: Vec<SnapshotEntry> =
            serde_json::from_str(&r.scores_snapshot_json).unwrap_or_default();
        settled_date_set.insert(r.tournament_date.clone());
        timeline.push((r.tournament_date, entries));
    }

    let unsettled_past_dates: Vec<String> = past_pairs
        .iter()
        .map(|(_, d)| d.clone())
        .filter(|d| !settled_date_set.contains(d))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let settled_pairs: Vec<(i64, String)> = past_pairs
        .into_iter()
        .filter(|(_, d)| settled_date_set.contains(d))
        .collect();

    if settled_pairs.is_empty() {
        return Ok(ReconcileReport {
            unsettled_past_dates,
            athlete_deltas: vec![],
        });
    }

    // Load immediately preceding settled rollover (if any) to know `streak_after` entering `min_date`.
    let prev_row = db
        .prepare(
            "SELECT tournament_date, scores_snapshot_json \
             FROM daily_rollovers \
             WHERE tournament_date < ?1 AND streak_processed_at IS NOT NULL \
             ORDER BY tournament_date DESC LIMIT 1",
        )
        .bind(&[JsValue::from_str(&min_date)])?
        .all()
        .await?
        .results::<SettledRow>()?
        .into_iter()
        .next()
        .filter(|r| !is_imported_watermark_json(&r.scores_snapshot_json));

    let prev_settled_date = prev_row.as_ref().map(|r| r.tournament_date.clone());
    let prev_settled_entries: Option<Vec<SnapshotEntry>> = prev_row
        .as_ref()
        .and_then(|r| serde_json::from_str::<Vec<SnapshotEntry>>(&r.scores_snapshot_json).ok());

    // Recompute points only for affected (athlete_id, settled_date) pairs using date-accurate maxes.
    let scoring = load_scoring_config(db).await?;
    let all_athletes = list_athletes(db, false).await?;
    let active_ids: HashSet<i64> = all_athletes
        .iter()
        .filter(|a| a.is_active == 1)
        .map(|a| a.id)
        .collect();
    let all_maxes = get_athlete_maxes(db, &all_athletes, &scoring).await?;
    let active_maxes: Vec<AthleteMaxes> = all_maxes
        .iter()
        .filter(|m| active_ids.contains(&m.athlete_id))
        .cloned()
        .collect();
    let all_max_logs = load_all_max_logs(db).await?;
    let first_activity_by_aid = load_first_activity_dates(db).await?;
    let athlete_state: HashMap<i64, (String, i64, i64)> = all_athletes
        .iter()
        .map(|a| {
            (
                a.id,
                (a.display_name.clone(), a.daily_goals_met, a.current_streak),
            )
        })
        .collect();

    let mut dates_to_score: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    for (aid, d) in &settled_pairs {
        dates_to_score.entry(d.clone()).or_default().push(*aid);
    }

    let mut logs_by_date: BTreeMap<String, Vec<ActivityLogRow>> = BTreeMap::new();
    for date in dates_to_score.keys() {
        logs_by_date.insert(date.clone(), get_logs_for_date(db, date).await?);
    }

    let recomputed_points = recompute_points_for_settled_dates(
        &logs_by_date,
        &dates_to_score,
        &today,
        &active_maxes,
        &all_maxes,
        &all_max_logs,
        &first_activity_by_aid,
        &scoring,
    );

    let yesterday = yesterday_berlin();
    let out = reconcile_snapshot_timeline_with_yesterday(
        timeline,
        prev_settled_date.as_deref(),
        prev_settled_entries.as_deref(),
        &athlete_state,
        &recomputed_points,
        scoring.settings.daily_goal_points,
        Some(yesterday.as_str()),
    );

    let mut stmts: Vec<D1PreparedStatement> = Vec::new();
    for (date, entries) in &out.updated_snapshots {
        let json =
            serde_json::to_string(entries).map_err(|e| worker::Error::RustError(e.to_string()))?;
        stmts.push(
            db.prepare(
                "UPDATE daily_rollovers SET scores_snapshot_json = ?1 WHERE tournament_date = ?2",
            )
            .bind(&[JsValue::from_str(&json), JsValue::from_str(date)])?,
        );
    }
    for &(aid, new_goals, new_streak) in &out.athlete_updates {
        stmts.push(
            db.prepare(
                "UPDATE athletes SET daily_goals_met = ?1, current_streak = ?2, best_streak = MAX(best_streak, ?2) WHERE id = ?3",
            )
            .bind(&[
                JsValue::from_f64(new_goals as f64),
                JsValue::from_f64(new_streak as f64),
                JsValue::from_f64(aid as f64),
            ])?,
        );
    }
    for (aid, rep_streak, rep_expires) in &out.athlete_repair_updates {
        stmts.push(
            db.prepare(
                "UPDATE athletes SET repairable_streak = ?1, repair_expires_date = ?2 WHERE id = ?3",
            )
            .bind(&[
                JsValue::from_f64(*rep_streak as f64),
                opt_str_js(rep_expires.as_deref()),
                JsValue::from_f64(*aid as f64),
            ])?,
        );
    }
    if !stmts.is_empty() {
        db.batch(stmts).await?;
    }

    Ok(ReconcileReport {
        unsettled_past_dates,
        athlete_deltas: out.athlete_deltas,
    })
}

/// Sync `streak_after` on the latest real settled rollover snapshot for `athlete_id` after an
/// organizer manually edits `athletes.current_streak` in `/admin`, so subsequent automatic
/// reconciliations chain cleanly from the authoritative streak value.
pub async fn sync_latest_rollover_streak_after(
    db: &D1Database,
    athlete_id: i64,
    new_streak: i64,
) -> Result<()> {
    #[derive(Deserialize)]
    struct LatestRow {
        tournament_date: String,
        scores_snapshot_json: String,
    }
    let today = today_berlin();
    let row = db
        .prepare(
            "SELECT tournament_date, scores_snapshot_json \
             FROM daily_rollovers \
             WHERE tournament_date < ?1 AND streak_processed_at IS NOT NULL \
             ORDER BY tournament_date DESC LIMIT 1",
        )
        .bind(&[JsValue::from_str(&today)])?
        .all()
        .await?
        .results::<LatestRow>()?
        .into_iter()
        .next();
    let Some(r) = row else {
        return Ok(());
    };
    if is_imported_watermark_json(&r.scores_snapshot_json) {
        return Ok(());
    }
    let Ok(mut entries) = serde_json::from_str::<Vec<SnapshotEntry>>(&r.scores_snapshot_json)
    else {
        return Ok(());
    };
    if let Some(entry) = entries.iter_mut().find(|e| e.athlete_id == athlete_id) {
        entry.streak_after = Some(new_streak.max(0));
        let json =
            serde_json::to_string(&entries).map_err(|e| worker::Error::RustError(e.to_string()))?;
        db.prepare(
            "UPDATE daily_rollovers SET scores_snapshot_json = ?1 WHERE tournament_date = ?2",
        )
        .bind(&[
            JsValue::from_str(&json),
            JsValue::from_str(&r.tournament_date),
        ])?
        .run()
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn athlete(id: i64, name: &str, streak: i64) -> AthleteRow {
        AthleteRow {
            id,
            display_name: name.to_string(),
            kanidm_sub: None,
            kanidm_username: None,
            is_active: 1,
            wins: 0,
            daily_goals_met: 0,
            current_streak: streak,
            best_streak: streak,
            repairable_streak: 0,
            repair_expires_date: None,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn test_berlin_win_cutoff_cet_and_cest() {
        // Winter (CET = UTC+1): 19:30 UTC = 20:30 Berlin (not yet), 20:30 UTC = 21:30 Berlin (yes)
        let cet_early = Utc.with_ymd_and_hms(2026, 12, 17, 19, 30, 0).unwrap();
        let cet_exact = Utc.with_ymd_and_hms(2026, 12, 17, 20, 30, 0).unwrap();
        let cet_late = Utc.with_ymd_and_hms(2026, 12, 17, 21, 30, 0).unwrap();
        assert!(!is_berlin_win_cutoff_reached(cet_early));
        assert!(is_berlin_win_cutoff_reached(cet_exact));
        assert!(is_berlin_win_cutoff_reached(cet_late));

        // Summer (CEST = UTC+2): 19:30 UTC = 21:30 Berlin (yes), 18:30 UTC = 20:30 Berlin (not yet)
        let cest_early = Utc.with_ymd_and_hms(2026, 7, 15, 18, 30, 0).unwrap();
        let cest_exact = Utc.with_ymd_and_hms(2026, 7, 15, 19, 30, 0).unwrap();
        let cest_fallback = Utc.with_ymd_and_hms(2026, 7, 15, 20, 30, 0).unwrap();
        assert!(!is_berlin_win_cutoff_reached(cest_early));
        assert!(is_berlin_win_cutoff_reached(cest_exact));
        assert!(is_berlin_win_cutoff_reached(cest_fallback));

        // Just after midnight Berlin (23:30 UTC in CET = 00:30 next day -> false)
        let after_midnight = Utc.with_ymd_and_hms(2026, 12, 17, 23, 30, 0).unwrap();
        assert!(!is_berlin_win_cutoff_reached(after_midnight));
    }

    #[test]
    fn test_compute_rollover_plan_clear_winner_and_goals() {
        let athletes = vec![
            athlete(1, "Seb", 4),
            athlete(2, "Oliver", 2),
            athlete(3, "Alex", 0),
        ];
        let pts = HashMap::from([(1, 650.0), (2, 500.0), (3, 499.9)]);
        let plan = compute_rollover_plan(&athletes, &pts, 500.0);

        assert_eq!(plan.max_points, 650.0);
        assert_eq!(plan.winner_ids, vec![1]);
        assert_eq!(plan.winner_names, vec!["Seb"]);
        assert_eq!(plan.goals_met_count, 2);

        assert!(plan.outcomes[0].is_winner && plan.outcomes[0].goal_met);
        assert!(!plan.outcomes[1].is_winner && plan.outcomes[1].goal_met);
        assert!(!plan.outcomes[2].is_winner && !plan.outcomes[2].goal_met);
    }

    #[test]
    fn test_daily_win_notifications_targeting_and_combined_sub_goal() {
        // Clear winner (goal met), second athlete (goal met -> no notification),
        // third athlete (active streak < 500), fourth athlete (0 streak < 500)
        let athletes = vec![
            athlete(1, "Seb", 5),
            athlete(2, "Oliver", 3),
            athlete(3, "Alex", 7),
            athlete(4, "Leon", 0),
        ];
        let pts = HashMap::from([(1, 680.0), (2, 520.0), (3, 250.0), (4, 0.0)]);
        let plan = compute_rollover_plan(&athletes, &pts, 500.0);
        let templates = NotificationTemplates::default();
        let notifs = build_daily_win_notifications(&plan, "2026-12-17", 500.0, &templates);

        let ids: Vec<i64> = notifs.iter().map(|n| n.athlete_id).collect();
        assert_eq!(ids, vec![1, 3, 4]);
        assert_eq!(notifs[0].copy.tag, "ft-win-2026-12-17");
        assert_eq!(notifs[1].copy.tag, "ft-streak-2026-12-17");
        assert_eq!(notifs[2].copy.tag, "ft-streak-2026-12-17");

        // Sub-goal winner gets ONE combined notification, not two
        let sub_pts = HashMap::from([(1, 320.0), (2, 100.0)]);
        let sub_plan = compute_rollover_plan(&athletes[0..2], &sub_pts, 500.0);
        let sub_notifs = build_daily_win_notifications(&sub_plan, "2026-12-17", 500.0, &templates);
        assert_eq!(sub_notifs.len(), 2);
        assert_eq!(sub_notifs[0].athlete_id, 1);
        assert!(sub_notifs[0].copy.body.contains("320"));
        assert!(sub_notifs[0].copy.body.contains("180"));
        assert_eq!(sub_notifs[1].athlete_id, 2);
    }

    #[test]
    fn test_compute_rollover_plan_tie_within_epsilon() {
        let athletes = vec![
            athlete(1, "Seb", 1),
            athlete(2, "Oliver", 1),
            athlete(3, "Leon", 1),
        ];
        let pts = HashMap::from([(1, 710.0000001), (2, 710.0), (3, 709.9)]);
        let plan = compute_rollover_plan(&athletes, &pts, 500.0);

        assert_eq!(plan.winner_ids, vec![1, 2]);
        assert_eq!(plan.winner_names, vec!["Seb", "Oliver"]);
        assert_eq!(plan.goals_met_count, 3);
    }

    #[test]
    fn test_compute_rollover_plan_zero_point_day_has_no_winners() {
        let athletes = vec![athlete(1, "Seb", 2), athlete(2, "Oliver", 0)];
        let plan = compute_rollover_plan(&athletes, &HashMap::new(), 500.0);

        assert_eq!(plan.max_points, 0.0);
        assert!(plan.winner_ids.is_empty());
        assert!(plan.winner_names.is_empty());
        assert_eq!(plan.goals_met_count, 0);
        assert!(plan.outcomes.iter().all(|o| !o.is_winner && !o.goal_met));

        // Zero-point day still sends streak reminders to all athletes below 500 pts
        let notifs = build_daily_win_notifications(
            &plan,
            "2026-12-17",
            500.0,
            &NotificationTemplates::default(),
        );
        assert_eq!(notifs.len(), 2);
    }

    #[test]
    fn test_compute_rollover_plan_sub_goal_winner_still_wins_day() {
        let athletes = vec![athlete(1, "Seb", 1), athlete(2, "Oliver", 0)];
        let pts = HashMap::from([(1, 320.0), (2, 180.0)]);
        let plan = compute_rollover_plan(&athletes, &pts, 500.0);

        assert_eq!(plan.winner_ids, vec![1]);
        assert_eq!(plan.goals_met_count, 0);
        assert!(plan.outcomes[0].is_winner);
        assert!(!plan.outcomes[0].goal_met);
    }

    #[test]
    fn test_rollover_plan_excludes_retroactive_points_from_day_win() {
        let athletes = vec![athlete(1, "Seb", 5), athlete(2, "Felix", 10)];
        // Felix backfilled to 650 total points (goal met!), but only 300 were win-eligible.
        let goal_pts = HashMap::from([(1, 450.0), (2, 650.0)]);
        let win_pts = HashMap::from([(1, 450.0), (2, 300.0)]);
        let plan = compute_rollover_plan_with_win_points(&athletes, &goal_pts, &win_pts, 500.0);

        assert_eq!(plan.winner_ids, vec![1]);
        assert!((plan.max_points - 450.0).abs() < 1e-6);
        assert_eq!(plan.goals_met_count, 1);
        assert!(plan.outcomes[0].is_winner && !plan.outcomes[0].goal_met);
        assert!(!plan.outcomes[1].is_winner && plan.outcomes[1].goal_met);
    }

    #[test]
    fn test_reconcile_timeline_restores_multi_day_streak_without_touching_wins() {
        // Day 1 (Dec 15): Felix missed (350 pts, streak 140 -> 0); Seb won (600 pts, streak 143 -> 144).
        // Day 2 (Dec 16): Felix hit goal (520 pts, streak 0 -> 1); Seb won (700 pts, streak 144 -> 145).
        let timeline = vec![
            (
                "2026-12-15".to_string(),
                vec![
                    SnapshotEntry {
                        athlete_id: 1,
                        display_name: "Seb".to_string(),
                        points: 600.0,
                        goal_met: true,
                        winner: true,
                        streak_before: Some(143),
                        streak_after: Some(144),
                        repaired_from_streak: None,
                    },
                    SnapshotEntry {
                        athlete_id: 4,
                        display_name: "Felix".to_string(),
                        points: 350.0,
                        goal_met: false,
                        winner: false,
                        streak_before: Some(140),
                        streak_after: Some(0),
                        repaired_from_streak: None,
                    },
                ],
            ),
            (
                "2026-12-16".to_string(),
                vec![
                    SnapshotEntry {
                        athlete_id: 1,
                        display_name: "Seb".to_string(),
                        points: 700.0,
                        goal_met: true,
                        winner: true,
                        streak_before: Some(144),
                        streak_after: Some(145),
                        repaired_from_streak: None,
                    },
                    SnapshotEntry {
                        athlete_id: 4,
                        display_name: "Felix".to_string(),
                        points: 520.0,
                        goal_met: true,
                        winner: false,
                        streak_before: Some(0),
                        streak_after: Some(1),
                        repaired_from_streak: None,
                    },
                ],
            ),
        ];

        let state = HashMap::from([
            (1, ("Seb".to_string(), 145, 145)),
            (4, ("Felix".to_string(), 141, 1)),
        ]);
        // Admin retroactively logs sets for Felix on Dec 15 bringing him to 900 pts (even > Seb's 600!)
        let recomputed = HashMap::from([((4, "2026-12-15".to_string()), 900.0)]);

        let out = reconcile_snapshot_timeline(timeline, None, None, &state, &recomputed, 500.0);

        // Felix's goals +1 (141 -> 142) and streak replayed across Dec 15 (141) and Dec 16 (142)!
        assert_eq!(out.athlete_updates, vec![(4, 142, 142)]);
        assert_eq!(out.athlete_deltas.len(), 1);
        assert_eq!(out.athlete_deltas[0].goals_delta, 1);
        assert_eq!(out.athlete_deltas[0].new_streak, 142);
        assert!(!out.athlete_deltas[0].baseline_unknown);

        // Winners are strictly untouched (Seb still winner, Felix still NOT winner)
        let dec15 = &out.updated_snapshots[0].1;
        let seb15 = dec15.iter().find(|e| e.athlete_id == 1).unwrap();
        let felix15 = dec15.iter().find(|e| e.athlete_id == 4).unwrap();
        assert!(seb15.winner);
        assert!(!felix15.winner);
        assert!(felix15.goal_met);
        assert_eq!(felix15.streak_before, Some(140));
        assert_eq!(felix15.streak_after, Some(141));

        let dec16 = &out.updated_snapshots[1].1;
        let felix16 = dec16.iter().find(|e| e.athlete_id == 4).unwrap();
        assert_eq!(felix16.streak_before, Some(141));
        assert_eq!(felix16.streak_after, Some(142));
    }

    #[test]
    fn test_reconcile_timeline_delete_breaks_streak_and_non_flip_keeps_streak() {
        let timeline = vec![(
            "2026-12-16".to_string(),
            vec![SnapshotEntry {
                athlete_id: 2,
                display_name: "Oliver".to_string(),
                points: 550.0,
                goal_met: true,
                winner: false,
                streak_before: Some(143),
                streak_after: Some(144),
                repaired_from_streak: None,
            }],
        )];
        let state = HashMap::from([(2, ("Oliver".to_string(), 144, 144))]);

        // Deleting a log drops Oliver to 400 pts -> goal_met flips true -> false
        let out_drop = reconcile_snapshot_timeline(
            timeline.clone(),
            None,
            None,
            &state,
            &HashMap::from([((2, "2026-12-16".to_string()), 400.0)]),
            500.0,
        );
        assert_eq!(out_drop.athlete_updates, vec![(2, 143, 0)]);

        // Editing points 550 -> 620 (still >= 500) updates snapshot points but does NOT touch athlete row
        let out_same = reconcile_snapshot_timeline(
            timeline,
            None,
            None,
            &state,
            &HashMap::from([((2, "2026-12-16".to_string()), 620.0)]),
            500.0,
        );
        assert!(out_same.athlete_updates.is_empty());
        assert_eq!(out_same.updated_snapshots.len(), 1);
        assert!((out_same.updated_snapshots[0].1[0].points - 620.0).abs() < 1e-6);
    }

    #[test]
    fn test_reconcile_uses_historical_maxes_after_later_pr() {
        let scoring = ScoringConfig::default();
        let active_current_maxes = vec![
            AthleteMaxes {
                athlete_id: 1,
                display_name: "Seb".to_string(),
                maxes: HashMap::from([("Dips".to_string(), Some(30.0))]),
            },
            AthleteMaxes {
                athlete_id: 2,
                display_name: "Felix".to_string(),
                maxes: HashMap::from([("Dips".to_string(), Some(30.0))]),
            },
        ];
        let max_logs = vec![
            MaxLogEvent {
                athlete_id: 1,
                exercise: "Dips".to_string(),
                max_reps: 30.0,
                logged_at: "2026-08-01T10:00:00Z".to_string(),
            },
            MaxLogEvent {
                athlete_id: 2,
                exercise: "Dips".to_string(),
                max_reps: 15.0,
                logged_at: "2026-08-01T10:00:00Z".to_string(),
            },
            MaxLogEvent {
                athlete_id: 2,
                exercise: "Dips".to_string(),
                max_reps: 30.0,
                logged_at: "2026-11-01T10:00:00Z".to_string(),
            },
        ];
        let first_activity =
            HashMap::from([(1, "2026-08-01".to_string()), (2, "2026-08-01".to_string())]);
        let logs_by_date = BTreeMap::from([(
            "2026-08-15".to_string(),
            vec![
                ActivityLogRow {
                    id: 1,
                    logged_at: "2026-08-15T10:00:00Z".to_string(),
                    tournament_date: "2026-08-15".to_string(),
                    athlete_id: 2,
                    entry_type: "exercise".to_string(),
                    item_name: "Dips".to_string(),
                    reps: 25.0,
                    modifiers: "Standard".to_string(),
                    added_load_pct: 0.0,
                    effective_reps: 25.0,
                    created_by_sub: None,
                    is_retroactive: 0,
                },
                ActivityLogRow {
                    id: 2,
                    logged_at: "2026-08-15T21:55:00Z".to_string(),
                    tournament_date: "2026-08-15".to_string(),
                    athlete_id: 2,
                    entry_type: "exercise".to_string(),
                    item_name: "Dips".to_string(),
                    reps: 5.0,
                    modifiers: "Standard".to_string(),
                    added_load_pct: 0.0,
                    effective_reps: 5.0,
                    created_by_sub: None,
                    is_retroactive: 1,
                },
            ],
        )]);
        let dates_to_score = BTreeMap::from([("2026-08-15".to_string(), vec![2])]);

        let recomputed = recompute_points_for_settled_dates(
            &logs_by_date,
            &dates_to_score,
            "2026-12-18",
            &active_current_maxes,
            &active_current_maxes,
            &max_logs,
            &first_activity,
            &scoring,
        );
        let pts = recomputed
            .get(&(2, "2026-08-15".to_string()))
            .copied()
            .unwrap_or(0.0);
        assert!(
            (pts - 570.0).abs() < 1e-6 && pts >= scoring.settings.daily_goal_points,
            "expected Felix's 2026-08-15 points to be 570.0 (goal met), got {pts}"
        );
    }

    #[test]
    fn test_berlin_sniper_window_cet_and_cest() {
        let dt = |s: &str| DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc);
        // Winter CET (UTC+1): 21:05 Berlin = 20:05 UTC
        assert!(is_berlin_sniper_window(dt("2026-12-21T20:05:00Z")));
        assert!(!is_berlin_sniper_window(dt("2026-12-21T19:05:00Z")));
        assert!(!is_berlin_sniper_window(dt("2026-12-21T20:30:00Z")));
        assert!(!is_berlin_sniper_window(dt("2026-12-21T21:05:00Z")));

        // Summer CEST (UTC+2): 21:05 Berlin = 19:05 UTC
        assert!(is_berlin_sniper_window(dt("2026-07-15T19:05:00Z")));
        assert!(!is_berlin_sniper_window(dt("2026-07-15T18:05:00Z")));
        assert!(!is_berlin_sniper_window(dt("2026-07-15T19:30:00Z")));
        assert!(!is_berlin_sniper_window(dt("2026-07-15T20:05:00Z")));
    }

    #[test]
    fn test_rollover_streak_repair_lifecycle() {
        // Missing with active 10-day streak opens 1-day repair window for next day.
        let miss =
            compute_athlete_rollover_streak(10, 0, None, "2026-12-19", "2026-12-20", 120.0, 500.0);
        assert_eq!(miss.new_streak, 0);
        assert_eq!(miss.new_repairable_streak, 10);
        assert_eq!(miss.new_repair_expires_date.as_deref(), Some("2026-12-20"));
        assert_eq!(miss.repaired_from_streak, None);

        // Hitting 5000 pts on repair day restores 10 + 2 = 12 (bridges missed day + today) and clears repair window.
        let repaired = compute_athlete_rollover_streak(
            0,
            10,
            Some("2026-12-20"),
            "2026-12-20",
            "2026-12-21",
            5000.0,
            500.0,
        );
        assert_eq!(repaired.new_streak, 12);
        assert_eq!(repaired.new_repairable_streak, 0);
        assert_eq!(repaired.new_repair_expires_date, None);
        assert_eq!(repaired.repaired_from_streak, Some(10));

        // Hitting 4999 pts on repair day only starts a fresh 1-day streak and expires window.
        let short = compute_athlete_rollover_streak(
            0,
            10,
            Some("2026-12-20"),
            "2026-12-20",
            "2026-12-21",
            4999.0,
            500.0,
        );
        assert_eq!(short.new_streak, 1);
        assert_eq!(short.new_repairable_streak, 0);
        assert_eq!(short.new_repair_expires_date, None);
        assert_eq!(short.repaired_from_streak, None);

        // Missing on repair day drops to 0 and expires window permanently.
        let expired = compute_athlete_rollover_streak(
            0,
            10,
            Some("2026-12-20"),
            "2026-12-20",
            "2026-12-21",
            100.0,
            500.0,
        );
        assert_eq!(expired.new_streak, 0);
        assert_eq!(expired.new_repairable_streak, 0);
        assert_eq!(expired.new_repair_expires_date, None);
    }

    #[test]
    fn test_reconcile_timeline_handles_5000pt_streak_repair() {
        let timeline = vec![
            (
                "2026-12-19".to_string(),
                vec![SnapshotEntry {
                    athlete_id: 2,
                    display_name: "Oliver".to_string(),
                    points: 100.0,
                    goal_met: false,
                    winner: false,
                    streak_before: Some(15),
                    streak_after: Some(0),
                    repaired_from_streak: None,
                }],
            ),
            (
                "2026-12-20".to_string(),
                vec![SnapshotEntry {
                    athlete_id: 2,
                    display_name: "Oliver".to_string(),
                    points: 600.0,
                    goal_met: true,
                    winner: true,
                    streak_before: Some(0),
                    streak_after: Some(1),
                    repaired_from_streak: None,
                }],
            ),
        ];
        let state = HashMap::from([(2, ("Oliver".to_string(), 16, 1))]);

        // Retroactive edit bumps Dec 20 from 600 -> 5000 pts: restores streak 15 -> 17 (bridges missed day + today) without changing goals or winner.
        let out = reconcile_snapshot_timeline_with_yesterday(
            timeline,
            None,
            None,
            &state,
            &HashMap::from([((2, "2026-12-20".to_string()), 5000.0)]),
            500.0,
            Some("2026-12-20"),
        );
        assert_eq!(out.athlete_updates, vec![(2, 16, 17)]);
        assert_eq!(out.athlete_repair_updates, vec![(2, 0, None)]);
        let dec20 = &out.updated_snapshots[0].1[0];
        assert!(dec20.winner);
        assert_eq!(dec20.streak_after, Some(17));
        assert_eq!(dec20.repaired_from_streak, Some(15));
    }

    #[test]
    fn test_reconcile_timeline_preserves_admin_adjusted_streak_on_5000pt_day() {
        // Dec 19 has goal_met=false, streak_before=15, but admin adjusted streak_after=20.
        let timeline = vec![
            (
                "2026-12-19".to_string(),
                vec![SnapshotEntry {
                    athlete_id: 2,
                    display_name: "Oliver".to_string(),
                    points: 100.0,
                    goal_met: false,
                    winner: false,
                    streak_before: Some(15),
                    streak_after: Some(20),
                    repaired_from_streak: None,
                }],
            ),
            (
                "2026-12-20".to_string(),
                vec![SnapshotEntry {
                    athlete_id: 2,
                    display_name: "Oliver".to_string(),
                    points: 600.0,
                    goal_met: true,
                    winner: false,
                    streak_before: Some(20),
                    streak_after: Some(21),
                    repaired_from_streak: None,
                }],
            ),
        ];
        let state = HashMap::from([(2, ("Oliver".to_string(), 21, 21))]);

        // Bumping Dec 20 to 5100 pts must NOT treat Dec 19 as a broken repair window.
        let out = reconcile_snapshot_timeline_with_yesterday(
            timeline,
            None,
            None,
            &state,
            &HashMap::from([((2, "2026-12-20".to_string()), 5100.0)]),
            500.0,
            Some("2026-12-20"),
        );
        assert_eq!(out.athlete_updates, vec![(2, 21, 21)]);
        let dec20 = &out.updated_snapshots[0].1[0];
        assert_eq!(dec20.streak_after, Some(21));
        assert_eq!(dec20.repaired_from_streak, None);
    }
}

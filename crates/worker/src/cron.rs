use crate::db::{
    compute_day_points_by_athlete, get_athlete_maxes, get_logs_for_date, list_athletes,
    load_scoring_config, now_utc_iso, today_berlin, yesterday_berlin, AthleteRow,
};
use crate::push::{
    build_streak_reminder_copy, build_winner_copy, enqueue_push_jobs,
    list_subscriptions_for_athletes, load_vapid_config, NotificationCopy, PushJob,
};
use chrono::{DateTime, Timelike, Utc};
use chrono_tz::Europe::Berlin;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use wasm_bindgen::JsValue;
use worker::{D1Database, D1PreparedStatement, Env, Result};

pub const CRON_MIDNIGHT_STREAKS: &str = "5 * * * *";
pub const CRON_DAILY_WIN: &str = "30 19,20,21 * * *";

const DAILY_NOTIFICATION_TTL_SECS: u32 = 3 * 3600;

#[derive(Debug, Clone, PartialEq)]
struct AthleteRolloverOutcome {
    athlete_id: i64,
    display_name: String,
    current_streak: i64,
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

fn compute_rollover_plan(
    athletes: &[AthleteRow],
    points_by_id: &HashMap<i64, f64>,
    daily_goal: f64,
) -> RolloverPlan {
    let max_points = athletes
        .iter()
        .map(|a| points_by_id.get(&a.id).copied().unwrap_or(0.0))
        .fold(0.0_f64, f64::max);

    let winner_ids: Vec<i64> = if max_points > 0.0 {
        athletes
            .iter()
            .filter(|a| (points_by_id.get(&a.id).copied().unwrap_or(0.0) - max_points).abs() < 1e-6)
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

    let mut goals_met_count = 0usize;
    let mut outcomes = Vec::with_capacity(athletes.len());

    for a in athletes {
        let pts = points_by_id.get(&a.id).copied().unwrap_or(0.0);
        let goal_met = pts >= daily_goal;
        if goal_met {
            goals_met_count += 1;
        }
        let is_winner = winner_ids.contains(&a.id);
        outcomes.push(AthleteRolloverOutcome {
            athlete_id: a.id,
            display_name: a.display_name.clone(),
            current_streak: a.current_streak,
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

/// Build per-athlete 21:30 push notification plans:
/// - Winners get a winner notification (combined with streak reminder if also `< daily_goal`).
/// - Non-winners with `< daily_goal` get a rotating streak reminder.
fn build_daily_win_notifications(
    plan: &RolloverPlan,
    tournament_date: &str,
    daily_goal: f64,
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
    win_processed_at: Option<String>,
    streak_processed_at: Option<String>,
}

async fn load_rollover_status(
    db: &D1Database,
    tournament_date: &str,
) -> Result<Option<RolloverStatusRow>> {
    let rows = db
        .prepare(
            "SELECT tournament_date, win_processed_at, streak_processed_at \
             FROM daily_rollovers WHERE tournament_date = ?1 LIMIT 1",
        )
        .bind(&[JsValue::from_str(tournament_date)])?
        .all()
        .await?
        .results::<RolloverStatusRow>()?;
    Ok(rows.into_iter().next())
}

fn snapshot_json_for_plan(plan: &RolloverPlan) -> Result<String> {
    let snapshot: Vec<serde_json::Value> = plan
        .outcomes
        .iter()
        .map(|o| {
            serde_json::json!({
                "athlete_id": o.athlete_id,
                "display_name": o.display_name,
                "points": o.points,
                "goal_met": o.goal_met,
                "winner": o.is_winner,
            })
        })
        .collect();
    serde_json::to_string(&snapshot).map_err(|e| worker::Error::RustError(e.to_string()))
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

    let scoring = load_scoring_config(db).await?;
    let athletes = list_athletes(db, true).await?;
    let maxes = get_athlete_maxes(db, &athletes, &scoring).await?;
    let logs = get_logs_for_date(db, tournament_date).await?;
    let points_by_id = compute_day_points_by_athlete(&logs, &maxes, &scoring);
    let daily_goal = scoring.settings.daily_goal_points;
    let plan = compute_rollover_plan(&athletes, &points_by_id, daily_goal);

    let mut stmts: Vec<D1PreparedStatement> = Vec::new();
    for &wid in &plan.winner_ids {
        stmts.push(
            db.prepare("UPDATE athletes SET wins = wins + 1 WHERE id = ?1")
                .bind(&[JsValue::from_f64(wid as f64)])?,
        );
    }

    let winner_ids_json = serde_json::to_string(&plan.winner_ids)
        .map_err(|e| worker::Error::RustError(e.to_string()))?;
    let snapshot_json = snapshot_json_for_plan(&plan)?;
    let processed_at = now_utc_iso();

    stmts.push(
        db.prepare(
            "INSERT INTO daily_rollovers \
             (tournament_date, winner_athlete_ids, winner_points, scores_snapshot_json, processed_at, win_processed_at, streak_processed_at, win_scores_snapshot_json) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?5, NULL, ?4) \
             ON CONFLICT(tournament_date) DO UPDATE SET \
               winner_athlete_ids = excluded.winner_athlete_ids, \
               winner_points = excluded.winner_points, \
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
                let planned = build_daily_win_notifications(&plan, tournament_date, daily_goal);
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

    let scoring = load_scoring_config(db).await?;
    let athletes = list_athletes(db, true).await?;
    let maxes = get_athlete_maxes(db, &athletes, &scoring).await?;
    let logs = get_logs_for_date(db, tournament_date).await?;
    let points_by_id = compute_day_points_by_athlete(&logs, &maxes, &scoring);
    let daily_goal = scoring.settings.daily_goal_points;
    let plan = compute_rollover_plan(&athletes, &points_by_id, daily_goal);

    let mut stmts: Vec<D1PreparedStatement> = Vec::new();
    let processed_at = now_utc_iso();
    let snapshot_json = snapshot_json_for_plan(&plan)?;

    if win_already_settled {
        for o in &plan.outcomes {
            if o.goal_met {
                stmts.push(
                    db.prepare(
                        "UPDATE athletes SET daily_goals_met = daily_goals_met + 1, current_streak = current_streak + 1 WHERE id = ?1",
                    )
                    .bind(&[JsValue::from_f64(o.athlete_id as f64)])?,
                );
            } else {
                stmts.push(
                    db.prepare("UPDATE athletes SET current_streak = 0 WHERE id = ?1")
                        .bind(&[JsValue::from_f64(o.athlete_id as f64)])?,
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
                        "UPDATE athletes SET wins = wins + ?1, daily_goals_met = daily_goals_met + 1, current_streak = current_streak + 1 WHERE id = ?2",
                    )
                    .bind(&[
                        JsValue::from_f64(win_inc as f64),
                        JsValue::from_f64(o.athlete_id as f64),
                    ])?,
                );
            } else {
                stmts.push(
                    db.prepare(
                        "UPDATE athletes SET wins = wins + ?1, current_streak = 0 WHERE id = ?2",
                    )
                    .bind(&[
                        JsValue::from_f64(win_inc as f64),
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
        let notifs = build_daily_win_notifications(&plan, "2026-12-17", 500.0);

        let ids: Vec<i64> = notifs.iter().map(|n| n.athlete_id).collect();
        assert_eq!(ids, vec![1, 3, 4]);
        assert_eq!(notifs[0].copy.tag, "ft-win-2026-12-17");
        assert_eq!(notifs[1].copy.tag, "ft-streak-2026-12-17");
        assert_eq!(notifs[2].copy.tag, "ft-streak-2026-12-17");

        // Sub-goal winner gets ONE combined notification, not two
        let sub_pts = HashMap::from([(1, 320.0), (2, 100.0)]);
        let sub_plan = compute_rollover_plan(&athletes[0..2], &sub_pts, 500.0);
        let sub_notifs = build_daily_win_notifications(&sub_plan, "2026-12-17", 500.0);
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
        let notifs = build_daily_win_notifications(&plan, "2026-12-17", 500.0);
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
}

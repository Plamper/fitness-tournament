use crate::db::{
    compute_day_points_by_athlete, get_athlete_maxes, get_logs_for_date, list_athletes,
    load_scoring_config, now_utc_iso, yesterday_berlin,
};
use serde::Serialize;
use wasm_bindgen::JsValue;
use worker::{D1Database, D1PreparedStatement, Result};

#[derive(Debug, Serialize)]
pub struct RolloverSummary {
    pub tournament_date: String,
    pub already_processed: bool,
    pub winner_names: Vec<String>,
    pub winner_points: f64,
    pub goals_met_count: usize,
}

#[derive(serde::Deserialize)]
struct ExistsRow {
    #[allow(dead_code)]
    tournament_date: String,
}

/// Idempotently compute daily winners, daily goals met, and streaks for `tournament_date`.
/// Note: Because `athletes.wins`, `daily_goals_met`, and `current_streak` are cumulative counters,
/// cron skips dates already present in `daily_rollovers`.
pub async fn run_rollover_for_date(
    db: &D1Database,
    tournament_date: &str,
) -> Result<RolloverSummary> {
    let existing = db
        .prepare("SELECT tournament_date FROM daily_rollovers WHERE tournament_date = ?1 LIMIT 1")
        .bind(&[JsValue::from_str(tournament_date)])?
        .all()
        .await?
        .results::<ExistsRow>()?;

    if !existing.is_empty() {
        return Ok(RolloverSummary {
            tournament_date: tournament_date.to_string(),
            already_processed: true,
            winner_names: vec![],
            winner_points: 0.0,
            goals_met_count: 0,
        });
    }

    let scoring = load_scoring_config(db).await?;
    let athletes = list_athletes(db, true).await?;
    let maxes = get_athlete_maxes(db, &athletes, &scoring).await?;
    let logs = get_logs_for_date(db, tournament_date).await?;
    let points_by_id = compute_day_points_by_athlete(&logs, &maxes, &scoring);
    let daily_goal = scoring.settings.daily_goal_points;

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

    let mut stmts: Vec<D1PreparedStatement> = Vec::new();
    let mut snapshot: Vec<serde_json::Value> = Vec::new();
    let mut goals_met_count = 0usize;

    for a in &athletes {
        let pts = points_by_id.get(&a.id).copied().unwrap_or(0.0);
        let goal_met = pts >= daily_goal;
        if goal_met {
            goals_met_count += 1;
        }
        let is_winner = winner_ids.contains(&a.id);

        snapshot.push(serde_json::json!({
            "athlete_id": a.id,
            "display_name": a.display_name,
            "points": pts,
            "goal_met": goal_met,
            "winner": is_winner,
        }));

        let win_inc = if is_winner { 1 } else { 0 };
        if goal_met {
            stmts.push(
                db.prepare(
                    "UPDATE athletes SET wins = wins + ?1, daily_goals_met = daily_goals_met + 1, current_streak = current_streak + 1 WHERE id = ?2",
                )
                .bind(&[JsValue::from_f64(win_inc as f64), JsValue::from_f64(a.id as f64)])?,
            );
        } else {
            stmts.push(
                db.prepare(
                    "UPDATE athletes SET wins = wins + ?1, current_streak = 0 WHERE id = ?2",
                )
                .bind(&[
                    JsValue::from_f64(win_inc as f64),
                    JsValue::from_f64(a.id as f64),
                ])?,
            );
        }
    }

    let winner_ids_json =
        serde_json::to_string(&winner_ids).map_err(|e| worker::Error::RustError(e.to_string()))?;
    let snapshot_json =
        serde_json::to_string(&snapshot).map_err(|e| worker::Error::RustError(e.to_string()))?;
    let processed_at = now_utc_iso();

    stmts.push(
        db.prepare(
            "INSERT INTO daily_rollovers (tournament_date, winner_athlete_ids, winner_points, scores_snapshot_json, processed_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        )
        .bind(&[
            JsValue::from_str(tournament_date),
            JsValue::from_str(&winner_ids_json),
            JsValue::from_f64(max_points),
            JsValue::from_str(&snapshot_json),
            JsValue::from_str(&processed_at),
        ])?,
    );

    // Also prune expired sessions opportunistically
    stmts.push(
        db.prepare("DELETE FROM sessions WHERE expires_at <= ?1")
            .bind(&[JsValue::from_str(&processed_at)])?,
    );

    db.batch(stmts).await?;

    Ok(RolloverSummary {
        tournament_date: tournament_date.to_string(),
        already_processed: false,
        winner_names,
        winner_points: max_points,
        goals_met_count,
    })
}

pub async fn run_scheduled_rollover(db: &D1Database) -> Result<()> {
    let target = yesterday_berlin();
    let summary = run_rollover_for_date(db, &target).await?;
    worker::console_log!(
        "Rollover check for {}: already_processed={}, winners={:?}, points={:.2}, goals_met={}",
        summary.tournament_date,
        summary.already_processed,
        summary.winner_names,
        summary.winner_points,
        summary.goals_met_count
    );
    Ok(())
}

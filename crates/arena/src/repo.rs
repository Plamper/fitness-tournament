use chrono::Utc;
use fitness_scoring::parse_tags_json;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use wasm_bindgen::JsValue;
use worker::{D1Database, D1PreparedStatement, Result};

#[derive(Debug, Clone, Deserialize)]
pub struct BossRunRow {
    pub id: i64,
    pub week_key: String,
    pub boss_type: String,
    pub hp: i64,
    pub max_hp: i64,
    pub armor: i64,
    pub max_armor: i64,
    pub team_hp: i64,
    pub team_max_hp: i64,
    pub daily_block: i64,
    pub daily_damage_dealt: i64,
    pub daily_shield_locked: i64,
    pub is_vulnerable_today: i64,
    pub is_cursed: i64,
    pub phase: i64,
    pub current_intent: String,
    pub aggro_user_id: Option<i64>,
    pub slayer_user_id: Option<i64>,
    pub status: String,
    pub weekly_card_pool_json: String,
    pub last_turn_processed_date: Option<String>,
    pub last_morning_push_date: Option<String>,
    pub last_hit_alert_sent_at: Option<String>,
    pub started_at: String,
    pub defeated_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BossEventRow {
    pub id: i64,
    pub run_id: i64,
    pub user_id: Option<i64>,
    pub tournament_date: String,
    pub event_type: String,
    pub damage: i64,
    pub block: i64,
    pub impact: i64,
    pub is_crit: i64,
    pub fx_id: String,
    pub metadata_json: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ArenaLoadoutRow {
    pub run_id: i64,
    pub user_id: i64,
    pub card_1: String,
    pub card_2: String,
    pub card_1_used_at: Option<String>,
    pub card_2_used_at: Option<String>,
    pub active_buff_json: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UserCosmeticsRow {
    pub user_id: i64,
    pub equipped_fx_id: String,
    pub equipped_armor_id: String,
    pub equipped_weapon_id: String,
    pub equipped_shield_id: String,
    pub equipped_title_id: Option<String>,
    pub unlocked_fx_json: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ArenaHofRow {
    pub id: i64,
    pub run_id: i64,
    pub week_key: String,
    pub boss_type: String,
    pub boss_name: String,
    pub title_kind: String,
    pub athlete_id: i64,
    pub score_value: i64,
    pub achieved_date: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AthleteNameRow {
    pub id: i64,
    pub display_name: String,
    pub is_active: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WrappedEditionMeta {
    pub id: i64,
    pub title: String,
    pub group_payload_json: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DailyQuestLogRow {
    pub name: String,
    pub description: String,
    pub tags: String,
}

#[derive(Debug, Deserialize)]
struct IdRow {
    id: i64,
}

#[derive(Debug, Deserialize)]
struct LoggedAtRow {
    logged_at: String,
}

#[derive(Debug, Deserialize)]
struct ItemNameRow {
    item_name: String,
}

#[derive(Debug, Deserialize)]
struct ExerciseTagRow {
    name: String,
    tags: String,
}

#[derive(Debug, Deserialize)]
struct RolloverSnapshotRow {
    scores_snapshot_json: String,
}

#[derive(Debug, Deserialize)]
struct PayloadJsonRow {
    payload_json: String,
}

pub fn now_utc_iso() -> String {
    Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

pub fn i64_js(v: i64) -> JsValue {
    JsValue::from_f64(v as f64)
}

pub fn opt_i64_js(v: Option<i64>) -> JsValue {
    match v {
        Some(x) => JsValue::from_f64(x as f64),
        None => JsValue::NULL,
    }
}

pub fn opt_str_js(v: Option<&str>) -> JsValue {
    match v {
        Some(s) => JsValue::from_str(s),
        None => JsValue::NULL,
    }
}

pub async fn load_athletes(db: &D1Database) -> Result<Vec<AthleteNameRow>> {
    db.prepare("SELECT id, display_name, is_active FROM athletes ORDER BY id ASC")
        .all()
        .await?
        .results::<AthleteNameRow>()
}

pub async fn load_boss_run_by_week(db: &D1Database, week_key: &str) -> Result<Option<BossRunRow>> {
    let rows = db
        .prepare(
            "SELECT id, week_key, boss_type, hp, max_hp, armor, max_armor, team_hp, team_max_hp, \
             daily_block, daily_damage_dealt, daily_shield_locked, is_vulnerable_today, is_cursed, \
             phase, current_intent, aggro_user_id, slayer_user_id, status, weekly_card_pool_json, \
             last_turn_processed_date, last_morning_push_date, last_hit_alert_sent_at, started_at, defeated_at \
             FROM boss_runs WHERE week_key = ?1 LIMIT 1",
        )
        .bind(&[JsValue::from_str(week_key)])?
        .all()
        .await?
        .results::<BossRunRow>()?;
    Ok(rows.into_iter().next())
}

pub async fn load_latest_active_boss_run(db: &D1Database) -> Result<Option<BossRunRow>> {
    let rows = db
        .prepare(
            "SELECT id, week_key, boss_type, hp, max_hp, armor, max_armor, team_hp, team_max_hp, \
             daily_block, daily_damage_dealt, daily_shield_locked, is_vulnerable_today, is_cursed, \
             phase, current_intent, aggro_user_id, slayer_user_id, status, weekly_card_pool_json, \
             last_turn_processed_date, last_morning_push_date, last_hit_alert_sent_at, started_at, defeated_at \
             FROM boss_runs WHERE status = 'active' ORDER BY id DESC LIMIT 1",
        )
        .all()
        .await?
        .results::<BossRunRow>()?;
    Ok(rows.into_iter().next())
}

pub async fn load_latest_boss_run(db: &D1Database) -> Result<Option<BossRunRow>> {
    let rows = db
        .prepare(
            "SELECT id, week_key, boss_type, hp, max_hp, armor, max_armor, team_hp, team_max_hp, \
             daily_block, daily_damage_dealt, daily_shield_locked, is_vulnerable_today, is_cursed, \
             phase, current_intent, aggro_user_id, slayer_user_id, status, weekly_card_pool_json, \
             last_turn_processed_date, last_morning_push_date, last_hit_alert_sent_at, started_at, defeated_at \
             FROM boss_runs ORDER BY id DESC LIMIT 1",
        )
        .all()
        .await?
        .results::<BossRunRow>()?;
    Ok(rows.into_iter().next())
}

pub async fn load_boss_run_by_id(db: &D1Database, run_id: i64) -> Result<Option<BossRunRow>> {
    let rows = db
        .prepare(
            "SELECT id, week_key, boss_type, hp, max_hp, armor, max_armor, team_hp, team_max_hp, \
             daily_block, daily_damage_dealt, daily_shield_locked, is_vulnerable_today, is_cursed, \
             phase, current_intent, aggro_user_id, slayer_user_id, status, weekly_card_pool_json, \
             last_turn_processed_date, last_morning_push_date, last_hit_alert_sent_at, started_at, defeated_at \
             FROM boss_runs WHERE id = ?1 LIMIT 1",
        )
        .bind(&[i64_js(run_id)])?
        .all()
        .await?
        .results::<BossRunRow>()?;
    Ok(rows.into_iter().next())
}

#[allow(clippy::too_many_arguments)]
pub async fn insert_or_get_boss_run(
    db: &D1Database,
    week_key: &str,
    boss_type: &str,
    max_hp: i64,
    max_armor: i64,
    team_max_hp: i64,
    intent: &str,
    card_pool_json: &str,
    started_at: &str,
) -> Result<BossRunRow> {
    db.prepare(
        "INSERT OR IGNORE INTO boss_runs \
         (week_key, boss_type, hp, max_hp, armor, max_armor, team_hp, team_max_hp, \
          daily_block, daily_damage_dealt, daily_shield_locked, is_vulnerable_today, is_cursed, \
          phase, current_intent, status, weekly_card_pool_json, started_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, 0, 0, 0, 0, 1, ?9, 'active', ?10, ?11)",
    )
    .bind(&[
        JsValue::from_str(week_key),
        JsValue::from_str(boss_type),
        i64_js(max_hp),
        i64_js(max_hp),
        i64_js(max_armor),
        i64_js(max_armor),
        i64_js(team_max_hp),
        i64_js(team_max_hp),
        JsValue::from_str(intent),
        JsValue::from_str(card_pool_json),
        JsValue::from_str(started_at),
    ])?
    .run()
    .await?;

    load_boss_run_by_week(db, week_key)
        .await?
        .ok_or_else(|| worker::Error::RustError(format!("Failed to create boss run {week_key}")))
}

pub async fn expire_old_active_runs(db: &D1Database, keep_week_key: &str) -> Result<()> {
    db.prepare(
        "UPDATE boss_runs SET status = 'expired' WHERE status = 'active' AND week_key != ?1",
    )
    .bind(&[JsValue::from_str(keep_week_key)])?
    .run()
    .await?;
    Ok(())
}

pub async fn load_boss_events_for_run(db: &D1Database, run_id: i64) -> Result<Vec<BossEventRow>> {
    db.prepare(
        "SELECT id, run_id, user_id, tournament_date, event_type, damage, block, impact, \
         is_crit, fx_id, metadata_json, created_at \
         FROM boss_events WHERE run_id = ?1 ORDER BY id ASC",
    )
    .bind(&[i64_js(run_id)])?
    .all()
    .await?
    .results::<BossEventRow>()
}

pub async fn load_boss_events_for_run_date(
    db: &D1Database,
    run_id: i64,
    tournament_date: &str,
) -> Result<Vec<BossEventRow>> {
    db.prepare(
        "SELECT id, run_id, user_id, tournament_date, event_type, damage, block, impact, \
         is_crit, fx_id, metadata_json, created_at \
         FROM boss_events WHERE run_id = ?1 AND tournament_date = ?2 ORDER BY id ASC",
    )
    .bind(&[i64_js(run_id), JsValue::from_str(tournament_date)])?
    .all()
    .await?
    .results::<BossEventRow>()
}

#[allow(clippy::too_many_arguments)]
pub async fn insert_boss_event(
    db: &D1Database,
    run_id: i64,
    user_id: Option<i64>,
    tournament_date: &str,
    event_type: &str,
    damage: i64,
    block: i64,
    impact: i64,
    is_crit: bool,
    fx_id: &str,
    metadata_json: &str,
    created_at: &str,
) -> Result<i64> {
    let rows = db
        .prepare(
            "INSERT INTO boss_events \
             (run_id, user_id, tournament_date, event_type, damage, block, impact, is_crit, fx_id, metadata_json, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
             RETURNING id",
        )
        .bind(&[
            i64_js(run_id),
            opt_i64_js(user_id),
            JsValue::from_str(tournament_date),
            JsValue::from_str(event_type),
            i64_js(damage),
            i64_js(block),
            i64_js(impact),
            i64_js(i64::from(is_crit)),
            JsValue::from_str(fx_id),
            JsValue::from_str(metadata_json),
            JsValue::from_str(created_at),
        ])?
        .all()
        .await?
        .results::<IdRow>()?;

    rows.into_iter()
        .next()
        .map(|r| r.id)
        .ok_or_else(|| worker::Error::RustError("Inserted boss_event missing id".to_string()))
}

pub async fn delete_boss_event_by_id(db: &D1Database, event_id: i64) -> Result<()> {
    db.prepare("DELETE FROM boss_events WHERE id = ?1")
        .bind(&[i64_js(event_id)])?
        .run()
        .await?;
    Ok(())
}

pub async fn load_loadouts_for_run(db: &D1Database, run_id: i64) -> Result<Vec<ArenaLoadoutRow>> {
    db.prepare(
        "SELECT run_id, user_id, card_1, card_2, card_1_used_at, card_2_used_at, active_buff_json \
         FROM arena_loadouts WHERE run_id = ?1",
    )
    .bind(&[i64_js(run_id)])?
    .all()
    .await?
    .results::<ArenaLoadoutRow>()
}

pub async fn load_loadout(
    db: &D1Database,
    run_id: i64,
    user_id: i64,
) -> Result<Option<ArenaLoadoutRow>> {
    let rows = db
        .prepare(
            "SELECT run_id, user_id, card_1, card_2, card_1_used_at, card_2_used_at, active_buff_json \
             FROM arena_loadouts WHERE run_id = ?1 AND user_id = ?2 LIMIT 1",
        )
        .bind(&[i64_js(run_id), i64_js(user_id)])?
        .all()
        .await?
        .results::<ArenaLoadoutRow>()?;
    Ok(rows.into_iter().next())
}

pub async fn upsert_loadout(
    db: &D1Database,
    run_id: i64,
    user_id: i64,
    card_1: &str,
    card_2: &str,
) -> Result<()> {
    db.prepare(
        "INSERT INTO arena_loadouts (run_id, user_id, card_1, card_2, active_buff_json) \
         VALUES (?1, ?2, ?3, ?4, '{}') \
         ON CONFLICT(run_id, user_id) DO UPDATE SET \
           card_1 = excluded.card_1, \
           card_2 = excluded.card_2",
    )
    .bind(&[
        i64_js(run_id),
        i64_js(user_id),
        JsValue::from_str(card_1),
        JsValue::from_str(card_2),
    ])?
    .run()
    .await?;
    Ok(())
}

pub fn stmt_update_loadout_buff(
    db: &D1Database,
    run_id: i64,
    user_id: i64,
    buff_json: &str,
) -> Result<D1PreparedStatement> {
    db.prepare("UPDATE arena_loadouts SET active_buff_json = ?1 WHERE run_id = ?2 AND user_id = ?3")
        .bind(&[
            JsValue::from_str(buff_json),
            i64_js(run_id),
            i64_js(user_id),
        ])
}

pub async fn update_loadout_buff(
    db: &D1Database,
    run_id: i64,
    user_id: i64,
    buff_json: &str,
) -> Result<()> {
    stmt_update_loadout_buff(db, run_id, user_id, buff_json)?
        .run()
        .await?;
    Ok(())
}

pub async fn mark_loadout_card_used(
    db: &D1Database,
    run_id: i64,
    user_id: i64,
    slot: u8,
    used_at: &str,
    buff_json: &str,
) -> Result<()> {
    let sql = if slot == 1 {
        "UPDATE arena_loadouts SET card_1_used_at = ?1, active_buff_json = ?2 WHERE run_id = ?3 AND user_id = ?4"
    } else {
        "UPDATE arena_loadouts SET card_2_used_at = ?1, active_buff_json = ?2 WHERE run_id = ?3 AND user_id = ?4"
    };
    db.prepare(sql)
        .bind(&[
            JsValue::from_str(used_at),
            JsValue::from_str(buff_json),
            i64_js(run_id),
            i64_js(user_id),
        ])?
        .run()
        .await?;
    Ok(())
}

pub async fn load_all_user_cosmetics(db: &D1Database) -> Result<Vec<UserCosmeticsRow>> {
    db.prepare(
        "SELECT user_id, equipped_fx_id, equipped_armor_id, equipped_weapon_id, \
         equipped_shield_id, equipped_title_id, unlocked_fx_json, updated_at \
         FROM user_cosmetics",
    )
    .all()
    .await?
    .results::<UserCosmeticsRow>()
}

pub async fn load_user_cosmetics(
    db: &D1Database,
    user_id: i64,
) -> Result<Option<UserCosmeticsRow>> {
    let rows = db
        .prepare(
            "SELECT user_id, equipped_fx_id, equipped_armor_id, equipped_weapon_id, \
             equipped_shield_id, equipped_title_id, unlocked_fx_json, updated_at \
             FROM user_cosmetics WHERE user_id = ?1 LIMIT 1",
        )
        .bind(&[i64_js(user_id)])?
        .all()
        .await?
        .results::<UserCosmeticsRow>()?;
    Ok(rows.into_iter().next())
}

#[allow(clippy::too_many_arguments)]
pub async fn upsert_user_cosmetics(
    db: &D1Database,
    user_id: i64,
    armor: &str,
    weapon: &str,
    shield: &str,
    fx_id: &str,
    title_id: Option<&str>,
    now_iso: &str,
) -> Result<()> {
    db.prepare(
        "INSERT INTO user_cosmetics \
         (user_id, equipped_fx_id, equipped_armor_id, equipped_weapon_id, equipped_shield_id, equipped_title_id, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
         ON CONFLICT(user_id) DO UPDATE SET \
           equipped_fx_id = excluded.equipped_fx_id, \
           equipped_armor_id = excluded.equipped_armor_id, \
           equipped_weapon_id = excluded.equipped_weapon_id, \
           equipped_shield_id = excluded.equipped_shield_id, \
           equipped_title_id = excluded.equipped_title_id, \
           updated_at = excluded.updated_at",
    )
    .bind(&[
        i64_js(user_id),
        JsValue::from_str(fx_id),
        JsValue::from_str(armor),
        JsValue::from_str(weapon),
        JsValue::from_str(shield),
        opt_str_js(title_id),
        JsValue::from_str(now_iso),
    ])?
    .run()
    .await?;
    Ok(())
}

pub async fn grant_fx_unlock(
    db: &D1Database,
    user_id: i64,
    fx_id: &str,
    now_iso: &str,
) -> Result<()> {
    let existing = load_user_cosmetics(db, user_id).await?;
    let mut unlocked: HashSet<String> = existing
        .as_ref()
        .map(|r| parse_tags_json(&r.unlocked_fx_json).into_iter().collect())
        .unwrap_or_default();
    unlocked.insert("default_strike".to_string());
    unlocked.insert("thunder_strike".to_string());
    if !unlocked.insert(fx_id.to_string()) && existing.is_some() {
        return Ok(());
    }
    let mut list: Vec<String> = unlocked.into_iter().collect();
    list.sort();
    let json = serde_json::to_string(&list)
        .unwrap_or_else(|_| "[\"default_strike\",\"thunder_strike\"]".to_string());

    db.prepare(
        "INSERT INTO user_cosmetics (user_id, unlocked_fx_json, updated_at) \
         VALUES (?1, ?2, ?3) \
         ON CONFLICT(user_id) DO UPDATE SET \
           unlocked_fx_json = excluded.unlocked_fx_json, \
           updated_at = excluded.updated_at",
    )
    .bind(&[
        i64_js(user_id),
        JsValue::from_str(&json),
        JsValue::from_str(now_iso),
    ])?
    .run()
    .await?;
    Ok(())
}

pub async fn load_arena_hof_rows(db: &D1Database) -> Result<Vec<ArenaHofRow>> {
    db.prepare(
        "SELECT id, run_id, week_key, boss_type, boss_name, title_kind, athlete_id, \
         score_value, achieved_date, created_at \
         FROM arena_hall_of_fame ORDER BY achieved_date DESC, run_id DESC, id ASC",
    )
    .all()
    .await?
    .results::<ArenaHofRow>()
}

pub async fn load_arena_hof_for_athlete(
    db: &D1Database,
    athlete_id: i64,
) -> Result<Vec<ArenaHofRow>> {
    db.prepare(
        "SELECT id, run_id, week_key, boss_type, boss_name, title_kind, athlete_id, \
         score_value, achieved_date, created_at \
         FROM arena_hall_of_fame WHERE athlete_id = ?1 ORDER BY achieved_date DESC, run_id DESC",
    )
    .bind(&[i64_js(athlete_id)])?
    .all()
    .await?
    .results::<ArenaHofRow>()
}

#[allow(clippy::too_many_arguments)]
pub async fn upsert_arena_hof_trophy(
    db: &D1Database,
    run_id: i64,
    week_key: &str,
    boss_type: &str,
    boss_name: &str,
    title_kind: &str,
    athlete_id: i64,
    score_value: i64,
    achieved_date: &str,
    created_at: &str,
) -> Result<()> {
    db.prepare(
        "INSERT INTO arena_hall_of_fame \
         (run_id, week_key, boss_type, boss_name, title_kind, athlete_id, score_value, achieved_date, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
         ON CONFLICT(run_id, title_kind) DO UPDATE SET \
           athlete_id = excluded.athlete_id, \
           score_value = excluded.score_value, \
           achieved_date = excluded.achieved_date",
    )
    .bind(&[
        i64_js(run_id),
        JsValue::from_str(week_key),
        JsValue::from_str(boss_type),
        JsValue::from_str(boss_name),
        JsValue::from_str(title_kind),
        i64_js(athlete_id),
        i64_js(score_value),
        JsValue::from_str(achieved_date),
        JsValue::from_str(created_at),
    ])?
    .run()
    .await?;
    Ok(())
}

pub async fn delete_arena_hof_for_run(db: &D1Database, run_id: i64) -> Result<()> {
    db.prepare("DELETE FROM arena_hall_of_fame WHERE run_id = ?1")
        .bind(&[i64_js(run_id)])?
        .run()
        .await?;
    Ok(())
}

/// Read up to 28 settled days from `daily_rollovers` (read-only), chunk into complete 7-day
/// weeks, and return summed group weekly point totals for 105% HP scaling.
pub async fn load_weekly_totals_for_hp(db: &D1Database) -> Result<Vec<f64>> {
    let rows = db
        .prepare(
            "SELECT scores_snapshot_json FROM daily_rollovers \
             WHERE streak_processed_at IS NOT NULL \
             ORDER BY tournament_date DESC LIMIT 28",
        )
        .all()
        .await?
        .results::<RolloverSnapshotRow>()?;

    let mut daily_totals: Vec<f64> = Vec::new();
    for row in rows {
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&row.scores_snapshot_json) else {
            continue;
        };
        if val.get("imported").and_then(|b| b.as_bool()) == Some(true) {
            continue;
        }
        let Some(arr) = val.as_array() else {
            continue;
        };
        let sum: f64 = arr
            .iter()
            .filter_map(|entry| entry.get("points").and_then(|p| p.as_f64()))
            .filter(|p| p.is_finite() && *p > 0.0)
            .sum();
        daily_totals.push(sum);
    }

    if daily_totals.len() < 7 {
        return Ok(Vec::new());
    }

    let mut weekly_totals = Vec::new();
    for chunk in daily_totals.as_chunks::<7>().0 {
        let wsum: f64 = chunk.iter().sum();
        if wsum > 0.0 {
            weekly_totals.push(wsum);
        }
    }
    Ok(weekly_totals)
}

/// Read-only check using `idx_activity_logs_athlete_date` whether `athlete_id` has any active log on `ymd`.
pub async fn has_any_log_on_date(db: &D1Database, athlete_id: i64, ymd: &str) -> Result<bool> {
    let rows = db
        .prepare(
            "SELECT id FROM activity_logs \
             WHERE athlete_id = ?1 AND tournament_date = ?2 AND deleted_at IS NULL LIMIT 1",
        )
        .bind(&[i64_js(athlete_id), JsValue::from_str(ymd)])?
        .all()
        .await?
        .results::<IdRow>()?;
    Ok(!rows.is_empty())
}

/// Read-only latest exercise log timestamp for `(athlete_id, ymd)` using `idx_activity_logs_athlete_date`.
pub async fn load_athlete_latest_set_time(
    db: &D1Database,
    athlete_id: i64,
    ymd: &str,
) -> Result<Option<String>> {
    let rows = db
        .prepare(
            "SELECT logged_at FROM activity_logs \
             WHERE athlete_id = ?1 AND tournament_date = ?2 AND entry_type = 'exercise' \
             AND deleted_at IS NULL ORDER BY logged_at DESC, id DESC LIMIT 1",
        )
        .bind(&[i64_js(athlete_id), JsValue::from_str(ymd)])?
        .all()
        .await?
        .results::<LoggedAtRow>()?;
    Ok(rows.into_iter().next().map(|r| r.logged_at))
}

/// Read-only distinct exercise names logged today for `(athlete_id, ymd)` using `idx_activity_logs_athlete_date`.
pub async fn load_athlete_exercise_names_on_date(
    db: &D1Database,
    athlete_id: i64,
    ymd: &str,
) -> Result<Vec<String>> {
    let rows = db
        .prepare(
            "SELECT item_name FROM activity_logs \
             WHERE athlete_id = ?1 AND tournament_date = ?2 AND entry_type = 'exercise' \
             AND deleted_at IS NULL",
        )
        .bind(&[i64_js(athlete_id), JsValue::from_str(ymd)])?
        .all()
        .await?
        .results::<ItemNameRow>()?;
    let mut set = HashSet::new();
    let mut out = Vec::new();
    for r in rows {
        if set.insert(r.item_name.clone()) {
            out.push(r.item_name);
        }
    }
    Ok(out)
}

/// Read-only quest rows claimed today for `(athlete_id, ymd)`.
pub async fn load_athlete_quests_on_date(
    db: &D1Database,
    athlete_id: i64,
    ymd: &str,
) -> Result<Vec<DailyQuestLogRow>> {
    let rows = db
        .prepare(
            "SELECT q.name, q.description, q.tags \
             FROM activity_logs a \
             JOIN quests q ON q.name = a.item_name \
             WHERE a.athlete_id = ?1 AND a.tournament_date = ?2 \
               AND a.entry_type = 'quest' AND a.deleted_at IS NULL",
        )
        .bind(&[i64_js(athlete_id), JsValue::from_str(ymd)])?
        .all()
        .await?
        .results::<DailyQuestLogRow>()?;
    Ok(rows)
}

pub async fn load_exercise_tags_map(db: &D1Database) -> Result<HashMap<String, Vec<String>>> {
    let rows = db
        .prepare("SELECT name, tags FROM exercises")
        .all()
        .await?
        .results::<ExerciseTagRow>()?;
    let mut map = HashMap::with_capacity(rows.len());
    for r in rows {
        map.insert(r.name, parse_tags_json(&r.tags));
    }
    Ok(map)
}

/// Gracefully read published/archived Wrapped editions; returns empty Vec if table is missing.
pub async fn load_wrapped_editions_safe(db: &D1Database) -> Vec<WrappedEditionMeta> {
    let res = db
        .prepare(
            "SELECT id, title, group_payload_json FROM wrapped_editions \
             WHERE status IN ('live', 'archived') ORDER BY id DESC",
        )
        .all()
        .await;
    match res {
        Ok(r) => r.results::<WrappedEditionMeta>().unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

/// Gracefully read one athlete's Wrapped snapshot JSON; returns None on missing table/row.
pub async fn load_wrapped_snapshot_json_safe(
    db: &D1Database,
    edition_id: i64,
    athlete_id: i64,
) -> Option<String> {
    let stmt = db
        .prepare(
            "SELECT payload_json FROM wrapped_snapshots \
             WHERE edition_id = ?1 AND athlete_id = ?2 LIMIT 1",
        )
        .bind(&[i64_js(edition_id), i64_js(athlete_id)])
        .ok()?;
    let res = stmt.all().await.ok()?;
    res.results::<PayloadJsonRow>()
        .ok()
        .and_then(|v| v.into_iter().next().map(|r| r.payload_json))
}

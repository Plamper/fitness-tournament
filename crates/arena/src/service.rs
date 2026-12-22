use crate::bosses::{boss_by_type, next_boss_after, roll_next_intent, BossIntent, BOSS_ROSTER};
use crate::cards::{
    card_pool_dtos, default_weekly_card_pool_json, evaluate_cast_condition, ActiveBuffState,
    CardId, CastContext, GauntletDuel, NextSetBuff,
};
use crate::combat::{
    armor_segments, compute_dynamic_boss_hp, compute_max_armor, daily_damage_cap, phase_floor_hp,
    resolve_midnight_turn, resolve_sets_combat, DuelEntry, MidnightTurnInput, SetCombatInput,
};
use crate::cosmetics::{
    build_cosmetics_view, name_matches_winner_list, validate_cosmetics_update, CosmeticsState,
    EarnedTitle,
};
use crate::repo::{
    self, i64_js, now_utc_iso, opt_i64_js, opt_str_js, stmt_update_loadout_buff, ArenaLoadoutRow,
    BossEventRow, BossRunRow, UserCosmeticsRow,
};
use crate::{
    current_iso_week_key, ArenaActionEvent, ArenaEventDto, ArenaHofRunView, ArenaHofTrophyView,
    ArenaNotification, ArenaStateSnapshot, BossStateDto, CardDefDto, CardSlotViewDto,
    CosmeticsView, EquipmentDto, LoadoutViewDto, PartyMemberDto, TeamStateDto,
};
use chrono::{DateTime, Duration, NaiveDate};
use fitness_scoring::parse_tags_json;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use wasm_bindgen::JsValue;
use worker::{D1Database, D1PreparedStatement, Result};

const ARENA_PUSH_TTL_SECS: u32 = 3 * 3600;

pub struct SetImpactParams<'a> {
    pub athlete_id: i64,
    pub athlete_name: &'a str,
    pub tournament_date: &'a str,
    pub exercise_name: &'a str,
    pub exercise_tags: &'a [String],
    pub categories_count_in_exercise: usize,
    pub modifiers: &'a [String],
    pub added_load_pct: f64,
    pub sets: i64,
    pub per_set_points: f64,
    pub is_pr: bool,
    pub high_rep_bonus: bool,
    pub sets_logged_before_today: usize,
    pub activity_log_ids: &'a [i64],
}

pub struct SetImpactResult {
    pub action_event: ArenaActionEvent,
    pub notifications: Vec<ArenaNotification>,
}

fn prev_ymd(ymd: &str) -> String {
    NaiveDate::parse_from_str(ymd, "%Y-%m-%d")
        .map(|d| (d - Duration::days(1)).format("%Y-%m-%d").to_string())
        .unwrap_or_else(|_| ymd.to_string())
}

fn parse_buff_state(raw: &str) -> ActiveBuffState {
    serde_json::from_str::<ActiveBuffState>(raw).unwrap_or_default()
}

fn serialize_buff_state(state: &ActiveBuffState) -> String {
    serde_json::to_string(state).unwrap_or_else(|_| "{}".to_string())
}

fn equipment_from_row(row: Option<&UserCosmeticsRow>) -> EquipmentDto {
    match row {
        Some(r) => EquipmentDto {
            armor: r.equipped_armor_id.clone(),
            weapon: r.equipped_weapon_id.clone(),
            shield: r.equipped_shield_id.clone(),
            fx_id: r.equipped_fx_id.clone(),
        },
        None => EquipmentDto::default(),
    }
}

fn runtime_tags_for_set(modifiers: &[String], added_load_pct: f64) -> Vec<String> {
    let mut tags = Vec::new();
    if added_load_pct >= 10.0 {
        tags.push("heavy".to_string());
    }
    for m in modifiers {
        let lower = m.to_ascii_lowercase();
        if lower.contains("unilateral") && !tags.iter().any(|t| t == "unilateral") {
            tags.push("unilateral".to_string());
        }
    }
    tags
}

pub fn is_form_stretch_quest(quest_tags: &str, name: &str, description: &str) -> bool {
    let parsed = parse_tags_json(quest_tags);
    if parsed.iter().any(|t| t == "form_stretch") {
        return true;
    }
    let hay = format!(
        "{} {}",
        name.to_ascii_lowercase(),
        description.to_ascii_lowercase()
    );
    [
        "stretch", "mobility", "form", "posture", "yoga", "wall y", "warm", "flexib",
    ]
    .iter()
    .any(|kw| hay.contains(kw))
}

fn parse_card_pool(raw_json: &str) -> Vec<CardDefDto> {
    let ids = serde_json::from_str::<Vec<String>>(raw_json).unwrap_or_default();
    let mut out = Vec::new();
    for id in ids {
        if let Some(card) = CardId::parse(&id) {
            out.push(card.def());
        }
    }
    if out.is_empty() {
        card_pool_dtos()
    } else {
        out
    }
}

#[derive(Default)]
struct AggStats {
    contribution: i64,
    damage: i64,
    block: i64,
    cleanse: i64,
    daily_damage: i64,
    daily_contribution: i64,
}

fn aggregate_events(
    events: &[BossEventRow],
    today_ymd: &str,
) -> (
    HashMap<i64, AggStats>,
    HashSet<i64>,
    Option<i64>,
    Option<i64>,
) {
    let mut stats: HashMap<i64, AggStats> = HashMap::new();
    let mut active_today: HashSet<i64> = HashSet::new();

    for ev in events {
        let Some(uid) = ev.user_id else {
            continue;
        };
        let entry = stats.entry(uid).or_default();
        entry.contribution += ev.impact;
        entry.damage += ev.damage;
        entry.block += ev.block;
        if ev.event_type == "cleanse" {
            entry.cleanse += 1;
        }
        if ev.tournament_date == today_ymd {
            if matches!(
                ev.event_type.as_str(),
                "hit" | "crit" | "block" | "armor_break" | "kill" | "cleanse"
            ) {
                active_today.insert(uid);
            }
            entry.daily_damage += ev.damage;
            entry.daily_contribution += ev.impact;
        }
    }

    let mvp_id = stats
        .iter()
        .filter(|(_, s)| s.contribution > 0)
        .max_by_key(|(uid, s)| (s.contribution, std::cmp::Reverse(**uid)))
        .map(|(uid, _)| *uid);

    let shieldwall_id = stats
        .iter()
        .filter(|(_, s)| s.block > 0)
        .max_by_key(|(uid, s)| (s.block, std::cmp::Reverse(**uid)))
        .map(|(uid, _)| *uid);

    (stats, active_today, mvp_id, shieldwall_id)
}

fn compute_aggro_from_daily(events: &[BossEventRow], date_ymd: &str) -> Option<i64> {
    let mut daily_dmg: HashMap<i64, i64> = HashMap::new();
    for ev in events {
        if ev.tournament_date == date_ymd {
            if let Some(uid) = ev.user_id {
                if ev.damage > 0 {
                    *daily_dmg.entry(uid).or_insert(0) += ev.damage;
                }
            }
        }
    }
    daily_dmg
        .into_iter()
        .filter(|(_, dmg)| *dmg > 0)
        .max_by_key(|(uid, dmg)| (*dmg, std::cmp::Reverse(*uid)))
        .map(|(uid, _)| uid)
}

pub async fn ensure_active_boss_run(db: &D1Database, today_ymd: &str) -> Result<BossRunRow> {
    let week_key = current_iso_week_key(today_ymd);
    if let Some(existing) = repo::load_boss_run_by_week(db, &week_key).await? {
        return Ok(existing);
    }

    let prev_run = repo::load_latest_boss_run(db).await?;
    let next_boss = match prev_run.as_ref() {
        Some(prev) => next_boss_after(&prev.boss_type),
        None => &BOSS_ROSTER[0],
    };

    repo::expire_old_active_runs(db, &week_key).await?;

    let weekly_totals = repo::load_weekly_totals_for_hp(db).await?;
    let max_hp = compute_dynamic_boss_hp(&weekly_totals);
    let max_armor = compute_max_armor(max_hp);
    let intent = roll_next_intent(prev_run.map_or(1, |r| r.id + 1), today_ymd, 1);
    let pool_json = default_weekly_card_pool_json();
    let started_at = now_utc_iso();

    repo::insert_or_get_boss_run(
        db,
        &week_key,
        next_boss.boss_type,
        max_hp,
        max_armor,
        next_boss.team_max_hp,
        intent.as_str(),
        &pool_json,
        &started_at,
    )
    .await
}

async fn build_cast_context(
    db: &D1Database,
    run: &BossRunRow,
    events: &[BossEventRow],
    agg_stats: &HashMap<i64, AggStats>,
    user_id: i64,
    today_ymd: &str,
) -> Result<CastContext> {
    let mut pr_logged_today = false;
    let mut high_rep_bonus_today = false;
    for ev in events {
        if ev.user_id == Some(user_id) && ev.tournament_date == today_ymd {
            if ev.is_crit != 0 {
                pr_logged_today = true;
            }
            if let Ok(meta) = serde_json::from_str::<serde_json::Value>(&ev.metadata_json) {
                if meta.get("high_rep_bonus").and_then(|v| v.as_bool()) == Some(true) {
                    high_rep_bonus_today = true;
                }
            }
        }
    }

    let boss_hp_pct = if run.max_hp > 0 {
        (run.hp.max(0) as f64 / run.max_hp as f64) * 100.0
    } else {
        0.0
    };

    let exercise_names = repo::load_athlete_exercise_names_on_date(db, user_id, today_ymd).await?;
    let tags_map = if exercise_names.is_empty() {
        HashMap::new()
    } else {
        repo::load_exercise_tags_map(db).await?
    };
    let mut cats = HashSet::new();
    for name in &exercise_names {
        if let Some(tags) = tags_map.get(name) {
            for t in tags {
                if matches!(t.as_str(), "push" | "pull" | "legs" | "core") {
                    cats.insert(t.clone());
                }
            }
        }
    }

    let mut logged_within_2h_of_aggro = false;
    if let Some(aggro_id) = run.aggro_user_id {
        if aggro_id != user_id {
            let my_ts = repo::load_athlete_latest_set_time(db, user_id, today_ymd).await?;
            let aggro_ts = repo::load_athlete_latest_set_time(db, aggro_id, today_ymd).await?;
            if let (Some(a), Some(b)) = (my_ts, aggro_ts) {
                if let (Ok(dt_a), Ok(dt_b)) = (
                    DateTime::parse_from_rfc3339(&a),
                    DateTime::parse_from_rfc3339(&b),
                ) {
                    logged_within_2h_of_aggro = (dt_a - dt_b).num_seconds().abs() <= 7200;
                }
            }
        }
    }

    let quests = repo::load_athlete_quests_on_date(db, user_id, today_ymd).await?;
    let form_stretch_quest_today = quests
        .iter()
        .any(|q| is_form_stretch_quest(&q.tags, &q.name, &q.description));

    let mut ranked: Vec<(i64, i64)> = agg_stats
        .iter()
        .map(|(&uid, s)| (uid, s.contribution))
        .filter(|(_, c)| *c > 0)
        .collect();
    ranked.sort_by_key(|(uid, c)| (std::cmp::Reverse(*c), *uid));
    let in_top3_weekly_contribution = ranked.iter().take(3).any(|(uid, _)| *uid == user_id);

    let yday = prev_ymd(today_ymd);
    let rested_yesterday = !repo::has_any_log_on_date(db, user_id, &yday).await?;

    Ok(CastContext {
        user_id,
        pr_logged_today,
        boss_hp_pct,
        high_rep_bonus_today,
        distinct_categories_today: cats.len(),
        aggro_user_id: run.aggro_user_id,
        logged_within_2h_of_aggro,
        form_stretch_quest_today,
        in_top3_weekly_contribution,
        rested_yesterday,
    })
}

fn build_loadout_view(
    loadout: &ArenaLoadoutRow,
    ctx: &CastContext,
    today_ymd: &str,
    names: &HashMap<i64, String>,
) -> LoadoutViewDto {
    let buff = parse_buff_state(&loadout.active_buff_json);
    let has_mirror_trap_armed = buff.mirror_trap_date.as_deref() == Some(today_ymd);
    let has_gauntlet_duel = buff
        .gauntlet_duel
        .as_ref()
        .is_some_and(|d| d.date == today_ymd);
    let gauntlet_target_name = if has_gauntlet_duel {
        buff.gauntlet_duel
            .as_ref()
            .and_then(|d| names.get(&d.target_user_id).cloned())
    } else {
        None
    };

    let mut cards = Vec::with_capacity(2);
    for (slot, card_str, used_at) in [
        (
            1u8,
            loadout.card_1.as_str(),
            loadout.card_1_used_at.as_deref(),
        ),
        (
            2u8,
            loadout.card_2.as_str(),
            loadout.card_2_used_at.as_deref(),
        ),
    ] {
        let Some(card_id) = CardId::parse(card_str) else {
            continue;
        };
        let def = card_id.def();
        let active_label = match card_id {
            CardId::MirrorTrap if has_mirror_trap_armed => Some("ARMED".to_string()),
            CardId::Gauntlet if has_gauntlet_duel => Some("DUEL ARMED".to_string()),
            _ => buff
                .next_set_buff
                .as_ref()
                .filter(|b| b.card_id == card_id.as_str() && b.charges_left > 0)
                .map(|b| format!("{}x LEFT", b.charges_left)),
        };

        let (status, condition_hint) = if active_label.is_some() {
            ("active".to_string(), def.condition_hint)
        } else if used_at.is_some() {
            ("used".to_string(), "Already cast this week.".to_string())
        } else {
            let (ok, reason) = evaluate_cast_condition(card_id, ctx);
            if ok {
                ("ready".to_string(), reason)
            } else {
                ("locked".to_string(), reason)
            }
        };

        cards.push(CardSlotViewDto {
            slot,
            card_id: def.id,
            name: def.name,
            short_name: def.short_name,
            description: def.description,
            condition_hint,
            status,
            accent: def.accent,
            active_label,
        });
    }

    LoadoutViewDto {
        run_id: loadout.run_id,
        cards,
        has_mirror_trap_armed,
        has_gauntlet_duel,
        gauntlet_target_name,
    }
}

pub async fn get_arena_state_snapshot(
    db: &D1Database,
    viewer_athlete_id: Option<i64>,
    today_ymd: &str,
    after_event_id: Option<i64>,
) -> Result<ArenaStateSnapshot> {
    let run = ensure_active_boss_run(db, today_ymd).await?;
    let boss_cfg = boss_by_type(&run.boss_type);
    let athletes = repo::load_athletes(db).await?;
    let names: HashMap<i64, String> = athletes
        .iter()
        .map(|a| (a.id, a.display_name.clone()))
        .collect();
    let events = repo::load_boss_events_for_run(db, run.id).await?;
    let cosmetics_rows = repo::load_all_user_cosmetics(db).await?;
    let cosmetics_map: HashMap<i64, &UserCosmeticsRow> =
        cosmetics_rows.iter().map(|r| (r.user_id, r)).collect();

    let (agg_stats, active_today, mvp_id, shieldwall_id) = aggregate_events(&events, today_ymd);

    let active_ids: Vec<i64> = athletes
        .iter()
        .filter(|a| a.is_active == 1)
        .map(|a| a.id)
        .collect();
    let title_labels = load_equipped_title_labels(db, &active_ids, today_ymd).await?;

    let mut party: Vec<PartyMemberDto> = athletes
        .iter()
        .filter(|a| a.is_active == 1 || agg_stats.contains_key(&a.id))
        .map(|a| {
            let s = agg_stats.get(&a.id);
            PartyMemberDto {
                athlete_id: a.id,
                name: a.display_name.clone(),
                contribution: s.map_or(0, |x| x.contribution),
                damage: s.map_or(0, |x| x.damage),
                block: s.map_or(0, |x| x.block),
                cleanse: s.map_or(0, |x| x.cleanse),
                daily_damage: s.map_or(0, |x| x.daily_damage),
                daily_contribution: s.map_or(0, |x| x.daily_contribution),
                rank: 0,
                is_me: viewer_athlete_id == Some(a.id),
                is_mvp: mvp_id == Some(a.id),
                is_aggro: run.aggro_user_id == Some(a.id),
                is_slayer: run.slayer_user_id == Some(a.id),
                is_shieldwall: shieldwall_id == Some(a.id),
                title_label: title_labels.get(&a.id).cloned(),
                equipment: equipment_from_row(cosmetics_map.get(&a.id).copied()),
            }
        })
        .collect();

    party.sort_by_key(|p| (std::cmp::Reverse(p.contribution), p.athlete_id));
    for (idx, p) in party.iter_mut().enumerate() {
        p.rank = idx + 1;
    }

    let intent = BossIntent::from_str_lossy(&run.current_intent);
    let boss_dto = BossStateDto {
        boss_type: boss_cfg.boss_type.to_string(),
        name: boss_cfg.name.to_string(),
        subtitle: boss_cfg.subtitle.to_string(),
        weakness_label: boss_cfg.weakness_label.to_string(),
        weakness_tags: boss_cfg
            .weakness_tags
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        sprite_key: boss_cfg.sprite_key.to_string(),
        tint_hex: boss_cfg.tint_hex.map(ToOwned::to_owned),
        hp: run.hp,
        max_hp: run.max_hp,
        armor: run.armor,
        max_armor: run.max_armor,
        armor_segments: armor_segments(run.armor, run.max_armor),
        phase: run.phase,
        intent: intent.as_str().to_string(),
        intent_label: intent.label().to_string(),
        intent_damage: intent.base_damage(),
        daily_damage_dealt: run.daily_damage_dealt,
        daily_damage_cap: daily_damage_cap(run.max_hp),
        daily_shield_locked: run.daily_shield_locked != 0,
        is_vulnerable: run.is_vulnerable_today != 0,
        is_cursed: run.is_cursed != 0,
        status: run.status.clone(),
        slayer_user_id: run.slayer_user_id,
        slayer_name: run.slayer_user_id.and_then(|id| names.get(&id).cloned()),
        aggro_user_id: run.aggro_user_id,
        aggro_name: run.aggro_user_id.and_then(|id| names.get(&id).cloned()),
    };

    let active_today_count = active_today.len();
    let team_dto = TeamStateDto {
        hp: run.team_hp,
        max_hp: run.team_max_hp,
        daily_block: run.daily_block,
        active_today_count,
        synergy_active: active_today_count >= 3,
    };

    let my_loadout = match viewer_athlete_id {
        Some(uid) => match repo::load_loadout(db, run.id, uid).await? {
            Some(lo) => {
                let ctx = build_cast_context(db, &run, &events, &agg_stats, uid, today_ymd).await?;
                Some(build_loadout_view(&lo, &ctx, today_ymd, &names))
            }
            None => None,
        },
        None => None,
    };

    let latest_event_id = events.last().map_or(0, |e| e.id);
    let filtered_events: Vec<&BossEventRow> = match after_event_id {
        Some(after) => events.iter().filter(|e| e.id > after).collect(),
        None => {
            let start = events.len().saturating_sub(25);
            events.iter().skip(start).collect()
        }
    };

    let recent_events = filtered_events
        .into_iter()
        .map(|ev| {
            let mut metadata: serde_json::Value = serde_json::from_str(&ev.metadata_json)
                .unwrap_or_else(|_| serde_json::Value::Object(serde_json::Map::new()));
            // Privacy firewall: never expose mirror_trap details for other users
            if ev.event_type == "card_cast" {
                if let Some(obj) = metadata.as_object_mut() {
                    if obj.get("card_id").and_then(|v| v.as_str()) == Some("mirror_trap")
                        && ev.user_id != viewer_athlete_id
                    {
                        obj.remove("card_id");
                        obj.insert("hidden".to_string(), serde_json::Value::Bool(true));
                    }
                }
            }
            ArenaEventDto {
                id: ev.id,
                event_type: ev.event_type.clone(),
                actor_id: ev.user_id,
                actor_name: ev.user_id.and_then(|id| names.get(&id).cloned()),
                damage: ev.damage,
                block: ev.block,
                impact: ev.impact,
                is_crit: ev.is_crit != 0,
                fx_id: ev.fx_id.clone(),
                metadata,
                created_at: ev.created_at.clone(),
            }
        })
        .collect();

    Ok(ArenaStateSnapshot {
        run_id: run.id,
        week_key: run.week_key,
        boss: boss_dto,
        team: team_dto,
        party,
        card_pool: parse_card_pool(&run.weekly_card_pool_json),
        my_loadout,
        recent_events,
        latest_event_id,
    })
}

async fn finalize_boss_defeat(
    db: &D1Database,
    run: &BossRunRow,
    slayer_user_id: i64,
    today_ymd: &str,
    now_iso: &str,
) -> Result<(Option<i64>, Option<i64>)> {
    let boss_cfg = boss_by_type(&run.boss_type);
    let events = repo::load_boss_events_for_run(db, run.id).await?;
    let (agg_stats, _, mvp_id, shieldwall_id) = aggregate_events(&events, today_ymd);

    if let Some(mvp) = mvp_id {
        let score = agg_stats.get(&mvp).map_or(0, |s| s.contribution);
        repo::upsert_arena_hof_trophy(
            db,
            run.id,
            &run.week_key,
            &run.boss_type,
            boss_cfg.name,
            "mvp",
            mvp,
            score,
            today_ymd,
            now_iso,
        )
        .await?;
        repo::grant_fx_unlock(db, mvp, "void_rift", now_iso).await?;
    }

    repo::upsert_arena_hof_trophy(
        db,
        run.id,
        &run.week_key,
        &run.boss_type,
        boss_cfg.name,
        "slayer",
        slayer_user_id,
        agg_stats.get(&slayer_user_id).map_or(0, |s| s.damage),
        today_ymd,
        now_iso,
    )
    .await?;
    repo::grant_fx_unlock(db, slayer_user_id, "void_rift", now_iso).await?;

    if let Some(sw) = shieldwall_id {
        let score = agg_stats.get(&sw).map_or(0, |s| s.block);
        repo::upsert_arena_hof_trophy(
            db,
            run.id,
            &run.week_key,
            &run.boss_type,
            boss_cfg.name,
            "shieldwall",
            sw,
            score,
            today_ymd,
            now_iso,
        )
        .await?;
        repo::grant_fx_unlock(db, sw, "frost_shatter", now_iso).await?;
    }

    for (&uid, s) in &agg_stats {
        if s.contribution > 0 {
            repo::grant_fx_unlock(db, uid, "crimson_slash", now_iso).await?;
        }
    }

    Ok((mvp_id, shieldwall_id))
}

pub async fn record_set_impact(
    db: &D1Database,
    params: SetImpactParams<'_>,
) -> Result<Option<SetImpactResult>> {
    let run = ensure_active_boss_run(db, params.tournament_date).await?;
    if run.status != "active" || run.hp <= 0 || params.sets <= 0 || params.per_set_points <= 0.0 {
        return Ok(None);
    }

    let boss_cfg = boss_by_type(&run.boss_type);
    let events = repo::load_boss_events_for_run(db, run.id).await?;
    let (_, mut active_today, _, _) = aggregate_events(&events, params.tournament_date);
    active_today.insert(params.athlete_id);

    let cosmetics = repo::load_user_cosmetics(db, params.athlete_id).await?;
    let fx_id = cosmetics
        .as_ref()
        .map_or("default_strike", |c| c.equipped_fx_id.as_str())
        .to_string();

    let loadout = repo::load_loadout(db, run.id, params.athlete_id).await?;
    let mut buff_state = loadout
        .as_ref()
        .map(|l| parse_buff_state(&l.active_buff_json))
        .unwrap_or_default();
    let prev_buff_snapshot = buff_state.next_set_buff.clone();

    let runtime_tags = runtime_tags_for_set(params.modifiers, params.added_load_pct);
    let outcome = resolve_sets_combat(SetCombatInput {
        boss: boss_cfg,
        hp: run.hp,
        max_hp: run.max_hp,
        armor: run.armor,
        max_armor: run.max_armor,
        phase: run.phase,
        daily_damage_dealt: run.daily_damage_dealt,
        daily_shield_locked: run.daily_shield_locked != 0,
        is_vulnerable_today: run.is_vulnerable_today != 0,
        is_cursed: run.is_cursed != 0,
        active_athletes_today: active_today.len(),
        sets_logged_before_today: params.sets_logged_before_today,
        sets: params.sets,
        per_set_points: params.per_set_points,
        exercise_tags: params.exercise_tags,
        runtime_tags: &runtime_tags,
        is_pr: params.is_pr,
        next_set_buff: buff_state.next_set_buff.take(),
    });

    buff_state.next_set_buff = outcome.next_buff.clone();

    let mut daily_dmg_map: HashMap<i64, i64> = HashMap::new();
    for ev in &events {
        if ev.tournament_date == params.tournament_date {
            if let Some(uid) = ev.user_id {
                if ev.damage > 0 {
                    *daily_dmg_map.entry(uid).or_insert(0) += ev.damage;
                }
            }
        }
    }
    if outcome.hp_damage > 0 {
        *daily_dmg_map.entry(params.athlete_id).or_insert(0) += outcome.hp_damage;
    }
    let new_aggro = daily_dmg_map
        .into_iter()
        .filter(|(_, d)| *d > 0)
        .max_by_key(|(uid, d)| (*d, std::cmp::Reverse(*uid)))
        .map(|(uid, _)| uid);

    let now_iso = now_utc_iso();
    let new_team_block = run.daily_block + outcome.block_gained;
    let new_status = if outcome.killed { "defeated" } else { "active" };
    let new_slayer = if outcome.killed {
        Some(params.athlete_id)
    } else {
        run.slayer_user_id
    };
    let defeated_at = if outcome.killed {
        Some(now_iso.as_str())
    } else {
        run.defeated_at.as_deref()
    };

    let metadata = serde_json::json!({
        "exercise": params.exercise_name,
        "sets": params.sets,
        "categories_count": params.categories_count_in_exercise,
        "activity_log_ids": params.activity_log_ids,
        "armor_damage": outcome.armor_damage,
        "overflow_to_block": outcome.overflow_to_block,
        "armor_broken": outcome.armor_broken,
        "shield_triggered": outcome.shield_triggered,
        "vulnerable_triggered": outcome.vulnerable_triggered,
        "theme_bonus": outcome.theme_bonus_applied,
        "high_rep_bonus": params.high_rep_bonus,
        "prev_buff": prev_buff_snapshot,
    });
    let metadata_json = serde_json::to_string(&metadata).unwrap_or_else(|_| "{}".to_string());

    let event_id = repo::insert_boss_event(
        db,
        run.id,
        Some(params.athlete_id),
        params.tournament_date,
        outcome.primary_action_type,
        outcome.hp_damage,
        outcome.block_gained,
        outcome.impact,
        outcome.is_crit,
        &fx_id,
        &metadata_json,
        &now_iso,
    )
    .await?;

    let mut stmts: Vec<D1PreparedStatement> = Vec::with_capacity(2);
    stmts.push(
        db.prepare(
            "UPDATE boss_runs SET hp = ?1, armor = ?2, daily_block = ?3, \
             daily_damage_dealt = ?4, daily_shield_locked = ?5, is_vulnerable_today = ?6, \
             aggro_user_id = ?7, slayer_user_id = ?8, status = ?9, defeated_at = ?10 \
             WHERE id = ?11",
        )
        .bind(&[
            i64_js(outcome.next_hp),
            i64_js(outcome.next_armor),
            i64_js(new_team_block),
            i64_js(outcome.next_daily_damage_dealt),
            i64_js(i64::from(outcome.next_daily_shield_locked)),
            i64_js(i64::from(outcome.next_is_vulnerable_today)),
            opt_i64_js(new_aggro),
            opt_i64_js(new_slayer),
            JsValue::from_str(new_status),
            opt_str_js(defeated_at),
            i64_js(run.id),
        ])?,
    );
    if loadout.is_some() {
        let buff_json = serialize_buff_state(&buff_state);
        stmts.push(stmt_update_loadout_buff(
            db,
            run.id,
            params.athlete_id,
            &buff_json,
        )?);
    }
    db.batch(stmts).await?;

    let mut notifications = Vec::new();

    // Aggro takeover notification
    if !outcome.killed && new_aggro != run.aggro_user_id {
        if let (Some(_), Some(prev_id)) = (new_aggro, run.aggro_user_id) {
            notifications.push(ArenaNotification {
                target_athlete_ids: vec![prev_id],
                title: format!("Aggro stolen by {}!", params.athlete_name),
                body: format!(
                    "{} now holds Aggro against {} — fight back today!",
                    params.athlete_name, boss_cfg.name
                ),
                url: "/".to_string(),
                tag: format!("arena-aggro-{}", params.tournament_date),
                urgency: "normal".to_string(),
                ttl_secs: ARENA_PUSH_TTL_SECS,
            });
        }
    }

    // Last-hit window alert (< 15% HP), sent at most once per run
    let hp_pct_after = if run.max_hp > 0 {
        (outcome.next_hp as f64 / run.max_hp as f64) * 100.0
    } else {
        0.0
    };
    if !outcome.killed && hp_pct_after < 15.0 && run.last_hit_alert_sent_at.is_none() {
        db.prepare("UPDATE boss_runs SET last_hit_alert_sent_at = ?1 WHERE id = ?2")
            .bind(&[JsValue::from_str(&now_iso), i64_js(run.id)])?
            .run()
            .await?;
        notifications.push(ArenaNotification {
            target_athlete_ids: Vec::new(),
            title: format!("{} is below 15% HP!", boss_cfg.name),
            body: format!(
                "Last-hit window is open ({} HP left). Log a set to claim Boss Slayer!",
                outcome.next_hp
            ),
            url: "/".to_string(),
            tag: format!("arena-lasthit-{}", run.id),
            urgency: "high".to_string(),
            ttl_secs: ARENA_PUSH_TTL_SECS,
        });
    }

    // Boss Defeated finalization + celebration push
    if outcome.killed {
        let (mvp_id, _) = finalize_boss_defeat(
            db,
            &run,
            params.athlete_id,
            params.tournament_date,
            &now_iso,
        )
        .await?;
        let athletes = repo::load_athletes(db).await?;
        let mvp_name = mvp_id
            .and_then(|id| athletes.iter().find(|a| a.id == id))
            .map_or(params.athlete_name, |a| a.display_name.as_str());
        notifications.push(ArenaNotification {
            target_athlete_ids: Vec::new(),
            title: format!("{} defeated!", boss_cfg.name),
            body: format!(
                "Slayer: {} · MVP: {}. Claim your new Arena unlocks!",
                params.athlete_name, mvp_name
            ),
            url: "/".to_string(),
            tag: format!("arena-kill-{}", run.id),
            urgency: "high".to_string(),
            ttl_secs: 6 * 3600,
        });
    }

    let state =
        get_arena_state_snapshot(db, Some(params.athlete_id), params.tournament_date, None).await?;

    Ok(Some(SetImpactResult {
        action_event: ArenaActionEvent {
            event_id,
            action_type: outcome.primary_action_type.to_string(),
            actor: params.athlete_name.to_string(),
            damage: outcome.hp_damage,
            block: outcome.block_gained,
            is_crit: outcome.is_crit,
            fx_id,
            phase_changed: false,
            phase: run.phase,
            killed: outcome.killed,
            state,
        },
        notifications,
    }))
}

pub async fn record_quest_cleanse(
    db: &D1Database,
    athlete_id: i64,
    athlete_name: &str,
    tournament_date: &str,
    quest_name: &str,
    quest_tags: &str,
    quest_description: &str,
) -> Result<Option<ArenaActionEvent>> {
    let run = ensure_active_boss_run(db, tournament_date).await?;
    if run.status != "active" {
        return Ok(None);
    }

    let is_form = is_form_stretch_quest(quest_tags, quest_name, quest_description);
    let was_cursed = run.is_cursed != 0;
    let impact = if is_form { 150 } else { 100 };
    let now_iso = now_utc_iso();
    let meta = serde_json::json!({
        "quest_name": quest_name,
        "form_stretch": is_form,
        "cleansed_curse": was_cursed,
    });
    let meta_json = serde_json::to_string(&meta).unwrap_or_else(|_| "{}".to_string());

    let event_id = repo::insert_boss_event(
        db,
        run.id,
        Some(athlete_id),
        tournament_date,
        "cleanse",
        0,
        0,
        impact,
        false,
        "default_strike",
        &meta_json,
        &now_iso,
    )
    .await?;

    if was_cursed {
        db.prepare("UPDATE boss_runs SET is_cursed = 0 WHERE id = ?1")
            .bind(&[i64_js(run.id)])?
            .run()
            .await?;
    }

    let state = get_arena_state_snapshot(db, Some(athlete_id), tournament_date, None).await?;
    Ok(Some(ArenaActionEvent {
        event_id,
        action_type: "block".to_string(),
        actor: athlete_name.to_string(),
        damage: 0,
        block: 0,
        is_crit: false,
        fx_id: "default_strike".to_string(),
        phase_changed: false,
        phase: run.phase,
        killed: false,
        state,
    }))
}

pub async fn revert_set_impact_on_undo(
    db: &D1Database,
    athlete_id: i64,
    tournament_date: &str,
    undone_log_ids: &[i64],
) -> Result<Option<ArenaStateSnapshot>> {
    if undone_log_ids.is_empty() {
        return Ok(None);
    }
    let week_key = current_iso_week_key(tournament_date);
    let Some(run) = repo::load_boss_run_by_week(db, &week_key).await? else {
        return Ok(None);
    };

    let target_set: HashSet<i64> = undone_log_ids.iter().copied().collect();
    let day_events = repo::load_boss_events_for_run_date(db, run.id, tournament_date).await?;

    let mut matched = Vec::new();
    for ev in &day_events {
        if ev.user_id != Some(athlete_id) {
            continue;
        }
        let Ok(meta) = serde_json::from_str::<serde_json::Value>(&ev.metadata_json) else {
            continue;
        };
        let overlaps = meta
            .get("activity_log_ids")
            .and_then(|v| v.as_array())
            .is_some_and(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_i64())
                    .any(|id| target_set.contains(&id))
            });
        if overlaps {
            matched.push((ev, meta));
        }
    }

    if matched.is_empty() {
        return Ok(None);
    }

    let mut hp = run.hp;
    let mut armor = run.armor;
    let mut daily_block = run.daily_block;
    let mut daily_dmg = run.daily_damage_dealt;
    let mut was_kill = false;
    let mut restore_buff: Option<NextSetBuff> = None;

    for (ev, meta) in &matched {
        hp = (hp + ev.damage).min(run.max_hp);
        let armor_dmg = meta
            .get("armor_damage")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        armor = (armor + armor_dmg).min(run.max_armor);
        daily_block = (daily_block - ev.block).max(0);
        daily_dmg = (daily_dmg - ev.damage).max(0);
        if ev.event_type == "kill" {
            was_kill = true;
        }
        if restore_buff.is_none() {
            if let Some(prev_val) = meta.get("prev_buff") {
                if !prev_val.is_null() {
                    restore_buff = serde_json::from_value::<NextSetBuff>(prev_val.clone()).ok();
                }
            }
        }
        repo::delete_boss_event_by_id(db, ev.id).await?;
    }

    let floor_hp = phase_floor_hp(run.max_hp, run.phase);
    let cap = daily_damage_cap(run.max_hp);
    let next_shield_locked = run.daily_shield_locked != 0 && (hp <= floor_hp || daily_dmg >= cap);
    let next_status = if was_kill && hp > 0 {
        "active"
    } else {
        run.status.as_str()
    };
    let next_slayer = if was_kill && hp > 0 {
        None
    } else {
        run.slayer_user_id
    };
    let next_defeated_at = if was_kill && hp > 0 {
        None
    } else {
        run.defeated_at.as_deref()
    };

    if was_kill && hp > 0 {
        repo::delete_arena_hof_for_run(db, run.id).await?;
    }

    let remaining_events = repo::load_boss_events_for_run_date(db, run.id, tournament_date).await?;
    let new_aggro = compute_aggro_from_daily(&remaining_events, tournament_date);

    db.prepare(
        "UPDATE boss_runs SET hp = ?1, armor = ?2, daily_block = ?3, daily_damage_dealt = ?4, \
         daily_shield_locked = ?5, aggro_user_id = ?6, slayer_user_id = ?7, status = ?8, defeated_at = ?9 \
         WHERE id = ?10",
    )
    .bind(&[
        i64_js(hp),
        i64_js(armor),
        i64_js(daily_block),
        i64_js(daily_dmg),
        i64_js(i64::from(next_shield_locked)),
        opt_i64_js(new_aggro),
        opt_i64_js(next_slayer),
        JsValue::from_str(next_status),
        opt_str_js(next_defeated_at),
        i64_js(run.id),
    ])?
    .run()
    .await?;

    if let Some(prev_buff) = restore_buff {
        if let Some(lo) = repo::load_loadout(db, run.id, athlete_id).await? {
            let mut bs = parse_buff_state(&lo.active_buff_json);
            if bs.next_set_buff.is_none() {
                bs.next_set_buff = Some(prev_buff);
                repo::update_loadout_buff(db, run.id, athlete_id, &serialize_buff_state(&bs))
                    .await?;
            }
        }
    }

    let state = get_arena_state_snapshot(db, Some(athlete_id), tournament_date, None).await?;
    Ok(Some(state))
}

pub async fn pick_loadout(
    db: &D1Database,
    athlete_id: i64,
    today_ymd: &str,
    card_1: &str,
    card_2: &str,
) -> Result<std::result::Result<ArenaStateSnapshot, String>> {
    let (Some(c1), Some(c2)) = (CardId::parse(card_1), CardId::parse(card_2)) else {
        return Ok(Err("Invalid tactical card selection.".to_string()));
    };
    if c1 == c2 {
        return Ok(Err("Pick two different tactical cards.".to_string()));
    }

    let run = ensure_active_boss_run(db, today_ymd).await?;
    if let Some(existing) = repo::load_loadout(db, run.id, athlete_id).await? {
        if existing.card_1_used_at.is_some() || existing.card_2_used_at.is_some() {
            return Ok(Err(
                "Loadout is locked after casting your first card this week.".to_string(),
            ));
        }
    }

    repo::upsert_loadout(db, run.id, athlete_id, c1.as_str(), c2.as_str()).await?;
    let state = get_arena_state_snapshot(db, Some(athlete_id), today_ymd, None).await?;
    Ok(Ok(state))
}

pub async fn cast_card(
    db: &D1Database,
    athlete_id: i64,
    today_ymd: &str,
    card_id_str: &str,
) -> Result<std::result::Result<(ArenaStateSnapshot, String), String>> {
    let Some(card_id) = CardId::parse(card_id_str) else {
        return Ok(Err("Unknown tactical card.".to_string()));
    };
    let run = ensure_active_boss_run(db, today_ymd).await?;
    if run.status != "active" {
        return Ok(Err("This week's boss is no longer active.".to_string()));
    }
    let Some(loadout) = repo::load_loadout(db, run.id, athlete_id).await? else {
        return Ok(Err("Pick your 2-card weekly loadout first.".to_string()));
    };

    let slot = if loadout.card_1 == card_id.as_str() {
        1u8
    } else if loadout.card_2 == card_id.as_str() {
        2u8
    } else {
        return Ok(Err("That card is not in your weekly loadout.".to_string()));
    };

    let already_used = if slot == 1 {
        loadout.card_1_used_at.is_some()
    } else {
        loadout.card_2_used_at.is_some()
    };
    if already_used {
        return Ok(Err("This card was already used this week.".to_string()));
    }

    let events = repo::load_boss_events_for_run(db, run.id).await?;
    let (agg_stats, _, _, _) = aggregate_events(&events, today_ymd);
    let ctx = build_cast_context(db, &run, &events, &agg_stats, athlete_id, today_ymd).await?;
    let (ok, reason) = evaluate_cast_condition(card_id, &ctx);
    if !ok {
        return Ok(Err(reason));
    }

    let mut buff = parse_buff_state(&loadout.active_buff_json);
    let msg = match card_id {
        CardId::Executioner => {
            buff.next_set_buff = Some(NextSetBuff {
                card_id: card_id.as_str().to_string(),
                charges_left: 1,
                dmg_mult: 1.8,
                reset_stamina: false,
                ignore_armor: true,
                execute_below_pct: Some(0.15),
            });
            "Executioner armed for your next set!".to_string()
        }
        CardId::MuscleFailure => {
            buff.next_set_buff = Some(NextSetBuff {
                card_id: card_id.as_str().to_string(),
                charges_left: 2,
                dmg_mult: 1.5,
                reset_stamina: true,
                ignore_armor: false,
                execute_below_pct: None,
            });
            "Muscle Failure active for your next 2 sets!".to_string()
        }
        CardId::Allrounder => {
            buff.next_set_buff = Some(NextSetBuff {
                card_id: card_id.as_str().to_string(),
                charges_left: 2,
                dmg_mult: 1.4,
                reset_stamina: false,
                ignore_armor: true,
                execute_below_pct: None,
            });
            "Allrounder active for your next 2 sets!".to_string()
        }
        CardId::Gauntlet => {
            let Some(target) = ctx.aggro_user_id else {
                return Ok(Err("No active Aggro leader to duel.".to_string()));
            };
            buff.gauntlet_duel = Some(GauntletDuel {
                date: today_ymd.to_string(),
                target_user_id: target,
            });
            "The Gauntlet is thrown — duel resolves at midnight!".to_string()
        }
        CardId::MirrorTrap => {
            buff.mirror_trap_date = Some(today_ymd.to_string());
            "Mirror Trap set secretly for tonight.".to_string()
        }
        CardId::Ambush => {
            buff.next_set_buff = Some(NextSetBuff {
                card_id: card_id.as_str().to_string(),
                charges_left: 1,
                dmg_mult: 1.75,
                reset_stamina: true,
                ignore_armor: false,
                execute_below_pct: None,
            });
            "Ambush primed for your next set!".to_string()
        }
    };

    let now_iso = now_utc_iso();
    repo::mark_loadout_card_used(
        db,
        run.id,
        athlete_id,
        slot,
        &now_iso,
        &serialize_buff_state(&buff),
    )
    .await?;

    let meta = serde_json::json!({ "card_id": card_id.as_str() });
    let meta_json = serde_json::to_string(&meta).unwrap_or_else(|_| "{}".to_string());
    let _ = repo::insert_boss_event(
        db,
        run.id,
        Some(athlete_id),
        today_ymd,
        "card_cast",
        0,
        0,
        0,
        false,
        "default_strike",
        &meta_json,
        &now_iso,
    )
    .await?;

    let state = get_arena_state_snapshot(db, Some(athlete_id), today_ymd, None).await?;
    Ok(Ok((state, msg)))
}

#[derive(Deserialize)]
struct GroupSuperlativesOnly {
    #[serde(default)]
    superlatives: Vec<WrappedSuperlativeRef>,
}

#[derive(Deserialize)]
struct WrappedSuperlativeRef {
    title: String,
    winner_names: String,
}

#[derive(Deserialize)]
struct AthleteArchetypeOnly {
    archetype: Option<WrappedArchetypeRef>,
}

#[derive(Deserialize)]
struct WrappedArchetypeRef {
    title: String,
}

async fn load_earned_titles_for_athlete(
    db: &D1Database,
    athlete_id: i64,
    display_name: &str,
) -> Result<Vec<EarnedTitle>> {
    let mut titles = Vec::new();

    for row in repo::load_arena_hof_for_athlete(db, athlete_id).await? {
        let label = match row.title_kind.as_str() {
            "mvp" => "Colosseum MVP",
            "slayer" => "Boss Slayer",
            "shieldwall" => "Shieldwall",
            other => other,
        };
        titles.push(EarnedTitle {
            id: format!("arena:{}:{}", row.title_kind, row.run_id),
            label: label.to_string(),
            source: "arena".to_string(),
            source_detail: format!("{} ({})", row.boss_name, row.week_key),
        });
    }

    for ed in repo::load_wrapped_editions_safe(db).await {
        if let Some(snap_json) = repo::load_wrapped_snapshot_json_safe(db, ed.id, athlete_id).await
        {
            if let Ok(parsed) = serde_json::from_str::<AthleteArchetypeOnly>(&snap_json) {
                if let Some(arch) = parsed.archetype {
                    if !arch.title.trim().is_empty() {
                        titles.push(EarnedTitle {
                            id: format!("wrapped:{}:archetype", ed.id),
                            label: arch.title,
                            source: "wrapped".to_string(),
                            source_detail: ed.title.clone(),
                        });
                    }
                }
            }
        }
        if let Ok(group) = serde_json::from_str::<GroupSuperlativesOnly>(&ed.group_payload_json) {
            for (idx, sup) in group.superlatives.into_iter().enumerate() {
                if name_matches_winner_list(&sup.winner_names, display_name) {
                    titles.push(EarnedTitle {
                        id: format!("wrapped:{}:sup:{idx}", ed.id),
                        label: sup.title,
                        source: "wrapped".to_string(),
                        source_detail: ed.title.clone(),
                    });
                }
            }
        }
    }

    Ok(titles)
}

fn cosmetics_state_from_row(row: Option<UserCosmeticsRow>) -> CosmeticsState {
    match row {
        Some(r) => {
            let unlocked_fx = parse_tags_json(&r.unlocked_fx_json).into_iter().collect();
            CosmeticsState {
                armor: r.equipped_armor_id,
                weapon: r.equipped_weapon_id,
                shield: r.equipped_shield_id,
                fx_id: r.equipped_fx_id,
                title_id: r.equipped_title_id,
                unlocked_fx,
            }
        }
        None => CosmeticsState::default(),
    }
}

pub async fn load_profile_cosmetics(
    db: &D1Database,
    athlete_id: i64,
    display_name: &str,
    can_edit: bool,
    _today_ymd: &str,
) -> Result<CosmeticsView> {
    let state = cosmetics_state_from_row(repo::load_user_cosmetics(db, athlete_id).await?);
    let titles = load_earned_titles_for_athlete(db, athlete_id, display_name).await?;
    Ok(build_cosmetics_view(athlete_id, can_edit, &state, &titles))
}

pub async fn load_equipped_title_labels(
    db: &D1Database,
    athlete_ids: &[i64],
    _today_ymd: &str,
) -> Result<HashMap<i64, String>> {
    if athlete_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let id_set: HashSet<i64> = athlete_ids.iter().copied().collect();
    let rows = repo::load_all_user_cosmetics(db).await?;
    let athletes = repo::load_athletes(db).await?;
    let names: HashMap<i64, String> = athletes
        .into_iter()
        .map(|a| (a.id, a.display_name))
        .collect();

    let mut out = HashMap::new();
    for r in rows {
        if !id_set.contains(&r.user_id) {
            continue;
        }
        let Some(tid) = r.equipped_title_id else {
            continue;
        };
        let Some(display_name) = names.get(&r.user_id) else {
            continue;
        };
        let earned = load_earned_titles_for_athlete(db, r.user_id, display_name).await?;
        if let Some(t) = earned.into_iter().find(|t| t.id == tid) {
            out.insert(r.user_id, t.label);
        }
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
pub async fn update_cosmetics(
    db: &D1Database,
    athlete_id: i64,
    display_name: &str,
    today_ymd: &str,
    armor: &str,
    weapon: &str,
    shield: &str,
    fx_id: &str,
    title_id: Option<&str>,
) -> Result<std::result::Result<CosmeticsView, String>> {
    let state = cosmetics_state_from_row(repo::load_user_cosmetics(db, athlete_id).await?);
    let titles = load_earned_titles_for_athlete(db, athlete_id, display_name).await?;
    let validated_title = match validate_cosmetics_update(
        armor,
        weapon,
        shield,
        fx_id,
        title_id,
        &state.unlocked_fx,
        &titles,
    ) {
        Ok(t) => t,
        Err(msg) => return Ok(Err(msg)),
    };

    let now_iso = now_utc_iso();
    repo::upsert_user_cosmetics(
        db,
        athlete_id,
        armor,
        weapon,
        shield,
        fx_id,
        validated_title.as_deref(),
        &now_iso,
    )
    .await?;

    let view = load_profile_cosmetics(db, athlete_id, display_name, true, today_ymd).await?;
    Ok(Ok(view))
}

pub async fn load_arena_hall_of_fame(db: &D1Database) -> Result<Vec<ArenaHofRunView>> {
    let rows = repo::load_arena_hof_rows(db).await?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let athletes = repo::load_athletes(db).await?;
    let names: HashMap<i64, String> = athletes
        .into_iter()
        .map(|a| (a.id, a.display_name))
        .collect();

    let mut runs: Vec<ArenaHofRunView> = Vec::new();
    for r in rows {
        let trophy = ArenaHofTrophyView {
            title_kind: r.title_kind,
            athlete_id: r.athlete_id,
            athlete_name: names
                .get(&r.athlete_id)
                .cloned()
                .unwrap_or_else(|| "Athlete".to_string()),
            score_value: r.score_value,
        };
        if let Some(last) = runs.last_mut().filter(|x| x.run_id == r.run_id) {
            last.trophies.push(trophy);
        } else {
            runs.push(ArenaHofRunView {
                run_id: r.run_id,
                week_key: r.week_key,
                boss_type: r.boss_type,
                boss_name: r.boss_name,
                achieved_date: r.achieved_date,
                trophies: vec![trophy],
            });
        }
    }
    Ok(runs)
}

pub async fn run_midnight_boss_turn(
    db: &D1Database,
    settled_date: &str,
    today_ymd: &str,
) -> Result<Vec<ArenaNotification>> {
    let Some(run) = repo::load_latest_active_boss_run(db).await? else {
        return Ok(Vec::new());
    };
    if run.last_turn_processed_date.as_deref() == Some(settled_date) {
        return Ok(Vec::new());
    }

    let boss_cfg = boss_by_type(&run.boss_type);
    let events = repo::load_boss_events_for_run_date(db, run.id, settled_date).await?;
    let mut daily_contributions: HashMap<i64, i64> = HashMap::new();
    for ev in &events {
        if let Some(uid) = ev.user_id {
            *daily_contributions.entry(uid).or_insert(0) += ev.impact;
        }
    }

    let loadouts = repo::load_loadouts_for_run(db, run.id).await?;
    let mut mirror_trap_users = Vec::new();
    let mut duels = Vec::new();
    for lo in &loadouts {
        let buff = parse_buff_state(&lo.active_buff_json);
        if buff.mirror_trap_date.as_deref() == Some(settled_date) {
            mirror_trap_users.push(lo.user_id);
        }
        if let Some(duel) = buff.gauntlet_duel {
            if duel.date == settled_date {
                duels.push(DuelEntry {
                    challenger_id: lo.user_id,
                    target_id: duel.target_user_id,
                });
            }
        }
    }

    let intent = BossIntent::from_str_lossy(&run.current_intent);
    let outcome = resolve_midnight_turn(MidnightTurnInput {
        run_id: run.id,
        next_ymd: today_ymd.to_string(),
        max_hp: run.max_hp,
        max_armor: run.max_armor,
        phase: run.phase,
        armor: run.armor,
        daily_shield_locked: run.daily_shield_locked != 0,
        team_hp: run.team_hp,
        team_max_hp: run.team_max_hp,
        daily_block: run.daily_block,
        intent,
        is_cursed: run.is_cursed != 0,
        daily_contributions,
        mirror_trap_users,
        duels,
    });

    let now_iso = now_utc_iso();
    let athletes = repo::load_athletes(db).await?;
    let names: HashMap<i64, String> = athletes
        .into_iter()
        .map(|a| (a.id, a.display_name))
        .collect();
    let mut notifications = Vec::new();

    // Persist duel adjustments
    for d in &outcome.duel_resolutions {
        if d.stolen_amount > 0 {
            let meta = serde_json::json!({
                "duel_winner": d.winner_id,
                "duel_loser": d.loser_id,
                "reflected": d.reflected_by_mirror,
            });
            let meta_json = serde_json::to_string(&meta).unwrap_or_else(|_| "{}".to_string());
            let _ = repo::insert_boss_event(
                db,
                run.id,
                Some(d.winner_id),
                settled_date,
                "duel_adjust",
                0,
                0,
                d.stolen_amount,
                false,
                "default_strike",
                &meta_json,
                &now_iso,
            )
            .await?;
            let _ = repo::insert_boss_event(
                db,
                run.id,
                Some(d.loser_id),
                settled_date,
                "duel_adjust",
                0,
                0,
                -d.stolen_amount,
                false,
                "default_strike",
                &meta_json,
                &now_iso,
            )
            .await?;
        }
        let wname = names.get(&d.winner_id).map_or("Athlete", String::as_str);
        let lname = names.get(&d.loser_id).map_or("Athlete", String::as_str);
        let body = if d.reflected_by_mirror {
            format!(
                "{wname}'s Mirror Trap reflected {lname}'s Gauntlet (+{} pts)!",
                d.stolen_amount
            )
        } else {
            format!(
                "{wname} beat {lname} in a Gauntlet duel (+{} pts)!",
                d.stolen_amount
            )
        };
        notifications.push(ArenaNotification {
            target_athlete_ids: vec![d.winner_id, d.loser_id],
            title: "Gauntlet Duel Resolved".to_string(),
            body,
            url: "/".to_string(),
            tag: format!("arena-duel-{settled_date}"),
            urgency: "normal".to_string(),
            ttl_secs: 6 * 3600,
        });
    }

    // Persist untriggered mirror trap block bonuses
    for uid in &outcome.mirror_bonus_users {
        let meta_json = "{\"source\":\"mirror_trap\"}";
        let _ = repo::insert_boss_event(
            db,
            run.id,
            Some(*uid),
            settled_date,
            "mirror_block",
            0,
            200,
            200,
            false,
            "default_strike",
            meta_json,
            &now_iso,
        )
        .await?;
    }

    // Persist boss midnight turn event
    let turn_meta = serde_json::json!({
        "intent": intent.as_str(),
        "intent_damage": outcome.intent_damage,
        "total_block": outcome.total_block,
        "team_hp_taken": outcome.team_hp_taken,
        "phase_broken": outcome.phase_broken,
        "team_wiped": outcome.team_wiped,
    });
    let turn_meta_json = serde_json::to_string(&turn_meta).unwrap_or_else(|_| "{}".to_string());
    let _ = repo::insert_boss_event(
        db,
        run.id,
        None,
        settled_date,
        "boss_turn",
        outcome.team_hp_taken,
        outcome.total_block,
        0,
        false,
        "default_strike",
        &turn_meta_json,
        &now_iso,
    )
    .await?;

    // Clear settled-date mirror traps and gauntlet duels from loadouts
    let mut clear_stmts = Vec::new();
    for lo in &loadouts {
        let mut bs = parse_buff_state(&lo.active_buff_json);
        let mut changed = false;
        if bs.mirror_trap_date.as_deref() == Some(settled_date) {
            bs.mirror_trap_date = None;
            changed = true;
        }
        if bs
            .gauntlet_duel
            .as_ref()
            .is_some_and(|d| d.date == settled_date)
        {
            bs.gauntlet_duel = None;
            changed = true;
        }
        if changed {
            clear_stmts.push(stmt_update_loadout_buff(
                db,
                run.id,
                lo.user_id,
                &serialize_buff_state(&bs),
            )?);
        }
    }
    if !clear_stmts.is_empty() {
        db.batch(clear_stmts).await?;
    }

    db.prepare(
        "UPDATE boss_runs SET team_hp = ?1, armor = ?2, phase = ?3, \
         daily_block = 0, daily_damage_dealt = 0, daily_shield_locked = 0, \
         is_vulnerable_today = 0, is_cursed = ?4, current_intent = ?5, \
         aggro_user_id = NULL, last_turn_processed_date = ?6 \
         WHERE id = ?7",
    )
    .bind(&[
        i64_js(outcome.next_team_hp),
        i64_js(outcome.next_armor),
        i64_js(outcome.next_phase),
        i64_js(i64::from(outcome.next_is_cursed)),
        JsValue::from_str(outcome.next_intent.as_str()),
        JsValue::from_str(settled_date),
        i64_js(run.id),
    ])?
    .run()
    .await?;

    if outcome.phase_broken {
        notifications.push(ArenaNotification {
            target_athlete_ids: Vec::new(),
            title: format!("{} entered Phase {}!", boss_cfg.name, outcome.next_phase),
            body: format!(
                "Daily shield shattered! Next intent: {}.",
                outcome.next_intent.label()
            ),
            url: "/".to_string(),
            tag: format!("arena-phase-{}-{}", run.id, outcome.next_phase),
            urgency: "high".to_string(),
            ttl_secs: 6 * 3600,
        });
    }

    Ok(notifications)
}

pub async fn run_weekly_boss_rotation(
    db: &D1Database,
    today_ymd: &str,
) -> Result<Vec<ArenaNotification>> {
    let week_key = current_iso_week_key(today_ymd);
    if repo::load_boss_run_by_week(db, &week_key).await?.is_some() {
        return Ok(Vec::new());
    }
    let run = ensure_active_boss_run(db, today_ymd).await?;
    let boss_cfg = boss_by_type(&run.boss_type);
    Ok(vec![ArenaNotification {
        target_athlete_ids: Vec::new(),
        title: format!("New weekly boss: {}!", boss_cfg.name),
        body: format!(
            "Weakness: {} · {} HP. Pick your 2 tactical cards!",
            boss_cfg.weakness_label, run.max_hp
        ),
        url: "/".to_string(),
        tag: format!("arena-week-{}", run.week_key),
        urgency: "normal".to_string(),
        ttl_secs: 12 * 3600,
    }])
}

pub async fn run_morning_intent_push(
    db: &D1Database,
    today_ymd: &str,
    berlin_hour: u32,
) -> Result<Vec<ArenaNotification>> {
    if !(8..=11).contains(&berlin_hour) {
        return Ok(Vec::new());
    }
    let Some(run) = repo::load_latest_active_boss_run(db).await? else {
        return Ok(Vec::new());
    };
    if run.last_morning_push_date.as_deref() == Some(today_ymd) {
        return Ok(Vec::new());
    }

    db.prepare("UPDATE boss_runs SET last_morning_push_date = ?1 WHERE id = ?2")
        .bind(&[JsValue::from_str(today_ymd), i64_js(run.id)])?
        .run()
        .await?;

    let boss_cfg = boss_by_type(&run.boss_type);
    let intent = BossIntent::from_str_lossy(&run.current_intent);
    Ok(vec![ArenaNotification {
        target_athlete_ids: Vec::new(),
        title: format!("{} prepares {}", boss_cfg.name, intent.label()),
        body: format!(
            "{} HP left · Weakness: {}. {}",
            run.hp,
            boss_cfg.weakness_label,
            intent.description()
        ),
        url: "/".to_string(),
        tag: format!("arena-morning-{today_ymd}"),
        urgency: "low".to_string(),
        ttl_secs: 6 * 3600,
    }])
}

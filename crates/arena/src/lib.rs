pub mod bosses;
pub mod cards;
pub mod combat;
pub mod cosmetics;
pub mod repo;
pub mod service;

use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};

/// Format a `YYYY-MM-DD` date as its ISO week key (`YYYY-Www`).
/// Falls back to `"2026-W01"` only if `ymd` cannot be parsed.
pub fn current_iso_week_key(ymd: &str) -> String {
    match NaiveDate::parse_from_str(ymd, "%Y-%m-%d") {
        Ok(date) => {
            let iso = date.iso_week();
            format!("{:04}-W{:02}", iso.year(), iso.week())
        }
        Err(_) => "2026-W01".to_string(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaStateSnapshot {
    pub run_id: i64,
    pub week_key: String,
    pub boss: BossStateDto,
    pub team: TeamStateDto,
    pub party: Vec<PartyMemberDto>,
    pub card_pool: Vec<CardDefDto>,
    pub my_loadout: Option<LoadoutViewDto>,
    pub recent_events: Vec<ArenaEventDto>,
    pub latest_event_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BossStateDto {
    pub boss_type: String,
    pub name: String,
    pub subtitle: String,
    pub weakness_label: String,
    pub weakness_tags: Vec<String>,
    pub sprite_key: String,
    pub tint_hex: Option<String>,
    pub hp: i64,
    pub max_hp: i64,
    pub armor: i64,
    pub max_armor: i64,
    pub armor_segments: u8,
    pub phase: i64,
    pub intent: String,
    pub intent_label: String,
    pub intent_damage: i64,
    pub daily_damage_dealt: i64,
    pub daily_damage_cap: i64,
    pub daily_shield_locked: bool,
    pub is_vulnerable: bool,
    pub is_cursed: bool,
    pub status: String,
    pub slayer_user_id: Option<i64>,
    pub slayer_name: Option<String>,
    pub aggro_user_id: Option<i64>,
    pub aggro_name: Option<String>,
}

impl BossStateDto {
    pub fn hp_pct(&self) -> f64 {
        if self.max_hp <= 0 {
            return 0.0;
        }
        ((self.hp.max(0) as f64 / self.max_hp as f64) * 100.0).clamp(0.0, 100.0)
    }

    pub fn is_defeated(&self) -> bool {
        self.status == "defeated" || self.hp <= 0
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamStateDto {
    pub hp: i64,
    pub max_hp: i64,
    pub daily_block: i64,
    pub active_today_count: usize,
    pub synergy_active: bool,
}

impl TeamStateDto {
    pub fn hp_pct(&self) -> f64 {
        if self.max_hp <= 0 {
            return 0.0;
        }
        ((self.hp.max(0) as f64 / self.max_hp as f64) * 100.0).clamp(0.0, 100.0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EquipmentDto {
    pub armor: String,
    pub weapon: String,
    pub shield: String,
    pub fx_id: String,
}

impl Default for EquipmentDto {
    fn default() -> Self {
        Self {
            armor: "squire".to_string(),
            weapon: "broadsword".to_string(),
            shield: "iron".to_string(),
            fx_id: "default_strike".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartyMemberDto {
    pub athlete_id: i64,
    pub name: String,
    pub contribution: i64,
    pub damage: i64,
    pub block: i64,
    pub cleanse: i64,
    pub daily_damage: i64,
    pub daily_contribution: i64,
    pub rank: usize,
    pub is_me: bool,
    pub is_mvp: bool,
    pub is_aggro: bool,
    pub is_slayer: bool,
    pub is_shieldwall: bool,
    pub title_label: Option<String>,
    pub equipment: EquipmentDto,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardDefDto {
    pub id: String,
    pub name: String,
    pub short_name: String,
    pub description: String,
    pub condition_hint: String,
    pub accent: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardSlotViewDto {
    pub slot: u8,
    pub card_id: String,
    pub name: String,
    pub short_name: String,
    pub description: String,
    pub condition_hint: String,
    pub status: String,
    pub accent: String,
    pub active_label: Option<String>,
}

impl CardSlotViewDto {
    pub fn is_ready(&self) -> bool {
        self.status == "ready"
    }

    pub fn is_active(&self) -> bool {
        self.status == "active"
    }

    pub fn is_used(&self) -> bool {
        self.status == "used"
    }

    pub fn is_locked(&self) -> bool {
        self.status == "locked"
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadoutViewDto {
    pub run_id: i64,
    pub cards: Vec<CardSlotViewDto>,
    pub has_mirror_trap_armed: bool,
    pub has_gauntlet_duel: bool,
    pub gauntlet_target_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaEventDto {
    pub id: i64,
    pub event_type: String,
    pub actor_id: Option<i64>,
    pub actor_name: Option<String>,
    pub damage: i64,
    pub block: i64,
    pub impact: i64,
    pub is_crit: bool,
    pub fx_id: String,
    pub metadata: serde_json::Value,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaActionEvent {
    pub event_id: i64,
    #[serde(rename = "type")]
    pub action_type: String,
    pub actor: String,
    pub damage: i64,
    pub block: i64,
    pub is_crit: bool,
    pub fx_id: String,
    pub phase_changed: bool,
    pub phase: i64,
    pub killed: bool,
    pub state: ArenaStateSnapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaNotification {
    /// Empty means broadcast to all active subscribed athletes.
    pub target_athlete_ids: Vec<i64>,
    pub title: String,
    pub body: String,
    pub url: String,
    pub tag: String,
    pub urgency: String,
    pub ttl_secs: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogItemView {
    pub id: String,
    pub label: String,
    pub icon: String,
    pub accent: String,
    pub unlocked: bool,
    pub unlock_hint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EquippableTitleView {
    pub id: String,
    pub label: String,
    pub source: String,
    pub source_detail: String,
    pub is_equipped: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CosmeticsView {
    pub athlete_id: i64,
    pub can_edit: bool,
    pub equipped_armor: String,
    pub equipped_weapon: String,
    pub equipped_shield: String,
    pub equipped_fx: String,
    pub equipped_title_id: Option<String>,
    pub equipped_title_label: Option<String>,
    pub armors: Vec<CatalogItemView>,
    pub weapons: Vec<CatalogItemView>,
    pub shields: Vec<CatalogItemView>,
    pub fx_list: Vec<CatalogItemView>,
    pub titles: Vec<EquippableTitleView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaHofTrophyView {
    pub title_kind: String,
    pub athlete_id: i64,
    pub athlete_name: String,
    pub score_value: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaHofRunView {
    pub run_id: i64,
    pub week_key: String,
    pub boss_type: String,
    pub boss_name: String,
    pub achieved_date: String,
    pub trophies: Vec<ArenaHofTrophyView>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_current_iso_week_key() {
        assert_eq!(current_iso_week_key("2026-01-01"), "2026-W01");
        assert_eq!(current_iso_week_key("2026-12-22"), "2026-W52");
        assert_eq!(current_iso_week_key("invalid"), "2026-W01");
    }
}

use crate::CardDefDto;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CardId {
    Executioner,
    MuscleFailure,
    Allrounder,
    Gauntlet,
    MirrorTrap,
    Ambush,
}

impl CardId {
    pub const ALL: [CardId; 6] = [
        Self::Executioner,
        Self::MuscleFailure,
        Self::Allrounder,
        Self::Gauntlet,
        Self::MirrorTrap,
        Self::Ambush,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Executioner => "executioner",
            Self::MuscleFailure => "muscle_failure",
            Self::Allrounder => "allrounder",
            Self::Gauntlet => "gauntlet",
            Self::MirrorTrap => "mirror_trap",
            Self::Ambush => "ambush",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "executioner" => Some(Self::Executioner),
            "muscle_failure" => Some(Self::MuscleFailure),
            "allrounder" => Some(Self::Allrounder),
            "gauntlet" => Some(Self::Gauntlet),
            "mirror_trap" => Some(Self::MirrorTrap),
            "ambush" => Some(Self::Ambush),
            _ => None,
        }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn from_str(raw: &str) -> Option<Self> {
        Self::parse(raw)
    }

    pub fn def(self) -> CardDefDto {
        match self {
            Self::Executioner => CardDefDto {
                id: self.as_str().to_string(),
                name: "Executioner".to_string(),
                short_name: "EXECUTE".to_string(),
                description: "Next set ignores armor, deals 1.8x damage, and finishes the boss if below 15% HP in Phase 3.".to_string(),
                condition_hint: "Log a PR today or boss below 25% HP".to_string(),
                accent: "crimson".to_string(),
            },
            Self::MuscleFailure => CardDefDto {
                id: self.as_str().to_string(),
                name: "Muscle Failure".to_string(),
                short_name: "FAILURE".to_string(),
                description: "Resets stamina decay to 100% and boosts your next 2 sets by 1.5x damage.".to_string(),
                condition_hint: "Trigger a High-Rep fatigue bonus today".to_string(),
                accent: "amber".to_string(),
            },
            Self::Allrounder => CardDefDto {
                id: self.as_str().to_string(),
                name: "Allrounder".to_string(),
                short_name: "ALLROUND".to_string(),
                description: "Next 2 sets deal 1.4x damage and ignore boss armor.".to_string(),
                condition_hint: "Train 3+ distinct movement categories today".to_string(),
                accent: "emerald".to_string(),
            },
            Self::Gauntlet => CardDefDto {
                id: self.as_str().to_string(),
                name: "The Gauntlet".to_string(),
                short_name: "GAUNTLET".to_string(),
                description: "Challenge the current Aggro leader to a midnight duel for 15% of their daily contribution.".to_string(),
                condition_hint: "Active Aggro leader (not you) & log within 2h of them".to_string(),
                accent: "gold".to_string(),
            },
            Self::MirrorTrap => CardDefDto {
                id: self.as_str().to_string(),
                name: "Mirror Trap".to_string(),
                short_name: "MIRROR".to_string(),
                description: "Hidden trap: reflects a Gauntlet duel at midnight, or grants +200 Team Block if untriggered.".to_string(),
                condition_hint: "Complete a form/stretch quest today".to_string(),
                accent: "frost".to_string(),
            },
            Self::Ambush => CardDefDto {
                id: self.as_str().to_string(),
                name: "Ambush".to_string(),
                short_name: "AMBUSH".to_string(),
                description: "Next set resets stamina to 100% and deals 1.75x damage.".to_string(),
                condition_hint: "Outside top-3 weekly contribution or rested yesterday".to_string(),
                accent: "violet".to_string(),
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NextSetBuff {
    pub card_id: String,
    pub charges_left: u8,
    pub dmg_mult: f64,
    pub reset_stamina: bool,
    pub ignore_armor: bool,
    #[serde(default)]
    pub execute_below_pct: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GauntletDuel {
    pub date: String,
    pub target_user_id: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ActiveBuffState {
    #[serde(default)]
    pub next_set_buff: Option<NextSetBuff>,
    #[serde(default)]
    pub mirror_trap_date: Option<String>,
    #[serde(default)]
    pub gauntlet_duel: Option<GauntletDuel>,
}

#[derive(Debug, Clone)]
pub struct CastContext {
    pub user_id: i64,
    pub pr_logged_today: bool,
    pub boss_hp_pct: f64,
    pub high_rep_bonus_today: bool,
    pub distinct_categories_today: usize,
    pub aggro_user_id: Option<i64>,
    pub logged_within_2h_of_aggro: bool,
    pub form_stretch_quest_today: bool,
    pub in_top3_weekly_contribution: bool,
    pub rested_yesterday: bool,
}

/// Evaluate whether `card_id` can be cast under `ctx`, returning `(allowed, reason_or_hint)`.
pub fn evaluate_cast_condition(card_id: CardId, ctx: &CastContext) -> (bool, String) {
    match card_id {
        CardId::Executioner => {
            if ctx.pr_logged_today {
                (true, "PR logged today — Executioner ready.".to_string())
            } else if ctx.boss_hp_pct <= 25.0 {
                (true, "Boss below 25% HP — Executioner ready.".to_string())
            } else {
                (
                    false,
                    "Requires a PR today or boss below 25% HP.".to_string(),
                )
            }
        }
        CardId::MuscleFailure => {
            if ctx.high_rep_bonus_today {
                (
                    true,
                    "High-rep fatigue bonus triggered — ready.".to_string(),
                )
            } else {
                (
                    false,
                    "Trigger a High-Rep fatigue bonus today first.".to_string(),
                )
            }
        }
        CardId::Allrounder => {
            if ctx.distinct_categories_today >= 3 {
                (
                    true,
                    format!(
                        "{} movement categories trained today — ready.",
                        ctx.distinct_categories_today
                    ),
                )
            } else {
                (
                    false,
                    format!(
                        "Train 3+ movement categories today ({}/3).",
                        ctx.distinct_categories_today
                    ),
                )
            }
        }
        CardId::Gauntlet => match ctx.aggro_user_id {
            None => (false, "No Aggro leader to challenge yet today.".to_string()),
            Some(aggro) if aggro == ctx.user_id => {
                (false, "You already hold Aggro today.".to_string())
            }
            Some(_) if !ctx.logged_within_2h_of_aggro => (
                false,
                "Log a set within 2 hours of the Aggro leader's latest set.".to_string(),
            ),
            Some(_) => (true, "Duel armed against today's Aggro leader.".to_string()),
        },
        CardId::MirrorTrap => {
            if ctx.form_stretch_quest_today {
                (
                    true,
                    "Form/stretch quest completed — Mirror Trap ready.".to_string(),
                )
            } else {
                (
                    false,
                    "Claim a form or stretch quest today first.".to_string(),
                )
            }
        }
        CardId::Ambush => {
            if !ctx.in_top3_weekly_contribution {
                (true, "Underdog bonus active — Ambush ready.".to_string())
            } else if ctx.rested_yesterday {
                (true, "Rested yesterday — Ambush ready.".to_string())
            } else {
                (
                    false,
                    "Requires being outside top 3 weekly or having rested yesterday.".to_string(),
                )
            }
        }
    }
}

pub fn card_pool_dtos() -> Vec<CardDefDto> {
    CardId::ALL.iter().map(|c| c.def()).collect()
}

pub fn default_weekly_card_pool_json() -> String {
    let ids: Vec<&str> = CardId::ALL.iter().map(|c| c.as_str()).collect();
    serde_json::to_string(&ids).unwrap_or_else(|_| "[]".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_ctx() -> CastContext {
        CastContext {
            user_id: 1,
            pr_logged_today: false,
            boss_hp_pct: 80.0,
            high_rep_bonus_today: false,
            distinct_categories_today: 1,
            aggro_user_id: None,
            logged_within_2h_of_aggro: false,
            form_stretch_quest_today: false,
            in_top3_weekly_contribution: true,
            rested_yesterday: false,
        }
    }

    #[test]
    fn test_all_card_cast_conditions() {
        let mut ctx = base_ctx();
        for card in CardId::ALL {
            assert!(
                !evaluate_cast_condition(card, &ctx).0,
                "{card:?} should lock"
            );
        }

        // Executioner: PR or HP <= 25%
        ctx.pr_logged_today = true;
        assert!(evaluate_cast_condition(CardId::Executioner, &ctx).0);
        ctx.pr_logged_today = false;
        ctx.boss_hp_pct = 25.0;
        assert!(evaluate_cast_condition(CardId::Executioner, &ctx).0);

        // Muscle Failure
        ctx.high_rep_bonus_today = true;
        assert!(evaluate_cast_condition(CardId::MuscleFailure, &ctx).0);

        // Allrounder
        ctx.distinct_categories_today = 2;
        assert!(!evaluate_cast_condition(CardId::Allrounder, &ctx).0);
        ctx.distinct_categories_today = 3;
        assert!(evaluate_cast_condition(CardId::Allrounder, &ctx).0);

        // Gauntlet
        ctx.aggro_user_id = Some(1);
        ctx.logged_within_2h_of_aggro = true;
        assert!(!evaluate_cast_condition(CardId::Gauntlet, &ctx).0);
        ctx.aggro_user_id = Some(2);
        ctx.logged_within_2h_of_aggro = false;
        assert!(!evaluate_cast_condition(CardId::Gauntlet, &ctx).0);
        ctx.logged_within_2h_of_aggro = true;
        assert!(evaluate_cast_condition(CardId::Gauntlet, &ctx).0);

        // Mirror Trap
        ctx.form_stretch_quest_today = true;
        assert!(evaluate_cast_condition(CardId::MirrorTrap, &ctx).0);

        // Ambush
        ctx.in_top3_weekly_contribution = false;
        assert!(evaluate_cast_condition(CardId::Ambush, &ctx).0);
        ctx.in_top3_weekly_contribution = true;
        ctx.rested_yesterday = true;
        assert!(evaluate_cast_condition(CardId::Ambush, &ctx).0);
    }

    #[test]
    fn test_card_id_parse_and_pool() {
        assert_eq!(card_pool_dtos().len(), 6);
        for c in CardId::ALL {
            assert_eq!(CardId::parse(c.as_str()), Some(c));
        }
        assert_eq!(CardId::parse("nope"), None);
    }
}

use crate::{CatalogItemView, CosmeticsView, EquippableTitleView};
use std::collections::HashSet;

pub struct CatalogItem {
    pub id: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
    pub accent: &'static str,
}

pub const ARMOR_CATALOG: &[CatalogItem] = &[
    CatalogItem {
        id: "squire",
        label: "Iron Squire",
        icon: "/assets/arena/ui_icon_armor.png",
        accent: "steel",
    },
    CatalogItem {
        id: "paladin",
        label: "Gold Paladin",
        icon: "/assets/arena/ui_icon_trophy.png",
        accent: "gold",
    },
    CatalogItem {
        id: "vanguard",
        label: "Azure Vanguard",
        icon: "/assets/arena/ui_icon_gem.png",
        accent: "frost",
    },
];

pub const WEAPON_CATALOG: &[CatalogItem] = &[
    CatalogItem {
        id: "broadsword",
        label: "Broadsword",
        icon: "/assets/arena/weapon_broadsword.png",
        accent: "steel",
    },
    CatalogItem {
        id: "greataxe",
        label: "Greataxe",
        icon: "/assets/arena/weapon_greataxe.png",
        accent: "crimson",
    },
    CatalogItem {
        id: "stormblade",
        label: "Stormblade",
        icon: "/assets/arena/weapon_stormblade.png",
        accent: "violet",
    },
    CatalogItem {
        id: "frosthalberd",
        label: "Frost Halberd",
        icon: "/assets/arena/weapon_frosthalberd.png",
        accent: "frost",
    },
];

pub const SHIELD_CATALOG: &[CatalogItem] = &[
    CatalogItem {
        id: "iron",
        label: "Iron Shield",
        icon: "/assets/arena/shield_iron.png",
        accent: "steel",
    },
    CatalogItem {
        id: "sun",
        label: "Sun Shield",
        icon: "/assets/arena/shield_sun.png",
        accent: "gold",
    },
    CatalogItem {
        id: "aegis",
        label: "Aegis Shield",
        icon: "/assets/arena/shield_aegis.png",
        accent: "frost",
    },
];

pub const FX_CATALOG: &[CatalogItem] = &[
    CatalogItem {
        id: "default_strike",
        label: "Default Strike",
        icon: "/assets/arena/ui_icon_sword.png",
        accent: "steel",
    },
    CatalogItem {
        id: "thunder_strike",
        label: "Thunder Strike",
        icon: "/assets/arena/ui_icon_gem.png",
        accent: "gold",
    },
    CatalogItem {
        id: "crimson_slash",
        label: "Crimson Slash",
        icon: "/assets/arena/ui_icon_flame.png",
        accent: "crimson",
    },
    CatalogItem {
        id: "frost_shatter",
        label: "Frost Shatter",
        icon: "/assets/arena/ui_icon_shield.png",
        accent: "frost",
    },
    CatalogItem {
        id: "void_rift",
        label: "Void Rift",
        icon: "/assets/arena/ui_icon_trophy.png",
        accent: "violet",
    },
];

pub fn fx_unlock_hint(fx_id: &str) -> Option<&'static str> {
    match fx_id {
        "default_strike" | "thunder_strike" => None,
        "crimson_slash" => Some("Defeat 1 weekly boss"),
        "frost_shatter" => Some("Earn Shieldwall or defeat 2 bosses"),
        "void_rift" => Some("Earn Boss MVP or Slayer"),
        _ => Some("Locked"),
    }
}

pub fn starter_fx_ids() -> &'static [&'static str] {
    &["default_strike", "thunder_strike"]
}

pub fn is_fx_unlocked(fx_id: &str, unlocked_fx: &HashSet<String>) -> bool {
    starter_fx_ids().contains(&fx_id) || unlocked_fx.contains(fx_id)
}

/// Exact case-insensitive athlete match inside a superlative winner list separated by `,`, `&`,
/// or `" and "`.
pub fn name_matches_winner_list(winner_names: &str, display_name: &str) -> bool {
    let target = display_name.trim().to_ascii_lowercase();
    if target.is_empty() {
        return false;
    }
    let normalized = winner_names.replace(" and ", ",").replace('&', ",");
    normalized
        .split(',')
        .map(|part| part.trim().to_ascii_lowercase())
        .any(|part| !part.is_empty() && part == target)
}

#[derive(Debug, Clone)]
pub struct CosmeticsState {
    pub armor: String,
    pub weapon: String,
    pub shield: String,
    pub fx_id: String,
    pub title_id: Option<String>,
    pub unlocked_fx: HashSet<String>,
}

impl Default for CosmeticsState {
    fn default() -> Self {
        Self {
            armor: "squire".to_string(),
            weapon: "broadsword".to_string(),
            shield: "iron".to_string(),
            fx_id: "default_strike".to_string(),
            title_id: None,
            unlocked_fx: HashSet::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct EarnedTitle {
    pub id: String,
    pub label: String,
    pub source: String,
    pub source_detail: String,
}

pub fn build_cosmetics_view(
    athlete_id: i64,
    can_edit: bool,
    state: &CosmeticsState,
    earned_titles: &[EarnedTitle],
) -> CosmeticsView {
    let armors = ARMOR_CATALOG
        .iter()
        .map(|it| CatalogItemView {
            id: it.id.to_string(),
            label: it.label.to_string(),
            icon: it.icon.to_string(),
            accent: it.accent.to_string(),
            unlocked: true,
            unlock_hint: None,
        })
        .collect();

    let weapons = WEAPON_CATALOG
        .iter()
        .map(|it| CatalogItemView {
            id: it.id.to_string(),
            label: it.label.to_string(),
            icon: it.icon.to_string(),
            accent: it.accent.to_string(),
            unlocked: true,
            unlock_hint: None,
        })
        .collect();

    let shields = SHIELD_CATALOG
        .iter()
        .map(|it| CatalogItemView {
            id: it.id.to_string(),
            label: it.label.to_string(),
            icon: it.icon.to_string(),
            accent: it.accent.to_string(),
            unlocked: true,
            unlock_hint: None,
        })
        .collect();

    let fx_list = FX_CATALOG
        .iter()
        .map(|it| {
            let unlocked = is_fx_unlocked(it.id, &state.unlocked_fx);
            CatalogItemView {
                id: it.id.to_string(),
                label: it.label.to_string(),
                icon: it.icon.to_string(),
                accent: it.accent.to_string(),
                unlocked,
                unlock_hint: if unlocked {
                    None
                } else {
                    fx_unlock_hint(it.id).map(ToOwned::to_owned)
                },
            }
        })
        .collect();

    let equipped_title_id = state
        .title_id
        .as_deref()
        .filter(|id| earned_titles.iter().any(|t| t.id == *id))
        .map(ToOwned::to_owned);

    let equipped_title_label = equipped_title_id
        .as_deref()
        .and_then(|id| earned_titles.iter().find(|t| t.id == id))
        .map(|t| t.label.clone());

    let titles = earned_titles
        .iter()
        .map(|t| EquippableTitleView {
            id: t.id.clone(),
            label: t.label.clone(),
            source: t.source.clone(),
            source_detail: t.source_detail.clone(),
            is_equipped: equipped_title_id.as_deref() == Some(t.id.as_str()),
        })
        .collect();

    CosmeticsView {
        athlete_id,
        can_edit,
        equipped_armor: state.armor.clone(),
        equipped_weapon: state.weapon.clone(),
        equipped_shield: state.shield.clone(),
        equipped_fx: state.fx_id.clone(),
        equipped_title_id,
        equipped_title_label,
        armors,
        weapons,
        shields,
        fx_list,
        titles,
    }
}

pub fn validate_cosmetics_update(
    armor: &str,
    weapon: &str,
    shield: &str,
    fx_id: &str,
    title_id: Option<&str>,
    unlocked_fx: &HashSet<String>,
    earned_titles: &[EarnedTitle],
) -> Result<Option<String>, String> {
    if !ARMOR_CATALOG.iter().any(|it| it.id == armor) {
        return Err(format!("Unknown armor: {armor}"));
    }
    if !WEAPON_CATALOG.iter().any(|it| it.id == weapon) {
        return Err(format!("Unknown weapon: {weapon}"));
    }
    if !SHIELD_CATALOG.iter().any(|it| it.id == shield) {
        return Err(format!("Unknown shield: {shield}"));
    }
    if !FX_CATALOG.iter().any(|it| it.id == fx_id) {
        return Err(format!("Unknown attack FX: {fx_id}"));
    }
    if !is_fx_unlocked(fx_id, unlocked_fx) {
        let hint = fx_unlock_hint(fx_id).unwrap_or("locked");
        return Err(format!("Attack FX '{fx_id}' is locked ({hint})."));
    }

    let cleaned_title = title_id.map(str::trim).filter(|s| !s.is_empty());
    if let Some(tid) = cleaned_title {
        if !earned_titles.iter().any(|t| t.id == tid) {
            return Err(format!("Title '{tid}' is not earned by this athlete."));
        }
    }

    Ok(cleaned_title.map(ToOwned::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_name_matches_winner_list() {
        assert!(name_matches_winner_list("Felix, Seb", "felix"));
        assert!(name_matches_winner_list("Felix & Seb", "Seb"));
        assert!(name_matches_winner_list("Felix and Oliver", "oliver"));
        assert!(!name_matches_winner_list("Felixia, Seb", "Felix"));
        assert!(!name_matches_winner_list("", "Felix"));
    }

    #[test]
    fn test_validate_cosmetics_update_and_fx_unlocks() {
        let mut unlocked = HashSet::new();
        let titles = vec![EarnedTitle {
            id: "arena:mvp:1".to_string(),
            label: "Colosseum MVP".to_string(),
            source: "arena".to_string(),
            source_detail: "Iron Golem (2026-W52)".to_string(),
        }];

        // Starter FX allowed
        assert_eq!(
            validate_cosmetics_update(
                "squire",
                "broadsword",
                "iron",
                "thunder_strike",
                Some("arena:mvp:1"),
                &unlocked,
                &titles,
            ),
            Ok(Some("arena:mvp:1".to_string()))
        );

        // Locked FX rejected
        assert!(validate_cosmetics_update(
            "squire",
            "broadsword",
            "iron",
            "void_rift",
            None,
            &unlocked,
            &titles,
        )
        .is_err());

        // Unlocked FX accepted
        unlocked.insert("void_rift".to_string());
        assert_eq!(
            validate_cosmetics_update(
                "paladin",
                "stormblade",
                "aegis",
                "void_rift",
                None,
                &unlocked,
                &titles,
            ),
            Ok(None)
        );

        // Unearned title rejected
        assert!(validate_cosmetics_update(
            "paladin",
            "stormblade",
            "aegis",
            "void_rift",
            Some("wrapped:99:archetype"),
            &unlocked,
            &titles,
        )
        .is_err());

        // Unknown gear rejected
        assert!(validate_cosmetics_update(
            "mythril",
            "broadsword",
            "iron",
            "default_strike",
            None,
            &unlocked,
            &titles,
        )
        .is_err());
    }
}

-- Cap combined modifier effect on scaled_max for high-rep fatigue bonus at 2.0x (min 50% of max before added load).
ALTER TABLE scoring_settings ADD COLUMN high_rep_modifier_difficulty_cap REAL NOT NULL DEFAULT 2.0;

-- Clear legacy Unilateral 3x standalone cap since the global 2x modifier difficulty cap supersedes it.
UPDATE scoring_modifiers
SET standalone_difficulty_cap = NULL
WHERE name = 'Unilateral' AND standalone_difficulty_cap = 3.0;

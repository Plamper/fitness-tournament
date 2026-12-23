-- Isometric exercise grouping/flagging and optional form cues/guide links.

ALTER TABLE exercises ADD COLUMN is_isometric INTEGER NOT NULL DEFAULT 0;
ALTER TABLE exercises ADD COLUMN form_cue TEXT;
ALTER TABLE exercises ADD COLUMN guide_url TEXT;

UPDATE exercises SET is_isometric = 1 WHERE name = 'Hang (sec)';

INSERT OR IGNORE INTO exercises (
  name, kind, base_points_mode, fixed_base_points, base_exercise, variation_scaler,
  secondary_base_exercise, secondary_weight, categories, sort_order, is_active,
  is_isometric, form_cue, guide_url
) VALUES
  ('Hollow Body Hold (sec)', 'variation', 'dynamic', NULL, 'Knee Raises', 0.5, NULL, NULL, 'core', 21, 1, 1, 'Lower back glued to the floor, ribs tucked down, arms overhead and legs straight.', NULL),
  ('L-sit (sec)', 'variation', 'dynamic', NULL, 'Knee Raises', 1.2, NULL, NULL, 'core', 22, 1, 1, 'Locked elbows, shoulders pushed down, legs straight and parallel to the floor.', NULL),
  ('Horse Stance (sec)', 'variation', 'dynamic', NULL, 'Squats', 1.3, NULL, NULL, 'legs', 23, 1, 1, 'Wide stance (2-3x shoulders), toes mostly forward, thighs parallel, knees pushed out, upright torso.', NULL),
  ('Single-Leg Bridge Hold (sec)', 'variation', 'dynamic', NULL, 'Squats', 1.0, NULL, NULL, 'legs', 24, 1, 1, 'One side counts as 1 set. Keep hips level and fully extended with glute squeezed.', NULL),
  ('Handstand Hold (sec)', 'variation', 'dynamic', NULL, 'Pike Push-ups', 0.25, NULL, NULL, 'push', 25, 1, 1, 'Chest-to-wall or freestanding, locked elbows, tall shoulders, ribs tucked.', NULL),
  ('Copenhagen Plank (sec)', 'variation', 'dynamic', NULL, 'Knee Raises', 0.75, NULL, NULL, 'core,legs', 26, 1, 1, 'One side counts as 1 set. Top leg on bench, body straight from shoulder to ankle, hips lifted.', NULL),
  ('Front Lever - Tuck (sec)', 'variation', 'dynamic', NULL, 'Pull-ups', 0.5, NULL, NULL, 'pull', 27, 1, 1, 'Straight arms, depressed shoulders, back flat and parallel to the floor with knees tucked.', NULL),
  ('Front Lever - Straddle (sec)', 'variation', 'dynamic', NULL, 'Pull-ups', 1.2, NULL, NULL, 'pull', 28, 1, 1, 'Straight arms, depressed shoulders, hips open in a straight line with legs straddled wide.', NULL),
  ('Front Lever - Full (sec)', 'variation', 'dynamic', NULL, 'Pull-ups', 2.0, NULL, NULL, 'pull', 29, 1, 1, 'Straight arms, depressed shoulders, full body horizontal in one rigid line.', NULL);

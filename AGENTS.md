# AGENTS.md — Fitness Tournament Tracker

Architectural notes, invariants, and developer workflows for future sessions and co-organizers.

---

## 1. Architecture & Stack Decisions

- **Target Host**: Cloudflare Workers Free Tier at `https://fitness.plamper.org`.
- **Single-Origin Rust Worker (`crates/worker`)**:
  - Uses `cloudflare/workers-rs` (`worker 0.9`) compiled to `wasm32-unknown-unknown` via `worker-build --release crates/worker`.
  - Serves server-rendered HTML via compile-time **Askama (`0.16`)** templates + vendored **HTMX (`2.0.4`)** (`public/assets/js/htmx.min.js`) + a tiny progressive-enhancement helper (`public/assets/js/ui.js` for 0ms `+/-` steppers, preset chips, quest filters, and inline Hang stopwatch) + pure-Rust inline SVGs (`crates/worker/src/charts.rs` for 16-week heatmaps and max-progression sparklines).
  - Key interactive UX endpoints: `GET /partials/log-form` (quick-repeat & preset form prefill), `POST /partials/preview` (goal-aware live points, rep presets, and CTA label via OOB), `POST /sets/undo` (instant inline undo), `GET /logs/:id/edit` + `POST /logs/:id/update` (organizer inline log editing with retroactive streak reconciliation), `POST /admin/athletes/:id/stats` (organizer daily streak & goals editor), and `GET /profiles/:id` (historical-max-replayed heatmaps with streak-adjusted indicators, sparklines, personal cheat sheet).
  - Static assets (`public/assets/css/style.css`, `public/assets/js/htmx.min.js`, `public/assets/js/ui.js`, `public/assets/icons/*`, `public/manifest.webmanifest`, `public/sw.js`, `public/offline.html`, `public/favicon.ico`, `public/apple-touch-icon.png`) are served via Cloudflare Workers Static Assets with `"run_worker_first": true` so authentication runs before everything except `/login`, `/auth/*`, and those explicit public static/PWA assets.
  - Why `workers-rs` + Askama + HTMX instead of `tola-ssg` or a WASM SPA: 100% of pages are behind authentication and backed by live D1 state; HTMX + Askama keeps the codebase pure Rust + HTML/CSS (~540 KB gzipped WASM, well below Cloudflare Free Tier's 3 MB compressed Worker limit).
- **Database**: **Cloudflare D1** (`DB` binding, SQLite). Schema in `migrations/0001_init.sql` through `migrations/0007_activity_logs_indexes.sql`.
  - **D1 Free Tier Row-Read Budget Rule (5M reads/day)**: Cloudflare D1 counts every scanned row or index entry toward the 5M daily quota (`activity_logs` has 4,500+ rows and grows daily). Avoid full-table or full-index scans on `activity_logs` in request paths:
    - **Per-entity aggregates (`MIN`/`MAX`/existence)**: Drive from the small parent table (`athletes`, `exercises`) with a correlated subquery or `EXISTS` that hits a composite index (`idx_activity_logs_athlete_date`, `idx_activity_logs_type_item`) instead of `GROUP BY` or `SELECT DISTINCT` over `activity_logs`.
    - **Pagination**: Fetch `LIMIT page_size + 1` to detect `has_next` instead of running a separate `SELECT COUNT(*)`.
    - **New queries and filters**: Check `EXPLAIN QUERY PLAN` against local SQLite/D1 to confirm hot queries use an index seek (`SEARCH ... USING INDEX` or `COVERING INDEX`), and add a migration index when a new lookup pattern has none.
- **Design System**: Kanagawa Dragon palette ported from `~/Projects/blog/static/web-assets/css/style.css` (`#0d0c0c`, `#181616`, `#1d1c19`, `#c5c9c5`, `#a6a69c`, `#c4b28a`, `#87a987`, `#c4746e`; fonts `Alegreya`, `Alegreya Sans`, `Inconsolata`; `.table-card`, `.card`, and pure-Rust inline SVGs).
  - **Corner Radius / No Pills Rule**: Prefer crisp **slightly rounded rectangles** across the entire UI — **never use pill/capsule shapes** (`border-radius: 999px` or a radius `>= height / 2`) on buttons, badges, chips, cards, or progress bars.
    - Buttons, inputs, chips, badges, icon buttons: `5px` corner radius.
    - Cards, banners, panels, table wrappers: `6px` corner radius (`10px` max on desktop full-frame containers like the Wrapped deck).
    - Thin progress bars & SVG horizontal bars: `2px`–`3px` corner radius (`rx="2"`–`2.5"` in SVG; `1px`–`2px` on inner fills inside `1px` bordered tracks) so thin bars stay visibly rectangular rather than collapsing into pills.
    - Allowed exceptions: tiny circular status dots (`.dot`) and the ultra-thin Instagram-story-style top progress segments (`.wr-seg`).

---

## 2. Standalone Point Calculation File (`crates/scoring/src/lib.rs`)

**All scoring formulas and default values live exclusively in `crates/scoring/src/lib.rs`** (pure Rust crate `fitness-scoring`, zero `worker`/`wasm` dependencies).
Runtime scoring parameters, exercises, and modifiers are stored in D1 (`scoring_settings`, `exercises`, `scoring_modifiers`), loaded into `ScoringConfig`, and editable by organizers at `/admin/scoring`.
Never duplicate scoring math inside SQL queries, templates, or route handlers.

Important formula rules preserved from `Fitness Tournament.xlsx`:
1. **Daily Goal**: `500` points (`DAILY_GOAL_POINTS`).
2. **Hybrid Base Points (`compute_base_points`)**:
   - Fixed core exercises: `Chin-ups` (`8.0`), `Dips` (`9.5`), `Pike Push-ups` (`9.0`).
   - Dynamic core exercises: `Push-ups`, `Pull-ups`, `Squats`, `Knee Raises`, `Hang (sec)` compute `MROUND(max_avg / avg, 0.5)` from current positive athlete maxes.
   - Variations scale from their core base (`variation_scaler`), except `Muscle-ups` (`2 * Pull-ups_base + Dips_base`).
3. **Personal Scalers (`compute_personal_scalers`)**:
   - `group_max(core) / athlete_max(core)` (`None` when unset; replaces Excel `-1` / `#NUM!`).
   - **Oliver's `Calf Raises` normalized**: Uses the standard `Squats` scaler like every other athlete (the original spreadsheet's `Settings!F14 = F10/3` anomaly was intentionally removed).
   - `Muscle-ups` scaler: `(2 * Pull-ups_scaler + Dips_scaler) / 3`.
4. **Effective Reps (`compute_effective_reps`)**:
   - Combinable modifiers multiply together (`Standard 1x`, `Explosive 2x`, `Rings 2x`, `Assisted Unilat 3x`, `Unilateral 7x`).
   - `load_scaler = 1 + added_load_pct_bw * 2`.
   - Standalone `Unilateral` uses `3x` in the difficulty denominator (`UNILATERAL_DIFFICULTY_CAP = 3.0`) matching the original sheet.
   - High-rep fatigue bonus triggers when `reps >= 10` AND `reps >= 0.5 * scaled_max`: `reps * (1 + ((reps / scaled_max) * 0.5 - 0.05))`.
5. **Deterministic Variable Quests (`select_daily_variable_quests`)**:
   - Picks 4 quests per day using `SIN(excel_serial * (74 + sort_order))` matching the Google Sheet's `Quests` tab.
6. **100 Days of Burpees (`compute_challenge_day_points`)**:
   - `100 + floor(day / 10) * 50` points per day.
7. **Movement Categories & Goal Helpers (`exercise_categories`, `high_rep_bonus_threshold`, `reps_needed_for_points`)**:
   - Classifies exercises into `Push`, `Pull`, `Legs`, `Core` (for the live `Full Body Athlete` quest tracker), and computes live reps-to-goal hints and fatigue-bonus thresholds.

---

## 3. Timezone, Daily Win (21:30), Midnight Streaks & Push Queue (`crates/worker/src/cron.rs`, `crates/worker/src/push.rs`)

- All tournament days ("today", wins, streaks, quests) use `Europe/Berlin` (`TOURNAMENT_TIMEZONE`).
- `wrangler.jsonc` runs two Cloudflare Cron Triggers:
  - **`"30 19,20,21 * * *"` (21:30 Daily Win & Push Dispatch)**: Checks `is_berlin_win_cutoff_reached()` (`>= 21:30` Berlin across both CET/UTC+1 and CEST/UTC+2). If `today_berlin()` does not yet have `win_processed_at` in `daily_rollovers`, it atomically awards `wins` to the 21:30 top scorer(s), records `win_processed_at` + `win_scores_snapshot_json`, and enqueues PWA Web Push notifications onto the Cloudflare Queue (`PUSH_QUEUE`, `fitness-push-notifications`) for the winner(s) and every active subscribed athlete still below the daily goal (combined into one notification if the winner is also `< 500` pts).
  - **`"5 * * * *"` (00:05 Midnight Streak Rollover)**: Checks `yesterday_berlin()`. If `streak_processed_at` is not yet set in `daily_rollovers`, it settles `daily_goals_met` and `current_streak` using full-day scores (`00:00`–`23:59:59`), preserving the 21:30 winner (only settling wins as a fallback if `win_processed_at` was missed), updates `scores_snapshot_json` + `streak_processed_at`, and prunes expired `sessions`.
- **Retroactive Log Edits & Streak Reconciliation (`migrations/0004_retroactive_logs.sql`, `crates/worker/src/cron.rs`, `crates/worker/src/history.rs`)**:
  - Organizers can backdate sets (`/`), backdate quests (`/quests`), inline-edit existing logs (`/logs`), or directly adjust `current_streak` and `daily_goals_met` (`/admin`).
  - Retroactive logs/edits set `activity_logs.is_retroactive = 1` and are strictly excluded from all daily win calculations (`athletes.wins`, `daily_rollovers.winner_athlete_ids`, and pre-import inferred wins).
  - Editing/adding/deleting logs on a settled past date automatically reconciles `daily_rollovers.scores_snapshot_json`, `daily_goals_met`, and `current_streak` forward using recorded `streak_before`/`streak_after` snapshots (without touching wins).
  - Profile heatmaps (`crates/worker/src/history.rs`, `crates/worker/src/charts.rs`) replay `max_logs` chronologically for pre-cutover dates, overlay authoritative `daily_rollovers` snapshots for post-cutover dates, and mark unlogged gaps inside an active streak as `Streak adjusted`.
- **Web Push Queue Consumer (`#[event(queue)]` in `crates/worker/src/lib.rs`)**:
  - Consumes `PushJob` messages from `PUSH_QUEUE` (`max_batch_size = 1`, `max_retries = 3`) so every encrypted Web Push runs in its own 10 ms Free Tier CPU budget using native WebCrypto (`crypto.subtle`) for VAPID `ES256` JWT signing (RFC 8292) and `aes128gcm` encryption (RFC 8291).
  - Deletes expired subscriptions from `push_subscriptions` on `404`/`410` and retries transient `429`/`5xx` failures automatically.
  - Requires Cloudflare secrets `VAPID_PUBLIC_KEY`, `VAPID_PRIVATE_KEY`, and `VAPID_SUBJECT` (generate with `python3 scripts/generate-vapid-keys.py`) and one-time Free Tier queue creation (`wrangler queues create fitness-push-notifications --message-retention-period-secs 86400`).

---

## 4. Kanidm OIDC Auth & Co-Organizer Delegation

- **Everything is behind auth**: Unauthenticated requests receive `302 /login` (or `HX-Redirect: /login` for HTMX requests).
- **OIDC Flow (`crates/worker/src/auth.rs`)**:
  - Authorization Code Flow with **PKCE (`S256`)**, `state`, and `nonce` against `KANIDM_ISSUER_URL`.
  - Requests `openid profile email groups` scopes and merges `groups` from `id_token` + `userinfo`.
  - Sessions are opaque random tokens stored SHA-256 hashed in D1 `sessions` (`__Host-ft_session` on HTTPS, `HttpOnly; SameSite=Lax`, 14-day TTL).
- **Groups**:
  - `fitness_tournament_players`: can log sets, claim quests/challenges, update own maxes, undo own same-day logs.
  - `fitness_tournament_organizers`: all player permissions + `/admin` console (add athletes, pre-assign `kanidm_username`, clear `kanidm_sub`, manage quests/Hall of Fame, delete any log, trigger manual rollovers, export JSON backup).
  - See [docs/kanidm-setup.md](docs/kanidm-setup.md) for delegating `fitness_tournament_players` membership management in Kanidm to `fitness_tournament_organizers`.
- **In-App Kanidm Onboarding (`crates/worker/src/kanidm_admin.rs`, `POST /admin/onboard`)**:
  - Organizers can onboard new or existing unlinked athletes via email even with Kanidm self-registration disabled.
  - Uses a scoped Kanidm 1.12.1 service account (`fitness-tournament-onboarder` in `idm_people_on_boarding` + `fitness_tournament_organizers` as `entry_managed_by` on `fitness_tournament_players`) authenticated with `KANIDM_PROVISIONER_TOKEN`.
  - Sets `mail` atomically during `POST /v1/person` creation and adds the user to `fitness_tournament_players`; friends complete credential setup via Kanidm's self-service recovery flow.
- **Local Dev Switcher**: `AUTH_MODE=dev` in `.dev.vars` enables `/auth/dev-login` **only when the request host is `localhost` or `127.0.0.1`**. Never set `AUTH_MODE` in production.

---

## 5. Git Hygiene & Data Files

- **Per-Feature Commits**: Commit each logical feature or milestone separately (using clear conventional commit messages like `feat(nav): ...`, `feat(logger): ...`) after verifying it compiles/passes tests, rather than bundling multiple unrelated features into one giant oneshot commit.
- **Excluded from git (`.gitignore`)**:
  - `*.xlsx` (original spreadsheet export)
  - `data/seed.sql` (generated one-time historical seed)
  - `.dev.vars` (local secrets)
  - `target/`, `crates/worker/build/`, `.wrangler/`
- Only `migrations/0001_init.sql` and `scripts/import-xlsx.py` are tracked in git.

---

## 6. Common Commands

```bash
# Enter Nix dev environment (Rust + rust-src + rust-analyzer + rustowl + wasm32 + worker-build + wrangler)
nix develop

# Check formatting & Clippy lints (host + wasm32)
nix develop --command cargo fmt --all -- --check
nix develop --command cargo clippy --workspace --all-targets -- -D warnings
nix develop --command cargo clippy -p fitness-worker --target wasm32-unknown-unknown -- -D warnings

# Run all workspace unit tests (scoring + worker)
nix develop --command cargo test --workspace

# Check RustOwl ownership/lifetime analysis availability
nix develop --command rustowl check

# Build production Worker WASM bundle
nix develop --command worker-build --release crates/worker

# Regenerate one-time historical seed from xlsx export (not committed)
nix develop --command python3 scripts/import-xlsx.py --input "Fitness Tournament.xlsx" --output data/seed.sql --verify

# Local D1 setup & dev server
cp .dev.vars.example .dev.vars
nix develop --command wrangler d1 migrations apply fitness-tournament --local
nix develop --command wrangler d1 execute fitness-tournament --local --file=data/seed.sql
nix develop --command wrangler dev --port 8787 --ip 127.0.0.1
```

---

## 7. Backend-Driven Colosseum Bossfight Arena (`crates/arena/` + `arena/`)

- **Dedicated Rust Crate (`crates/arena`, `fitness-arena`)**: Owns all Bossfight domain logic (`bosses.rs`, `cards.rs`, `combat.rs`, `cosmetics.rs`, `repo.rs`, `service.rs`) with a strict one-way firewall: it only reads regular workout effort scores/tags and never mutates main competition tables (`athletes`, `activity_logs`, `daily_rollovers`, `athlete_maxes`, `max_logs`, `scoring_*`, `wrapped_*`). Zero cross-week stat carryover; long-term rewards are strictly cosmetic.
- **Schema (`migrations/0008_arena_bossfight.sql`)**: Adds `tags` JSON metadata to `exercises` and `quests`, plus `boss_runs`, `boss_events`, `arena_loadouts`, `user_cosmetics`, and `arena_hall_of_fame` (kept separate from `hall_of_fame_entries`'s `CHECK` constraint). Weekly Boss HP scales to **105%** of the trailing 3–4 week group average from settled `daily_rollovers` (fallback `10,000 HP`).
- **8-Boss Theme Roster**: `Iron Golem` (active starter), `Markus Ruhlius`, `One-Armed Warden`, `The Hangman`, `Root Colossus`, `Siege Gate`, `Quake Elemental`, `The Purist`. Bosses grant weakness bonuses without prohibiting any exercise.
- **Endpoints & Cron**: `GET /api/arena/state`, `POST /arena/loadout`, `POST /arena/cards/cast`, `POST /arena/cosmetics`. `POST /sets` and `POST /quests/:id/claim` hook into `fitness-arena` softly (emitting `HX-Trigger-After-Swap` `arena:action` + `#arena-cards-bar` OOB). The hourly `"5 * * * *"` cron handles the Midnight Boss Turn (duels, `mirror_trap`, Boss Intent vs Team Block, Phase Shield break), Monday weekly rotation (MVP/Slayer/Shieldwall trophies + cosmetic FX unlocks), and 08:00 Berlin Morning Boss Intent push.
- **Phaser 4 Subproject & Build (`arena/`)**: Isolated Vite + Phaser 4.3.0 ES module subproject (`arena/node_modules/`, `public/assets/arena/`, and `assets/raw/` are gitignored). `cd arena && npm run build` emits `public/assets/arena/arena.js` and copies `assets/sprites/*.png`. Hydrates from server-rendered `#arena-bootstrap` JSON, positions heroes by weekly Boss Contribution (MVP crown, Aggro marker, equipped gear/titles), and plays skippable unseen-event replays (`ft_arena_last_event_run_<runId>`). `[DEV] Arena Visual Controls` is hidden behind `?dev=1` (organizer only).
- **CI Integration**: `flake.nix` includes `pkgs.nodejs` in `devShells.ci`, and `.github/workflows/deploy.yml` runs `cd arena && npm ci && npm run build` before `worker-build --release crates/worker`.
- **Site-Wide Arena Theme, Bottom-Bar Log Flyout & Profile Armory**: `base.html` applies `body.theme-pixel` and loads `public/assets/css/arena-theme.css` across the entire app (0-radius stepped pixel corners). `#log-drawer` lives globally in `base.html` and opens from the raised emerald **Log** button in the mobile bottom bar (or desktop top bar). Hero gear, Attack FX, and equippable **Wrapped + Arena Titles** live inside `#profile-armory-card` on `/profiles/:id`.
- **Sprite Generation**: Use `generate-solstice-sprite` for native 32×32 icons/badges and `scripts/generate_asset.py` / Nano Banana only for hi-res art. Validate transparent sprite edges with `scripts/check_sprite_edges.py`.

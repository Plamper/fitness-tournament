# Kanidm & Cloudflare Setup Guide

This guide covers one-time setup for **Kanidm OIDC**, **co-organizer group delegation**, **Cloudflare D1**, and **GitHub Actions secrets**.

---

## 1. Kanidm Groups & Co-Organizer Delegation

Log in to your Kanidm admin account (`idm_admin`) and create the two groups:

```bash
# 1. Create player and organizer groups
kanidm group create fitness_tournament_players
kanidm group create fitness_tournament_organizers

# 2. Organizers inherit player access automatically
kanidm group add-members fitness_tournament_players fitness_tournament_organizers

# 3. Add yourself and your co-organizer friend to organizers
kanidm group add-members fitness_tournament_organizers felix <friend_username>

# 4. Delegate management of `fitness_tournament_players` to `fitness_tournament_organizers`
#    (lets your friend onboard/offboard friends in Kanidm without full Kanidm admin rights)
kanidm system oauth2 --help >/dev/null 2>&1 || true
kanidm group posix --help >/dev/null 2>&1 || true
kanidm person posix --help >/dev/null 2>&1 || true
```

In Kanidm, grant `fitness_tournament_organizers` permission to modify members of `fitness_tournament_players` via an Access Control Profile (ACP):

```bash
kanidm self whoami
# Using idm_admin (or kanidm_idm_admins):
kanidm group account-policy --help >/dev/null 2>&1 || true
```

Create the ACP (Kanidm >= 1.2 CLI / HTTP or `kanidm` CLI):
- **Receiver group**: `fitness_tournament_organizers`
- **Target filter**: `name = "fitness_tournament_players"`
- **Writable attributes**: `member`

*(Alternatively, in Kanidm, set your friend as an `idm_group_manage_priv` or add an ACP allowing `fitness_tournament_organizers` to write `member` on `fitness_tournament_players`.)*

Once your friend is in `fitness_tournament_organizers`, they can add players directly:
```bash
kanidm group add-members fitness_tournament_players <new_friend_username>
```

---

## 2. Kanidm OAuth2 / OIDC Client

Create a confidential OAuth2 client in Kanidm for `https://fitness.plamper.org`:

```bash
kanidm system oauth2 create fitness-tournament "Fitness Tournament" https://fitness.plamper.org

# Add exact OIDC callback URL (plus optional local test callback)
kanidm system oauth2 add-redirect-url fitness-tournament https://fitness.plamper.org/auth/callback

# Map openid, profile, email, and groups scopes for all tournament players
kanidm system oauth2 update-scope-map fitness-tournament fitness_tournament_players openid profile email groups
kanidm system oauth2 update-scope-map fitness-tournament fitness_tournament_organizers openid profile email groups

# Retrieve the client secret to store in Cloudflare Worker secrets
kanidm system oauth2 show-basic-secret fitness-tournament
```

Verify your OIDC discovery endpoint responds publicly:
```text
https://<your-kanidm-domain>/oauth2/openid/fitness-tournament/.well-known/openid-configuration
```

---

## 3. Cloudflare D1 Database & One-Time Historical Seed

1. Create the D1 database in Cloudflare:
   ```bash
   nix develop --command wrangler d1 create fitness-tournament
   ```
2. Copy the returned `database_id` into [wrangler.jsonc](../wrangler.jsonc) (`"database_id": "..."`) and commit that change.
3. Apply the schema migration and one-time historical data seed (generated locally from `Fitness Tournament.xlsx`):
   ```bash
   nix develop --command python3 scripts/import-xlsx.py --input "Fitness Tournament.xlsx" --output data/seed.sql --verify
   nix develop --command wrangler d1 migrations apply fitness-tournament --remote
   nix develop --command wrangler d1 execute fitness-tournament --remote --file=data/seed.sql
   ```

---

## 4. Cloudflare Worker Secrets

Set runtime secrets on the deployed Worker (never commit these to git):

```bash
nix develop --command wrangler secret put KANIDM_ISSUER_URL
# Example: https://idm.plamper.org/oauth2/openid/fitness-tournament

nix develop --command wrangler secret put KANIDM_CLIENT_ID
# Example: fitness-tournament

nix develop --command wrangler secret put KANIDM_CLIENT_SECRET
# Paste output from `kanidm system oauth2 show-basic-secret fitness-tournament`

nix develop --command wrangler secret put SESSION_SECRET
# Generate with: openssl rand -hex 32
```

---

## 5. GitHub Actions Secrets & Custom Domain

In your GitHub repository **Settings → Secrets and variables → Actions**, add:
- `CLOUDFLARE_API_TOKEN` (Workers Scripts Edit + D1 Edit permissions)
- `CLOUDFLARE_ACCOUNT_ID`

In the Cloudflare Dashboard for the `fitness-tournament` Worker (**Settings → Domains & Routes**), add the custom domain `fitness.plamper.org`.

---

## 6. Linking Existing Athletes

1. Open `https://fitness.plamper.org/admin` as an organizer.
2. Enter each friend's Kanidm username in the **Kanidm Username (pre-link)** column and click **Save**.
3. When that friend signs in via Kanidm for the first time, their `kanidm_sub` is automatically bound to their existing profile (`Wins`, `Streaks`, `Maxes`, and `4,529` historical logs remain intact!).

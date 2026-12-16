# Kanidm & Cloudflare Setup Guide

This guide covers one-time setup for **Kanidm OIDC**, **co-organizer group delegation**, **Cloudflare D1**, and **GitHub Actions secrets**.

---

## 1. Kanidm 1.12.1 Groups & Onboarding Service Account

Log in as `idm_admin` and create the organizer and player groups, setting `fitness_tournament_organizers` as the `entry_managed_by` manager of `fitness_tournament_players`:

```bash
# 1. Create organizer group and add yourself + your co-organizer friend
kanidm group create fitness_tournament_organizers
kanidm group add-members fitness_tournament_organizers felix <friend_username>

# 2. Create player group managed by fitness_tournament_organizers (entry_managed_by)
kanidm group create fitness_tournament_players fitness_tournament_organizers

# 3. Organizers inherit player access automatically
kanidm group add-members fitness_tournament_players fitness_tournament_organizers
```

### 1b. Onboarding Service Account (`fitness-tournament-onboarder`)

Because Kanidm's REST API requires a native service-account API token (it does not accept OIDC user JWTs), `/admin` delegates onboarding through a least-privilege service account:

```bash
# 1. Create service account managed by idm_admins (only Kanidm admins can rotate its tokens)
kanidm service-account create fitness-tournament-onboarder "Fitness Tournament Onboarder" idm_admins

# 2. Allow creating new person entries with `mail` set at creation time
#    (idm_people_on_boarding cannot modify existing accounts or touch idm_high_privilege users)
kanidm group add-members idm_people_on_boarding fitness-tournament-onboarder

# 3. Allow adding users to fitness_tournament_players via entry_managed_by
kanidm group add-members fitness_tournament_organizers fitness-tournament-onboarder

# 4. Generate a read-write API token and store it as Cloudflare secret `KANIDM_PROVISIONER_TOKEN`
kanidm service-account api-token generate fitness-tournament-onboarder "cloudflare-worker" --readwrite
```

Once your Kanidm instance has `kanidm-mail-sender` running and self-service recovery enabled (`kanidm system domain set-allow-account-recovery true`), newly onboarded friends receive their `mail` attribute on creation and can use Kanidm's password reset / recovery flow themselves to set a password or passkey.

*(If `fitness_tournament_players` was created earlier without `entry_managed_by`, update it as an `idm_access_control_admins` / `admin` user, or add a targeted ACP allowing `fitness_tournament_organizers` to write `member` on `fitness_tournament_players`.)*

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

nix develop --command wrangler secret put KANIDM_PROVISIONER_TOKEN
# Paste read-write API token from `kanidm service-account api-token generate fitness-tournament-onboarder ...`

# Optional: only needed if Kanidm API origin differs from KANIDM_ISSUER_URL origin
# nix develop --command wrangler secret put KANIDM_BASE_URL
```

---

## 5. GitHub Actions Secrets & Custom Domain

In your GitHub repository **Settings → Secrets and variables → Actions**, add:
- `CLOUDFLARE_API_TOKEN` (Workers Scripts Edit + D1 Edit permissions)
- `CLOUDFLARE_ACCOUNT_ID`

In the Cloudflare Dashboard for the `fitness-tournament` Worker (**Settings → Domains & Routes**), add the custom domain `fitness.plamper.org`.

---

## 6. Onboarding New & Migrated Athletes

1. Open `https://fitness.plamper.org/admin` as an organizer (`fitness_tournament_organizers`).
2. In **Onboard Athlete via Kanidm**, either select an existing unlinked athlete from the Excel import (`Seb`, `Oliver`, etc.) or enter a new Display Name, enter their **Email** (and optional Kanidm Username), and submit.
3. The Worker creates the Kanidm person with their `mail` attribute (`POST /v1/person`), adds them to `fitness_tournament_players`, and pre-links `kanidm_username` in D1.
4. Tell your friend to open `https://fitness.plamper.org`, follow Sign in -> Kanidm password reset / account recovery to set up their password or passkey, and sign in. On first login their `kanidm_sub` binds automatically to their profile (`Wins`, `Streaks`, `Maxes`, and historical logs stay intact).

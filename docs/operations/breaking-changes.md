# Breaking Changes: Migration Compatibility Removal

This release removes the remaining compatibility paths for pre-migration
deployments. Removed inputs fail explicitly instead of silently falling back to
a default.

## Configuration

- PostgreSQL connection strings are read only from `DATABASE_URL`.
  `AETHER_DATABASE_URL` and `AETHER_GATEWAY_DATA_POSTGRES_URL` are no longer
  accepted.
- The gateway data encryption key is read only from `ENCRYPTION_KEY`.
  `AETHER_GATEWAY_DATA_ENCRYPTION_KEY` is no longer accepted.
- `AETHER_GATEWAY_AUTO_PREPARE_DATABASE` and `--auto-prepare-database` are
  removed. Use `AETHER_GATEWAY_DATABASE_MODE=auto|verify-only` or
  `--database-mode`.
- Legacy system-config keys are no longer normalized on read or write:
  `request_log_level`, `module.notification_email.*`, and
  `module.important_notification.server_chan_*` must be replaced by
  `request_record_level`, `module.important_notification.*`, and
  `module.server_chan_push.*`.
- `update.sh` only discovers `docker-compose.yml`; the former
  `docker-compose.single-node.yml` fallback is removed.


## Secrets

- New secret writes use the `aether-secret:v1` envelope: AES-256-GCM with a
  PBKDF2-HMAC-SHA256 (600k) root key, HKDF-SHA256 per-message keys, and
  associated data binding the envelope version, key id, and typed field
  context. `AETHER_SECRET`-style business prefixes are no longer added to new
  writes.
- Existing `aether-*-v2/v3/v4` prefixes and legacy Python-Fernet ciphertexts
  are no longer readable. Every read path rejects them and `aether-gateway
  secrets verify` reports any record still carrying one as `legacy-format`;
  `secrets rotate` cannot rewrite retired formats, so those credentials must be
  re-entered manually before upgrading. A deployment that upgrades with
  `legacy-format` residue left will fail to read those provider credentials,
  payment gateway keys, OAuth client secrets and proxy node passwords.
- System configuration secrets (`system_config`, SMTP, Bark device key) are now
  written as `aether-secret:v1`; plaintext legacy values continue
  to migrate on read.

## LDAP

- LDAP authentication and its configuration surface are removed. The
  `/api/admin/ldap/*` routes, the `ldap_configs` table (dropped by migration
  `20261216000000_remove_ldap`), the `users.ldap_dn` / `users.ldap_username`
  columns, the config export/import `ldap_config` section, and the
  `module.ldap.enabled` system-config key are gone. Login is local-password or
  identity OAuth only; deployments that relied on LDAP must provision local
  accounts instead.

## Claude Code OAuth reverse proxy

- The outbound `claude_code` provider type and its OAuth subscription account
  support are removed. The Claude Code OAuth adapter, authorization/token
  endpoints, cookie (`sessionKey`) authorization, batch cookie import and its
  background task routes, provider OAuth templates, pool quota adapter, OAuth
  usage bucket, model-fetch strategy, fixed provider template and the
  Claude Code request transport/fingerprint/client-profile maintenance task are
  all gone, together with the admin and frontend account-management surfaces.
  Existing providers of type `claude_code` must be re-created as a supported
  provider (normally `custom` with a `claude:messages` endpoint and an API key);
  subscription OAuth credentials are no longer accepted.
- Anthropic API support is unchanged: the `anthropic` model family,
  `claude:messages` format, request/response conversion, and inbound
  identification of Claude Code clients (`ClientSurface::ClaudeCode`) remain.
  The explicit `anthropic.compatibility_profile=claude_code_legacy` option is
  retained for inbound read-tool response compatibility; it no longer enables
  outbound Claude Code transport mimicry.

## TLS fingerprinting and browser transport

- The `wreq` / `wreq-util` HTTP clients and their BoringSSL (`btls` /
  `btls-sys`) transport backend are removed from the build graph. No TLS
  fingerprint spoofing or browser impersonation library replaces them.
- The `browser_wreq` transport backend is gone. `ResolvedTransportProfile`
  accepts `reqwest_rustls` only; stored provider profiles or plans naming
  `browser_wreq` now fail closed instead of silently falling back to another
  transport. Browser-profile names in `extra` (`browser_profile`,
  `impersonate`) have no effect.
- Upstream WebSockets now run on `tokio-tungstenite` over rustls instead of
  `wreq::ws`. `ws://` and `wss://` remain supported, `wss` verifies against the
  workspace webpki roots, and the existing execution-safe DNS, HTTP CONNECT /
  SOCKS5 proxy (including authentication and remote DNS), handshake header
  filtering, frame-size limits, close-frame, and cancellation behavior are
  preserved.
- Upstream HTTP stays on `reqwest` over rustls. The existing `http_mode`
  (`auto`, `http1_only`, `h2c_prior_knowledge`) configuration is unchanged.

## Deployment and control plane

- The Redis runtime backend is removed; the gateway keeps only the in-process
  `memory` runtime state and therefore supports a single instance. The
  `AETHER_RUNTIME_BACKEND`, `REDIS_URL`, `AETHER_RUNTIME_REDIS_URL` and
  `AETHER_GATEWAY_DATA_REDIS_URL` settings are no longer read, the `redis`
  Compose service and `REDIS_PASSWORD` are gone, and the gateway metrics no
  longer emit `redis_runtime_*` samples. The monitoring cache's Redis-key panel
  and API are removed with it; cache affinity, model mapping, usage queue and
  rate-limit state remain process-local.
- The gateway runs in single-node mode only. `AETHER_GATEWAY_DEPLOYMENT_TOPOLOGY`,
  `AETHER_GATEWAY_NODE_ROLE`, split frontdoor/background roles, isolated
  background database pools, and distributed request/WebSocket gates are
  removed. `AETHER_GATEWAY_BACKGROUND_DB_MAX_CONNECTIONS` and
  `AETHER_GATEWAY_DISTRIBUTED_*` are no longer read.
- The `/api/internal/gateway/*` control plane and its
  `AETHER_INTERNAL_GATEWAY_AUTH_SECRET` HMAC secret are removed. Management and
  operational routes remain on their public/admin endpoints.
- The standalone execution-runtime server, its Unix/TCP serving entry points,
  and the `execution_runtime_harness` example are removed. Execution runs
  in-process.
- The macOS/launchd installer path is removed. `install.sh` supports Linux only;
  macOS users must use Docker or build from source.

## Schema maintenance

- The logical-schema compiler, `crates/aether-data/schema`,
  `crates/aether-data/runtime/schema/logical`,
  `crates/aether-data/runtime/schema/generated`,
  `crates/aether-data/runtime/schema/overrides`, and `compose_schema.sh` are removed.
  The baseline SQL is maintained directly in
  `crates/aether-data/adapters/postgres/migrations/20260403000000_baseline.sql`;
  the bootstrap snapshot remains an ordered fragment set under
  `crates/aether-data/runtime/schema/bootstrap/postgres`.
- The legacy `enabled` boolean mirrors on `providers`, `provider_endpoints`,
  `models`, and `global_models` are dropped. `is_active` was already the only
  column the Rust code read or wrote; the two historical backfills that copied
  between the pair become no-ops.
- `provider_api_keys.encrypted_key` is dropped. The legacy mirror is not
  migrated; credentials must already be in `provider_api_keys.api_key`.

## Management tokens

- Account-level `403` responses from the auth endpoints now include a stable
  `code` (`account_disabled` or `account_not_found`). Clients should branch on it
  instead of matching the localized `detail` text, which is still sent for
  display.
- Admin audit events are now persisted to `audit_logs` (event type, actor,
  route/action/target, status, trace id in the metadata). Until now they were
  written to the process log only, so the admin activity view and the audit
  retention job operated on a table nothing filled. A deployment that relied on
  external log shipping should expect the table to grow to the audit retention
  window; a write failure is logged and does not fail the admin request.
- Escalated admin route kinds now also cover OAuth flow starts, device
  authorization, the OAuth import/poll task status reads, and
  `GET /api/admin/usage/records`. Management tokens with
  `admin:provider_oauth:write` / `admin:provider_oauth:read` or
  `admin:usage:read` lose access to exactly those routes and need the matching
  `:admin` permission.
- Tokens whose `permissions` value is SQL `NULL` are rejected during
  authentication. Legacy tokens must be reissued with explicit permissions;
  the former frozen full-permission fallback is removed.

## Users

- User exports use version `1.7`, and only `1.7` is importable. Versions
  `1.5` and `1.6` are rejected.
- User imports may carry `password_hash` and API key material. Credentials are
  validated before use (bcrypt password hash, canonical lowercase SHA-256 key
  hash, plaintext matching the key hash) and are written as-is; payloads that
  declare `credential_state=not_exported` while carrying credentials are
  rejected. Payloads without credentials still import a tombstone, so the
  account must reset its password.
- Overwrite imports no longer disable existing API keys. A user export without
  credential material carries a tombstone hash and an `is_active` flag that says
  nothing about the key running in this deployment, so an existing key keeps its
  current hash and active state; only newly created keys are forced inactive
  when their credentials were not exported.
- Per-user access policies are no longer supported. User authorization is
  derived from user groups only.
- The `public.users` columns `allowed_providers`, `allowed_providers_mode`,
  `allowed_api_formats`, `allowed_api_formats_mode`, `allowed_models`,
  `allowed_models_mode`, `rate_limit`, and `rate_limit_mode` are dropped.
- Admin user responses no longer include top-level per-user policy fields;
  `effective_policy` remains the read-only, group-derived policy view.

## Request candidate traces

- Legacy candidate trace values `tunnel`, `tunnel_affinity`, `local_tunnel`,
  `control_execute_sync`, `control_execute_stream`, and
  `tunnel_affinity_forward` are no longer retained or displayed. The legacy
  `api_key_concurrency_limit_reached` skip reason is also removed.

## Video tasks

- AI video generation support is removed. The `openai:video`, `gemini:video`, and
  `xai:video` surfaces, `/v1/videos*`, `/openai/v1/videos*`, `/v1beta/operations*`,
  and `:predictLongRunning` are no longer served; the admin video-task APIs,
  `admin:video_tasks:*` permissions, and the async video-task poller are gone.
- Migration `20261119030000_remove_video_support` drops `public.video_tasks` and
  cleans video endpoints, provider models, billing rules/collectors, per-format
  credential grants, and video pricing from global model configs. Management tokens
  that only carried `admin:video_tasks:*` fall back to `admin:monitoring:read`.
- The same migration removes the video formats from `user_groups.allowed_api_formats`
  and deletes global models whose provider models all served video formats. Global
  models that still have another format attached are untouched (a legacy provider
  model row without an `api_format` also keeps its global model).
- Deleting the video provider endpoints also deletes the `request_candidates` rows that
  referenced them (`request_candidates_endpoint_id_fkey` is `ON DELETE CASCADE`), so
  candidate traces for historical video requests are gone. This matches what the admin
  endpoint delete does today. Usage rows keep their video `api_format` and cost history,
  because the usage identity foreign keys were decoupled in
  `20260522000000_decouple_usage_identity_foreign_keys`, and `usage.provider_endpoint_id`
  is a denormalized attribution column that intentionally survives endpoint deletion.
- `AETHER_GATEWAY_VIDEO_TASK_POLLER_INTERVAL_MS`,
  `AETHER_GATEWAY_VIDEO_TASK_POLLER_BATCH_SIZE`, and
  `AETHER_GATEWAY_VIDEO_TASK_STORE_PATH` are removed together with their CLI flags.


## Payments and referrals

- The external payment gateways are gone: EPay, official Alipay, official
  WeChat Pay, Stripe checkout/webhook, the recharge and refund endpoints, and
  the admin payment gateway/order-write endpoints return `404 Route not found`.
  `payment_gateway_configs`, `payment_callbacks` and `refund_requests` are dropped.
- `payment_orders` remains as the internal ledger for manual wallet credits,
  redeem-code redemptions and administrator-granted plans; it is not dropped.
- Wallet pages keep the balance, ledger and redeem-code surfaces. Plan checkout
  is removed; plans are read-only for users and granted by an administrator.
- The referral programme is removed: invite codes, registration binding, reward
  settlement/reversal/retry, the public and admin referral endpoints, the
  `referral_*` system-config keys and the `REFERRAL_AVAILABLE` switch. The
  `user_invite_codes`, `user_referrals` and `referral_rewards` tables are dropped.
  Existing invitation links no longer resolve to a registration form field.
- Management tokens keep `admin:payments` for redeem-code management; the removed
  gateway route kinds are no longer classified. No separate referral permission
  existed (`admin:billing` / `admin:system` were used).

## Backups

- Backup restores accept only the v3 AES-256-GCM envelope with a key ID.
  Version 1 and version 2 backups, the keyring `legacy_v1` field, and legacy
  v1 key candidates are no longer supported.
- New backups use the v3 envelope and a 600k + HKDF-derived root key.
- Automatic migration of legacy plaintext backup objects is removed.
  Pre-existing plaintext objects are left untouched for explicit operator
  cleanup.

## Configuration import

- Admin config exports accept only version `2.3`.
- User exports use `1.7`; only `1.7` is importable, including payloads that
  carry validated user credentials. Versions `1.3`–`1.6` are rejected.
- Legacy OAuth provider normalization for exports `2.0`-`2.2` is removed.

## PII redaction

- Redaction restoration no longer fails a response whose upstream ignored
  `accept-encoding: identity`. An encoded (gzip/br/zstd) body is forwarded
  untouched with a `redaction_restore_skipped_encoded_response` warning instead of
  becoming a `500`. The redaction sentinels stay in that response, so a client
  with redaction enabled sees `<AETHER:...>` placeholders rather than the original
  values.

## Local proxy fallback

- The removed `local_proxy_passthrough_removed` execution path is gone. An
  unmatched local route now returns the ordinary `404 Route not found`
  response instead of `501`.

## Routing

- The `global_key` routing priority value is rejected. Routing groups always
  rank providers before keys. `disabled_providers` and
  `key_global_priority_by_format` remain supported.
- `failover_rules` accepts only `stop_on_status_codes` and
  `continue_on_status_codes`; the former `early_stop_status_codes`,
  `non_retryable_status_codes`, `stop_status_codes`, `retryable_status_codes`,
  `retry_on_status_codes`, and `continue_status_codes` aliases are rejected.

## Usage

- Usage reads no longer coalesce deprecated `usage.*` mirror columns with the
  split audit/settlement tables. Historical rows without canonical satellite
  rows may display empty billing state.
- The retired legacy accounting columns (`input_output_total_tokens`,
  `input_context_tokens`, the unused split cost/price fields, and
  `created_at_unix_ms`), the legacy `usage` HTTP header mirrors, and the
  settlement wallet/rate/price/timestamp mirrors are dropped from
  `public.usage`. Fresh databases drop them while replaying the retirement
  migrations; upgraded databases drop them in the same retirement backfills.
- `usage_billing_facts` now reads wallet, rate, price, and finalized timestamp
  fields only from `usage_settlement_snapshots`. `billing_status` remains on
  `usage` as the write-arbitration state rather than a settlement mirror.
- The deprecated billing mirrors (`input_tokens`, `output_tokens`,
  `total_tokens`, the cache token variants, `input_cost_usd`, `output_cost_usd`,
  `cache_creation_cost_usd`, `cache_read_cost_usd`, `total_cost_usd`, and
  `actual_total_cost_usd`) are dropped from `public.usage`. Token and cost
  values are read only from `usage_settlement_snapshots`. Two kinds of
  historical row therefore display zero or empty values after the upgrade:
  rows with **no** settlement snapshot, and rows whose snapshot exists but kept
  `billing_*` columns `NULL` (early settlements only wrote the wallet fields).
  The drop runs before the values could be copied into the snapshot, so both
  cases are irreversible; the mirror columns were the last copy.
- `username` and `api_key_name` remain as historical display snapshots so
  audit rows stay readable after users or API keys are deleted.

## Wallet

- Wallet fields on user and API-key writes (`unlimited`, `initial_gift_usd`,
  `limit_mode`, `unlimited_balance`) take effect only for callers that may
  adjust wallet balances (`admin:wallets:write` or `admin:wallets:admin`).
  A management token holding only `admin:users:write` / `admin:api_keys:write`
  no longer creates unlimited accounts, hands out gifts, or switches a key
  wallet to unlimited: the fields are ignored and an
  `admin_wallet_field_ignored` warning is logged. The request itself still
  succeeds, and local (JWT) admin sessions are unaffected.
- `POST /api/admin/api-keys` (standalone keys) requires an explicit wallet mode:
  `initial_balance_usd` or `unlimited_balance`. Omitting both used to create an
  unlimited key and now fails with `400`. A key created with only
  `initial_balance_usd` is finite.
- `POST /api/admin/payments/redeem-codes/batches` now requires
  `admin:payments:admin` instead of `admin:payments:write`. A redeem-code batch
  credits `amount_usd * count` to wallets as codes are redeemed, so it is
  treated like the other money-shaping payment routes
  (`update_epay_gateway`, `update_payment_gateway`) rather than as a delegated
  write. Tokens with `admin:payments:write` must be reissued with
  `admin:payments:admin` to keep creating batches.
- Wallet daily usage reads now use `APP_TIMEZONE` (the maintenance timezone)
  instead of the fixed `Asia/Shanghai` calendar. Historical ledger rows written
  under a different timezone are not rewritten, so those dates may no longer
  appear in the current calendar view.
- Wallet today windows, flow grouping, and zero-value today entries all use the
  configured timezone, including DST-aware local-midnight boundaries.

## Format conversion

- The public `convert_request` / `convert_response` legacy exports are removed.
  External callers must use the audited `*_pure` API and apply model/stream
  edits explicitly.

## Protocol state

- `/v1/responses`, `/v1/responses/compact`, `/v1/chat/completions` and
  `/v1/alpha/search` reject `store=true`, `background=true` and any
  `conversation` value. An explicit `store:null` is rewritten to `store:false`
  before dispatch so it cannot fall back to the upstream server-side default.
- Responses WebSocket events apply the same rule; a `store:null` event is
  normalized to `store:false`.
- Routing a Responses request to a non-Responses upstream now fails closed when
  the body carries `previous_response_id` (HTTP 400 /
  `LossyConversionBlocked`). It is no longer dropped silently, which used to
  return 200 with the conversation context lost.
- A WebSocket connection that resumes another connection's
  `previous_response_id` is rejected with `previous_response_not_found` and logs
  a `responses_websocket_previous_response_rejected` warning. Same-socket
  continuation keeps working.

## Removed endpoints and inputs

- The anonymous catalog and capability endpoints are gone:
  `/api/public/providers`, `/api/public/models`, `/api/public/search/models`,
  `/api/public/stats`, `/api/public/global-models`, `/api/capabilities*` and
  `/v1/providers*` return `404 Route not found`.
- `/api/users/me/health/v2/*`, `/api/admin/endpoints/health/v2/*`,
  `/_gateway/health` and `/.well-known/aether/frontdoor.json` are removed; the
  readiness probe only reports process status.
- The one-click CLI install surface is removed: `/install/*`, `/i/*`,
  `/install-tunnel` and the per-key install session API no longer exist.
- `--database-driver` / `AETHER_DATABASE_DRIVER` are no longer accepted; the
  only backend is PostgreSQL selected by `DATABASE_URL`.
- `AETHER_GATEWAY_VIDEO_TASK_TRUTH_SOURCE_MODE` and the video task pollers are
  gone with the video surface.
- Admin monitoring responses no longer carry the `internal_gateway` object.
- `AETHER_GATEWAY_DIRECT_H2C_*` and `AETHER_GATEWAY_DIRECT_PASSTHROUGH_*` are no
  longer read; the legacy direct passthrough stream path is removed.

## Removed cc-switch usage query

- `GET /api/ccswitch/usage` is removed, together with its
  `aether:ccswitch_usage` auth signature and the identity-only auth gate that
  existed solely for it. The generated `ccswitch://v1/import` deep link no
  longer carries `usageEnabled` / `usageBaseUrl` / `usageApiKey` /
  `usageAutoInterval` / `usageScript`; cc-switch imports only the provider
  configuration and cannot poll Aether for usage.

## Removed expression billing-rule engine

- `/api/admin/billing/presets`, `/api/admin/billing/rules` and
  `/api/admin/billing/collectors` are removed. The `billing_rules` and
  `dimension_collectors` tables are dropped by
  `20261217000000_remove_billing_rule_engine`.
- The runtime never read those tables: request cost is priced from the default
  rule generated out of the model's pricing, and the admin API was their only
  writer. Deployments that stored formula rules or collector definitions there
  lose that configuration; no billing behaviour changes because it was never
  consulted.

## Removed legacy stats endpoints

- `/api/admin/stats/comparison`, `/api/admin/stats/cost/forecast`,
  `/api/admin/stats/cost/savings`, `/api/admin/stats/providers/quota-usage`,
  `/api/admin/stats/leaderboard/models` and
  `/api/admin/stats/leaderboard/api-keys` are removed.
- The admin console reads `/api/admin/overview/*` instead, which carries the
  cost forecast, cache savings, provider performance and the per-model /
  per-key breakdowns. `/api/admin/stats/time-series`, `errors/distribution`,
  `performance/percentiles`, `performance/providers` and the `users` /
  `user-groups` leaderboards stay.

## Removed legacy system endpoints

- `GET /api/admin/system/update-history`, `GET /api/admin/system/stats`,
  `GET|PUT /api/admin/system/settings` and `POST /api/admin/system/cleanup`
  are removed.
- The console reads `/api/admin/system/configs` and
  `/api/admin/overview/dashboard` instead. The cleanup run history
  (`/api/admin/system/cleanup/runs`) and the granular purge routes stay.
- `.aether-update-history.json` is still written by update and rollback as an
  operator audit trail, but no HTTP surface reads it.

## Removed dashboard and auth aliases

- `GET /api/dashboard/recent-requests` and `GET /api/dashboard/provider-status`
  are removed. The dashboard reads `/api/admin/overview/dashboard*` and the
  operations surfaces instead; `/api/dashboard/stats` and
  `/api/dashboard/daily-stats` stay.
- `GET /api/auth/me` is removed; it was an alias for `GET /api/users/me`,
  which runs the same handler. Clients must read the current user from
  `/api/users/me`.

## Removed catalog, monitoring and pool extras

- `GET /api/admin/models/catalog` is removed; the model page composes
  `/api/admin/models/global` and the per-provider model routes.
- `GET /api/admin/monitoring/system-status` and
  `GET /api/admin/monitoring/user-behavior/{user_id}` are removed;
  `/api/admin/monitoring/suspicious-activities` and the resilience/cache/trace
  routes stay.
- `GET /api/admin/pool/{provider_id}/scores` is removed; the pool key list
  already carries each key's score.
- `GET /api/admin/provider-strategy/strategies`,
  `PUT /api/admin/provider-strategy/providers/{id}/billing` and
  `GET /api/admin/provider-strategy/providers/{id}/stats` are removed
  (billing fields are written through `PATCH /api/admin/providers/{id}`).
  `DELETE /api/admin/provider-strategy/providers/{id}/quota` stays.

## Removed unused one-off endpoints

- `DELETE /api/admin/system/configs/{key}`, `GET
  /api/admin/system/email/templates/{type}`,
  `GET /api/admin/payments/redeem-codes/batches/{id}` and
  `GET /api/admin/endpoints/health/summary` are removed; the console edits
  configs, templates and batches through the list/update routes and reads the
  endpoint health matrix instead.
- `GET /api/announcements/active` is removed; the announcement list and the
  unread-count endpoints carry the active filtering.
- `GET /api/admin/monitoring/cache/metrics`,
  `DELETE /api/admin/monitoring/cache/providers/{id}` and
  `DELETE /api/admin/monitoring/cache/users/{id}` are removed; the cache
  console uses the stats/config/affinity routes.

## Provider key pool

- The provider key pool is removed: the per-provider scoring scheduler, its
  cooldowns, probing workers, key leases, sticky sessions and the
  `/api/admin/pool/**` console surface no longer exist. Providers now select
  keys through the ordinary scheduler (health, priority, RPM and
  circuit-breaker state) for every request.
- `providers.config.pool_advanced` is removed from every provider row. The key
  carried scheduling presets, probe settings, score weights, cooldowns and the
  automatic-removal flags; no replacement key is read.
- The removed admin routes return `404`: `/api/admin/pool/**`,
  `GET /api/admin/providers/{id}/pool-status`,
  `POST /api/admin/providers/{id}/pool/clear-cooldown/{key}` and
  `POST /api/admin/providers/{id}/pool/reset-cost/{key}`.
- Management-token scopes `admin:pool:read`, `admin:pool:write` and
  `admin:pool:admin` are removed. The upgrade migration strips them from stored
  tokens and disables any token that held only pool scopes; those tokens must be
  reissued. The delegated-write elevation they carried is gone with them.
- The `pool_member_scores` table is dropped by migration
  `20261218000000_remove_provider_key_pool`, together with its indexes. Score,
  probe and hard-state history is irrecoverable after the upgrade; export the
  table first if that history matters. Because the drop runs when the new binary
  starts, old instances must be stopped before the upgrade; this release does
  not support a rolling upgrade across the migration.
- Automatic removal of banned or quota-exhausted accounts is removed. Accounts
  flagged banned or quota-exhausted are still skipped during candidate
  selection; they are no longer deleted from the catalog in the background. Use
  the provider key management surface for manual cleanup.
- The `provider_pool_abnormal` notification item is removed; it had no
  producer. The `provider_quota_alert` item keeps its key but its display name
  changes from `号池额度不足` to `额度不足`.
- Background tasks `pool.score.rebuild.worker`, `pool.quota.probe.worker` and
  `account.self_check.worker` are retired with their history rows; the
  `pool.monitor.worker` database-connection sampler is unrelated and stays.
- Pool traces disappear from request diagnostics: `pool_selection`,
  `pool_skip`, `pool_group_id`, `pool_ranking_vector`, `pool_expansion`,
  `pool_key_index` and `pool_key_lease*` extra fields are no longer written.
  Historical rows keep the fields they already carry.
- The `pool_priority_overrides` and `pool_policy_overrides` routing-group
  fields are removed; the upgrade migration strips them from live routing-group
  configs. Historical routing-group versions keep their stored JSON.

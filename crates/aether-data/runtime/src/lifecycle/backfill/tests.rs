use sqlx::{query, query_scalar, PgPool};

use super::{pending_backfills, pending_backfills_from_applied, run_backfills, AppliedBackfill};
use crate::lifecycle::migrate::{prepare_database_for_startup, run_migrations};
use crate::lifecycle::postgres_test_support::ManagedPostgresServer;

const LEGACY_SYNC_ENABLED_ACTIVE_FLAGS_VERSION: i64 = 20260517012000;
const LEGACY_SYNC_ENABLED_ACTIVE_FLAGS_SQL: &str =
    include_str!("../../../backfills/postgres/20260517012000_sync_legacy_enabled_active_flags.sql");
const USAGE_HTTP_CAPTURE_BACKFILL_SQL: &str =
    include_str!("../../../backfills/postgres/20261102010000_migrate_usage_http_capture.sql");
const USAGE_LEGACY_ACCOUNTING_COLUMNS_BACKFILL_SQL: &str = include_str!(
    "../../../backfills/postgres/20261118000000_drop_usage_legacy_accounting_columns.sql"
);
const USAGE_SETTLEMENT_MIRROR_COLUMNS_BACKFILL_SQL: &str = include_str!(
    "../../../backfills/postgres/20261118000100_drop_usage_settlement_mirror_columns.sql"
);

#[test]
fn capture_backfill_skips_missing_legacy_tables_before_dropping_them() {
    assert!(
        USAGE_HTTP_CAPTURE_BACKFILL_SQL.contains("to_regclass('public.usage_http_audits')"),
        "the copy must tolerate a database that never created the retired table"
    );
    assert!(
        USAGE_HTTP_CAPTURE_BACKFILL_SQL.contains("to_regclass('public.usage_http_headers')"),
        "the copy must check the split header table before dropping legacy headers"
    );
    assert!(
        USAGE_HTTP_CAPTURE_BACKFILL_SQL.contains("RAISE EXCEPTION"),
        "a missing split table must abort the backfill instead of losing legacy headers"
    );
    assert!(
        USAGE_HTTP_CAPTURE_BACKFILL_SQL.contains("information_schema.columns"),
        "column comments must be guarded for databases that already dropped the compatibility columns"
    );
    assert!(
        USAGE_HTTP_CAPTURE_BACKFILL_SQL.contains("DROP TABLE IF EXISTS public.usage_body_blobs")
    );
    assert!(
        USAGE_HTTP_CAPTURE_BACKFILL_SQL.contains("DROP TABLE IF EXISTS public.usage_http_audits")
    );
}

#[test]
fn usage_retirement_backfill_drops_columns_without_cascade() {
    for column in [
        "input_output_total_tokens",
        "input_context_tokens",
        "created_at_unix_ms",
        "request_headers",
        "provider_request_headers",
        "response_headers",
        "client_response_headers",
    ] {
        assert!(
            USAGE_LEGACY_ACCOUNTING_COLUMNS_BACKFILL_SQL
                .contains(&format!("DROP COLUMN IF EXISTS {column}")),
            "retirement backfill must drop {column}"
        );
    }
    assert_eq!(
        USAGE_LEGACY_ACCOUNTING_COLUMNS_BACKFILL_SQL
            .matches("DROP COLUMN IF EXISTS")
            .count(),
        23,
        "retirement backfill must drop every retired column exactly once"
    );
    assert!(
        !USAGE_LEGACY_ACCOUNTING_COLUMNS_BACKFILL_SQL.contains("CASCADE"),
        "retirement backfill must fail instead of cascading through unknown dependents"
    );
}

#[test]
fn usage_settlement_mirror_backfill_drops_columns_and_indexes() {
    for column in [
        "finalized_at",
        "wallet_id",
        "wallet_balance_before",
        "wallet_balance_after",
        "wallet_recharge_balance_before",
        "wallet_recharge_balance_after",
        "wallet_gift_balance_before",
        "wallet_gift_balance_after",
        "rate_multiplier",
        "input_price_per_1m",
        "output_price_per_1m",
        "cache_creation_price_per_1m",
        "cache_read_price_per_1m",
        "price_per_request",
    ] {
        assert!(
            USAGE_SETTLEMENT_MIRROR_COLUMNS_BACKFILL_SQL
                .contains(&format!("DROP COLUMN IF EXISTS {column}")),
            "settlement mirror backfill must drop {column}"
        );
    }
    assert_eq!(
        USAGE_SETTLEMENT_MIRROR_COLUMNS_BACKFILL_SQL
            .matches("DROP COLUMN IF EXISTS")
            .count(),
        14,
        "settlement mirror backfill must drop every retired column exactly once"
    );
    for index in [
        "idx_usage_billing_finalized_wallet",
        "idx_usage_wallet_finalized",
        "ix_usage_wallet_id",
        "usage_wallet_id_idx",
    ] {
        assert!(
            USAGE_SETTLEMENT_MIRROR_COLUMNS_BACKFILL_SQL
                .contains(&format!("DROP INDEX IF EXISTS public.{index}")),
            "settlement mirror backfill must drop {index}"
        );
    }
    assert!(
        !USAGE_SETTLEMENT_MIRROR_COLUMNS_BACKFILL_SQL.contains("CASCADE"),
        "settlement mirror backfill must fail instead of cascading through unknown dependents"
    );
}

#[tokio::test]
async fn usage_retirement_backfill_is_noop_on_fresh_database() {
    let Some(server) = ManagedPostgresServer::try_start()
        .await
        .expect("postgres backfill test should start or skip")
    else {
        return;
    };

    let pool = PgPool::connect(server.database_url())
        .await
        .expect("pool should connect");
    prepare_database_for_startup(&pool)
        .await
        .expect("schema should prepare");

    run_backfills(&pool)
        .await
        .expect("usage retirement backfill should tolerate absent columns");

    let legacy_exists: bool = query_scalar(
        "SELECT EXISTS (
            SELECT 1
            FROM information_schema.columns
            WHERE table_schema = 'public'
              AND table_name = 'usage'
              AND column_name IN (
                'input_output_total_tokens',
                'input_context_tokens',
                'created_at_unix_ms',
                'request_headers',
                'provider_request_headers',
                'response_headers',
                'client_response_headers',
                'finalized_at',
                'wallet_id',
                'wallet_balance_before',
                'wallet_balance_after',
                'wallet_recharge_balance_before',
                'wallet_recharge_balance_after',
                'wallet_gift_balance_before',
                'wallet_gift_balance_after',
                'rate_multiplier',
                'input_price_per_1m',
                'output_price_per_1m',
                'cache_creation_price_per_1m',
                'cache_read_price_per_1m',
                'price_per_request'
              )
        )",
    )
    .fetch_one(&pool)
    .await
    .expect("retired column presence should load");
    assert!(!legacy_exists);
}

#[tokio::test]
async fn capture_backfill_runs_when_legacy_tables_never_existed() {
    let Some(server) = ManagedPostgresServer::try_start()
        .await
        .expect("postgres backfill test should start or skip")
    else {
        return;
    };

    let pool = PgPool::connect(server.database_url())
        .await
        .expect("pool should connect");
    prepare_database_for_startup(&pool)
        .await
        .expect("schema should prepare");

    let legacy_exists: bool = query_scalar(
        "SELECT to_regclass('public.usage_body_blobs') IS NOT NULL OR to_regclass('public.usage_http_audits') IS NOT NULL",
    )
    .fetch_one(&pool)
    .await
    .expect("legacy table presence should load");
    assert!(!legacy_exists);

    run_backfills(&pool)
        .await
        .expect("capture backfill should tolerate absent legacy tables");

    let legacy_exists: bool = query_scalar(
        "SELECT to_regclass('public.usage_body_blobs') IS NOT NULL OR to_regclass('public.usage_http_audits') IS NOT NULL",
    )
    .fetch_one(&pool)
    .await
    .expect("legacy table presence should load");
    assert!(!legacy_exists);
}

#[test]
fn legacy_enabled_backfill_preserves_canonical_active_flags() {
    for table in ["providers", "provider_endpoints", "models"] {
        assert!(
            LEGACY_SYNC_ENABLED_ACTIVE_FLAGS_SQL.contains(&format!(
                "UPDATE public.{table}\n        SET enabled = is_active"
            )),
            "legacy {table}.enabled should be initialized from canonical is_active"
        );
    }
    assert!(
        !LEGACY_SYNC_ENABLED_ACTIVE_FLAGS_SQL.contains("is_active = enabled"),
        "the corrected script must not enable canonically disabled records"
    );
}

#[test]
fn pending_backfills_from_applied_returns_all_versions_when_none_applied() {
    let versions = pending_backfills_from_applied(&[])
        .into_iter()
        .map(|item| item.version)
        .collect::<Vec<_>>();
    assert_eq!(
        versions,
        vec![
            20260422110000,
            20260422120000,
            20260504120000,
            20260505120000,
            20260517012000,
            20260716010000,
            20260722140744,
            20261102010000,
            20261118000000,
            20261118000100,
            20261121000000
        ]
    );
}

#[test]
fn pending_backfills_from_applied_skips_versions_already_applied() {
    let versions = pending_backfills_from_applied(&[AppliedBackfill {
        version: 20260422110000,
        checksum: Vec::new(),
    }])
    .into_iter()
    .map(|item| item.version)
    .collect::<Vec<_>>();
    assert_eq!(
        versions,
        vec![
            20260422120000,
            20260504120000,
            20260505120000,
            20260517012000,
            20260716010000,
            20260722140744,
            20261102010000,
            20261118000000,
            20261118000100,
            20261121000000
        ]
    );
}

#[test]
fn corrected_legacy_backfill_is_not_requeued_after_application() {
    let pending_versions = pending_backfills_from_applied(&[AppliedBackfill {
        version: LEGACY_SYNC_ENABLED_ACTIVE_FLAGS_VERSION,
        checksum: Vec::new(),
    }])
    .into_iter()
    .map(|item| item.version)
    .collect::<Vec<_>>();

    assert!(!pending_versions.contains(&LEGACY_SYNC_ENABLED_ACTIVE_FLAGS_VERSION));
}

#[tokio::test]
async fn run_backfills_rebuilds_stats_and_records_execution() {
    let Some(server) = ManagedPostgresServer::try_start()
        .await
        .expect("postgres backfill test should start or skip")
    else {
        return;
    };

    let pool = PgPool::connect(server.database_url())
        .await
        .expect("pool should connect");
    prepare_database_for_startup(&pool)
        .await
        .expect("schema should prepare");

    query(
        r#"
            INSERT INTO public.users (id, username, email_verified)
            VALUES ('user-backfill-1', 'alice', TRUE)
            "#,
    )
    .execute(&pool)
    .await
    .expect("user fixture should insert");

    query(
        r#"
            INSERT INTO public.api_keys (
                id,
                user_id,
                key_hash,
                name,
                total_requests,
                total_tokens,
                total_cost_usd
            ) VALUES (
                'api-key-backfill-1',
                'user-backfill-1',
                'hash-backfill-1',
                'Alice CLI',
                77,
                7777,
                77.77
            )
            "#,
    )
    .execute(&pool)
    .await
    .expect("api key fixture should insert");

    query(
        r#"
            INSERT INTO public.global_models (
                id,
                name,
                display_name,
                usage_count
            ) VALUES (
                'global-model-backfill-1',
                'gpt-4o-mini',
                'GPT-4o Mini',
                77
            )
            "#,
    )
    .execute(&pool)
    .await
    .expect("global model fixture should insert");

    query(
        r#"
            INSERT INTO public.usage (
                id,
                user_id,
                api_key_id,
                request_id,
                provider_name,
                model,
                status,
                billing_status,
                created_at,
                username,
                api_format,
                endpoint_api_format,
                response_time_ms,
                first_byte_time_ms
            ) VALUES (
                'usage-backfill-1',
                'user-backfill-1',
                'api-key-backfill-1',
                'req-backfill-1',
                'openai',
                'gpt-4o-mini',
                'completed',
                'settled',
                TIMESTAMPTZ '2024-05-06 07:08:09+00',
                'alice',
                'openai',
                'openai',
                250,
                120
            )
            "#,
    )
    .execute(&pool)
    .await
    .expect("usage fixture should insert");

    query(
        r#"
            INSERT INTO public.usage_settlement_snapshots (
                request_id,
                billing_status,
                finalized_at,
                billing_input_tokens,
                billing_effective_input_tokens,
                billing_output_tokens,
                billing_cache_creation_tokens,
                billing_cache_creation_5m_tokens,
                billing_cache_creation_1h_tokens,
                billing_cache_read_tokens,
                billing_total_input_context,
                billing_cache_creation_cost_usd,
                billing_cache_read_cost_usd,
                billing_total_cost_usd,
                billing_actual_total_cost_usd,
                input_price_per_1m,
                output_price_per_1m
            ) VALUES (
                'req-backfill-1',
                'settled',
                TIMESTAMPTZ '2024-05-06 07:18:09+00',
                120,
                NULL,
                30,
                50,
                40,
                10,
                20,
                120,
                0.0,
                0.0,
                1.25,
                1.10,
                50.0,
                50.0
            )
            "#,
    )
    .execute(&pool)
    .await
    .expect("settlement fixture should insert");

    let pending_before = pending_backfills(&pool)
        .await
        .expect("pending backfills should load");
    assert_eq!(pending_before.len(), 11);
    assert_eq!(pending_before[0].version, 20260422110000);
    assert_eq!(pending_before[1].version, 20260422120000);
    assert_eq!(pending_before[2].version, 20260504120000);
    assert_eq!(pending_before[3].version, 20260505120000);
    assert_eq!(pending_before[4].version, 20260517012000);
    assert_eq!(pending_before[5].version, 20260716010000);
    assert_eq!(pending_before[6].version, 20260722140744);
    assert_eq!(pending_before[7].version, 20261102010000);
    assert_eq!(pending_before[8].version, 20261118000000);
    assert_eq!(pending_before[9].version, 20261118000100);
    assert_eq!(pending_before[10].version, 20261121000000);

    run_backfills(&pool)
        .await
        .expect("backfills should apply successfully");

    let pending_after = pending_backfills(&pool)
        .await
        .expect("pending backfills should reload");
    assert!(pending_after.is_empty());

    let applied_versions: Vec<i64> =
        query_scalar("SELECT version FROM public.schema_backfills ORDER BY version ASC")
            .fetch_all(&pool)
            .await
            .expect("applied backfill versions should load");
    assert_eq!(
        applied_versions,
        vec![
            20260422110000,
            20260422120000,
            20260504120000,
            20260505120000,
            20260517012000,
            20260716010000,
            20260722140744,
            20261102010000,
            20261118000000,
            20261118000100,
            20261121000000
        ]
    );

    let api_key_total_requests: i64 = query_scalar(
            "SELECT COALESCE(total_requests, 0)::BIGINT FROM public.api_keys WHERE id = 'api-key-backfill-1'",
        )
        .fetch_one(&pool)
        .await
        .expect("api key total requests should load");
    assert_eq!(api_key_total_requests, 1);

    let global_model_usage_count: i64 = query_scalar(
            "SELECT COALESCE(usage_count, 0)::BIGINT FROM public.global_models WHERE name = 'gpt-4o-mini'",
        )
        .fetch_one(&pool)
        .await
        .expect("global model usage count should load");
    assert_eq!(global_model_usage_count, 1);

    let api_key_total_tokens: i64 = query_scalar(
            "SELECT COALESCE(total_tokens, 0)::BIGINT FROM public.api_keys WHERE id = 'api-key-backfill-1'",
        )
        .fetch_one(&pool)
        .await
        .expect("api key total tokens should load");
    assert_eq!(api_key_total_tokens, 150);

    let api_key_total_cost: f64 = query_scalar(
            "SELECT COALESCE(CAST(total_cost_usd AS DOUBLE PRECISION), 0) FROM public.api_keys WHERE id = 'api-key-backfill-1'",
        )
        .fetch_one(&pool)
        .await
        .expect("api key total cost should load");
    assert_eq!(api_key_total_cost, 1.25);

    let api_key_last_used_at_unix_secs: Option<i64> = query_scalar(
            "SELECT CAST(EXTRACT(EPOCH FROM last_used_at) AS BIGINT) FROM public.api_keys WHERE id = 'api-key-backfill-1'",
        )
        .fetch_one(&pool)
        .await
        .expect("api key last used should load");
    assert_eq!(
        api_key_last_used_at_unix_secs,
        Some(
            chrono::DateTime::parse_from_rfc3339("2024-05-06T07:08:09Z")
                .expect("expected last used timestamp should parse")
                .timestamp(),
        )
    );

    let expected_finalized_at = chrono::DateTime::parse_from_rfc3339("2024-05-06T07:18:09Z")
        .expect("expected finalized timestamp should parse")
        .with_timezone(&chrono::Utc);

    let hourly_requests: i64 =
        query_scalar("SELECT COALESCE(SUM(total_requests), 0)::BIGINT FROM public.stats_hourly")
            .fetch_one(&pool)
            .await
            .expect("hourly stats should load");
    assert_eq!(hourly_requests, 1);

    let daily_requests: i64 =
        query_scalar("SELECT COALESCE(SUM(total_requests), 0)::BIGINT FROM public.stats_daily")
            .fetch_one(&pool)
            .await
            .expect("daily stats should load");
    assert_eq!(daily_requests, 1);

    let daily_ephemeral_5m_tokens: i64 = query_scalar(
            "SELECT COALESCE(SUM(cache_creation_ephemeral_5m_tokens), 0)::BIGINT FROM public.stats_daily",
        )
        .fetch_one(&pool)
        .await
        .expect("daily 5m cache tokens should load");
    assert_eq!(daily_ephemeral_5m_tokens, 40);

    let daily_ephemeral_1h_tokens: i64 = query_scalar(
            "SELECT COALESCE(SUM(cache_creation_ephemeral_1h_tokens), 0)::BIGINT FROM public.stats_daily",
        )
        .fetch_one(&pool)
        .await
        .expect("daily 1h cache tokens should load");
    assert_eq!(daily_ephemeral_1h_tokens, 10);

    let daily_cache_hit_total_requests: i64 = query_scalar(
        "SELECT COALESCE(SUM(cache_hit_total_requests), 0)::BIGINT FROM public.stats_daily",
    )
    .fetch_one(&pool)
    .await
    .expect("daily cache-hit total requests should load");
    assert_eq!(daily_cache_hit_total_requests, 1);

    let daily_cache_hit_requests: i64 =
        query_scalar("SELECT COALESCE(SUM(cache_hit_requests), 0)::BIGINT FROM public.stats_daily")
            .fetch_one(&pool)
            .await
            .expect("daily cache-hit requests should load");
    assert_eq!(daily_cache_hit_requests, 1);

    let hourly_cache_hit_total_requests: i64 = query_scalar(
        "SELECT COALESCE(SUM(cache_hit_total_requests), 0)::BIGINT FROM public.stats_hourly",
    )
    .fetch_one(&pool)
    .await
    .expect("hourly cache-hit total requests should load");
    assert_eq!(hourly_cache_hit_total_requests, 1);

    let hourly_cache_hit_requests: i64 = query_scalar(
        "SELECT COALESCE(SUM(cache_hit_requests), 0)::BIGINT FROM public.stats_hourly",
    )
    .fetch_one(&pool)
    .await
    .expect("hourly cache-hit requests should load");
    assert_eq!(hourly_cache_hit_requests, 1);

    let daily_completed_total_requests: i64 = query_scalar(
        "SELECT COALESCE(SUM(completed_total_requests), 0)::BIGINT FROM public.stats_daily",
    )
    .fetch_one(&pool)
    .await
    .expect("daily completed total requests should load");
    assert_eq!(daily_completed_total_requests, 1);

    let daily_completed_cache_hit_requests: i64 = query_scalar(
        "SELECT COALESCE(SUM(completed_cache_hit_requests), 0)::BIGINT FROM public.stats_daily",
    )
    .fetch_one(&pool)
    .await
    .expect("daily completed cache-hit requests should load");
    assert_eq!(daily_completed_cache_hit_requests, 1);

    let daily_completed_input_tokens: i64 = query_scalar(
        "SELECT COALESCE(SUM(completed_input_tokens), 0)::BIGINT FROM public.stats_daily",
    )
    .fetch_one(&pool)
    .await
    .expect("daily completed input tokens should load");
    assert_eq!(daily_completed_input_tokens, 120);

    let daily_completed_cache_creation_tokens: i64 = query_scalar(
        "SELECT COALESCE(SUM(completed_cache_creation_tokens), 0)::BIGINT FROM public.stats_daily",
    )
    .fetch_one(&pool)
    .await
    .expect("daily completed cache creation tokens should load");
    assert_eq!(daily_completed_cache_creation_tokens, 50);

    let daily_completed_cache_read_tokens: i64 = query_scalar(
        "SELECT COALESCE(SUM(completed_cache_read_tokens), 0)::BIGINT FROM public.stats_daily",
    )
    .fetch_one(&pool)
    .await
    .expect("daily completed cache read tokens should load");
    assert_eq!(daily_completed_cache_read_tokens, 20);

    let daily_completed_total_input_context: i64 = query_scalar(
        "SELECT COALESCE(SUM(completed_total_input_context), 0)::BIGINT FROM public.stats_daily",
    )
    .fetch_one(&pool)
    .await
    .expect("daily completed total input context should load");
    assert_eq!(daily_completed_total_input_context, 120);

    let daily_completed_cache_creation_cost: f64 = query_scalar(
            "SELECT COALESCE(SUM(completed_cache_creation_cost), 0)::DOUBLE PRECISION FROM public.stats_daily",
        )
        .fetch_one(&pool)
        .await
        .expect("daily completed cache creation cost should load");
    assert_eq!(daily_completed_cache_creation_cost, 0.0);

    let daily_completed_cache_read_cost: f64 = query_scalar(
            "SELECT COALESCE(SUM(completed_cache_read_cost), 0)::DOUBLE PRECISION FROM public.stats_daily",
        )
        .fetch_one(&pool)
        .await
        .expect("daily completed cache read cost should load");
    assert_eq!(daily_completed_cache_read_cost, 0.0);

    let hourly_completed_total_requests: i64 = query_scalar(
        "SELECT COALESCE(SUM(completed_total_requests), 0)::BIGINT FROM public.stats_hourly",
    )
    .fetch_one(&pool)
    .await
    .expect("hourly completed total requests should load");
    assert_eq!(hourly_completed_total_requests, 1);

    let hourly_completed_cache_hit_requests: i64 = query_scalar(
        "SELECT COALESCE(SUM(completed_cache_hit_requests), 0)::BIGINT FROM public.stats_hourly",
    )
    .fetch_one(&pool)
    .await
    .expect("hourly completed cache-hit requests should load");
    assert_eq!(hourly_completed_cache_hit_requests, 1);

    let hourly_completed_input_tokens: i64 = query_scalar(
        "SELECT COALESCE(SUM(completed_input_tokens), 0)::BIGINT FROM public.stats_hourly",
    )
    .fetch_one(&pool)
    .await
    .expect("hourly completed input tokens should load");
    assert_eq!(hourly_completed_input_tokens, 120);

    let hourly_completed_cache_creation_tokens: i64 = query_scalar(
        "SELECT COALESCE(SUM(completed_cache_creation_tokens), 0)::BIGINT FROM public.stats_hourly",
    )
    .fetch_one(&pool)
    .await
    .expect("hourly completed cache creation tokens should load");
    assert_eq!(hourly_completed_cache_creation_tokens, 50);

    let hourly_completed_cache_read_tokens: i64 = query_scalar(
        "SELECT COALESCE(SUM(completed_cache_read_tokens), 0)::BIGINT FROM public.stats_hourly",
    )
    .fetch_one(&pool)
    .await
    .expect("hourly completed cache read tokens should load");
    assert_eq!(hourly_completed_cache_read_tokens, 20);

    let hourly_completed_total_input_context: i64 = query_scalar(
        "SELECT COALESCE(SUM(completed_total_input_context), 0)::BIGINT FROM public.stats_hourly",
    )
    .fetch_one(&pool)
    .await
    .expect("hourly completed total input context should load");
    assert_eq!(hourly_completed_total_input_context, 120);

    let hourly_completed_cache_creation_cost: f64 = query_scalar(
            "SELECT COALESCE(SUM(completed_cache_creation_cost), 0)::DOUBLE PRECISION FROM public.stats_hourly",
        )
        .fetch_one(&pool)
        .await
        .expect("hourly completed cache creation cost should load");
    assert_eq!(hourly_completed_cache_creation_cost, 0.0);

    let hourly_completed_cache_read_cost: f64 = query_scalar(
            "SELECT COALESCE(SUM(completed_cache_read_cost), 0)::DOUBLE PRECISION FROM public.stats_hourly",
        )
        .fetch_one(&pool)
        .await
        .expect("hourly completed cache read cost should load");
    assert_eq!(hourly_completed_cache_read_cost, 0.0);

    let daily_settled_total_cost: f64 = query_scalar(
        "SELECT COALESCE(SUM(settled_total_cost), 0)::DOUBLE PRECISION FROM public.stats_daily",
    )
    .fetch_one(&pool)
    .await
    .expect("daily settled total cost should load");
    assert_eq!(daily_settled_total_cost, 1.25);

    let daily_settled_total_requests: i64 = query_scalar(
        "SELECT COALESCE(SUM(settled_total_requests), 0)::BIGINT FROM public.stats_daily",
    )
    .fetch_one(&pool)
    .await
    .expect("daily settled total requests should load");
    assert_eq!(daily_settled_total_requests, 1);

    let daily_settled_input_tokens: i64 = query_scalar(
        "SELECT COALESCE(SUM(settled_input_tokens), 0)::BIGINT FROM public.stats_daily",
    )
    .fetch_one(&pool)
    .await
    .expect("daily settled input tokens should load");
    assert_eq!(daily_settled_input_tokens, 120);

    let daily_settled_output_tokens: i64 = query_scalar(
        "SELECT COALESCE(SUM(settled_output_tokens), 0)::BIGINT FROM public.stats_daily",
    )
    .fetch_one(&pool)
    .await
    .expect("daily settled output tokens should load");
    assert_eq!(daily_settled_output_tokens, 30);

    let daily_settled_cache_creation_tokens: i64 = query_scalar(
        "SELECT COALESCE(SUM(settled_cache_creation_tokens), 0)::BIGINT FROM public.stats_daily",
    )
    .fetch_one(&pool)
    .await
    .expect("daily settled cache creation tokens should load");
    assert_eq!(daily_settled_cache_creation_tokens, 50);

    let daily_settled_cache_read_tokens: i64 = query_scalar(
        "SELECT COALESCE(SUM(settled_cache_read_tokens), 0)::BIGINT FROM public.stats_daily",
    )
    .fetch_one(&pool)
    .await
    .expect("daily settled cache read tokens should load");
    assert_eq!(daily_settled_cache_read_tokens, 20);

    let daily_settled_first_finalized_at: Option<chrono::DateTime<chrono::Utc>> =
        query_scalar("SELECT MIN(settled_first_finalized_at) FROM public.stats_daily")
            .fetch_one(&pool)
            .await
            .expect("daily settled first finalized timestamp should load");
    assert_eq!(
        daily_settled_first_finalized_at,
        Some(expected_finalized_at)
    );

    let daily_settled_last_finalized_at: Option<chrono::DateTime<chrono::Utc>> =
        query_scalar("SELECT MAX(settled_last_finalized_at) FROM public.stats_daily")
            .fetch_one(&pool)
            .await
            .expect("daily settled last finalized timestamp should load");
    assert_eq!(daily_settled_last_finalized_at, Some(expected_finalized_at));

    let hourly_settled_total_cost: f64 = query_scalar(
        "SELECT COALESCE(SUM(settled_total_cost), 0)::DOUBLE PRECISION FROM public.stats_hourly",
    )
    .fetch_one(&pool)
    .await
    .expect("hourly settled total cost should load");
    assert_eq!(hourly_settled_total_cost, 1.25);

    let hourly_settled_total_requests: i64 = query_scalar(
        "SELECT COALESCE(SUM(settled_total_requests), 0)::BIGINT FROM public.stats_hourly",
    )
    .fetch_one(&pool)
    .await
    .expect("hourly settled total requests should load");
    assert_eq!(hourly_settled_total_requests, 1);

    let hourly_settled_input_tokens: i64 = query_scalar(
        "SELECT COALESCE(SUM(settled_input_tokens), 0)::BIGINT FROM public.stats_hourly",
    )
    .fetch_one(&pool)
    .await
    .expect("hourly settled input tokens should load");
    assert_eq!(hourly_settled_input_tokens, 120);

    let hourly_settled_output_tokens: i64 = query_scalar(
        "SELECT COALESCE(SUM(settled_output_tokens), 0)::BIGINT FROM public.stats_hourly",
    )
    .fetch_one(&pool)
    .await
    .expect("hourly settled output tokens should load");
    assert_eq!(hourly_settled_output_tokens, 30);

    let hourly_settled_cache_creation_tokens: i64 = query_scalar(
        "SELECT COALESCE(SUM(settled_cache_creation_tokens), 0)::BIGINT FROM public.stats_hourly",
    )
    .fetch_one(&pool)
    .await
    .expect("hourly settled cache creation tokens should load");
    assert_eq!(hourly_settled_cache_creation_tokens, 50);

    let hourly_settled_cache_read_tokens: i64 = query_scalar(
        "SELECT COALESCE(SUM(settled_cache_read_tokens), 0)::BIGINT FROM public.stats_hourly",
    )
    .fetch_one(&pool)
    .await
    .expect("hourly settled cache read tokens should load");
    assert_eq!(hourly_settled_cache_read_tokens, 20);

    let hourly_settled_first_finalized_at: Option<chrono::DateTime<chrono::Utc>> =
        query_scalar("SELECT MIN(settled_first_finalized_at) FROM public.stats_hourly")
            .fetch_one(&pool)
            .await
            .expect("hourly settled first finalized timestamp should load");
    assert_eq!(
        hourly_settled_first_finalized_at,
        Some(expected_finalized_at)
    );

    let hourly_settled_last_finalized_at: Option<chrono::DateTime<chrono::Utc>> =
        query_scalar("SELECT MAX(settled_last_finalized_at) FROM public.stats_hourly")
            .fetch_one(&pool)
            .await
            .expect("hourly settled last finalized timestamp should load");
    assert_eq!(
        hourly_settled_last_finalized_at,
        Some(expected_finalized_at)
    );

    let daily_model_provider_requests: i64 = query_scalar(
        "SELECT COALESCE(SUM(total_requests), 0)::BIGINT FROM public.stats_daily_model_provider",
    )
    .fetch_one(&pool)
    .await
    .expect("daily model-provider stats should load");
    assert_eq!(daily_model_provider_requests, 1);

    let user_daily_model_provider_requests: i64 = query_scalar(
            "SELECT COALESCE(SUM(total_requests), 0)::BIGINT FROM public.stats_user_daily_model_provider",
        )
        .fetch_one(&pool)
        .await
        .expect("user daily model-provider stats should load");
    assert_eq!(user_daily_model_provider_requests, 1);

    let canonical_rollup_totals: Vec<i64> = query_scalar(
        r#"
SELECT total_tokens FROM public.stats_daily_model_provider
UNION ALL
SELECT total_tokens FROM public.stats_user_daily_model
UNION ALL
SELECT total_tokens FROM public.stats_user_daily_provider
UNION ALL
SELECT total_tokens FROM public.stats_user_daily_api_format
UNION ALL
SELECT total_tokens FROM public.stats_user_daily_model_provider
ORDER BY total_tokens
"#,
    )
    .fetch_all(&pool)
    .await
    .expect("canonical persisted rollup totals should load");
    assert_eq!(canonical_rollup_totals, vec![150, 150, 150, 150, 150]);

    let user_daily_ephemeral_5m_tokens: i64 = query_scalar(
            "SELECT COALESCE(SUM(cache_creation_ephemeral_5m_tokens), 0)::BIGINT FROM public.stats_user_daily",
        )
        .fetch_one(&pool)
        .await
        .expect("user daily 5m cache tokens should load");
    assert_eq!(user_daily_ephemeral_5m_tokens, 40);

    let user_daily_ephemeral_1h_tokens: i64 = query_scalar(
            "SELECT COALESCE(SUM(cache_creation_ephemeral_1h_tokens), 0)::BIGINT FROM public.stats_user_daily",
        )
        .fetch_one(&pool)
        .await
        .expect("user daily 1h cache tokens should load");
    assert_eq!(user_daily_ephemeral_1h_tokens, 10);

    let user_daily_settled_total_cost: f64 = query_scalar(
            "SELECT COALESCE(SUM(settled_total_cost), 0)::DOUBLE PRECISION FROM public.stats_user_daily",
        )
        .fetch_one(&pool)
        .await
        .expect("user daily settled total cost should load");
    assert_eq!(user_daily_settled_total_cost, 1.25);

    let user_daily_settled_total_requests: i64 = query_scalar(
        "SELECT COALESCE(SUM(settled_total_requests), 0)::BIGINT FROM public.stats_user_daily",
    )
    .fetch_one(&pool)
    .await
    .expect("user daily settled total requests should load");
    assert_eq!(user_daily_settled_total_requests, 1);

    let user_daily_settled_input_tokens: i64 = query_scalar(
        "SELECT COALESCE(SUM(settled_input_tokens), 0)::BIGINT FROM public.stats_user_daily",
    )
    .fetch_one(&pool)
    .await
    .expect("user daily settled input tokens should load");
    assert_eq!(user_daily_settled_input_tokens, 120);

    let user_daily_settled_output_tokens: i64 = query_scalar(
        "SELECT COALESCE(SUM(settled_output_tokens), 0)::BIGINT FROM public.stats_user_daily",
    )
    .fetch_one(&pool)
    .await
    .expect("user daily settled output tokens should load");
    assert_eq!(user_daily_settled_output_tokens, 30);

    let user_daily_settled_cache_creation_tokens: i64 = query_scalar(
            "SELECT COALESCE(SUM(settled_cache_creation_tokens), 0)::BIGINT FROM public.stats_user_daily",
        )
        .fetch_one(&pool)
        .await
        .expect("user daily settled cache creation tokens should load");
    assert_eq!(user_daily_settled_cache_creation_tokens, 50);

    let user_daily_settled_cache_read_tokens: i64 = query_scalar(
        "SELECT COALESCE(SUM(settled_cache_read_tokens), 0)::BIGINT FROM public.stats_user_daily",
    )
    .fetch_one(&pool)
    .await
    .expect("user daily settled cache read tokens should load");
    assert_eq!(user_daily_settled_cache_read_tokens, 20);

    let user_daily_settled_first_finalized_at: Option<chrono::DateTime<chrono::Utc>> =
        query_scalar("SELECT MIN(settled_first_finalized_at) FROM public.stats_user_daily")
            .fetch_one(&pool)
            .await
            .expect("user daily settled first finalized timestamp should load");
    assert_eq!(
        user_daily_settled_first_finalized_at,
        Some(expected_finalized_at)
    );

    let user_daily_settled_last_finalized_at: Option<chrono::DateTime<chrono::Utc>> =
        query_scalar("SELECT MAX(settled_last_finalized_at) FROM public.stats_user_daily")
            .fetch_one(&pool)
            .await
            .expect("user daily settled last finalized timestamp should load");
    assert_eq!(
        user_daily_settled_last_finalized_at,
        Some(expected_finalized_at)
    );

    let hourly_user_settled_total_cost: f64 = query_scalar(
            "SELECT COALESCE(SUM(settled_total_cost), 0)::DOUBLE PRECISION FROM public.stats_hourly_user",
        )
        .fetch_one(&pool)
        .await
        .expect("hourly user settled total cost should load");
    assert_eq!(hourly_user_settled_total_cost, 1.25);

    let hourly_user_settled_total_requests: i64 = query_scalar(
        "SELECT COALESCE(SUM(settled_total_requests), 0)::BIGINT FROM public.stats_hourly_user",
    )
    .fetch_one(&pool)
    .await
    .expect("hourly user settled total requests should load");
    assert_eq!(hourly_user_settled_total_requests, 1);

    let hourly_user_settled_input_tokens: i64 = query_scalar(
        "SELECT COALESCE(SUM(settled_input_tokens), 0)::BIGINT FROM public.stats_hourly_user",
    )
    .fetch_one(&pool)
    .await
    .expect("hourly user settled input tokens should load");
    assert_eq!(hourly_user_settled_input_tokens, 120);

    let hourly_user_settled_output_tokens: i64 = query_scalar(
        "SELECT COALESCE(SUM(settled_output_tokens), 0)::BIGINT FROM public.stats_hourly_user",
    )
    .fetch_one(&pool)
    .await
    .expect("hourly user settled output tokens should load");
    assert_eq!(hourly_user_settled_output_tokens, 30);

    let hourly_user_settled_cache_creation_tokens: i64 = query_scalar(
            "SELECT COALESCE(SUM(settled_cache_creation_tokens), 0)::BIGINT FROM public.stats_hourly_user",
        )
        .fetch_one(&pool)
        .await
        .expect("hourly user settled cache creation tokens should load");
    assert_eq!(hourly_user_settled_cache_creation_tokens, 50);

    let hourly_user_settled_cache_read_tokens: i64 = query_scalar(
        "SELECT COALESCE(SUM(settled_cache_read_tokens), 0)::BIGINT FROM public.stats_hourly_user",
    )
    .fetch_one(&pool)
    .await
    .expect("hourly user settled cache read tokens should load");
    assert_eq!(hourly_user_settled_cache_read_tokens, 20);

    let hourly_user_settled_first_finalized_at: Option<chrono::DateTime<chrono::Utc>> =
        query_scalar("SELECT MIN(settled_first_finalized_at) FROM public.stats_hourly_user")
            .fetch_one(&pool)
            .await
            .expect("hourly user settled first finalized timestamp should load");
    assert_eq!(
        hourly_user_settled_first_finalized_at,
        Some(expected_finalized_at)
    );

    let hourly_user_settled_last_finalized_at: Option<chrono::DateTime<chrono::Utc>> =
        query_scalar("SELECT MAX(settled_last_finalized_at) FROM public.stats_hourly_user")
            .fetch_one(&pool)
            .await
            .expect("hourly user settled last finalized timestamp should load");
    assert_eq!(
        hourly_user_settled_last_finalized_at,
        Some(expected_finalized_at)
    );

    let daily_cost_savings_cache_read_tokens: i64 = query_scalar(
        "SELECT COALESCE(SUM(cache_read_tokens), 0)::BIGINT FROM public.stats_daily_cost_savings",
    )
    .fetch_one(&pool)
    .await
    .expect("daily cost-savings cache read tokens should load");
    assert_eq!(daily_cost_savings_cache_read_tokens, 20);

    let daily_cost_savings_estimated_full_cost: f64 = query_scalar(
            "SELECT COALESCE(SUM(estimated_full_cost), 0)::DOUBLE PRECISION FROM public.stats_daily_cost_savings",
        )
        .fetch_one(&pool)
        .await
        .expect("daily cost-savings estimated full cost should load");
    assert_eq!(daily_cost_savings_estimated_full_cost, 0.001);

    let daily_cost_savings_provider_cache_read_tokens: i64 = query_scalar(
            "SELECT COALESCE(SUM(cache_read_tokens), 0)::BIGINT FROM public.stats_daily_cost_savings_provider",
        )
        .fetch_one(&pool)
        .await
        .expect("daily provider cost-savings cache read tokens should load");
    assert_eq!(daily_cost_savings_provider_cache_read_tokens, 20);

    let daily_cost_savings_model_cache_read_tokens: i64 = query_scalar(
            "SELECT COALESCE(SUM(cache_read_tokens), 0)::BIGINT FROM public.stats_daily_cost_savings_model",
        )
        .fetch_one(&pool)
        .await
        .expect("daily model cost-savings cache read tokens should load");
    assert_eq!(daily_cost_savings_model_cache_read_tokens, 20);

    let daily_cost_savings_model_provider_cache_read_tokens: i64 = query_scalar(
            "SELECT COALESCE(SUM(cache_read_tokens), 0)::BIGINT FROM public.stats_daily_cost_savings_model_provider",
        )
        .fetch_one(&pool)
        .await
        .expect("daily model-provider cost-savings cache read tokens should load");
    assert_eq!(daily_cost_savings_model_provider_cache_read_tokens, 20);

    let user_daily_cost_savings_cache_read_tokens: i64 = query_scalar(
            "SELECT COALESCE(SUM(cache_read_tokens), 0)::BIGINT FROM public.stats_user_daily_cost_savings",
        )
        .fetch_one(&pool)
        .await
        .expect("user daily cost-savings cache read tokens should load");
    assert_eq!(user_daily_cost_savings_cache_read_tokens, 20);

    let user_daily_cost_savings_estimated_full_cost: f64 = query_scalar(
            "SELECT COALESCE(SUM(estimated_full_cost), 0)::DOUBLE PRECISION FROM public.stats_user_daily_cost_savings",
        )
        .fetch_one(&pool)
        .await
        .expect("user daily cost-savings estimated full cost should load");
    assert_eq!(user_daily_cost_savings_estimated_full_cost, 0.001);

    let user_daily_cost_savings_provider_cache_read_tokens: i64 = query_scalar(
            "SELECT COALESCE(SUM(cache_read_tokens), 0)::BIGINT FROM public.stats_user_daily_cost_savings_provider",
        )
        .fetch_one(&pool)
        .await
        .expect("user daily provider cost-savings cache read tokens should load");
    assert_eq!(user_daily_cost_savings_provider_cache_read_tokens, 20);

    let user_daily_cost_savings_model_cache_read_tokens: i64 = query_scalar(
            "SELECT COALESCE(SUM(cache_read_tokens), 0)::BIGINT FROM public.stats_user_daily_cost_savings_model",
        )
        .fetch_one(&pool)
        .await
        .expect("user daily model cost-savings cache read tokens should load");
    assert_eq!(user_daily_cost_savings_model_cache_read_tokens, 20);

    let user_daily_cost_savings_model_provider_cache_read_tokens: i64 = query_scalar(
            "SELECT COALESCE(SUM(cache_read_tokens), 0)::BIGINT FROM public.stats_user_daily_cost_savings_model_provider",
        )
        .fetch_one(&pool)
        .await
        .expect("user daily model-provider cost-savings cache read tokens should load");
    assert_eq!(user_daily_cost_savings_model_provider_cache_read_tokens, 20);

    let summary_requests: i64 =
        query_scalar("SELECT all_time_requests::BIGINT FROM public.stats_summary LIMIT 1")
            .fetch_one(&pool)
            .await
            .expect("summary stats should load");
    assert_eq!(summary_requests, 1);

    let active_days: i32 = query_scalar(
        "SELECT active_days FROM public.stats_user_summary WHERE user_id = 'user-backfill-1'",
    )
    .fetch_one(&pool)
    .await
    .expect("user summary should load");
    assert_eq!(active_days, 1);

    run_backfills(&pool)
        .await
        .expect("re-running backfills should no-op");

    let applied_count: i64 = query_scalar("SELECT COUNT(*)::BIGINT FROM public.schema_backfills")
        .fetch_one(&pool)
        .await
        .expect("backfill count should load");
    assert_eq!(applied_count, 11);
}

#[tokio::test]
async fn fresh_database_migrations_keep_historical_backfills_runnable() {
    let Some(server) = ManagedPostgresServer::try_start()
        .await
        .expect("postgres backfill test should start or skip")
    else {
        return;
    };

    let pool = PgPool::connect(server.database_url())
        .await
        .expect("pool should connect");
    prepare_database_for_startup(&pool)
        .await
        .expect("schema should prepare");
    run_migrations(&pool)
        .await
        .expect("schema migrations should apply");

    let retired_usage_column: bool = query_scalar(
        "SELECT EXISTS (
            SELECT 1
            FROM information_schema.columns
            WHERE table_schema = 'public'
              AND table_name = 'usage'
              AND column_name = 'input_tokens'
        )",
    )
    .fetch_one(&pool)
    .await
    .expect("usage column presence should load");
    assert!(!retired_usage_column);

    run_backfills(&pool)
        .await
        .expect("historical backfills must tolerate retired usage mirrors");

    let billing_view_exists: bool =
        query_scalar("SELECT to_regclass('public.usage_billing_facts') IS NOT NULL")
            .fetch_one(&pool)
            .await
            .expect("billing view presence should load");
    assert!(billing_view_exists);
}

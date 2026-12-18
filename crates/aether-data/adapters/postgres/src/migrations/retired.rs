//! Applied migration versions whose SQL files were deliberately removed.
//!
//! A tombstone is not "ignore every unknown version": only versions listed here
//! are accepted without an embedded file. Add a version only after its effect
//! is present in the baseline snapshot, otherwise a fresh database and an
//! upgraded database stop agreeing on the schema.
//!
//! Keep the list sorted and unique; the validation path binary-searches it.
//!
//! Retiring a migration also means the executable baseline must still produce
//! its effect for a database that never applied it: see
//! `adapters/postgres/migrations/20260403000000_baseline.sql` for the
//! consolidated DDL, and the note on each version below for migrations whose
//! effect is instead produced by a later migration that stays.
pub(super) const RETIRED_MIGRATION_VERSIONS: &[i64] = &[
    // Folded into the baseline: `provider_endpoints.health_score` was already
    // part of the shipped table definition.
    20260406000000,
    // Superseded: the body-state columns are created together with the table by
    // the remaining `20260413020000_squash_usage_schema_split.sql`.
    20260418000000,
    // Folded into the baseline: every column/table it introduced is part of the
    // baseline table definitions.
    20260505000000,
    // Folded into the baseline: the shipped `announcement_reads` foreign key is
    // already `ON DELETE CASCADE`.
    20260507000000,
    // Folded into the baseline: `management_tokens.permissions` ships as jsonb.
    20260507120000,
    // Retired with the tunnel proxy: every object it created (proxy node metric
    // tables, the `event_metadata` column) is dropped by the remaining
    // `20261019010000_remove_proxy_tunnel.sql`; the column is folded into the
    // baseline so that migration stays runnable on a pre-tunnel database.
    20260508000000,
    // Folded into the baseline: both token columns ship as jsonb with the same
    // `check_allowed_ips_not_empty` guard.
    20260510000000,
    // Covered by the baseline: both pool-sort indexes are declared by the
    // baseline index fragment, which runs before this version either way.
    20260511000000,
    // Covered by the baseline: the table and its four indexes are declared by
    // the baseline fragments.
    20260511130000,
    // Covered by the baseline: the default-pool sort index is declared by the
    // baseline index fragment.
    20260519130000,
    // Folded into the baseline: `api_keys.ip_rules` ships as jsonb.
    20260520000000,
    // Byte-identical repair duplicate of the remaining
    // `20260516000000_add_routing_profiles.sql`.
    20260528010000,
    // Folded into the baseline: `upstream_metadata` ships as jsonb.
    20260711000000,
    // Paired with `20261011000000`; the partial index never survives.
    20260715000000,
    // Paired with `20260918000100`; only `..._cover_v2` survives.
    20260715130000,
    // Superseded by the remaining view definitions: `20261119020000` drops and
    // recreates `usage_billing_facts` with the canonical settlement fields.
    20260716000000,
    // Folded into the baseline: `proxy_nodes.proxy_password` ships as `text`.
    20260827040000,
    // Drops an index whose only creator is retired above.
    20260918000100,
    // Superseded view definition: `20261007000000` replaces the same view and
    // `20261119020000` recreates it from scratch.
    20261004000000,
    // Reverted by the remaining
    // `20261103000000_restore_customer_billing_parallel_safe.sql`; the
    // `PARALLEL UNSAFE` marking is the function's default anyway.
    20261008000000,
    // Drops an index whose only creator is retired above.
    20261011000000,
    // Superseded view definition: `20261119020000` drops and recreates
    // `usage_billing_facts` immediately afterwards.
    20261118000000,
];

#[cfg(test)]
pub(super) fn list_is_sorted_and_unique(versions: &[i64]) -> bool {
    versions.windows(2).all(|pair| pair[0] < pair[1])
}

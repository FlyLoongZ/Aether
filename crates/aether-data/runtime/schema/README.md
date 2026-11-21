# Aether Schema Fragments

This directory holds the ordered SQL fragments used to assemble the Postgres
baseline migration and the empty-database bootstrap snapshot.

| Path | Role |
|---|---|
| `drivers/postgres/` | Source fragments for `adapters/postgres/migrations/20260403000000_baseline.sql`. |
| `bootstrap/postgres/` | Source fragments composed by `aether-data`'s `build.rs` into the embedded bootstrap snapshot. |

The executable baseline migration must stay byte-for-byte equal to the
composition of `drivers/postgres/baseline/manifest.txt`;
`src/lifecycle/migrate/tests.rs` enforces that equality. Incremental migrations
live directly under `adapters/postgres/migrations/` and are not composed here.

There is no logical-schema source tree or generated SQL directory. Edit driver
fragments and the executable baseline together, preserve manifest ordering, and
do not change checksums of migrations that have already been applied.

Retirement changes are the one exception. When a whole surface is removed, the
baseline fragments, the empty-database snapshot and the historical migrations
that reference the retired objects may be rewritten together in the same commit,
so a fresh bootstrap never creates objects that a later migration has to delete
again. Keep the statements on the older path idempotent (`DROP TABLE IF EXISTS`,
`DROP CONSTRAINT IF EXISTS`, guarded `DO $mig$` blocks) because databases that
still replay them must stay upgradeable. This only works while applied-migration
validation stays version-based; `validate_applied_migrations` deliberately
downgrades a checksum mismatch to a warning. Do not restore strict checksum
validation without providing an upgrade story for the rewritten versions.

### Retiring a whole migration file

A migration file may be deleted once its effect is produced without it. Its
version then goes into `RETIRED_MIGRATION_VERSIONS`
(`adapters/postgres/src/migrations/retired.rs`), which keeps startup from
treating the applied row as a missing file.

There are three ways an effect survives:

1. `006_retired_migration_effects.sql` folds it into the baseline. Use this for
   additive fixes (`ADD COLUMN IF NOT EXISTS`, index/table creation that the
   baseline fragments already declare) and for column type or nullability
   changes: the baseline runs before every other migration, so a database whose
   tables already exist still receives them even though
   `CREATE TABLE IF NOT EXISTS` skips its own definition for that table.
2. A later migration still in the tree performs the same statement (a
   byte-identical repair duplicate, or an index that the baseline index
   fragment already creates).
3. A later migration still in the tree cancels it: a create/drop index pair, or
   a view definition that a later migration replaces or recreates wholesale.

Never fold data rewrites (`UPDATE`/`DELETE`/`INSERT`) into the baseline; they
stay in their own versioned file, because replay order relative to the other
migrations is part of their meaning.

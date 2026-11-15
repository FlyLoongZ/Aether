-- Stage 1 of the usage revision-stamp migration: introduce a real
-- public.usage.updated_at (timestamptz, microsecond precision) alongside the
-- existing seconds-precision updated_at_unix_secs.
--
-- This migration only adds the column and backfills history. The write path
-- dual-writes both columns; no reader, Rust type, or data contract consumes
-- updated_at yet, so the change is invisible to the running release.
--
-- Hot table: bound how long the upgrade may queue for a lock, and give the
-- one-time backfill room beyond the runner's default statement timeout. The
-- backfill is idempotent (WHERE updated_at IS NULL), so a re-run after an
-- aborted attempt only fills the rows that are still missing.
SET LOCAL lock_timeout = '5s';
SET LOCAL statement_timeout = '10min';

-- Nullable and without DEFAULT on purpose. A DEFAULT now() is volatile, so it
-- rewrites the whole table on add; a constant default would still need a second
-- migration to drop it after the backfill. A correlated backfill assigns every
-- existing row explicitly, and the writers supply the value from here on.
ALTER TABLE public.usage
    ADD COLUMN IF NOT EXISTS updated_at timestamp with time zone;

-- updated_at carries exactly the meaning of updated_at_unix_secs: a monotonic
-- revision stamp that advances on every lifecycle transition and never precedes
-- created_at, but at microsecond precision. The fallback chain below mirrors the
-- current read path verbatim:
--   COALESCE(NULLIF(usage.updated_at_unix_secs, 0),
--            EPOCH(usage_settlement_snapshots.finalized_at),
--            EPOCH(usage.created_at))
-- so switching the readers over to updated_at later is a pure refactor.
-- The settlement lookup probes usage_settlement_snapshots_pkey (request_id), so
-- it costs one index lookup per usage row; the equivalent LEFT JOIN LATERAL
-- parses to the same plan, while a plain "UPDATE ... FROM
-- public.usage_settlement_snapshots" has to scan/hash the entire settlement
-- table even though it only needs the rows this update touches.
-- `updated_at_unix_secs` is read through `to_jsonb(u)` rather than as a column,
-- because a database bootstrapped from the current baseline never had that column
-- (its retirement rewrote the baseline) while an upgraded database still has it at
-- this point in the chain. A JSONB lookup resolves at run time, so the same
-- statement parses on both, yields NULL where the column is absent, and still
-- preserves the real revision on databases that do have it.
UPDATE public.usage AS u
   SET updated_at = COALESCE(
         CASE
           WHEN COALESCE((to_jsonb(u) ->> 'updated_at_unix_secs')::bigint, 0) > 0
             THEN to_timestamp((to_jsonb(u) ->> 'updated_at_unix_secs')::double precision)
         END,
         (SELECT settlement.finalized_at
            FROM public.usage_settlement_snapshots AS settlement
           WHERE settlement.request_id = u.request_id),
         u.created_at)
 WHERE u.updated_at IS NULL;

-- Deliberately NOT dropping anything in this deploy. updated_at_unix_secs stays
-- because the single-record and audit read queries still select it (with the
-- settlement finalized_at fallback above), the first-byte write path still
-- guards it against created_at, and the running release has not been switched
-- over yet. public.usage.finalized_at stays because it is only a deprecated
-- compatibility mirror that leaves together with updated_at_unix_secs. Dropping
-- either column here would break the release that is already running against
-- this database, so the retirement happens in a later stage once every reader
-- and writer uses updated_at and the same-second finalized_at tiebreaker is no
-- longer needed.

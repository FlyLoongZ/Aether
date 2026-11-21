-- PostgreSQL 17 relaxed the parallel-mode subtransaction restriction
-- ("Allow internal subtransactions in parallel mode", 2024-03-28); PG18's
-- parallel-safety rules exempt subtransactions used for error recovery. The
-- PG15/16 workaround that marked this function PARALLEL UNSAFE was retired, so
-- this statement only restates the PARALLEL SAFE marking `20261007000000` gave
-- the function when it was created.
ALTER FUNCTION public.usage_customer_billable_amount(jsonb, numeric, numeric) PARALLEL SAFE;

-- `pool_member_scores` 的 8 个时间列从裸 `bigint` 改成 `timestamptz`。
--
-- 这批列是此前按列名扫描时漏掉的：它们叫 `last_ranked_at` / `updated_at` 这种
-- **没有单位后缀**的普通名字，类型却是 `bigint`，所以既没被按名字扫描的审计发现，
-- 也没被 `sql_epoch_projections_do_not_alias_seconds_as_unix_ms` 棘轮发现
-- （那个守卫扫的是 `AS *_unix_ms` 这类别名，不是列类型）。
--
-- 单位判定：写入侧一直是 `i64_opt_from_u64(stored.last_ranked_at, ..)` 直传，
-- 而 `stale_before_unix_secs`（窗口边界，整秒）直接和 `last_probe_attempt_at`
-- 比较，所以列里存的是**整秒**。`to_timestamp` 因此是精确逆变换。
--
-- 这里用 `ALTER COLUMN ... TYPE ... USING` 而不是「加列 → 转换 → 删列 → 重建索引」：
-- 本表是「每个池成员一行」的量级（不是 `usage` 那种请求流水表），
-- 直接改类型的全表重写代价可以接受，而且 **Postgres 会自动重建依赖它的索引**，
-- 不需要手工 DROP/重建成 `pool_member_scores_probe_idx`、
-- `pool_member_scores_updated_at_idx`、`pool_member_scores_scheduler_account_rank_idx`。
--
-- 两个必须守住的点：
--
-- 1. **不要套 `GREATEST(col, 0)`。** PostgreSQL 的 `GREATEST` 会**忽略 NULL**：
--    `GREATEST(NULL, 0)` 返回 `0` 而不是 NULL。套上去会把「从未排名」
--    （`last_ranked_at IS NULL`）变成 1970-01-01 这个看起来完全合法的时刻。
--    `to_timestamp` 本身是 strict 函数，NULL 进 NULL 出，所以可空列直接转。
-- 2. **不要钳位负值。** 应用写入侧是 `u64`，负 epoch 不可能由正常路径产生；
--    旧读取代码（`u64_from_i64`）遇到负值是**整体报错**，不是钳到 1970。
--    所以这里反过来：先检查，有负值就让迁移**失败**，而不是把脏数据悄悄
--    改写成 1970 —— 那会产出一个看起来合法、实际错误的时刻。

SET LOCAL lock_timeout = '5s';
SET LOCAL statement_timeout = '10min';

DO $mig$
BEGIN
    IF NOT EXISTS (
        SELECT 1
        FROM information_schema.columns
        WHERE table_schema = 'public'
          AND table_name = 'pool_member_scores'
          AND column_name = 'last_ranked_at'
          AND data_type = 'bigint'
    ) THEN
        RETURN;
    END IF;

    IF EXISTS (
        SELECT 1
        FROM public.pool_member_scores
        WHERE last_ranked_at < 0
           OR last_scheduled_at < 0
           OR last_success_at < 0
           OR last_failure_at < 0
           OR last_probe_attempt_at < 0
           OR last_probe_success_at < 0
           OR last_probe_failure_at < 0
           OR updated_at < 0
    ) THEN
        RAISE EXCEPTION
            'pool_member_scores holds negative epoch seconds; refusing to guess their meaning. '
            'Fix the rows by hand (they cannot come from the application, which writes u64) '
            'and re-run this migration.';
    END IF;

    ALTER TABLE public.pool_member_scores
        ALTER COLUMN last_ranked_at TYPE timestamp with time zone USING to_timestamp(last_ranked_at),
        ALTER COLUMN last_scheduled_at TYPE timestamp with time zone USING to_timestamp(last_scheduled_at),
        ALTER COLUMN last_success_at TYPE timestamp with time zone USING to_timestamp(last_success_at),
        ALTER COLUMN last_failure_at TYPE timestamp with time zone USING to_timestamp(last_failure_at),
        ALTER COLUMN last_probe_attempt_at TYPE timestamp with time zone USING to_timestamp(last_probe_attempt_at),
        ALTER COLUMN last_probe_success_at TYPE timestamp with time zone USING to_timestamp(last_probe_success_at),
        ALTER COLUMN last_probe_failure_at TYPE timestamp with time zone USING to_timestamp(last_probe_failure_at),
        ALTER COLUMN updated_at TYPE timestamp with time zone USING to_timestamp(updated_at);
END
$mig$;

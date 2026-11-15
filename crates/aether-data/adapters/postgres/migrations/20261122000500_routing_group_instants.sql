-- `routing_groups` / `routing_group_bindings` / `routing_group_versions` 的 6 个
-- 时间列从裸 `bigint` 改成 `timestamptz`。
--
-- 与 `pool_member_scores` 同一类问题：列名是 `created_at` / `updated_at`，
-- **没有单位后缀**，类型却是 `bigint`。单位是**整秒** ——
-- 写入侧就是 `updated_at = EXTRACT(EPOCH FROM NOW())::bigint`（见
-- `adapters/postgres/src/provider_catalog.rs` 的 routing group 分支），
-- `EXTRACT(EPOCH FROM ..)` 返回秒。
--
-- `published_at` 故意不在这条里转：它随后被
-- `20261122000600_drop_routing_group_published_at.sql` 直接退役，先
-- `ALTER COLUMN … TYPE timestamptz` 再 `DROP COLUMN` 只是给一张表加一次
-- `ACCESS EXCLUSIVE` 全表重写。留作 `bigint` 不影响任何读取者——读它的
-- 代码在同一个批次里一起删。
--
-- 负 epoch 不钳位：旧读取路径遇到负值是报错，不是钳到 1970。应用写入侧是
-- `EXTRACT(EPOCH FROM NOW())`，不可能为负；真出现就让迁移失败，别静默改写。
--
-- 三张表都没有索引引用这些时间列（`routing_groups` 的索引都在 `enabled` /
-- `sort_order` / `is_system_default` 上），所以直接改类型不牵动索引。

SET LOCAL lock_timeout = '5s';
SET LOCAL statement_timeout = '10min';

DO $mig$
BEGIN
    -- 三张表同一批引入，用 `routing_groups.created_at` 作为「这批还没转」的哨兵。
    IF NOT EXISTS (
        SELECT 1
        FROM information_schema.columns
        WHERE table_schema = 'public'
          AND table_name = 'routing_groups'
          AND column_name = 'created_at'
          AND data_type = 'bigint'
    ) THEN
        RETURN;
    END IF;

    IF EXISTS (SELECT 1 FROM public.routing_groups
               WHERE created_at < 0 OR updated_at < 0)
       OR EXISTS (SELECT 1 FROM public.routing_group_bindings
                  WHERE created_at < 0 OR updated_at < 0)
       OR EXISTS (SELECT 1 FROM public.routing_group_versions WHERE created_at < 0)
    THEN
        RAISE EXCEPTION
            'routing group tables hold negative epoch seconds; refusing to guess their meaning. '
            'Fix the rows by hand and re-run this migration.';
    END IF;

    ALTER TABLE public.routing_groups
        ALTER COLUMN created_at TYPE timestamp with time zone USING to_timestamp(created_at),
        ALTER COLUMN updated_at TYPE timestamp with time zone USING to_timestamp(updated_at);

    ALTER TABLE public.routing_group_bindings
        ALTER COLUMN created_at TYPE timestamp with time zone USING to_timestamp(created_at),
        ALTER COLUMN updated_at TYPE timestamp with time zone USING to_timestamp(updated_at);

    ALTER TABLE public.routing_group_versions
        ALTER COLUMN created_at TYPE timestamp with time zone USING to_timestamp(created_at);
END
$mig$;

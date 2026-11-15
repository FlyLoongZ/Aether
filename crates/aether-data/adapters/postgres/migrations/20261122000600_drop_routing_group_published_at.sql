-- 退役 `routing_groups.published_at`。
--
-- 为什么删：它是**只写不读、且与另一张表完全重复**的字段。
--
-- * 唯一写入点是 `/api/admin/routing/groups/{id}/publish`，那里用的是同一个 `now`
--   同时写 `routing_groups.published_at` 和 `routing_group_versions.created_at`；
-- * 没有任何地方读它做判断，前端也没有任何组件展示它；
-- * 因此「这组什么时候发布的」＝「版本号最大的那行 `created_at`」，两处存的是同一个值。
--
-- 两份拷贝的代价已经出现过一次：类型化的时候必须保证 `updated_at` /
-- `published_at` / 版本行 `created_at` 三者取同一个 `now`，否则会差几微秒。
-- 删掉之后这个约束自动消失。
--
-- 同时删掉 PATCH 入参里的 `published_at`：它从来没有任何调用方发送过
-- （发布是 `/publish` 这个动作，不该是「顺手 patch 一个时间戳」）。
--
-- 不带 `CASCADE`：若还有视图或约束依赖它，应当报错而不是连带删掉。
-- 守卫用 `information_schema`，新库直接 `RETURN`（baseline / 空库快照 /
-- 历史迁移都已不再创建该列）。

SET LOCAL lock_timeout = '5s';
SET LOCAL statement_timeout = '10min';

DO $mig$
BEGIN
    IF NOT EXISTS (
        SELECT 1
        FROM information_schema.columns
        WHERE table_schema = 'public'
          AND table_name = 'routing_groups'
          AND column_name = 'published_at'
    ) THEN
        RETURN;
    END IF;

    ALTER TABLE public.routing_groups DROP COLUMN published_at;
END
$mig$;

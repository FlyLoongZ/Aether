# ai_execute / control 测试迁移方案（C38）

## 现状

| 目录 | 行数 | 文件数 | `crate::` 引用 |
|---|---:|---:|---:|
| `apps/aether-gateway/src/tests/ai_execute/` | 29,287 | 40 | 597 |
| `apps/aether-gateway/src/tests/control/` | 66,547 | 54 | 1,227 |

两组测试都直接持有 `AppState`、router 与 handler 内部类型，绝大多数断言贴执行路径，不是纯逻辑测试。

## 阻塞点

1. `build_state_with_execution_runtime_override`、`start_server`、`sample_files_*` 等 harness 仍是 app 私有；跨 crate 复用需要先把 `AppState` 的 `#[cfg(test)]` 面（35 项）扩到 `testkit` feature，而 `state/testing.rs` 又依赖 `crate::tests`/`crate::provider_oauth`，必须一起搬出测试树。
2. 大量测试依赖 `execution_runtime_sync_override` 返回假 `ExecutionResult`；该 seam 与 `remote_compat` 绑定。删除 remote 路径需要先把这些用例改成注入假 provider/transport。
3. `control` 测试直接断言 admin handler 的 JSON 结构与内部状态，迁出后仍需保留 app 级 router 才能覆盖鉴权/路由，不属于“纯逻辑进 crate”。

## 分阶段方案

1. **harness 公开**：新增 `aether-gateway-testkit`（或扩展现有 `testkit` 的 `gateway` feature），提供 `build_test_state`、`start_test_server`、`large_stack_test`、`seeded_*`，不暴露 handler 内部类型。
2. **纯逻辑下沉**：先把 ai_execute 中只做 canonical/format 断言的用例移到 `aether-ai-formats` 的测试；把 control 中只做 payload 校验的用例移到对应 domain crate。
3. **HTTP 级迁移**：剩余用例按域移到 `crates/aether-testing/integration/tests/{ai_execute,control}/`，用 testkit 的公共 harness 启动 router；每迁一个域用 `nextest list` 对比用例数。
4. **seam 收口**：迁移完成后删除 `execution_runtime_sync_override` 与 `remote_compat`，再落 C04/C05。

## 不在本方案内

- 不把 `AppState` 字段或 handler 内部类型改成 `pub`。
- 不为迁移复制 app 私有 fixture；fixture 统一进 testkit。

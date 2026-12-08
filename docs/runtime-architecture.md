# Runtime 架构与演进

> 更新日期：2026-12-02
> 相关文档：[Coding Agent 架构设计](./agent-architecture.md)、[LLM 层实现状态](./llm-implementation-status.md)

## 1. 当前状态

`core` 已重命名为 `runtime`，并按职责拆分：

```text
src/runtime/
  dispatcher.rs     # Dispatcher、Shared、路由 worker、任务登记
  publisher.rs      # EventPublisher、PendingGuard
  subscriber.rs     # Subscriber、forwarder、消费循环
  stats.rs          # Metrics、DispatchStats
  task_group.rs     # TaskGroup、任务取消、join 与 panic 汇总
  dead_letter.rs    # DeadLetter、DeadLetterQueue
```

依赖边界：

- `runtime` 只依赖 `messaging`，不读取全局配置；
- 不认识 domain、service、nodes；
- 配置由 `bootstrap` 注入，发布端口由 `messaging::Publisher` 定义。

但 `runtime` 的本质仍然是**带任务管理、死信和统计的 Pub/Sub 总线**，不是完整的运行时内核。

本轮已落地生命周期基础：

- `runtime/task_group.rs` 提供 `TaskGroup::spawn`、`cancel`、`join`、
  `cancel_and_join`，并收集任务 panic；
- `Dispatcher` 的 worker、subscriber 和 forwarder 都登记到 `TaskGroup`；
- `AgentMailbox` 的每个 `state_id` 消费任务也登记到可注入的 `TaskGroup`；
- `App` 是生命周期 owner，负责装配、驱动 Producer、flush 和统一关闭；
- `Dispatcher::run` / `RunReport` 已移出 runtime，改由 `app::App::run` 驱动输入。

已知遗留：

- `shutdown` 目前基于 abort，没有优雅 drain；需要保证退出前已经 flush；
- 每个事件的 `consume` 仍通过临时 `tokio::spawn` 隔离 panic，这个短任务不在
  TaskGroup 中，取消时可能短暂继续运行；
- 运行时顺序、幂等、事务保证仍取决于后续持久化与 outbox。

### 应用组件拆分

`nodes` 已按语义拆分：

```text
application/
  agent_actor.rs          # 有状态 Agent Actor / 状态机
  handlers/
    llm_request.rs        # 无状态 LLM 请求处理器
    tool_call.rs          # 无状态工具调用处理器（真实执行后续下沉到 ToolService）

adapters/
  input/stdin.rs          # 输入适配器
  output/print.rs         # 终端输出适配器

app.rs                    # App 生命周期、Producer 驱动与任务关闭
```

处理器只依赖 `messaging::Publisher` 端口，不再依赖 `runtime::EventPublisher` 具体类型。

## 2. 长期定义

> `runtime` 是 theta 的本地运行时内核：在不理解具体业务事件的前提下，为有地址的执行单元提供邮箱、调度、背压、取消、监督和观测能力。

这是长期方向，不代表当前就要实现完整的 Actor runtime。当前阶段仍保留“类型分发 + 按 state_id 串行写入”的两级模型。

## 3. 本轮已完成与下一步

### 已完成：最小 TaskGroup / 生命周期

已提供：

- 统一 `spawn`、`join`、`cancel`、`cancel_and_join`；
- 收集任务 panic、取消数量和任务名称；
- `Dispatcher` 与 `AgentMailbox` 可共享同一个 `TaskGroup`。

原因：原先所有任务都是 detach 的，测试和退出没有确定的 join 语义；这是
低风险、与持久化无关的运行时基础能力。

### 已完成：App / Runtime 生命周期

`app::App` 提供：

```text
App::start()   # 读取配置并启动
App::new(llm)  # 注入 LLM 服务，便于测试
App::run(producer)
App::shutdown()
```

`App::run` 负责拉取 Producer、发布事件、flush，并返回本次运行的增量统计；
`Dispatcher::run` / `RunReport` 已从 runtime 删除。Producer 失败时会先 flush
已入队事件再返回错误。

后续可以做：

- 让 App/Runtime 独立于输入源存活，支持 HTTP、审批、多 Producer；
- 用更优雅的 shutdown 信号替代纯 abort，保证在途事件有界等待。

### 已完成：effect 失败事件

已补：

- `LLMFailed`
- per-call 工具错误结果（`ToolCallResponse` 中的 `ToolResultStatus::Error`）
- `ToolCallFailed`（保留为执行器级失败通道）

并把 DLQ 限定为消息无法投递、消费者 panic、路由/downcast 失败。业务 effect
失败会作为结果回到原 Agent：

- LLM 失败：`AgentActor` 接收并记录日志，不自动重试、不修改上下文；
- 工具失败：`ToolCallHandler` 为每个调用生成独立结果（成功或 Error），
  `AgentActor` 记录后继续下一轮 LLM 请求，保证工具调用与结果仍然配对；
- `PrintOutput` 消费失败事件并输出到 stderr。

### P1：保持现有路由和 Mailbox

暂时保留：

- `Dispatcher` 按 `TypeId` 分发；
- `AgentMailbox` 按 `state_id` 串行化状态写入。

原因：

- 当前只有一个 Agent 实例，没有“按实例寻址”的真实接收方；
- 两级路由是合法设计，不是缺陷；
- 直接引入 AddressedRouter / ReplyRoute 会把项目推向 Actor runtime 重写。

### 测试补充

已补：

- TaskGroup 的 join、panic 收集和取消测试；
- App 的 Producer 驱动、错误传播和 shutdown 测试；
- LLM/tool 失败事件回传 Agent 的测试；
- 保持现有的路由、顺序、背压、mailbox 测试。

## 4. 暂缓的内容

| 能力 | 暂缓原因 | 触发条件 |
|---|---|---|
| AddressedRouter / 实例寻址 | 当前只有一个 Agent 实例，没有第二个地址接收方 | 多 Agent 或 HTTP 多会话共享总线 |
| ReplyRoute / effect 定向返回 | 可以用失败事件 + correlation 先解决 | 需要跨实例请求/响应或远程 effect |
| ObservationStream | 当前只有 `PrintOutput` 一个观察者 | UI 流式输出、日志量或指标压力出现 |
| 完整 Supervisor / 重启策略 | 当前没有长驻 Actor 和重启语义 | 出现长期运行任务、失败恢复需求 |
| 内存层 exactly-once / 事务 | 内存队列无法提供持久化和原子性 | SQLite/outbox/事件日志落地 |

## 5. 事件系统保证矩阵

| 能力 | 当前保证 | 缺口 |
|---|---|---|
| 背压 | 主队列有界，订阅者通道有界 | 中间投递队列无界，慢订阅者内存仍可能无限增长 |
| 顺序 | 单个订阅者内部 FIFO | 不保证跨订阅者、跨事件类型、跨 Producer、跨 run 的全局顺序；`sequence` 字段未由运行时分配或校验 |
| 幂等 | `ProcessedMessages` 端口 + `IdempotentConsumer`（内存测试替身） | 状态消费者仍需把去重标记写入 UoW；持久化去重表待落库 |
| 事务 | `Outbox` 端口与“先发布、后标记”的 `OutboxWorker` 已存在（未接入 App/mailbox） | 状态提交与 effect 发布仍不是原子的；没有 UnitOfWork；publish 失败时状态已写入但 effect 丢失 |

严格说，当前只能依赖“单个订阅者内部有序”；从系统整体看，顺序性、幂等性、事务性都不可依赖。

## 6. 为什么复杂需求需要三者

以下需求会同时要求顺序、幂等和事务：

- **Checkpoint / 恢复**：需要确定的事件顺序、可重放的事件日志、幂等恢复；
- **审批后继续执行**：需要 pending 状态持久化、恢复时不重复执行 effect；
- **多 Agent 协作**：需要实例寻址、消息顺序、重复消息去重；
- **外部工具有副作用**：需要幂等键、outbox、结果关联和失败补偿。

这些能力无法只在内存 Dispatcher 里实现，通常需要：

```text
持久化事件日志 / outbox
  + 消费者去重表（event_id / idempotency key）
  + 状态版本或乐观锁
  + 明确的 effect 结果事件
  + TaskGroup / Supervisor
```

因此当前顺序应该是：

1. ~~先补运行时生命周期和失败语义~~（已完成）；
2. 先完成 SQLite 之前的语义与接线（见 §8）；
3. 再做持久化与 outbox；
4. 最后在持久化基础上实现顺序、幂等和事务保证。

[D13](./open-decisions.md) 已落地：`domain::conversation` 是持久化事实来源，genai client 与 `ChatModel` 实现只存在于 `infrastructure/genai_adapter`，wire 类型转换只存在于 `infrastructure/genai_mapping`。

## 7. 当前结论

- `runtime` 保持“投递层”定位，不急着变成完整 Actor runtime。
- TaskGroup、App 生命周期、effect 失败事件已落地。
- 保留 `TypeId + AgentMailbox` 的两级路由。
- 下一步不是直接写 SQLite，而是先完成 §8 的事务边界、事件事实、outbox 接线和幂等接线；
  SQLite 只替换这些端口的实现，不应引入新语义。

## 8. SQLite 之前的剩余工作（2026-12-08）

当前完成度：事件契约已经具备基础（`SubscriberId`、稳定事件名、`EventRecord`/`EventRegistry`、`ProcessedMessages`、`Outbox`、`EventStore`），但全部是内存测试替身；`AgentMailbox` 仍是“仓储更新后直接 publish”。在 SQLite 之前必须先固化语义，SQLite 只替换实现。

### 8.1 能力矩阵

| 能力 | 当前状态 | SQLite 前必须补 |
|---|---|---|
| 顺序 | 单订阅者 FIFO；`sequence` 字段已有但无分配器 | UoW 提交时统一分配 `(state_id, sequence)`；事件日志按序读取 |
| 幂等 | `ProcessedMessages` 端口与 `IdempotentConsumer` 已存在 | 状态消费者把 processed mark 放进 UoW；否则重复投递仍会重复改状态 |
| 事务 | mailbox 仍 `repo.update` 后直接 `publisher.publish` | `UnitOfWork` 契约 + mailbox 迁移：状态 CAS + agent_events + outbox + processed 同事务 |
| at-least-once / 恢复 | 内存队列；outbox 只有 `run_once` | 常驻 outbox 循环、重试/退避、App 装配、关闭时 drain；发布后崩溃的重复路径测试 |
| 背压 | 主队列有界；forwarder 是无界队列 | 有界投递策略或明确溢出策略，避免慢订阅者无限占内存 |
| 生命周期 | shutdown 基于 abort；consume 的临时 spawn 不在 TaskGroup | 优雅 drain、消费任务纳管；事务提交期间不能被 abort |
| 死信/重放 | 有界死信，无重放流程 | 重放也经过 `ProcessedMessages`，不能绕过幂等 |
| effect 幂等 | 只有通用消费去重 | 状态消费者原子 mark；工具 `(state_id, call_id)`、LLM pending/correlation 后续补 |
| 观测 | published/delivered/dead_lettered/pending | 可选：去重跳过数、outbox backlog、重试次数、replay lag |

### 8.2 必须先完成的语义与接线

1. **确定 event log 语义（最关键）**
   - 当前 `AgentActor` 只追加消息、发布 effect，没有产生 `UserMessageAccepted`、`LlmCompletionRecorded` 这类 domain event；
   - 没有 domain event，`agent_events` 没有可回放的事实；
   - 必须二选一：A. 定义并让 Actor 产生 domain events；B. 明确第一版只做状态快照 + outbox，事件日志/回放延后并同步文档。

2. **UnitOfWork 契约与 mailbox 迁移**
   - 建议提交结构包含：`state_id`、`expected_version`、`new_state_json`、`new_last_sequence`、`domain_events`、`outbox_events`、`processed`；
   - UoW 内部完成状态 CAS、事件追加、outbox 写入和 processed mark；
   - `sequence` 在 commit 时分配，domain events 与 outbox 共用同一 per-state 空间；
   - mailbox 不再直接 publish，只提交 UoW；
   - `AgentActor` 把 `event_id`/`SubscriberId` 传给 mailbox，供原子去重。

3. **AgentState 增加持久化字段**
   - 当前只有 `state_id/revision/context`，缺少 `last_sequence`；
   - 需要明确 `state_json` 的形状；`PersistedConversation` 只包含消息，不够；
   - 否则 UoW 无法恢复 sequence、CAS 后的状态和事件日志水位。

4. **Outbox 常驻循环与 App 装配**
   - `run_once` 不够，需要后台循环、批量大小、间隔/退避和取消；
   - 解码失败的 poison event 需要隔离/死信策略；
   - App 启停顺序：停止生产 -> drain dispatcher -> 完成当前 outbox 批次 -> 关闭；
   - Outbox/Processed/EventStore 在 bootstrap 中构造并注入。

5. **状态消费者原子幂等**
   - `AgentMailbox::execute` 需要接收订阅者 ID 和 `event_id`；
   - processed mark 与状态 CAS、事件、outbox 同事务；
   - 普通消费者继续使用 `IdempotentConsumer`，但文档必须明确其非事务语义。

6. **Runtime 生命周期与背压**
   - 优雅 shutdown/drain，避免中途 abort 事务；
   - consume 的 spawn 纳入 TaskGroup；
   - forwarder 无界队列改为有界或明确丢弃/阻塞策略；
   - 死信重放路径接入幂等。

7. **保留策略接口**
   - `processed_messages` 保留期必须覆盖所有可能重放来源；
   - 提供“最大重放窗口”或“保留 horizon”的显式接口，而不是固定 TTL；
   - 清理条件：outbox、死信、事件日志、手工回放、备份/审计入口都已裁剪。

### 8.3 SQLite 阶段才做的事

- 决定 D2：sqlx 0.9 + SQLite 还是 rusqlite（仍未决）；
- schema/migrations：`agent_states`、`agent_events`、`event_outbox`、`processed_messages`；
- CAS、`BEGIN IMMEDIATE`、busy 重试、WAL；
- 真实事务测试：CAS 冲突、publish 失败、publish 后崩溃、重复投递；
- processed 保留策略实现（按最大可能重放窗口清理，不是 TTL）；
- checkpoint / workspace 快照（D3 仍待定）。

### 8.4 建议顺序

1. 决定 event log 语义（domain events 或 snapshot-only）和 D2；
2. 定义 UoW + `AgentState.last_sequence` + `state_json`；
3. mailbox 改为 UoW；状态消费者原子 processed mark；
4. outbox 常驻 worker + App 装配 + crash-window 测试；
5. 优雅关闭、背压、死信重放；
6. SQLite 实现并替换内存替身。

### 8.5 待决问题

- event log 第一版是否必须有 domain events，还是接受 snapshot-only；
- D2 持久化选型；
- `state_json` 是完整 `AgentState` 序列化，还是 `PersistedConversation + metadata`；
- outbox poison event 是进入死信、隔离表，还是阻塞队列等待人工处理；
- processed 保留 horizon 的权威来源（事件日志、outbox、死信、备份策略）；
- shutdown 与 UoW 提交的交互：当前批次完成后退出，还是允许中止并回滚。

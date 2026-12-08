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
| 事务 | 无 | 状态提交与 effect 发布不是原子的；publish 失败时状态已写入但 effect 丢失；没有 outbox |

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
2. 再做持久化与 outbox；
3. 最后在持久化基础上实现顺序、幂等和事务保证。

[D13](./open-decisions.md) 已落地：`domain::conversation` 是持久化事实来源，genai client 与 `ChatModel` 实现只存在于 `infrastructure/genai_adapter`，wire 类型转换只存在于 `infrastructure/genai_mapping`。

## 7. 当前结论

- `runtime` 保持“投递层”定位，不急着变成完整 Actor runtime。
- TaskGroup、App 生命周期、effect 失败事件已落地。
- 保留 `TypeId + AgentMailbox` 的两级路由。
- 下一步是持久化与 outbox；顺序性、幂等性、事务性作为持久化阶段的目标，
  不在当前内存层假装实现。

# Runtime 架构与演进

> 更新日期：2026-12-01
> 相关文档：[Coding Agent 架构设计](./agent-architecture.md)、[LLM 层实现状态](./llm-implementation-status.md)

## 1. 当前状态

`core` 已重命名为 `runtime`，并按职责拆分：

```text
src/runtime/
  dispatcher.rs     # Dispatcher、Shared、路由 worker、run 驱动
  publisher.rs      # EventPublisher、PendingGuard
  subscriber.rs     # Subscriber、forwarder、消费循环
  stats.rs          # Metrics、DispatchStats、RunReport
  dead_letter.rs    # DeadLetter、DeadLetterQueue
```

依赖边界：

- `runtime` 只依赖 `messaging`，不读取全局配置；
- 不认识 domain、service、nodes；
- 配置由 `bootstrap` 注入，发布端口由 `messaging::Publisher` 定义。

但 `runtime` 的本质仍然是**带任务管理、死信和统计的 Pub/Sub 总线**，不是完整的运行时内核。

当前任务创建仍然分散且 detach：

- `Dispatcher::with_capacity` 启动 worker；
- `Dispatcher::subscribe` 启动 subscriber 和 forwarder；
- `AgentMailbox::sender` 为每个 `state_id` 启动消费任务；
- 没有统一 TaskGroup、shutdown、join、panic 汇总。

已知遗留：

- `AgentMailbox::new` 仍读取全局 `config()` 的 mailbox 容量；
- ~~`nodes` 仍依赖 `runtime::EventPublisher` 具体类型~~：已拆分为 `application/handlers`，处理器改为依赖 `messaging::Publisher`；
- `Dispatcher::run` / `RunReport` 仍在 runtime，计划随 App 生命周期一起上移。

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
```

处理器只依赖 `messaging::Publisher` 端口，不再依赖 `runtime::EventPublisher` 具体类型。

## 2. 长期定义

> `runtime` 是 theta 的本地运行时内核：在不理解具体业务事件的前提下，为有地址的执行单元提供邮箱、调度、背压、取消、监督和观测能力。

这是长期方向，不代表当前就要实现完整的 Actor runtime。当前阶段仍保留“类型分发 + 按 state_id 串行写入”的两级模型。

## 3. 当前适合做的内容

### P0：最小 TaskGroup / 生命周期

先提供：

- 统一 `spawn`、`join`、`cancel`；
- 收集 panic；
- `Runtime::shutdown()` 或 `TaskGroup::close()`。

原因：

- 现在所有任务都是 detach 的，测试和退出没有确定的 join 语义；
- 这是低风险、与持久化无关的运行时基础能力；
- 不需要引入完整 Supervisor，也不需要实例寻址。

### P0：App / Runtime 生命周期

在 `bootstrap` 或新的 `App` 中提供：

```text
App::start()
App::shutdown()
App::wait()
```

把 `Dispatcher::run(producer)` 移出 `runtime`，由 CLI / App 驱动输入。

原因：

- Producer 是入站适配器，不应该定义 Runtime 生命周期；
- 当前 `run` 在 Producer 返回 `None` 时结束，隐含“输入结束 = Runtime 结束”；
- 未来 HTTP、审批、多 Producer 都需要 Runtime 独立于输入源存活。

### P1：effect 失败事件

为 LLM、工具等请求补失败结果事件，例如：

- `LLMFailed` / `LLMCompleted { error }`
- `ToolCallFailed`

并把 DLQ 限定为：

- 消息无法投递；
- 消费者 panic；
- 路由/downcast 失败。

业务 effect 失败不应只进 DLQ，而应作为结果返回原 Agent。

原因：

- 当前 LLM/tool 消费失败只进死信，AgentActor 收不到结果，流程会停住；
- 这不需要完整 supervision，只需要明确失败事件语义；
- 能先修复真实功能缺口，再考虑重启/监督策略。

### P1：保持现有路由和 Mailbox

暂时保留：

- `Dispatcher` 按 `TypeId` 分发；
- `AgentMailbox` 按 `state_id` 串行化状态写入。

原因：

- 当前只有一个 Agent 实例，没有“按实例寻址”的真实接收方；
- 两级路由是合法设计，不是缺陷；
- 直接引入 AddressedRouter / ReplyRoute 会把项目推向 Actor runtime 重写。

### 测试补充

- TaskGroup 的 start/join/shutdown 测试；
- 消费者 panic 后的运行时行为测试；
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
| 幂等 | 无 | 没有按 `event_id` 去重；死信重放、outbox 重发、未来 at-least-once 都可能重复 |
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

1. 先补运行时生命周期和失败语义；
2. 再做持久化与 outbox；
3. 最后在持久化基础上实现顺序、幂等和事务保证。

领域会话类型的选择见 [D13](./open-decisions.md)：持久化前必须完成 domain 自有 IR，不能让 genai 类型直接成为持久化 schema。

## 7. 当前结论

- `runtime` 保持“投递层”定位，不急着变成完整 Actor runtime。
- 先做 TaskGroup、App 生命周期、effect 失败事件。
- 保留 `TypeId + AgentMailbox` 的两级路由。
- 顺序性、幂等性、事务性作为持久化阶段的目标，不在当前内存层假装实现。

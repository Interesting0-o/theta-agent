# 多 Agent 协作设计（DDD 建模稿）

状态：设计草案，业务已建模，第一版不实现。  
定位：多 Agent 是 theta 业务的一部分，但近期只冻结模型和边界，不进入第一版运行时。  
目标：明确父子 Agent、委派、只读子 Agent、消息路由、结果汇总和配额，避免后续实现时把多 Agent 做成“共享可变状态”或“无界递归”。

相关文档：

- [工具系统设计（DDD 建模稿）](./tool-system.md)
- [上下文工程设计（DDD 建模稿）](./context-engineering.md)
- [代码智能与 LSP 支持设计](./lsp-system.md)
- [Coding Agent 架构设计](./agent-architecture.md)
- [最小 ReAct Agent 与审核链路](./minimal-react-agent.md)
- [完整 DDD 分析](./ddd-analysis.md)
- [待决策清单](./open-decisions.md)

## 1. 业务定位

多 Agent 不是为了“更多 Agent”，而是为了解决单 Agent 的三个限制：

1. **上下文隔离**：大项目调研会产生大量中间材料，子 Agent 在独立上下文中消化，只把摘要和 artifact 交回父 Agent。
2. **并行探索**：多个只读子 Agent 可以同时调研不同模块、依赖、测试或方案，父 Agent 负责汇总和决策。
3. **职责分解**：父 Agent 保留决策和写入权，子 Agent 负责只读调研、取证和汇总，降低主上下文污染。

第一版业务形态：

```text
用户
  -> 主 Agent（可读写）
       -> 只读子 Agent A（调研模块/依赖）
       -> 只读子 Agent B（调研测试/构建）
       -> 只读子 Agent C（调研方案/风险）
  <- 子 Agent 摘要 + artifact
  -> 主 Agent 汇总、决策、执行写入
```

核心原则：

- **子 Agent 默认只读**：读取文件、列目录、检索、Web、记忆读、LSP 只读查询；禁止写文件、写记忆、执行变更命令。
- **父子不共享可变状态**：每个 Agent 有独立 `state_id`、上下文、预算和 turn。
- **父 Agent 保留写入权**：子 Agent 不直接改 workspace，不直接改父 `AgentSession`。
- **结果以摘要 + artifact 返回**：父上下文不接收子 Agent 的完整轨迹。
- **有界协作**：限制深度、并行数、消息 hop、预算和生命周期。

## 2. 业务抽取

### 2.1 业务能力

| 业务能力 | 业务结果 | 主要参与者 |
|---|---|---|
| 任务委派 | 父 Agent 把只读调研任务交给子 Agent | 父 Agent、Supervisor |
| 并行调研 | 多个子 Agent 同时检查不同模块/方案 | 父 Agent、子 Agent |
| 结果汇总 | 子 Agent 返回摘要、证据和 artifact | 子 Agent、父 Agent |
| 生命周期管理 | 创建、等待、取消、回收子 Agent | 父 Agent、Supervisor |
| 消息路由 | 父子 Agent 之间发送有界消息 | 父 Agent、子 Agent、Supervisor |
| 配额控制 | 限制深度、并行数、token、时间、工具调用数 | Supervisor、BudgetPolicy |
| 审计追踪 | 所有子事件带父会话和 group 标识 | Persistence、Observability |

### 2.2 核心业务规则

1. 子 Agent 是独立 `AgentSession`，不是父会话里的一个普通工具调用记录。
2. 父子关系必须写入子 Agent 的所有事件和持久化记录。
3. 子 Agent 默认只读；写入型子 Agent 不是第一版范围。
4. 子 Agent 不得直接修改父 `AgentSession`；只能通过消息和结果事件影响父 Agent。
5. 父 Agent 取消时，子 Agent 及其 pending 调用、进程和消息必须级联取消。
6. 父子关系不得成环；深度、并行数、hop 和消息大小必须有上限。
7. 子 Agent 默认不能 `ask_user`，避免多个 Agent 同时争用用户输入。
8. 子 Agent 的结果必须可追溯：摘要、artifact、引用、状态和指标。
9. 多 Agent 不改变单 Agent 的核心不变量：单写者、一调用一结果、审批不继承。
10. 多 Agent 是业务模型的一部分，但第一版实现可以缺席；接口和事件名先冻结。

## 3. 子域与限界上下文

### 3.1 子域

| 子域 | 类型 | 负责 | 投入策略 |
|---|---|---|---|
| 多 Agent 协作 | **支撑域（业务已建模，实现后置）** | 委派、父子关系、消息路由、结果汇总、配额 | 先冻结模型，后续实现 |
| Agent 任务编排 | 核心域 | 每个 Agent 自己的状态机、工具结果、完成判断 | 自研，最强建模 |
| 运行时投递 | 通用域 | 按 `state_id` 路由、mailbox、背压、死信 | 复用/扩展现有 runtime |
| 持久化 | 通用域 | 父子关系、消息、结果 artifact | SQLite 优先 |
| 安全与审批 | 支撑域 | 子 Agent 工具 profile、审批不继承 | 自研策略 |

### 3.2 限界上下文

| 上下文 | 拥有的状态 | 核心语言 | 不负责 |
|---|---|---|---|
| **Collaboration** | AgentGroup、成员关系、AgentMessage、SubagentSpec、SubagentResult、配额 | AgentGroup、Subagent、Supervisor、HopLimit、ReadOnlyProfile | 子 Agent 内部决策、共享可变 AgentSession |
| **Agent Orchestration** | 每个 AgentSession 的 Plan、PendingQuestion、PendingToolCall、审批 | Turn、ToolCall、ToolResult | 父子路由、消息队列、配额全局视图 |
| **Workspace & Tooling** | ToolExecution、ProcessExecution、FileChange | CapabilityTool、Execution | Agent 协作决策 |
| **Safety & Approval** | Approval、PolicyDecision、ToolProfile | RiskLevel、ApprovalDecision | 消息路由、子 Agent 生命周期 |
| **Runtime** | 订阅、mailbox、死信、任务句柄 | EventEnvelope、Subscriber、DLQ | 业务规则 |
| **Persistence** | agent_groups、agent_messages、agent_states、agent_events、artifacts | StateStore、EventStore、ArtifactStore | 状态机、审批策略 |
| **Interaction** | 用户输入队列、审批提示 | CliInput、ApprovalPrompt | 多 Agent 决策 |

### 3.3 上下文映射

```text
[Agent Orchestration: 父 AgentSession]
  │ SpawnSubagent / CancelSubagent / SendAgentMessage
  v
[Collaboration: AgentGroup / Supervisor] ──路由──> [Agent Orchestration: 子 AgentSession]
  │                                                   │
  │                                                   ├── 只读工具 -> [Workspace & Tooling]
  │                                                   └── 结果 artifact -> [Persistence]
  │
  └── 结果/消息事件 ──> 父 AgentSession

[Safety & Approval] ──工具 profile/审批策略──> [Agent Orchestration] / [Workspace & Tooling]
[Runtime] ──按 state_id 路由──> 所有 AgentSession
```

| 上游 | 下游 | 关系 | 契约 |
|---|---|---|---|
| Agent Orchestration（父） | Collaboration | Customer/Supplier | `SpawnSubagent`、`CancelSubagent`、`SendAgentMessage` |
| Collaboration | Agent Orchestration（子） | Customer/Supplier | `SubagentSpec`、`AgentMessage`、控制命令 |
| Agent Orchestration（子） | Collaboration | Published Language | `SubagentResult`、完成/失败事件 |
| Collaboration | Persistence | Shared Infrastructure | AgentGroup、消息、结果引用 |
| Safety & Approval | Agent Orchestration | Partnership | `ReadOnlyProfile`、审批策略 |

## 4. 统一语言

| 术语 | 定义 | 反例 / 边界 |
|---|---|---|
| Multi-Agent | 多个独立 AgentSession 通过受控协作完成一个任务 | 不是共享一个上下文/状态的多个并发调用 |
| AgentGroup | 一次多 Agent 协作的边界，拥有成员、配额和生命周期 | 不是 AgentSession 本身 |
| Supervisor | 负责创建、路由、等待、取消子 Agent 的领域服务/流程管理器 | 不是 AgentSession 的写者 |
| Parent Agent | 发起委派、保留写入权的 Agent | 不直接改子 Agent 状态 |
| Subagent | 由父 Agent 创建、拥有独立 `state_id` 的子 Agent | 不是父会话里的普通工具调用 |
| SubagentSpec | 创建子 Agent 的任务、工具 profile、预算和结果格式 | 不是执行结果 |
| SubagentResult | 子 Agent 返回的摘要、证据、artifact 和指标 | 不是完整轨迹 |
| AgentMessage | 父子/协作 Agent 之间的有界消息 | 不直接写目标 AgentSession |
| HopLimit | 消息或委派允许的最大跳数 | 不用于绕过深度限制 |
| ReadOnlyProfile | 只读工具白名单/权限集合 | 不是“默认信任” |
| SpawnPolicy | 深度、并行数、预算、工具 profile 的创建策略 | 不是运行时调度器 |
| AgentGroupStatus | AgentGroup 的生命周期状态 | 不是单个 AgentStatus |

## 5. 战术设计：聚合与实体

### 5.1 AgentGroup（聚合根）

```rust
pub struct AgentGroup {
    pub group_id: AgentGroupId,
    pub root_session_id: AgentSessionId,
    pub members: BTreeMap<AgentSessionId, AgentMember>,
    pub status: AgentGroupStatus,
    pub limits: AgentGroupLimits,
    pub created_at: Timestamp,
    pub completed_at: Option<Timestamp>,
}

pub struct AgentMember {
    pub session_id: AgentSessionId,
    pub parent_id: Option<AgentSessionId>,
    pub role: AgentRole,
    pub state: AgentMemberState,
    pub profile: AgentToolProfile,
    pub budget: Budget,
    pub result_ref: Option<SubagentResultRef>,
}

pub enum AgentRole {
    Root,
    Subagent,
}

pub enum AgentMemberState {
    Requested,
    Running,
    Completed,
    Failed,
    Cancelled,
    Unknown,
}

pub enum AgentGroupStatus {
    Active,
    Completed,
    Failed,
    Cancelled,
}

pub struct AgentGroupLimits {
    pub max_depth: u32,
    pub max_parallel: u32,
    pub max_total_agents: u32,
    pub max_message_hops: u32,
    pub max_message_bytes: usize,
    pub total_budget: Budget,
}
```

不变量：

1. `root_session_id` 必须存在且是 `Root` 成员。
2. 每个成员只有一个父成员；父子关系不得成环。
3. 深度不超过 `max_depth`；并行运行成员不超过 `max_parallel`；总成员不超过 `max_total_agents`。
4. 子成员的预算不能超过 group 剩余预算。
5. 父成员取消时，所有后代进入 `Cancelled`。
6. 成员完成/失败/取消后状态不可逆。
7. `AgentGroup` 不持有子 Agent 的完整状态；只持有引用、配额和生命周期。
8. 所有子 Agent 事件必须携带 `group_id` 和 `parent_state_id`。

### 5.2 AgentSession（子 Agent）

子 Agent 仍是独立聚合，复用单 Agent 的全部不变量。新增/使用字段：

```rust
pub struct AgentSession {
    pub id: AgentSessionId,
    pub parent_id: Option<AgentSessionId>,
    pub group_id: Option<AgentGroupId>,
    pub role: AgentRole, // Root / Subagent
    // ...单 Agent 字段
}
```

规则：

1. 子 Agent 由 `AgentGroup` 创建，但状态只由自己的 `AgentActor` 写。
2. 子 Agent 的工具可见集合来自 `AgentToolProfile`，不是全局工具目录。
3. 子 Agent 不能修改父 AgentSession；跨 Agent 只通过消息和结果事件。
4. 子 Agent 的 `parent_id` 写入所有事件和持久化记录。
5. 子 Agent 完成后由 `AgentGroup` 记录结果引用，父 Agent 通过事件读取。

### 5.3 AgentToolProfile / ReadOnlyProfile

```rust
pub struct AgentToolProfile {
    pub profile_id: ToolProfileId,
    pub access: ToolAccess,
    pub allowed_tools: BTreeSet<ToolName>,
    pub denied_tools: BTreeSet<ToolName>,
    pub allow_skills: bool,
    pub allow_mcp: bool,
    pub allow_ask_user: bool,
    pub allow_process: bool,
}
```

第一版只读 profile：

| 能力 | 允许 | 说明 |
|---|---|---|
| 文件读取/列目录/stat/检索 | 是 | 只读，限制在 workspace |
| Web search | 是 | 只读，受预算和隐私策略 |
| 长期记忆读取/检索 | 是 | 只读 |
| LSP 只读查询 | 是 | 仅配置内可信 server；禁止格式化/重命名/应用 code action |
| Plan CRUD | 是 | 子 Agent 自己的计划，不影响父 |
| `ask_user` | 否 | 避免多个 Agent 争用用户输入 |
| 文件写入/删除/复制/移动 | 否 | 只读 profile 禁止 |
| 命令执行/后台进程 | 否 | 默认禁止；后续可加只读命令白名单 |
| 记忆写入/删除 | 否 | 防止子 Agent 污染长期记忆 |
| Skill 激活 | 否 | 第一版不允许子 Agent 动态扩展 |
| MCP 连接/工具调用 | 否 | 第一版不允许；后续按只读 MCP 工具评估 |

不变量：

1. 只读 profile 只能包含 `ToolAccess::ReadOnly` 工具。
2. `denied_tools` 优先于 `allowed_tools`。
3. profile 不能提升权限；只能收窄父 Agent 或系统默认权限。
4. 子 Agent 不能通过 Skill/MCP 绕过 profile。
5. profile 与 `group_id`、`session_id` 一起持久化，恢复时重新校验。

### 5.4 SubagentSpec / SubagentResult

```rust
pub struct SubagentSpec {
    pub task: String,
    pub purpose: SubagentPurpose,
    pub profile: AgentToolProfile,
    pub budget: Budget,
    pub result_format: ResultFormat,
    pub parent_call_id: CallId,
    pub idempotency_key: IdempotencyKey,
}

pub enum SubagentPurpose {
    Research,
    Review,
    TestAnalysis,
    DependencyAnalysis,
}

pub struct SubagentResult {
    pub subagent_id: AgentSessionId,
    pub status: SubagentResultStatus,
    pub summary: String,
    pub findings: Vec<Finding>,
    pub artifact_refs: Vec<ArtifactRef>,
    pub citations: Vec<Citation>,
    pub metrics: SubagentMetrics,
}

pub enum SubagentResultStatus {
    Completed,
    Failed,
    Cancelled,
    TimedOut,
    Unknown,
}
```

规则：

1. `task` 必须明确目标、范围和期望输出；不能只写“去看看”。
2. `SubagentResult` 只返回摘要、发现、引用和 artifact，不返回完整消息历史。
3. 结果大小有上限；超出部分落 artifact。
4. 父 Agent 读取结果时使用 `subagent_id` + `correlation_id`。
5. 结果必须可追溯：引用文件路径/行号/URL/事件 ID。
6. `SubagentMetrics` 至少包含 turn 数、工具调用数、token、耗时、artifact 数。

### 5.5 AgentMessage

```rust
pub struct AgentMessage {
    pub message_id: AgentMessageId,
    pub group_id: AgentGroupId,
    pub from: AgentSessionId,
    pub to: AgentSessionId,
    pub correlation_id: Option<EventId>,
    pub hop: u32,
    pub payload: AgentMessagePayload,
    pub sent_at: Timestamp,
}

pub enum AgentMessagePayload {
    Task(SubagentSpec),
    Progress(String),
    Result(SubagentResultRef),
    Cancel(CancelReason),
    Text(String),
}
```

不变量：

1. 消息只写入目标 Agent 的 mailbox，不直接修改目标 AgentSession。
2. `hop` 不超过 group 限制；超过时拒绝或死信。
3. 消息大小有上限；大内容使用 artifact 引用。
4. 发送方必须是 group 成员；接收方必须存在。
5. 消息不得形成广播风暴；需要广播时由 Supervisor 受控展开。
6. 消息投递是 at-least-once，消费方按 `message_id` 幂等。

### 5.6 Supervisor

Supervisor 是领域服务/流程管理器，不是聚合：

- 创建 `AgentGroup` 和子 AgentSession；
- 按 `state_id` 路由事件/消息；
- 维护成员状态视图；
- 执行配额、深度、并行和 hop 限制；
- 处理等待、超时、取消和失败回收；
- 汇总 `SubagentResult` 引用给父 Agent；
- 不持有子 Agent 的业务状态，不替代 AgentActor。

## 6. 编排工具（Future）

| 工具 | 参数 | 结果 | 说明 |
|---|---|---|---|
| `spawn_subagent` | `task`, `purpose?`, `profile=read_only`, `budget?`, `result_format?` | `subagent_id`、`state_id`、状态 | 创建子 Agent；幂等 |
| `wait_subagent` | `subagent_id`, `timeout_ms?` | `SubagentResult` 摘要 + artifact | 异步等待；不阻塞事件循环 |
| `cancel_subagent` | `subagent_id`, `reason?` | 最终状态 | 级联取消后代和 pending |
| `list_subagents` | `group_id?`, `status?` | 成员列表 | 只读视图 |
| `send_agent_message` | `to`, `payload`, `timeout_ms?` | 消息 ID/发送结果 | 受 hop 和大小限制 |
| `wait_agent_message` | `message_id`, `timeout_ms?` | 消息或超时 | 可选；第一版可只支持父子完成等待 |

规则：

1. 这些工具全部是 Orchestration，不进入 `ToolExecutor`。
2. `spawn_subagent` 创建独立 `AgentSession`，不是普通工具调用。
3. 子 Agent 默认 `ReadOnlyProfile`；不能写文件、写记忆、执行变更命令。
4. 子 Agent 默认不能 `ask_user`；父 Agent 负责与用户交互。
5. 子 Agent 默认不嵌套；第一版 `max_depth=1`。
6. 父 Agent 等待子 Agent 时不能阻塞事件循环；使用事件 + pending 状态。
7. 父 Agent 取消时级联取消；子 Agent 的 pending tool call 合成取消结果。
8. 子 Agent 失败是 observation，不是父 Agent 崩溃；父 Agent 可重试或换方案。
9. 子 Agent 的审批不继承父 Agent；只读 profile 下原则上不需要审批；未来写入型子 Agent 必须独立审批。
10. 子 Agent 结果进入父上下文前必须截断并摘要。

## 7. 命令与事件

### 7.1 命令

| 命令 | 发起方 | 目标 | 说明 |
|---|---|---|---|
| `SpawnSubagent` | 父 Agent | AgentGroup | 创建子 Agent |
| `WaitSubagent` | 父 Agent | AgentGroup | 等待完成 |
| `CancelSubagent` | 父 Agent/系统 | AgentGroup | 取消子 Agent |
| `SendAgentMessage` | 父/子 Agent | AgentGroup | 发送消息 |
| `CompleteSubagent` | 子 Agent | AgentGroup | 子 Agent 完成 |
| `FailSubagent` | 子 Agent/系统 | AgentGroup | 子 Agent 失败 |
| `CancelAgentGroup` | 父 Agent/系统 | AgentGroup | 取消整组 |

### 7.2 事件

| 事件 | 产生方 | 稳定名称 |
|---|---|---|
| SubagentRequested | Collaboration | `theta.collaboration.subagent_requested.v1` |
| SubagentSpawned | Collaboration | `theta.collaboration.subagent_spawned.v1` |
| SubagentStarted | Collaboration | `theta.collaboration.subagent_started.v1` |
| SubagentCompleted | Collaboration | `theta.collaboration.subagent_completed.v1` |
| SubagentFailed | Collaboration | `theta.collaboration.subagent_failed.v1` |
| SubagentCancelled | Collaboration | `theta.collaboration.subagent_cancelled.v1` |
| SubagentBudgetExceeded | Collaboration | `theta.collaboration.subagent_budget_exceeded.v1` |
| AgentMessageSent | Collaboration | `theta.collaboration.message_sent.v1` |
| AgentMessageReceived | Collaboration | `theta.collaboration.message_received.v1` |
| AgentGroupCompleted | Collaboration | `theta.collaboration.group_completed.v1` |
| AgentGroupCancelled | Collaboration | `theta.collaboration.group_cancelled.v1` |

事件规则：

1. 所有子 Agent 事件携带 `group_id`、`parent_state_id`、`correlation_id`。
2. 父 Agent 通过 `subagent_id` / `correlation_id` 关联结果。
3. 重复事件按 `event_id` 或 `message_id` 幂等。
4. 大结果只放 artifact 引用。

## 8. 状态机

### 8.1 AgentGroup

```text
Active -> Completed
Active -> Failed
Active -> Cancelled
```

终态不可逆。

### 8.2 Subagent

```text
Requested -> Running -> Completed
Requested -> Cancelled
Running -> Failed
Running -> Cancelled
Running -> Unknown（恢复时无法确认）
```

### 8.3 AgentMember

```text
Requested -> Running
Running -> Completed / Failed / Cancelled / Unknown
```

### 8.4 AgentMessage

```text
Sent -> Delivered -> Received
Sent -> Expired / Rejected
```

投递失败进入死信或返回发送方，不直接终止 AgentGroup。

## 9. 策略与不变量

### 9.1 委派策略

1. 只在任务可拆分、可并行或需要上下文隔离时创建子 Agent。
2. 简单任务不创建子 Agent，避免额外成本和协调开销。
3. 子 Agent 任务必须有明确目标、范围、工具 profile、预算和结果格式。
4. 父 Agent 不能把“写文件/执行命令”委派给只读子 Agent。
5. 子 Agent 不继承父 Agent 的写入权限和审批。
6. 子 Agent 的选择、模型、预算和并发由 SpawnPolicy 决定。

### 9.2 配额

| 配额 | 第一版建议 |
|---|---|
| 最大深度 | 1（父 + 直接子 Agent） |
| 最大并行 | 4 |
| 最大总成员 | 8 |
| 最大消息 hop | 8 |
| 最大消息大小 | 64 KiB，超出用 artifact |
| 子 Agent 最大 turn | 独立配置，默认小于父 Agent |
| 子 Agent token/时间预算 | 独立配置，计入 group 总预算 |
| 结果摘要上限 | 由父上下文预算决定，超出用 artifact |

### 9.3 安全与审批

1. 只读 profile 只能使用 `ToolAccess::ReadOnly` 工具。
2. 子 Agent 不得写 workspace、写记忆、执行变更命令、连接 MCP 或激活 Skill。
3. 子 Agent 默认不能 `ask_user`。
4. 审批不继承；未来写入型子 Agent 必须独立审批。
5. 子 Agent 的所有工具调用仍进入 `ToolExecution` 和审计账本。
6. 父 Agent 不能通过消息绕过子 Agent 的 profile。
7. MCP 和 Skill 对子 Agent 默认关闭；后续仅允许只读能力。

### 9.4 取消与失败

1. 父 Agent 取消时级联取消所有后代。
2. 子 Agent 取消时，所有 pending tool call 合成 `Cancelled` 结果，保持上下文配对。
3. 子 Agent 失败是 observation；父 Agent 可重试、换子 Agent 或自己完成。
4. 子 Agent 超时进入 `TimedOut` 或 `Unknown`，不自动重跑写操作。
5. 消息投递失败进入死信或返回发送方，不阻塞整个 group。

### 9.5 结果汇总

1. 子 Agent 结果必须包含摘要、发现、引用和 artifact。
2. 父 Agent 只读取摘要和引用；需要细节时按需读取 artifact。
3. 结果大小超过父上下文预算时，父 Agent 只保留摘要和 artifact 引用。
4. 多个子 Agent 结果冲突时，父 Agent 负责判断；必要时 `ask_user`。
5. 结果必须可追溯到子 Agent、事件、文件/URL 和工具调用。

## 10. 事务、一致性与恢复

### 10.1 事务边界

| 操作 | 事务 |
|---|---|
| 创建/取消 AgentGroup 成员 | `AgentGroup` 事务 |
| 子 AgentSession 状态 | 子 `AgentSession` 独立事务 |
| 消息发送/接收 | `AgentMessage`/mailbox 事务 |
| 子 Agent 工具执行 | `ToolExecution` 事务 |
| 结果汇总引用 | `AgentGroup` 事务 + artifact |

原则：

1. 一个事务只修改一个聚合。
2. 父子关系、成员状态、group 配额在一个事务内更新。
3. 子 AgentSession 与父 AgentSession 不共享事务。
4. 跨 Agent 一致性通过事件、消息和幂等实现，不做分布式强一致。
5. `spawn_subagent` 流程：先创建 `AgentGroup` 成员记录并占用配额，再创建子 `AgentSession`，最后发布 `SubagentSpawned`；任一步失败时把成员标记 `Failed` 并释放配额。

### 10.2 幂等

- `spawn_subagent` 使用 `idempotency_key`；重复请求返回同一子 Agent。
- `cancel_subagent` 幂等；已处于终态时返回当前状态。
- 消息按 `message_id` 去重。
- 结果事件按 `event_id` 去重。

### 10.3 恢复

1. 恢复 `AgentGroup` 成员关系、状态和配额。
2. 子 AgentSession 按各自 checkpoint 恢复。
3. 未完成子 Agent 若无法恢复，标记 `Unknown`；父 Agent 可取消或重新委派。
4. 消息重投按 `message_id` 幂等。
5. 已取消的 group 不自动复活。
6. 父 Agent 恢复时不能自动批准子 Agent 的 pending approval；审批必须独立处理。

## 11. 代码落地建议

```text
src/domain/
  collaboration/
    group.rs          # AgentGroup / AgentMember / limits
    profile.rs        # AgentToolProfile / ReadOnlyProfile
    spec.rs           # SubagentSpec / SubagentResult
    message.rs        # AgentMessage / HopLimit
    events.rs
    repository.rs

src/application/
  collaboration/
    supervisor.rs     # 创建、路由、等待、取消、汇总
    spawn_policy.rs   # 深度/并行/预算/模型选择
  agent/
    tool_router.rs    # spawn/wait/cancel 等编排工具分流

src/ports/
  agent_router.rs     # 按 state_id 路由 Agent 事件/消息
  agent_group_repo.rs

src/infrastructure/
  persistence/
    agent_groups.rs
    agent_messages.rs
```

与当前代码的差距：

| 当前 | 目标 |
|---|---|
| `AgentState.parent_state_id` 只存在于事件信封/规划 | 扩展 `AgentSession` 的 `parent_id`、`group_id`、`role` |
| 无 Supervisor | 增加按 `state_id` 路由的 Supervisor |
| 无 AgentGroup | 增加成员、配额、生命周期 |
| 无消息 | 增加 AgentMessage、hop 限制、幂等投递 |
| 无只读 profile | 增加 ToolProfile 和工具可见集合过滤 |
| 无结果汇总 | 增加 SubagentResult、artifact 引用和摘要 |

## 12. 演进顺序

1. 先完成单 Agent 核心：AgentSession、工具、审批、持久化。
2. 完成 Skill/MCP 基础，确认工具可见集合和 profile 可过滤。
3. 引入 `AgentGroup`、`AgentMember` 和只读 `AgentToolProfile`。
4. 实现 `spawn_subagent`、`wait_subagent`、`cancel_subagent`。
5. 实现按 `state_id` 路由的 Supervisor 和子 Agent 生命周期。
6. 实现 `AgentMessage`、hop/大小限制和幂等投递。
7. 实现结果汇总、artifact、指标和父上下文截断。
8. 最后再评估写入型子 Agent、嵌套和更复杂的协作拓扑。

## 13. 待决策

| 编号 | 问题 | 当前建议 |
|---|---|---|
| M1 | 子 Agent 是否允许嵌套？ | 第一版不嵌套，`max_depth=1` |
| M2 | 最大并行子 Agent 数？ | 4 |
| M3 | 子 Agent 是否允许执行只读命令？ | 第一版禁止；后续按白名单评估 |
| M4 | 子 Agent 是否允许使用 Skill/MCP？ | 第一版禁止；后续仅只读能力 |
| M5 | 子 Agent 是否允许 `ask_user`？ | 默认不允许 |
| M6 | 子 Agent 使用独立模型还是继承父模型？ | 由 SpawnPolicy 决定，默认继承 |
| M7 | 子 Agent 预算是否共享父预算？ | 计入 group 总预算，但独立核算 |
| M8 | 父 Agent 等待子 Agent 的超时策略？ | 默认无超时；可配置并进入 `TimedOut` |
| M9 | 子 Agent 结果格式？ | 摘要 + findings + citations + artifact |
| M10 | 未来写入型子 Agent 的审批如何隔离？ | 每个子 Agent 独立审批，绝不继承父决定 |
| M11 | 消息路由用全局总线 + Supervisor 还是每 Agent 独立队列？ | 先全局总线 + `state_id` 路由 |
| M12 | 子 Agent 失败后父 Agent 是否自动重试？ | 不自动；父 Agent 决策 |

## 14. 与现有文档的关系

1. `docs/ddd-analysis.md` 已把 Collaboration 标为未来支撑域；本文把它从“未来接口”补成完整业务模型。
2. `docs/tool-system.md` 已保留 `parent_id`、`AgentGroupId` 和 Future 工具位；本文是多 Agent 的详细展开。
3. `docs/minimal-react-agent.md` 第一版明确不做多 Agent；本文支持该结论：业务上必须建模，实现上后置。
4. `docs/agent-architecture.md` 已有 Supervisor、`parent_state_id` 和消息路由方向；本文补充聚合、工具 profile、消息和结果汇总。
5. 多 Agent 不改变单 Agent 的核心不变量：单写者、一调用一结果、审批不继承、大输出用 artifact。

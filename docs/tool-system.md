# 工具系统设计（DDD 建模稿）

状态：设计草案，尚未实现。  
范围：单 Agent 为主体，CLI、本地 workspace；多 Agent 作为业务的一部分完成建模，但实现阶段后置。  
目标：把“工具端”和“能力扩展端”的业务、子域、限界上下文、聚合、命令/事件和不变量冻结下来，避免后续实现时出现命名、状态归属和事务边界歧义。

相关文档：

- [Coding Agent 架构设计](./agent-architecture.md)
- [最小 ReAct Agent 与审核链路](./minimal-react-agent.md)
- [完整 DDD 分析](./ddd-analysis.md)
- [上下文工程设计](./context-engineering.md)
- [代码智能与 LSP 支持设计](./lsp-system.md)
- [多 Agent 协作设计](./multi-agent-system.md)
- [Command 系统设计](./command-system.md)
- [待决策清单](./open-decisions.md)

## 1. 范围与边界

### 1.1 本文包含

能力工具（Capability Tool）：

- 文件/目录 CRUD：读取、新建、写入、更新、复制、移动、删除、列目录、检索；
- 终端管理：短时命令、长时命令、后台进程、输出读取、等待和终止；
- Web 检索：先接 Tavily，保留 provider 抽象；
- 代码智能：LSP 诊断、定义、引用、悬停、符号和 code action 查询；
- 外部 MCP 服务连接后暴露的具体工具调用（工具面，与普通能力工具平级）。

编排工具（Orchestration Tool）：

- `ask_user`：向用户澄清细节或方向；
- Plan Step CRUD：创建、更新、清空计划；
- 三层长期记忆 CRUD：设备层、范式层、项目层的写入、更新、删除和检索；
- Skill 管理：发现、激活、停用、读取 Markdown Skill；
- MCP 管理：连接、断开、发现、启停外部 MCP 服务（管理面）；
- 多 Agent 协作：创建、等待、取消子 Agent 和发送 Agent 消息（业务已建模，实现后置）。

工具基础设施：

- `ToolDescriptor`、`ToolRegistry`、`ToolRouter`；
- `ToolExecution` 副作用账本；
- 审批、幂等、输出截断、artifact、恢复策略；
- 与 `AgentSession`、Context Engineering、Persistence、Capability Extension 的边界。

### 1.2 本文不包含

- 多 Agent 运行时的第一版实现（设计见 [多 Agent 协作设计](./multi-agent-system.md)）；
- MCP 协议栈和 Skill 加载器的具体代码；
- 完整 checkpoint/evaluation 机制；
- 具体 UI 实现和 provider 协议细节。

> 多 Agent 是业务的一部分，必须建模；但第一版不实现。子 Agent 工具在本文标记为 `Future`，不进入 v1 `ToolRegistry` 的默认可见集合。

## 2. 业务抽取

### 2.1 业务目标

theta 的工具端业务不是“提供一堆函数”，而是：

> 让 Agent 在受控边界内读取和改变工作区、运行外部进程、获取外部知识、向用户澄清问题、维护显式计划，把长期有效的信息沉淀为分层记忆，并按需插拔 Skill 和 MCP 能力；所有能力调用都要可审计、可限制、可恢复。

### 2.2 业务能力

| 业务能力 | 业务结果 | 主要参与者 |
|---|---|---|
| 工作区操作 | 文件/目录被安全地读取、创建、修改、复制、移动、删除 | Agent、Workspace Policy、审批 |
| 终端执行 | 命令被执行，短任务同步返回，长任务可后台管理 | Agent、Execution Environment、审批 |
| Web 检索 | 通过外部搜索服务获得可引用的资料 | Agent、Search Provider |
| 代码智能 | 通过 LSP 获取诊断、定义、引用、类型和符号，减少通读文件 | Agent、LSP Manager、Code Intelligence |
| 用户澄清 | Agent 在拿不准时向用户提问并拿到结构化回答 | Agent、用户、CLI |
| 计划管理 | Agent 维护显式、可更新的步骤计划 | Agent、AgentSession |
| 长期记忆 | 设备层、范式层、项目层知识被保存、更新、删除和检索 | Agent、Context Engineering |
| Skill 扩展 | 功能性或 Markdown 型 Skill 可按会话激活/停用 | Agent、Capability Extension |
| MCP 扩展 | 外部 MCP 服务可连接、发现、启停并调用其能力工具 | Agent、Capability Extension、Workspace & Tooling |
| 多 Agent 协作 | 主 Agent 创建只读子 Agent 调研并汇总结果 | Agent、Supervisor、子 Agent |
| 工具治理 | 工具被注册、发现、校验、审批、路由和审计 | ToolRegistry、Safety、Persistence |

### 2.3 核心业务规则

1. 能力工具可以读写外部世界；编排工具只能操作 Agent 自己拥有的状态、知识、扩展或控制流。
2. 能力工具的执行结果必须进入副作用账本；编排工具的状态修改必须进入 `AgentSession` 事务或对应的内部存储事务。
3. 文件路径不得越出 workspace；写入必须可审计、可回滚；删除默认进入回收站。
4. 命令必须在受限环境执行；长任务必须有进程句柄、超时、输出上限和终止手段。
5. Web 检索是只读能力，但必须记录请求、结果和 provider，支持回放。
6. LSP 查询是只读代码智能能力；第一版不提供格式化、重命名或应用 code action。
7. `ask_user` 是任务澄清，不是审批；审批是安全控制面，两者不能混用。
8. 计划属于 `AgentSession`；记忆属于 Context Engineering；两者不能互相替代。
9. 长期记忆固定为三层：设备层、范式层、项目层；低层可以在非安全规则上覆盖高层，但不能覆盖设备层安全约束。
10. Skill 和 MCP 的接入/激活是编排工具；它们暴露的具体能力工具仍走能力工具执行账本。
11. 多 Agent 不共享可变 AgentSession；子 Agent 通过消息和 artifact 汇总，不直接改父 Agent 状态。
12. 每个工具调用恰好产生一个工具结果；结果必须匹配原始 `call_id`。
13. 大输出只保存摘要和 artifact 引用，不进入上下文和聚合。
14. 恢复时不能盲目重试写操作；未完成的后台进程必须重新附着或标记 `Unknown`。

## 3. 子域与限界上下文

### 3.1 子域

| 子域 | 类型 | 负责 | 投入策略 |
|---|---|---|---|
| Agent 任务编排 | **核心域** | 工具路由、计划、用户澄清、工具结果记录、完成判断 | 自研，最强建模 |
| 上下文工程 | **核心支撑域** | 长期记忆、记忆检索、上下文注入、token 预算 | 自研，重点投入 |
| 工作区与工具 | **支撑域** | 文件/目录、进程、工具注册、执行账本 | 自研 + 复用成熟库 |
| 代码智能 | **支撑域** | LSP server、文档同步、诊断、定义/引用、符号 | 自研薄客户端 + 复用协议库 |
| 审批与安全策略 | **支撑域** | 风险分级、审批生命周期、路径/命令策略 | 自研策略 |
| 能力扩展 | **支撑域** | Web search provider、Skill 插件、MCP 连接与能力发现 | 薄适配层，协议/传输复用 |
| 多 Agent 协作 | **支撑域（业务已建模，实现后置）** | Supervisor、父子关系、Agent 消息、子 Agent 结果汇总 | 先冻结模型，后续实现 |
| 连续性与评估 | **支撑域** | checkpoint、恢复、回放、评估 | 本轮只定义接口 |
| 运行时投递 | 通用域 | 事件队列、路由、背压、死信 | 复用现有 runtime |
| 持久化 | 通用域 | 状态、事件、outbox、artifact、记忆、进程记录 | SQLite 优先 |
| 交互适配 | 边缘 | `ask_user` 提示、审批提示、CLI 输入输出 | 薄适配 |
| 平台服务 | 通用域 | 配置、密钥、日志、指标 | 标准库/成熟库 |

### 3.2 限界上下文

| 上下文 | 拥有的状态 | 核心语言 | 不负责 |
|---|---|---|---|
| **Agent Orchestration** | AgentSession、Plan、PendingQuestion、PendingToolCall、PendingApproval、ActiveSkillSet、ToolResult 记录 | Turn、PlanStep、AskUser、ToolCall、ToolResult、SkillBinding | 文件执行、进程执行、审批策略、记忆存储、Skill/MCP 内容 |
| **Workspace & Tooling** | ToolRegistry、ToolDescriptor、ToolExecution、ProcessExecution、FileChange、WorkspacePath | CapabilityTool、Execution、Process、SideEffect | Agent 决策、审批策略、AgentSession 修改 |
| **Code Intelligence** | LspServerInstance、LspDocument、DiagnosticsSnapshot、LspServerConfig | LspServer、Diagnostic、Location、Symbol | 文件内容、Agent 决策、上下文压缩 |
| **Context Engineering** | MemoryEntry、MemoryIndex、检索缓存、上下文预算 | MemoryLayer、MemoryKey、MemorySearch、ContextBudget | 会话事实、工具执行 |
| **Safety & Approval** | Approval、PolicyDecision、SessionGrant | RiskLevel、ApprovalDecision、ArgsHash | 执行工具、修改 AgentSession |
| **Capability Extension** | SearchProvider 配置、SkillCatalog、SkillManifest、SkillActivationRecord、McpServerConnection、动态 ToolDescriptor | WebSearchProvider、SkillKind、McpServerState、ToolSchema | 执行状态、Agent 会话决策 |
| **Collaboration** | AgentGroup、父子关系、AgentMessage、SubagentSpec、SubagentResult | Subagent、Supervisor、HopLimit、ReadOnlyProfile | 共享可变 AgentSession、子 Agent 内部决策 |
| **Continuity & Evaluation** | Checkpoint、Recordings、EvalScenario | CheckpointKind、ReplayMode | 在线 Agent 决策、真实副作用 |
| **Runtime** | 队列、订阅、死信、任务句柄 | EventEnvelope、Subscriber、DLQ | 业务规则 |
| **Persistence** | agent_states、agent_events、event_outbox、tool_executions、processes、memory_entries、skills、mcp_connections、artifacts | StateStore、EventStore、Outbox、ArtifactStore | 状态机、审批策略 |
| **Interaction** | 输入队列、输出串行化 | AskUserPrompt、ApprovalPrompt、CliInput | 领域决策 |
| **Platform** | 配置、密钥、日志、指标 | Config、Secret、Metric | 业务规则 |

### 3.3 上下文映射

```text
[Interaction / CLI]
  │ AnswerUserQuestion / ApprovalDecision
  v
[Agent Orchestration (Core)]
  ├── Plan / AskUser ──────────────> 本地 AgentSession 状态
  ├── Context 组装 ────────────────> [Context Engineering] ──> [Model Gateway]
  ├── CapabilityToolCall ──────────> [Workspace & Tooling]
  │                                    ├── Workspace Operations
  │                                    ├── Execution Environment
  │                                    ├── Code Intelligence (LSP)
  │                                    └── Tool Capability
  ├── ApprovalRequested ───────────> [Safety & Approval]
  ├── Memory CRUD ─────────────────> [Context Engineering]
  ├── Skill activate/deactivate ───> [Capability Extension] ──> [Context Engineering]
  ├── MCP connect/discover ────────> [Capability Extension] ──> [Workspace & Tooling]
  └── Checkpoint / Recovery ───────> [Continuity & Evaluation]

[Collaboration] ──Spawn/Cancel/Message──> [Agent Orchestration]
[Capability Extension] ──SearchProvider/Skill/MCP ToolDescriptor──> [Workspace & Tooling]
[Runtime] [Persistence] [Platform] = 通用支撑
```

| 上游 | 下游 | 关系 | 契约 |
|---|---|---|---|
| Agent Orchestration | Workspace & Tooling | Partnership | `ToolCall` / `ToolResult` / `ToolExecution` 事件 |
| Agent Orchestration | Context Engineering | Customer/Supplier | `MemoryCommand` / `MemoryEntry` / `MemorySearch` |
| Agent Orchestration | Safety & Approval | Partnership（控制面） | `ApprovalRequested` / `ApprovalResolved` |
| Agent Orchestration | Interaction | Adapter | `AskUserRequested` / `UserQuestionAnswered` |
| Agent Orchestration | Capability Extension | Customer/Supplier | `SkillActivate/Deactivate`、`McpConnect/Disconnect` |
| Capability Extension | Workspace & Tooling | Customer/Supplier | `ToolDescriptor` / `SearchProvider` / MCP 工具描述 |
| Collaboration | Agent Orchestration | Customer/Supplier | `SpawnSubagent` / `CancelSubagent` / `AgentMessage` |
| Workspace & Tooling | Persistence | Shared Infrastructure | 执行账本、进程、artifact |
| Context Engineering | Persistence | Shared Infrastructure | 记忆、索引、摘要 |
| Capability Extension | Persistence | Shared Infrastructure | Skill 清单、MCP 连接状态 |

### 3.4 工具类别到子域/上下文的映射

| 工具类别 | 子域 | 限界上下文 | 拥有状态的模型 |
|---|---|---|---|
| 文件/目录 CRUD | 工作区与工具（支撑） | Workspace & Tooling | `ToolExecution` + `FileChange` |
| 终端管理 | 工作区与工具（支撑） | Execution Environment | `ToolExecution` + `ProcessExecution` |
| Web 检索 | 能力扩展（支撑） | Capability Extension → Workspace & Tooling | `ToolExecution` + provider 配置 |
| 代码智能 LSP | 代码智能（支撑） | Code Intelligence → Workspace & Tooling | `ToolExecution` + `DiagnosticsSnapshot` |
| `ask_user` | Agent 任务编排（核心） | Agent Orchestration + Interaction | `AgentSession` + `PendingQuestion` |
| Plan Step CRUD | Agent 任务编排（核心） | Agent Orchestration | `AgentSession` + `Plan` |
| 长期记忆 CRUD | 上下文工程（核心支撑） | Context Engineering | `MemoryEntry` + `MemoryIndex` |
| Skill 管理 | 能力扩展（支撑） | Capability Extension + Agent Orchestration | `SkillManifest` + `ActiveSkillSet` |
| MCP 管理 | 能力扩展（支撑） | Capability Extension + Agent Orchestration | `McpServerConnection` + 同一 `ToolRegistry` 中的普通 `ToolDescriptor` |
| 多 Agent 协作 | 多 Agent 协作（支撑，后置） | Collaboration | `AgentGroup` + `AgentMessage` + `SubagentResult` |
| 工具注册/路由 | 工作区与工具 + 能力扩展 | ToolRegistry / ToolRouter | `ToolDescriptor` 只读目录 |

## 4. 统一语言

| 术语 | 定义 | 反例 / 边界 |
|---|---|---|
| Tool | 暴露给模型的能力，带描述、参数 schema、分类和执行策略 | 不要把 Tool 等同于函数实现 |
| Capability Tool | 读写外部世界的能力工具，如文件、命令、Web | 不要通过 MCP 承载编排工具 |
| Orchestration Tool | 只操作 Agent 自有状态、内部知识或控制流的工具 | 不要把它交给外部 ToolExecutor |
| ToolCall | 模型提出的一次工具调用请求 | 不是 Command，也不是 ToolResult |
| ToolResult | 返回给模型的一次工具观测，必须引用 `call_id` | 不要用一个结果响应多个调用 |
| ToolExecution | 能力工具在外部世界的实际执行记录 | 编排工具不产生 ToolExecution |
| ProcessExecution | 一条被启动的 OS 进程及其生命周期 | 不要把它塞进 ToolExecution 状态机 |
| WorkspacePath | 规范化并限制在 workspace 内的路径 | 不要直接使用未经校验的用户路径 |
| FileChange | 一次文件修改的前后 hash、操作和 diff 引用 | 不要只记录“写了文件” |
| LSP Tool | 通过语言服务器获取诊断/定义/引用/符号的只读工具 | 不是编排工具，不修改 workspace |
| LspServerInstance | 一个 workspace + language 的语言服务器实例 | 不是全局单例 |
| DiagnosticsSnapshot | 某个文件版本的诊断缓存 | 不是永久事实，版本不匹配即过期 |
| Plan | Agent 对任务的显式步骤分解 | 不要把消息列表当成 Plan |
| PlanStep | Plan 中的一个有状态步骤 | 不要用自由文本代替状态 |
| AskUser | 为澄清任务而向用户发起的结构化提问 | 不能替代 Approval |
| UserQuestion | 一次待回答的用户问题 | 不要把它建模成普通消息 |
| MemoryEntry | 一条长期记忆，带 layer、key、内容、版本 | 不要把会话消息直接当长期记忆 |
| MemoryLayer | 长期记忆的三层：设备层、范式层、项目层 | 不要用单一 scope 混装三层语义 |
| MemoryIndex | 从 MemoryEntry 派生的检索索引 | 不是事实来源 |
| Skill | 可随时插拔的 Agent 扩展包，分功能性和 Markdown 型 | 不是普通工具，也不是 MCP server |
| Functional Skill | 注册能力工具/命令/上下文提供者的 Skill | 不得绕过 ToolExecution 执行外部副作用 |
| Markdown Skill | 只提供指令、知识或工作流的 Skill | 不注册可执行工具 |
| SkillManifest | Skill 的静态声明：类型、版本、权限、提供的工具/上下文 | 不是激活状态 |
| SkillActivation | 某个会话当前激活的 Skill 集合 | 不是全局开关 |
| MCP Server | 通过 Model Context Protocol 提供能力的外部服务 | MCP 不是安全边界 |
| McpTool | MCP server 暴露的具体能力工具，连接后注册为普通工具 | 与内置能力工具平级；不要绕过本地审批/账本 |
| McpServerConnection | 一条 MCP 连接及其生命周期 | 不是某个会话的激活状态 |
| Subagent | 由父 Agent 创建、拥有独立 `state_id` 的子 Agent | 不共享父 Agent 可变状态 |
| AgentGroup | 一组父子 Agent 的协作边界和配额 | 不是 AgentSession 本身 |
| AgentMessage | 父子/协作 Agent 之间的消息 | 不直接写目标 AgentSession |
| ToolDescriptor | 工具的静态元数据 | 不是执行记录 |
| ToolRegistry | 工具目录，负责注册和查找 | 不负责执行 |
| ToolRouter | 按 `ToolKind` 分流的应用服务 | 不直接修改 AgentSession |
| Approval | 对高风险能力工具的显式控制面决策 | 不是能力工具，不是 AskUser |
| Artifact | 大输出或二进制内容的存储引用 | 不要把大内容塞进事件 |
| Sandbox | 执行文件和命令时的受限环境 | MCP 不是安全边界 |

## 5. 工具分类模型

`ToolKind` 只表达“路由和一致性边界”，不能表达全部风险。建议增加以下独立维度：

```rust
pub enum ToolKind {
    Capability,
    Orchestration,
}

pub enum ToolAccess {
    ReadOnly,
    Mutating,
}

pub enum ToolBackend {
    InProcess,
    Sandbox,
    LocalProcess,
    Lsp,
    RemoteApi,
    Mcp,
}

pub enum ExecutionMode {
    Immediate,
    LongRunning,
    Background,
}

pub enum ApprovalMode {
    AutoAllow,
    Ask,
    Deny,
}

pub enum DataScope {
    None,
    Workspace,
    Device,
    Norm,
    Project,
}

pub enum TrustLevel {
    Builtin,
    LocalTrusted,
    ExternalUntrusted,
}

pub enum SkillKind {
    Functional,
    MarkdownOnly,
}

pub enum McpServerState {
    Disconnected,
    Connecting,
    Connected,
    Failed,
}

pub struct ToolDescriptor {
    pub name: String,
    pub version: u32,
    pub description: String,
    pub kind: ToolKind,
    pub access: ToolAccess,
    pub backend: ToolBackend,
    pub execution: ExecutionMode,
    pub risk: RiskLevel,
    pub approval: ApprovalMode,
    pub data_scope: DataScope,
    pub input_schema: serde_json::Value,
    pub output_schema: Option<serde_json::Value>,
    pub timeout: Option<Duration>,
    pub max_output_bytes: usize,
    pub idempotent: bool,
    pub source: ToolSource,
    pub trust: TrustLevel,
}

pub enum ToolSource {
    Builtin,
    Skill,
    Mcp,
}
```

规则：

1. `kind` 决定执行路径：`Capability` 进入 `ToolExecutor`，`Orchestration` 进入 `AgentActor`。
2. `access` 和 `risk` 决定审批；`kind` 不能替代审批。
3. `backend` 决定部署位置；`Mcp` 只是部署边界，不是安全边界。
4. `execution` 决定是否产生 `ProcessExecution`；只有终端类工具使用 `LongRunning/Background`。
5. `data_scope` 决定路径/记忆作用域；`None` 表示不访问持久数据。
6. `trust` 决定 Skill/MCP 来源的可信级别；`ExternalUntrusted` 默认按可能破坏性处理。
7. `ToolDescriptor` 是只读元数据；执行状态在 `ToolExecution`，不能在 descriptor 上存运行状态。

## 6. 工具目录与契约

以下字段是领域层契约，JSON Schema 在实现时由 `schemars` 或手写 schema 生成。结果统一包装为 `ToolOutput`：

```rust
pub enum ToolResultStatus {
    Success,
    Error,      // 参数、校验、执行错误
    Denied,     // 审批或策略拒绝
    Cancelled,  // 用户/系统取消
    TimedOut,   // 超时
    Unknown,    // 恢复时无法确认结果
}

pub struct ToolOutput {
    pub status: ToolResultStatus,
    pub content: String,
    pub artifact_refs: Vec<ArtifactRef>,
    pub metadata: Option<serde_json::Value>,
}
```

`content` 是给模型看的文本/JSON 摘要；完整输出放 artifact。`ToolResult` 只携带 `content`、状态和可选元数据引用。当前会话 IR 只有 `Success/Error`；持久化和真实工具落地前必须扩展为上述状态，或在 `Error` 上增加稳定的 `error_code`。工具侧只提供完整输出、摘要和 artifact 引用；最终进入上下文的压缩策略由 [上下文工程设计](./context-engineering.md) 的 `ContextPolicy` 统一决定。

### 6.1 工作区工具（Capability / Sandbox）

| 工具 | 参数 | 结果 | 风险 | 审批 |
|---|---|---|---|---|
| `list_dir` | `path?`, `recursive?`, `max_depth?`, `include_hidden?` | 目录项列表 | 低 | 自动允许 |
| `read_file` | `path`, `offset?`, `limit?` | 文本、`sha256`、是否截断 | 低 | 自动允许 |
| `stat_path` | `path` | 类型、大小、mtime、hash? | 低 | 自动允许 |
| `write_file` | `path`, `content`, `mode=create/overwrite`, `expected_sha256?` | 前后 hash、字节数 | 中 | 询问 |
| `edit_file` | `path`, `old_text`, `new_text`, `expected_sha256?` | 前后 hash、替换次数 | 中 | 询问 |
| `apply_patch` | `patch`, `expected_hashes?` | 变更摘要、前后 hash | 中 | 询问 |
| `create_dir` | `path`, `recursive?` | 创建结果 | 中 | 询问 |
| `copy_path` | `from`, `to`, `overwrite?` | 变更摘要 | 中 | 询问 |
| `move_path` | `from`, `to`, `overwrite?` | 变更摘要 | 中 | 询问 |
| `delete_path` | `path`, `recursive?`, `permanent?` | 删除/回收站结果 | 高 | 询问 |
| `find_files` | `pattern`, `path?`, `max_results?` | 路径列表 | 低 | 自动允许 |
| `search_text` | `query`, `path?`, `glob?`, `max_results?`, `context_lines?` | 匹配和上下文 | 低 | 自动允许 |

工作区语义：

1. 所有路径先规范化为 workspace-relative canonical path；拒绝 `..`、绝对路径越界和 symlink 逃逸。
2. `write_file(mode=create)` 在文件已存在时失败；`overwrite` 需要审批并记录旧 hash。
3. `edit_file` 用 `old_text` 精确匹配；未找到或多处匹配时失败，除非显式允许 `replace_all`。
4. `apply_patch` 第一版可后置；如果实现，必须支持冲突检测和逐文件 hash。
5. 复制/移动只允许 workspace 内；目标存在时默认失败，`overwrite=true` 才覆盖。
6. 删除默认进入 workspace 内回收站；`permanent=true` 需要额外审批。
7. 大文件读取默认限制字节数和行数；二进制文件返回元数据或 artifact，不把原始字节塞进上下文。
8. 每次写操作产生 `FileChange`，记录路径、操作、旧 hash、新 hash、diff artifact 引用。
9. 写入优先原子替换；冲突用 `expected_sha256` 做前置条件。

### 6.2 终端工具（Capability / LocalProcess）

| 工具 | 参数 | 结果 | 说明 |
|---|---|---|---|
| `run_command` | `command`, `cwd?`, `timeout_ms?`, `env?`, `on_timeout=kill/detach`, `max_output_bytes?` | 退出码、stdout/stderr 摘要、截断标志、`process_id?` | 短命令同步执行；超时默认 kill，`detach` 时转后台并返回 handle |
| `start_process` | `command`, `cwd?`, `env?`, `output_limit_bytes?` | `process_id` | 直接后台运行 |
| `read_process_output` | `process_id`, `cursor?`, `max_bytes?` | 输出块、`next_cursor`、`eof` | 增量读取，cursor 单调递增 |
| `wait_process` | `process_id`, `timeout_ms?` | 进程状态、退出码、输出摘要 | 不忙等；超时返回当前状态 |
| `kill_process` | `process_id`, `force?` | 最终状态 | 先 SIGTERM，宽限期后 SIGKILL，清理进程树 |
| `list_processes` | `session_id?` | 进程列表 | 仅返回当前会话可见进程 |

终端语义：

1. 第一版 `command` 是字符串，通过系统 shell 执行；`cwd` 必须在 workspace 内。
2. 环境变量使用 allowlist；网络、可写路径和资源限制由 SandboxPolicy 决定。
3. `run_command` 的 `timeout_ms` 到期后默认 kill；`on_timeout=detach` 时返回 `process_id`，由进程管理工具继续管理。
4. `start_process` 立即返回 handle，适合下载、编译、训练等长任务。
5. 完整 stdout/stderr 落 artifact；上下文只拿摘要、尾部输出和引用。
6. 进程输出使用有界缓冲；`read_process_output` 用 cursor 读取，避免重复。
7. 进程属于创建它的 `session_id`；其他会话不能读取或终止。
8. 恢复时：进程仍存活且身份匹配则重新附着；否则标记 `Unknown`，不自动重启写命令。
9. 所有命令执行记录命令行、cwd、开始/结束时间、退出码、输出摘要和副作用引用。

### 6.3 Web 检索（Capability / RemoteApi）

| 工具 | 参数 | 结果 | 说明 |
|---|---|---|---|
| `web_search` | `query`, `max_results?`, `recency_days?`, `include_domains?`, `exclude_domains?` | `results[]`: title、url、snippet、published_at? | 第一版接 Tavily |
| `web_fetch` | `url`, `max_bytes?` | 正文、content_type、final_url | 预留，是否第一版实现待定 |

Web 语义：

1. 定义 `WebSearchProvider` 端口，Tavily 只是第一个适配器；Agent 不直接依赖 Tavily 类型。
2. API key 来自配置/密钥服务，不进入事件、日志或模型上下文。
3. 结果规范化、去重、限制条数；每条结果保留 URL，便于引用。
4. 请求和响应记录为 artifact 或录制记录，支持评估回放。
5. 默认只读、低风险；隐私模式或企业策略可改为询问/拒绝。
6. `web_search` 不负责抓取页面正文；需要时再引入 `web_fetch`。

### 6.4 `ask_user`（Orchestration）

```text
ask_user {
  question: string,
  options?: [{ id, label, description? }],
  multi_select?: bool,
  allow_custom?: bool,
  allow_supplement?: bool,
  timeout_ms?: number
}
```

```text
result {
  status: answered | unavailable | timed_out | cancelled,
  selected_option_ids?: string[],
  custom_text?: string,
  supplement?: string
}
```

规则：

1. 没有 `options` 时是自由文本问答；有 `options` 时至少一个选项，选项 id 唯一。
2. `multi_select=false` 时最多选择一个选项；`allow_custom` 允许用户输入自定义选项。
3. `allow_supplement` 允许用户在选项之外补充说明。
4. 同一 `AgentSession` 同时最多一个 pending question。
5. 提问期间当前 turn 挂起，但仍可处理取消、超时和 checkpoint；不能发起新的 LLM 请求。
6. 非交互模式立即返回 `unavailable`，由 Agent 决定是否继续或中止。
7. 交互模式默认等待用户回答；如果设置 `timeout_ms`，超时返回 `timed_out`。
8. 恢复时 pending question 必须重新询问，不能自动沿用旧答案。
9. `ask_user` 不是审批；高风险操作必须走 `Approval`。
10. 用户回答写入 `AgentSession` 的工具结果和 pending question 状态，不直接改计划或记忆。

### 6.5 Plan Step CRUD（Orchestration）

| 工具 | 参数 | 结果 | 说明 |
|---|---|---|---|
| `plan_create` | `steps: [{ title, detail? }]` | `plan_id`、步骤列表 | 创建计划；已有计划时失败，需先 `plan_clear` |
| `plan_update` | `step_id`, `status?`, `title?`, `detail?`, `expected_version?` | 更新后的步骤 | 状态转移必须合法 |
| `plan_clear` | 无 | 清空结果 | 只清空计划，不删除消息和历史 |

规则：

1. Plan 属于 `AgentSession`，生命周期与会话一致；不单独建聚合。
2. `PlanStep` 状态：`Pending → InProgress → Completed / Blocked / Cancelled`。
3. 第一版最多一个 `InProgress`；步骤按 position 顺序执行，允许阻塞和取消。
4. 步骤 id、position 唯一；标题和详情有长度上限。
5. `plan_update` 必须使用合法状态转移；终态不能再变。
6. `plan_clear` 不删除历史消息、不删除记忆、不影响工具副作用账本。
7. Plan 更新与事件追加在 `AgentSession` 同一事务中完成。
8. Context Engineering 在组装上下文时注入计划摘要；大计划只注入当前步骤和摘要。

### 6.6 长期记忆 CRUD（Orchestration）

| 工具 | 参数 | 结果 | 说明 |
|---|---|---|---|
| `memory_write` | `layer`, `key`, `content`, `kind?`, `tags?`, `mode=create/update/upsert`, `expected_version?` | MemoryEntry 摘要 | 写入或更新 |
| `memory_read` | `layer`, `key` | MemoryEntry | 精确读取 |
| `memory_search` | `query`, `layers?`, `tags?`, `limit?` | MemoryEntry 摘要列表 | 检索 |
| `memory_delete` | `layer`, `key`, `expected_version?` | 删除结果 | 删除并更新索引 |

长期记忆固定为三层：

| 层 | 名称 | 存什么 | 典型内容 |
|---|---|---|---|
| L1 | `Device` | 这台设备长期不会改变的内容 | 用户偏好、设备级安全规则、工具默认行为、身份/环境约束 |
| L2 | `Norm` | 写代码时需要遵守的范式和约束 | 架构原则、语言/框架规范、命名/测试/评审标准、禁止事项 |
| L3 | `Project` | 具体项目内容的延展 | 项目架构、领域术语、关键决策、模块约定、任务背景 |

规则：

1. 三层固定为 `Device`、`Norm`、`Project`，不能把项目知识塞进设备层，也不能把设备级安全规则下放。
2. `Device` 层是设备级长期稳定内容，跨项目生效；`Norm` 层是编码范式/约束，默认跨项目生效；`Project` 层只对当前 workspace 生效。
3. 会话内的短期事实属于 `AgentSession`，不作为长期记忆存储；未来可扩展 `User`、`Team` 维度，但不改变三层语义。
4. `(layer, key)` 唯一；更新使用版本 CAS，避免覆盖并发写入。
5. `memory_write` 支持 create/update/upsert；`expected_version` 用于冲突检测。
6. 写入内容有大小上限；疑似密钥/凭据必须拒绝或脱敏。
7. `memory_delete` 删除条目并更新索引；删除事件保留审计记录。
8. 记忆写入属于编排工具，但 `MemoryEntry` 由 Context Engineering 拥有，使用独立事务；`AgentSession` 只记录工具结果和引用，不保存记忆正文。
9. 记忆读取有两种方式：Context Engineering 自动注入 Top-N，以及 Agent 显式调用 `memory_search` / `memory_read`。
10. `MemoryIndex` 可重建，不是事实来源；检索结果必须带 `memory_id`，便于追溯。
11. 冲突与覆盖规则：
    - `Device` 层的安全/权限/隐私约束是硬约束，低层不能覆盖；
    - 非安全类约定，`Project` 覆盖 `Norm`，`Norm` 覆盖 `Device`；
    - 事实类信息，`Project` 优先于 `Norm` 和 `Device`；
    - 无法判断时不得静默覆盖，使用 `ask_user` 澄清。
12. 注入顺序为 `Device → Norm → Project`；`Device` 常驻但限额，`Norm` 仅在编码任务注入，`Project` 按相关性和最近更新注入，整体受 token 预算限制。
13. 写入策略默认：`Project` 允许 Agent 写入；`Norm` 需要用户显式确认或配置放行；`Device` 默认只允许用户/配置写入，Agent 只能提出建议。

### 6.7 Skill 系统（Orchestration + Capability）

Skill 定位：**Agent 可随时插拔的扩展包**。Skill 不是普通工具，也不是 MCP server；它是能力的组织单位。

| 类型 | 内容 | 激活后发生什么 |
|---|---|---|
| `Functional` | manifest + 可执行代码/配置 | 向当前会话注册能力工具、命令或上下文提供者；外部副作用仍走 `ToolExecution` |
| `MarkdownOnly` | manifest + Markdown 文档 | 把文档注入当前会话的系统/上下文；不注册可执行工具 |

编排工具：

| 工具 | 参数 | 结果 | 说明 |
|---|---|---|---|
| `skill_list` | `filter?`, `include_inactive?` | Skill 摘要列表 | 发现已安装 Skill |
| `skill_read` | `skill_id` | manifest + Markdown 内容 | 读取 Skill 说明 |
| `skill_activate` | `skill_id`, `version?` | 激活结果、贡献的工具列表 | 插入当前会话 |
| `skill_deactivate` | `skill_id` | 停用结果 | 从当前会话移除 |
| `skill_status` | 无 | 当前激活集合 | 查询会话内 Skill |

规则：

1. Skill 安装/发现属于 Capability Extension；激活状态属于 `AgentSession` 的 `ActiveSkillSet`，不采用全局开关。
2. `skill_activate` / `skill_deactivate` 是编排工具，必须由 `AgentActor` 执行并写入会话事务。
3. 只有已安装且可信的 Skill 才能激活；`Functional` Skill 默认要求 `LocalTrusted`，外部来源必须是 `ExternalUntrusted` 并受审批/权限约束。
4. `MarkdownOnly` Skill 激活后由 Context Engineering 注入文档；受 token 预算限制，可只注入摘要和相关章节。
5. `Functional` Skill 贡献的工具必须以 Skill 命名空间注册，例如 `skill.<skill_id>.<tool>`；工具调用仍按能力工具进入 `ToolExecution`。
6. Functional Skill 如需贡献编排工具，必须在本侧进程内执行并通过 AgentActor 校验；绝不能通过 MCP 暴露。
7. 停用 Skill 只影响当前会话的可见工具和上下文，不删除历史调用和副作用账本。
8. Skill 的 manifest 必须声明版本、权限、提供的工具/命令/上下文；激活失败不能破坏已有会话状态。
9. Skill 不能静默提升权限；审批策略仍由本地 Safety 决定。
10. 恢复会话时恢复 `ActiveSkillSet`；如果 Skill 已被卸载，标记缺失并等待用户处理。

### 6.8 MCP 系统（管理面 Orchestration，工具面 Capability）

MCP 只把“连接和发现”作为编排操作；连接成功后，MCP 工具进入普通工具目录，**与内置能力工具平级**。

| 平面 | 工具 | 分类 | 说明 |
|---|---|---|---|
| 管理面 | `mcp_list_servers` | Orchestration | 列出已配置/已连接 server |
| 管理面 | `mcp_connect` | Orchestration | 连接外部 MCP server，握手并发现工具 |
| 管理面 | `mcp_disconnect` | Orchestration | 断开连接，移除对应 MCP 工具 |
| 管理面 | `mcp_list_tools` | Orchestration | 列出 server 暴露的工具和风险元数据 |
| 工具面 | 连接后发现的 MCP 工具 | Capability | 以普通 `ToolDescriptor` 注册，与文件/终端/Web 工具同级 |

规则：

1. `mcp_connect` 成功后，发现到的工具直接注册进同一个 `ToolRegistry`，`kind = Capability`、`backend = Mcp`、`source = Mcp`；它们和内置能力工具使用同一个 `ToolExecutor`、同一个 `ToolExecution`、同一套审批和结果格式。
2. MCP 工具不设独立执行通道、独立结果类型或独立审批路径；`backend/source/trust` 只是元数据，用于风险判断和审计，不改变工具层级。
3. `mcp_disconnect` 从 `ToolRegistry` 移除对应工具；历史 `ToolExecution` 和事件保留。
4. `McpServerConnection` 由 Capability Extension 拥有；连接成功后工具进入全局工具目录。单 Agent 默认全部可见；多 Agent 或受限会话通过 `AgentToolProfile` 过滤，不再引入 MCP 专属绑定。
5. MCP annotations 只是提示，缺失时按可能破坏性处理；本地策略始终兜底。
6. 不同 server 的同名工具必须命名空间隔离，例如 `mcp.<server>.<tool>`；命名空间只是避免冲突，不代表特殊层级。
7. 编排工具永远不通过 MCP 暴露；MCP 不能修改 `AgentSession`、Plan、Memory 或 Approval。
8. 连接失败、握手失败、工具发现失败只影响当前连接，不终止 Agent；已有工具保持不变。
9. `mcp_connect` 不自动授予高风险工具调用权限；调用时仍逐次审批。
10. `mcp_disconnect` 只影响后续可见性，不取消已经发出的调用；未完成调用按超时/取消策略返回，必要时由 Agent 等待或取消。
11. 连接状态属于 Capability Extension；会话恢复时重新连接并注册工具，不能恢复一个已失效的远程调用。

### 6.9 多 Agent 工具（Future）

多 Agent 是业务的一部分，第一版不实现。工具名和边界先冻结在 [多 Agent 协作设计](./multi-agent-system.md)：

| 工具 | 分类 | 说明 |
|---|---|---|
| `spawn_subagent` | Orchestration | 创建独立 `state_id` 的子 Agent，默认只读工具 profile |
| `wait_subagent` | Orchestration | 等待子 Agent 完成并取回摘要 + artifact |
| `cancel_subagent` | Orchestration | 取消子 Agent，级联清理其 pending 和进程 |
| `list_subagents` | Orchestration | 列出父子 Agent 和状态 |
| `send_agent_message` | Orchestration | 向子/父 Agent 发送有 hop 限制的消息 |

这些工具不进入 v1 默认可见集合；设计见专门文档。

### 6.10 代码智能 LSP（Capability / ReadOnly）

LSP 工具用于先定位、再读少量文件，避免为了排查错误通读整个项目。详细模型见 [代码智能与 LSP 支持设计](./lsp-system.md)。

| 工具 | 参数 | 结果 | 说明 |
|---|---|---|---|
| `lsp_diagnostics` | `path?`, `severity?`, `limit?` | diagnostics[] + 文件/版本 | 文件或工作区诊断 |
| `lsp_definition` | `path`, `line`, `column` | locations[] | 定义位置 |
| `lsp_references` | `path`, `line`, `column`, `include_declaration?` | locations[] | 引用位置 |
| `lsp_hover` | `path`, `line`, `column` | 类型/文档 + range | 悬停信息 |
| `lsp_document_symbols` | `path` | symbol tree | 文件结构 |
| `lsp_workspace_symbols` | `query`, `limit?` | symbols[] | 工作区符号 |
| `lsp_code_actions` | `path`, `range`, `kinds?` | code actions[] | 只查询不应用 |
| `lsp_status` | `path?` | server 状态 | 只读状态视图 |

规则：

1. LSP 工具是普通能力工具，`backend = Lsp`，默认只读、自动允许；与文件/终端/Web/MCP 工具平级。
2. 位置参数对 Agent 使用 1-based line/column；适配器统一转换为 LSP 的 0-based UTF-16。
3. 首次 LSP 查询可按配置自动启动可信 server；Agent 不能安装或运行未配置的 server。
4. 文件修改后必须同步 LSP 文档或使诊断过期；不能返回旧版本诊断。
5. 第一版不提供格式化、重命名、应用 code action 或写文件。
6. LSP 结果进入 Context Engineering 压缩；大结果落 artifact。
7. LSP 失败是 observation，可降级到编译/测试/手动读取。

## 7. 战术设计：聚合与实体

### 7.1 AgentSession

在现有 `AgentState` 基础上扩展为聚合根：

```rust
pub struct AgentSession {
    pub id: AgentSessionId,
    pub parent_id: Option<AgentSessionId>,
    pub version: u64,
    pub last_sequence: Sequence,
    pub status: AgentStatus,
    pub messages: Vec<Message>,
    pub turn: TurnState,
    pub budget: Budget,
    pub plan: Plan,
    pub pending_question: Option<PendingQuestion>,
    pub pending_tool_calls: BTreeMap<CallId, PendingToolCall>,
    pub pending_approvals: BTreeMap<ApprovalId, PendingApproval>,
    pub active_skills: BTreeSet<SkillId>,
    pub subagent_group: Option<AgentGroupId>, // 多 Agent 预留
}
```

拥有的内容：

- Plan 和 PlanStep；
- PendingQuestion；
- PendingToolCall；
- PendingApproval；
- ActiveSkillSet（Skill 激活绑定）；
- 工具结果记录（作为消息和事件，不保存大输出）。

不拥有：

- 文件内容、命令输出全文、进程句柄、记忆正文、ToolExecution 状态；
- Skill 包内容、MCP 连接本身、子 Agent 的内部状态。

关键不变量：

1. `state_id` 与事件 scope 一致；`version` 和 `last_sequence` 单调递增。
2. 同一时刻最多一个 in-flight LLM 请求。
3. 每个 tool call 恰好一个 result，result 必须匹配 pending call。
4. 有 pending tool call/approval/question 时不能插入新的 user/system 消息，除非显式排队。
5. 高风险能力工具执行前必须有 approved 决策。
6. 完成时不能有 pending LLM/tool/approval/question。
7. Plan 状态转移合法；最多一个 `InProgress` 步骤。
8. 同一会话最多一个 pending question。
9. 编排工具不能进入外部 ToolExecutor，也不能通过 MCP 暴露。
10. 大型工具输出只保存摘要和 artifact 引用。
11. 只有已安装且可信的 Skill 才能进入 `ActiveSkillSet`；停用后不再出现在工具目录。
12. MCP 工具只能来自 `Connected` 的 server；连接断开时从工具目录移除，但不回滚历史。
13. 子 Agent 的 `parent_id` 必须指向存在的父会话；父子关系不得成环。

### 7.2 Plan / PlanStep

```rust
pub struct Plan {
    pub plan_id: PlanId,
    pub version: u64,
    pub steps: Vec<PlanStep>,
}

pub struct PlanStep {
    pub step_id: StepId,
    pub position: u32,
    pub title: String,
    pub detail: Option<String>,
    pub status: StepStatus,
    pub updated_at: Timestamp,
}

pub enum StepStatus {
    Pending,
    InProgress,
    Completed,
    Blocked,
    Cancelled,
}
```

- Plan 是 `AgentSession` 内的实体集合，不单独建聚合。
- `plan_create` 创建计划；已有计划时失败，需先 `plan_clear`，避免误覆盖。
- `plan_update` 只能做合法状态转移；终态不可逆。
- `plan_clear` 清空计划并产生事件，不删除历史。

### 7.3 PendingQuestion

```rust
pub struct PendingQuestion {
    pub question_id: QuestionId,
    pub call_id: CallId,
    pub prompt: String,
    pub options: Vec<QuestionOption>,
    pub multi_select: bool,
    pub allow_custom: bool,
    pub allow_supplement: bool,
    pub state: QuestionState,
    pub expires_at: Option<Timestamp>,
}

pub enum QuestionState {
    Pending,
    Answered,
    TimedOut,
    Cancelled,
    Unavailable,
}
```

- 属于 `AgentSession`；一次只允许一个 pending question。
- `ask_user` 工具调用产生 pending question；用户回答事件驱动状态转移。
- 回答结果必须引用合法 option；自定义/补充内容按 flag 校验。
- 恢复时重新询问；不能自动使用旧答案。

### 7.4 PendingToolCall

```rust
pub struct PendingToolCall {
    pub call_id: CallId,
    pub tool_name: ToolName,
    pub kind: ToolKind,
    pub args_hash: ArgsHash,
    pub state: PendingToolState,
}

pub enum PendingToolState {
    Requested,
    WaitingApproval,
    Executing,
    Completed,
    Failed,
    Denied,
    Cancelled,
    TimedOut,
    Unknown,
}
```

- 能力工具在等待审批/执行时进入 `AgentSession`；编排工具通常同步完成，只有 `ask_user` 和需要异步 I/O 的记忆写入会短暂挂起。
- `args_hash` 用于审批绑定和 TOCTOU 校验。
- 结果事件必须带 `call_id` 和 `correlation_id`。

### 7.5 ToolExecution（能力工具账本）

```rust
pub struct ToolExecution {
    pub execution_id: ToolExecutionId,
    pub session_id: AgentSessionId,
    pub call_id: CallId,
    pub tool_name: ToolName,
    pub kind: ToolKind, // 只允许 Capability
    pub idempotency_key: IdempotencyKey,
    pub input_hash: ContentHash,
    pub state: ToolExecutionState,
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
    pub output_ref: Option<ArtifactRef>,
    pub side_effect_ref: Option<SideEffectRef>,
    pub process_ref: Option<ProcessId>,
    pub error: Option<ToolError>,
}

pub enum ToolExecutionState {
    Started,
    Succeeded,
    Failed,
    Denied,
    Cancelled,
    TimedOut,
    Unknown,
}
```

不变量：

1. 只记录能力工具；编排工具不产生 `ToolExecution`。
2. `(session_id, call_id)` 唯一；重试复用同一个 `idempotency_key`。
3. 写操作必须先记录 `Started`，再执行副作用。
4. 只能从 `Started` 转移到终态；终态不可变。
5. 大输出截断并落 artifact；事件只放摘要和引用。
6. 文件、命令、Web 请求都记录输入 hash、输出引用和错误。
7. 工具执行不得直接修改 `AgentSession`。
8. 审批拒绝不创建 `ToolExecution`，只产生 `Denied` 的 `ToolResult`；`ToolExecution.Denied` 仅用于执行器在执行阶段被策略拒绝（如路径逃逸、沙箱拒绝）。

### 7.6 ProcessExecution（终端进程）

```rust
pub struct ProcessExecution {
    pub process_id: ProcessId,
    pub session_id: AgentSessionId,
    pub start_call_id: CallId,
    pub command: String,
    pub cwd: WorkspacePath,
    pub env_hash: ContentHash,
    pub state: ProcessState,
    pub pid: Option<u32>,
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
    pub exit_code: Option<i32>,
    pub output_ref: Option<ArtifactRef>,
    pub output_cursor: u64,
}

pub enum ProcessState {
    Starting,
    Running,
    Exited,
    Failed,
    TimedOut,
    Killed,
    Unknown,
}
```

不变量：

1. 一次 `start_process` 或 detach 的 `run_command` 恰好创建一个 `ProcessExecution`；普通短命令只创建 `ToolExecution`，不创建 `ProcessExecution`。
2. 只有创建它的 `session_id` 可以读取输出、等待或终止。
3. 只有 `Running` 可以 `kill`；终态不可变。
4. `output_cursor` 单调递增；读取输出不重复、不跳过。
5. 完整输出落 artifact；上下文只拿摘要。
6. 取消/超时必须清理整个进程树。
7. 恢复时只能重新附着身份匹配的存活进程，否则标记 `Unknown`。

### 7.7 MemoryEntry（长期记忆）

```rust
pub struct MemoryEntry {
    pub memory_id: MemoryId,
    pub layer: MemoryLayer,
    pub key: MemoryKey,
    pub content: String,
    pub tags: Vec<String>,
    pub kind: MemoryKind,
    pub version: u64,
    pub source: MemorySource,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

pub enum MemoryLayer {
    Device(DeviceId),              // L1：设备级长期稳定内容
    Norm,                          // L2：编码范式/约束，跨项目生效
    Project(WorkspaceId),          // L3：具体项目内容
}

pub enum MemoryKind {
    Preference,     // 用户/Agent 偏好
    SafetyRule,     // 设备级安全/权限/隐私约束
    CodingNorm,     // 语言/框架/架构/测试规范
    ProjectFact,    // 项目事实
    Convention,     // 项目约定
    Decision,       // 关键决策
    Note,           // 其他
}

pub enum MemorySource {
    UserExplicit,
    AgentInferred,
    Imported,
}
```

不变量：

1. `(layer, key)` 唯一；`Project` 必须绑定 workspace。
2. 更新使用版本 CAS；旧版本写入失败。
3. 内容大小、标签数量和 key 长度有上限。
4. 疑似密钥/凭据拒绝写入。
5. 删除后索引同步更新；删除事件保留审计。
6. `MemoryIndex` 可重建，不是事实来源。
7. 记忆写入与 `AgentSession` 事务分离；`AgentSession` 只保存工具结果和 `memory_id` 引用。
8. `Device` 层的 `SafetyRule` 不可被 `Norm` 或 `Project` 覆盖；其他冲突按 `Project > Norm > Device` 处理。
9. `Norm` 层默认跨项目生效；项目特殊规范写入 `Project` 层并使用 `MemoryKind::Convention`。
10. 同一 key 在不同层可以并存，但检索结果必须带 `layer`，Agent 不得把不同层的事实静默合并。

### 7.8 Approval（引用）

审批聚合继续按 [完整 DDD 分析](./ddd-analysis.md) 的 `Approval` 设计：

- 只作用于能力工具；
- 绑定 `approval_id`、`call_id`、`args_hash`；
- 执行前重新计算 args hash，防 TOCTOU；
- 恢复时 pending approval 重新询问；
- 超时/EOF 默认拒绝；
- 编排工具不走审批 UI，由 `AgentActor` 校验。

### 7.9 ToolRegistry / ToolRouter

- `ToolRegistry` 是工具目录，不是聚合根；注册项是 `ToolDescriptor`。
- `ToolRouter` 是应用服务：
  1. 校验工具名和参数 schema；
  2. 按 `kind` 分流；
  3. 能力工具交给 `ToolExecutor`，由 `ToolExecutor` 创建 `ToolExecution` 并执行；
  4. 编排工具交给 `AgentActor`；
  5. 未知工具/非法参数生成错误结果，不执行。
- 注册不变量：名称唯一、schema 必须存在、编排工具不得标记为 MCP 可导出、后端能力必须匹配 kind。
- LLM 工具列表不是全量目录，而是 `ToolRegistry` 按当前会话的 `ActiveSkillSet`、`AgentToolProfile` 和连接状态过滤后的可见集合；未激活 Skill 和未连接 MCP 工具不能出现在上下文中。

### 7.10 Skill 模型

```rust
pub struct SkillManifest {
    pub skill_id: SkillId,
    pub version: u32,
    pub kind: SkillKind,
    pub description: String,
    pub permissions: Vec<SkillPermission>,
    pub tools: Vec<ToolDescriptor>,
    pub commands: Vec<CommandDescriptor>,
    pub context_providers: Vec<ContextProviderRef>,
    pub markdown_ref: Option<ArtifactRef>,
}

pub struct SkillActivation {
    pub skill_id: SkillId,
    pub version: u32,
    pub activated_at: Timestamp,
    pub contributed_tools: Vec<ToolName>,
}
```

不变量：

1. `SkillManifest` 属于 Capability Extension；`SkillActivation` 属于当前 `AgentSession`。
2. 激活/停用必须幂等；重复激活返回已有绑定，不重复注册工具。
3. `MarkdownOnly` Skill 不产生可执行工具；只产生上下文注入和 `skill_read` 内容。
4. `Functional` Skill 的工具名必须命名空间化；与已有工具冲突时拒绝激活。
5. 只有已安装且可信的 Skill 能激活；卸载已激活 Skill 时标记缺失状态，不静默替换。
6. Skill 权限不能超过 manifest 声明；本地 Safety 策略始终可以收紧。
7. 激活状态随会话 checkpoint 恢复；Skill 包本身不进入 `AgentSession`。

### 7.11 MCP 模型

```rust
pub struct McpServerConnection {
    pub server_id: McpServerId,
    pub name: String,
    pub endpoint: String,
    pub state: McpServerState,
    pub trust: TrustLevel,
    pub tools: Vec<ToolDescriptor>,
    pub last_error: Option<String>,
}
```

不变量：

1. `McpServerConnection` 属于 Capability Extension；连接成功后，`tools` 中的工具直接注册进同一个 `ToolRegistry`，与普通能力工具平级。
2. 只有 `Connected` 状态的 server 才能贡献工具；连接断开时从工具目录移除，但不回滚历史调用。
3. MCP 工具使用与普通工具相同的 `ToolDescriptor`、`ToolExecutor`、`ToolExecution`、审批和结果格式；`backend = Mcp`、`source = Mcp` 只是元数据。
4. MCP annotations 只是提示；缺失或不可信时按可能破坏性处理。
5. 不同 server 的同名工具必须命名空间化；工具列表变化产生 `McpToolsChanged` 事件。
6. 连接管理是编排工具；MCP 工具调用是能力工具，二者不能混淆。
7. 编排工具永远不通过 MCP 暴露；MCP 不能直接修改 `AgentSession`。

### 7.12 多 Agent 模型（Future）

多 Agent 的聚合和状态机放在 [多 Agent 协作设计](./multi-agent-system.md)。本文只冻结边界：

- `AgentGroup` 属于 Collaboration，是父子关系和配额的事务边界；
- 每个子 Agent 仍是独立 `AgentSession`，由自己的 Actor 单写；
- 父子之间只通过 `AgentMessage` 和 `SubagentResult` 交互；
- `spawn_subagent` / `wait_subagent` / `cancel_subagent` 是编排工具；
- 子 Agent 默认使用只读工具 profile，不写 workspace、不写记忆、不执行变更命令。

### 7.13 状态所有权

| 状态 | Owner | 事务边界 |
|---|---|---|
| AgentSession / Plan / PendingQuestion / ActiveSkillSet | Agent Orchestration | `agent_states` + `agent_events` + outbox 同事务 |
| ToolExecution | Workspace & Tooling | `tool_executions` 事务 |
| ProcessExecution | Workspace & Tooling | `processes` 事务 |
| LspServerInstance / LspDocument / DiagnosticsSnapshot | Code Intelligence | 内存状态 + `lsp_servers` / 可重建诊断缓存 |
| FileChange | Workspace & Tooling | 与 ToolExecution 同事务或追加账本 |
| MemoryEntry | Context Engineering | `memory_entries` 事务 |
| Approval | Safety & Approval | `approvals` 事务 |
| SkillManifest / McpServerConnection | Capability Extension | `skills` / `mcp_connections` 事务 |
| AgentGroup / AgentMessage | Collaboration | `agent_groups` / `agent_messages` 事务 |
| Artifact | Persistence | artifact store |
| ToolDescriptor | Capability Extension / ToolRegistry | 启动时加载；动态注册需事件 |

## 8. 状态机

### 8.1 能力工具调用

```text
LLM tool_call
  -> 校验 descriptor / schema
  -> unknown tool 或非法参数: 生成 Error ToolResult，不执行
  -> 需要审批:
       PendingApproval -> ApprovalRequested
       -> Approved: Executing
       -> Denied/Expired: Denied ToolResult
  -> 不需要审批: Executing
  -> ToolExecutionStarted
  -> Succeeded / Failed / TimedOut / Cancelled / Unknown
  -> ToolResultRecorded
  -> AgentSession 继续
```

### 8.2 编排工具调用

```text
LLM orchestration tool_call
  -> AgentActor 校验并应用
  -> plan_*: 直接修改 AgentSession，产生 ToolResult
  -> ask_user: 创建 PendingQuestion，挂起 turn，等待回答
  -> memory_*: 发出 Memory Effect，由 Context Engineering 执行
       -> 成功/失败事件 -> AgentActor 记录 ToolResult
  -> 任何编排工具都不进入 ToolExecutor
```

### 8.3 ToolExecution

```text
Started -> Succeeded
Started -> Failed
Started -> Denied
Started -> Cancelled
Started -> TimedOut
Started -> Unknown
```

终态不可再转移。

### 8.4 ProcessExecution

```text
Starting -> Running
Running -> Exited
Running -> Failed
Running -> TimedOut
Running -> Killed
Starting/Running -> Unknown（恢复时无法确认）
```

### 8.5 PlanStep

```text
Pending -> InProgress
Pending -> Cancelled
InProgress -> Completed
InProgress -> Blocked
InProgress -> Cancelled
Blocked -> InProgress
Blocked -> Cancelled
Completed / Cancelled = 终态
```

### 8.6 UserQuestion

```text
Pending -> Answered
Pending -> TimedOut
Pending -> Cancelled
Pending -> Unavailable
```

恢复时 `Pending` 重新询问；不能自动转为 `Answered`。

### 8.7 Skill 激活

```text
Installed -> Active
Active -> Inactive
Active -> Missing（Skill 被卸载但会话仍引用）
```

激活/停用幂等；`Missing` 需要用户处理，不能自动替换为同名 Skill。

### 8.8 MCP 连接

```text
Disconnected -> Connecting -> Connected
Connecting -> Failed
Connected -> Disconnected
Connected -> Failed
```

`Connected` 才能向工具目录贡献工具；断开后对应工具被移除。工具列表变化不改变连接状态，只产生 `McpToolsChanged`。

### 8.9 Subagent（Future）

```text
Requested -> Started -> Completed
Requested -> Cancelled
Started -> Failed
Started -> Cancelled
```

详见 [多 Agent 协作设计](./multi-agent-system.md)。

### 8.10 LSP Server

```text
Stopped -> Starting -> Running
Starting -> Failed
Running -> Stopping -> Stopped
Running -> Failed
Failed -> Starting（重试）
```

诊断缓存状态：`Missing -> Current -> Stale -> Current`。详见 [代码智能与 LSP 支持设计](./lsp-system.md)。

## 9. 命令与事件目录

### 9.1 命令

| 命令 | 发起方 | 目标 | 说明 |
|---|---|---|---|
| `SubmitUserMessage` | 用户/CLI | AgentSession | 提交任务或追加输入 |
| `StartTurn` | Agent | AgentSession | 开始新一轮 |
| `RequestLlmCompletion` | Agent | AgentSession | 请求模型补全 |
| `RecordLlmCompletion` | Model Gateway | AgentSession | 记录模型响应 |
| `ExecuteToolCalls` | Agent | ToolRouter | 按 kind 分流执行 |
| `RecordToolResult` | Tooling/Agent | AgentSession | 记录工具结果 |
| `AskUser` | Agent | AgentSession | 创建 pending question |
| `AnswerUserQuestion` | 用户/CLI | AgentSession | 回答用户问题 |
| `CreatePlan` | Agent | AgentSession | 创建计划 |
| `UpdatePlanStep` | Agent | AgentSession | 更新步骤 |
| `ClearPlan` | Agent | AgentSession | 清空计划 |
| `WriteMemory` | Agent | MemoryStore | 创建/更新三层记忆 |
| `DeleteMemory` | Agent | MemoryStore | 删除记忆 |
| `SearchMemory` | Agent/Context | MemoryStore | 按层检索记忆 |
| `ActivateSkill` | Agent | AgentSession + Capability Extension | 激活 Skill |
| `DeactivateSkill` | Agent | AgentSession + Capability Extension | 停用 Skill |
| `ConnectMcpServer` | Agent | Capability Extension | 连接 MCP server |
| `DisconnectMcpServer` | Agent | Capability Extension | 断开 MCP server |
| `StartLspServer` | Agent/LSP Manager | Code Intelligence | 按需启动语言服务器 |
| `StopLspServer` | Agent/LSP Manager | Code Intelligence | 停止语言服务器 |
| `SyncLspDocument` | LSP Manager | Code Intelligence | 文件变更后同步文档 |
| `SpawnSubagent` | Agent | Collaboration | 创建子 Agent（Future） |
| `WaitSubagent` | Agent | Collaboration | 等待子 Agent（Future） |
| `CancelSubagent` | Agent | Collaboration | 取消子 Agent（Future） |
| `SendAgentMessage` | Agent | Collaboration | 发送 Agent 消息（Future） |
| `StartProcess` | Agent | ProcessManager | 启动后台进程 |
| `ReadProcessOutput` | Agent | ProcessManager | 增量读取输出 |
| `WaitProcess` | Agent | ProcessManager | 等待进程结束 |
| `KillProcess` | Agent | ProcessManager | 终止进程 |
| `RequestApproval` | Agent | Approval | 请求审批 |
| `ResolveApproval` | 用户/策略 | Approval | 批准/拒绝/过期 |
| `CancelAgent` | 用户/系统 | AgentSession | 取消并合成失败结果 |
| `ResumeFromCheckpoint` | 用户/系统 | AgentSession | 恢复会话 |

### 9.2 领域/集成事件

事件名使用稳定字符串和版本；内部领域事件可以更细，集成事件只暴露稳定契约。

| 事件 | 产生方 | 稳定名称 |
|---|---|---|
| ToolCallRequested | AgentSession | `theta.tool.call_requested.v1` |
| ToolExecutionStarted | ToolExecution | `theta.tool.execution_started.v1` |
| ToolExecutionSucceeded | ToolExecution | `theta.tool.execution_succeeded.v1` |
| ToolExecutionFailed | ToolExecution | `theta.tool.execution_failed.v1` |
| ToolExecutionDenied | ToolExecution | `theta.tool.execution_denied.v1` |
| ToolExecutionCancelled | ToolExecution | `theta.tool.execution_cancelled.v1` |
| ToolExecutionTimedOut | ToolExecution | `theta.tool.execution_timed_out.v1` |
| ToolExecutionMarkedUnknown | ToolExecution | `theta.tool.execution_marked_unknown.v1` |
| ToolResultRecorded | AgentSession | `theta.tool.result_recorded.v1` |
| ToolRegistered | ToolRegistry | `theta.tool.registered.v1` |
| ProcessStarted | ProcessExecution | `theta.process.started.v1` |
| ProcessExited | ProcessExecution | `theta.process.exited.v1` |
| ProcessTimedOut | ProcessExecution | `theta.process.timed_out.v1` |
| ProcessKilled | ProcessExecution | `theta.process.killed.v1` |
| FileChanged | Workspace | `theta.workspace.file_changed.v1` |
| FileChangeRejected | Workspace | `theta.workspace.file_change_rejected.v1` |
| LspServerStarted | Code Intelligence | `theta.lsp.server_started.v1` |
| LspServerStopped | Code Intelligence | `theta.lsp.server_stopped.v1` |
| LspServerFailed | Code Intelligence | `theta.lsp.server_failed.v1` |
| LspDiagnosticsUpdated | Code Intelligence | `theta.lsp.diagnostics_updated.v1` |
| LspDiagnosticsStale | Code Intelligence | `theta.lsp.diagnostics_stale.v1` |
| UserQuestionAsked | AgentSession | `theta.agent.question_asked.v1` |
| UserQuestionAnswered | AgentSession | `theta.agent.question_answered.v1` |
| UserQuestionTimedOut | AgentSession | `theta.agent.question_timed_out.v1` |
| UserQuestionCancelled | AgentSession | `theta.agent.question_cancelled.v1` |
| PlanCreated | AgentSession | `theta.agent.plan_created.v1` |
| PlanStepUpdated | AgentSession | `theta.agent.plan_step_updated.v1` |
| PlanCleared | AgentSession | `theta.agent.plan_cleared.v1` |
| MemoryEntryWritten | Context Engineering | `theta.memory.entry_written.v1` |
| MemoryEntryUpdated | Context Engineering | `theta.memory.entry_updated.v1` |
| MemoryEntryDeleted | Context Engineering | `theta.memory.entry_deleted.v1` |
| MemorySearchPerformed | Context Engineering | `theta.memory.search_performed.v1` |
| SkillActivated | AgentSession | `theta.skill.activated.v1` |
| SkillDeactivated | AgentSession | `theta.skill.deactivated.v1` |
| SkillActivationFailed | Capability Extension | `theta.skill.activation_failed.v1` |
| McpConnected | Capability Extension | `theta.mcp.connected.v1` |
| McpDisconnected | Capability Extension | `theta.mcp.disconnected.v1` |
| McpConnectionFailed | Capability Extension | `theta.mcp.connection_failed.v1` |
| McpToolsChanged | Capability Extension | `theta.mcp.tools_changed.v1` |
| SubagentSpawned | Collaboration | `theta.collaboration.subagent_spawned.v1` |
| SubagentCompleted | Collaboration | `theta.collaboration.subagent_completed.v1` |
| SubagentFailed | Collaboration | `theta.collaboration.subagent_failed.v1` |
| SubagentCancelled | Collaboration | `theta.collaboration.subagent_cancelled.v1` |
| AgentMessageSent | Collaboration | `theta.collaboration.message_sent.v1` |
| AgentMessageReceived | Collaboration | `theta.collaboration.message_received.v1` |

事件规则：

1. 所有请求/响应事件必须带 `correlation_id`；工具结果必须带 `call_id`。
2. 同一 `AgentSession` 的事件按 `(state_id, sequence)` 排序。
3. 消费方按 `event_id` 幂等；重复投递忽略。
4. 大输出只放 artifact 引用；事件 payload 不携带完整文件/命令输出。
5. 领域事件不直接暴露内部聚合结构；集成事件使用稳定 schema 和版本。

## 10. 策略与不变量

### 10.1 审批策略

| 操作 | 默认策略 |
|---|---|
| `list_dir`、`read_file`、`stat_path`、`find_files`、`search_text` | 自动允许 |
| workspace 内 `write_file` / `edit_file` / `apply_patch` / `create_dir` / `copy_path` / `move_path` | 询问 |
| workspace 外写路径 | 默认拒绝 |
| `delete_path` | 询问；永久删除额外确认 |
| `run_command` / `start_process` | 询问 + 沙箱；只读白名单可自动允许 |
| `read_process_output` / `wait_process` / `list_processes` | 自动允许 |
| `kill_process` | 自动允许（只能操作本会话进程） |
| `web_search` | 自动允许；隐私模式可改为询问/拒绝 |
| `web_fetch` | 待定，默认询问 |
| `skill_list` / `skill_read` / `skill_status` | 自动允许 |
| `skill_activate` / `skill_deactivate` | 编排校验；Functional Skill 首次激活需要用户确认或配置放行 |
| `mcp_list_servers` / `mcp_list_tools` | 自动允许 |
| `mcp_connect` / `mcp_disconnect` | 编排校验；连接外部 server 需要用户确认或配置放行 |
| MCP 工具（连接后与普通能力工具平级） | 按工具风险走同一套审批；`ExternalUntrusted` 默认询问 |
| LSP 查询（diagnostics/definition/references/hover/symbols/code actions/status） | 自动允许（只读） |
| 启动 LSP server | 仅配置中可信的 server；未配置/不可信默认拒绝 |
| 多 Agent 工具 | 编排校验；子 Agent 只读 profile，不继承高风险审批 |
| 编排工具（`ask_user`/plan/memory） | 不走审批 UI；由 AgentActor 和 MemoryPolicy 校验 |
| 非交互模式 | 需要审批的操作默认拒绝；只读自动允许 |

### 10.2 工具执行不变量

1. 一个 tool call 恰好一个 result。
2. 结果必须匹配已知且未完成的 call。
3. 未知工具、非法参数不执行，直接返回错误观测。
4. 高风险能力工具必须先审批；审批绑定参数 hash。
5. 能力工具执行不直接修改 `AgentSession`，只通过结果事件回传。
6. 编排工具必须由 `AgentActor` 处理；不能注册为 MCP 工具。
7. 工具失败是 observation，不是系统崩溃；基础设施错误才终止 run。
8. 取消时为所有 pending calls 合成结果，保证上下文配对完整。
9. 大输出必须截断并保存 artifact。
10. 工具执行必须幂等；重试复用同一个 `idempotency_key`。

### 10.3 文件/目录规则

1. 路径必须位于 workspace 内，防止 symlink 逃逸。
2. 写入优先原子替换；记录旧/新 hash。
3. 编辑使用前置 hash 或精确文本匹配，检测冲突。
4. 删除默认进回收站；永久删除需要审批和审计。
5. 大文件、二进制内容使用 artifact 引用。
6. 复制/移动不得跨出 workspace；目标冲突默认失败。
7. 搜索默认遵守 `.gitignore`；可配置是否包含隐藏文件。

### 10.4 终端规则

1. 命令必须在沙箱或受限环境执行。
2. 限制 cwd、环境变量、可写路径和网络。
3. 设置超时、输出上限，取消时清理整个进程树。
4. 长任务必须有 process handle；不能静默阻塞。
5. 后台进程属于会话，恢复时重新附着或标记 `Unknown`。
6. 高风险命令需要审批或显式白名单。
7. 记录命令行、cwd、退出码、输出摘要和副作用引用。

### 10.5 记忆规则

1. `(layer, key)` 唯一；写入/更新使用版本 CAS。
2. 内容有大小上限；疑似密钥拒绝写入。
3. 自动注入有 token 预算；超出时按层优先级/相关性裁剪。
4. 记忆检索结果必须带 `memory_id` 和 `layer`，便于追溯。
5. 删除同步更新索引；索引可重建。
6. `AgentSession` 不保存记忆正文，只保存工具结果和引用。
7. `Device` 层默认只允许用户/配置写入；`Norm` 层需要显式确认或配置放行；`Project` 层允许 Agent 写入。
8. `Device.SafetyRule` 不能被低层覆盖；非安全冲突按 `Project > Norm > Device` 解析，无法判断时 `ask_user`。
9. `Norm` 层默认跨项目生效；项目特殊规范写 `Project` 层并使用 `MemoryKind::Convention`。

### 10.6 计划规则

1. 计划属于会话；最多一个 `InProgress` 步骤。
2. 状态转移合法；终态不可逆。
3. 计划更新与事件追加同事务。
4. `plan_clear` 不删除历史、不删除记忆。
5. 计划摘要进入上下文；大计划只注入当前步骤和摘要。

### 10.7 用户提问规则

1. 一次只允许一个 pending question。
2. 回答必须引用合法选项；自定义/补充按 flag 校验。
3. 提问期间挂起当前 turn，不发起新 LLM 请求。
4. 非交互模式返回 `unavailable`；超时返回 `timed_out`。
5. 恢复时重新询问，不能自动沿用旧答案。
6. `ask_user` 不能用于审批。

### 10.8 Skill 规则

1. 激活状态属于会话，不采用全局开关；同一 Skill 可被多个会话独立激活。
2. 只有已安装、版本匹配且可信的 Skill 能激活；外部来源默认 `ExternalUntrusted`。
3. Functional Skill 提供的工具必须命名空间化，并走能力工具执行账本。
4. MarkdownOnly Skill 只注入上下文，不注册可执行工具。
5. Skill 不能静默提升权限；审批仍由本地 Safety 决定。
6. 停用 Skill 只移除当前会话可见能力，不删除历史调用和副作用记录。
7. 恢复时恢复 `ActiveSkillSet`；缺失 Skill 标记 `Missing`，不自动替换。

### 10.9 MCP 规则

1. MCP 连接/发现/启停是编排工具；连接后的 MCP 工具是普通能力工具，与内置工具平级。
2. MCP 工具必须通过 `ToolExecutor` 和 `ToolExecution`，不得绕过审批和副作用账本。
3. `McpServerConnection` 可跨会话复用；连接成功后工具进入同一个 `ToolRegistry`，受限会话通过 `AgentToolProfile` 过滤可见性。
4. MCP annotations 只是提示；缺失时按可能破坏性处理。
5. 不同 server 的同名工具必须命名空间化，但这不改变工具层级。
6. 连接断开只移除工具，不回滚历史，不修改 AgentSession 历史。
7. 编排工具永远不通过 MCP 暴露。

### 10.10 多 Agent 规则（Future）

1. 父子 Agent 不共享可变 AgentSession；父 Agent 只通过消息和结果事件影响子 Agent。
2. 子 Agent 默认只读：允许文件读、列目录、检索、Web、记忆读；禁止写文件、写记忆、变更命令。
3. 子 Agent 默认不能 `ask_user`，避免多个 Agent 同时占用用户输入。
4. 每个子 Agent 有独立 `state_id`、预算、turn 和工具可见集合。
5. 父 Agent 取消时级联取消子 Agent 及其 pending 调用和进程。
6. 子 Agent 结果以摘要 + artifact 引用返回，不把完整轨迹塞进父上下文。
7. 父子关系不得成环；消息有 hop 上限和大小上限。

## 11. 事务、一致性与恢复

### 11.1 事务边界

原则：一个事务只修改一个聚合。

| 操作 | 事务 |
|---|---|
| Plan/AskUser/工具结果记录 | `AgentSession` + `agent_events` + outbox 同事务 |
| 能力工具执行 | `ToolExecution` 事务；副作用账本同事务 |
| 文件修改 | `ToolExecution` + `FileChange` 同事务（或追加账本） |
| 后台进程 | `ProcessExecution` 事务 |
| 记忆写入/删除 | `MemoryEntry` 事务 |
| Skill 激活/停用 | `AgentSession` 事务（ActiveSkillSet）+ Skill 事件 |
| MCP 连接/断开 | `McpServerConnection` 事务；工具注册/移除走 ToolRegistry 事件 |
| MCP 工具调用 | `ToolExecution` 事务 |
| LSP server/文档状态 | Code Intelligence 内存状态 + 事件；LSP 工具调用记 `ToolExecution` |
| 子 Agent 创建/取消 | `AgentGroup` 事务；子 `AgentSession` 独立事务 |
| 审批 | `Approval` 事务 |

### 11.2 能力工具调用流程

```text
AgentActor
  -> 记录 assistant tool_call
  -> ToolRouter 校验 descriptor/schema
  -> 需要审批: ApprovalRequested -> ApprovalResolved
  -> ToolCallRequested
  -> ToolExecutor 创建 ToolExecution(Started)
  -> 执行文件/命令/Web
  -> ToolExecution(Succeeded/Failed/...)
  -> ToolResultRecorded
  -> AgentSession 继续下一轮
```

### 11.3 编排工具调用流程

```text
AgentActor
  -> 记录 assistant tool_call
  -> ToolRouter 判定 Orchestration
  -> plan_*: 直接修改 AgentSession，同事务记录 ToolResult
  -> ask_user: 创建 PendingQuestion，挂起 turn
       -> 用户回答 -> AgentSession 更新 -> ToolResult
  -> memory_*: 发出 Memory Effect
       -> Context Engineering 独立事务写入/搜索
       -> 结果事件 -> AgentActor 记录 ToolResult
  -> skill_*: 修改 AgentSession.ActiveSkillSet
       -> Capability Extension 提供/撤销工具描述
       -> MarkdownOnly 文档交给 Context Engineering 注入
  -> mcp_*: Capability Extension 连接/发现
       -> 把发现的工具注册为普通 Capability ToolDescriptor
       -> 与内置工具共用 ToolRegistry / ToolExecutor / 审批
```

### 11.4 幂等

- 能力工具：`(session_id, call_id)` 唯一；重试复用 same `idempotency_key`。
- 进程操作：`kill_process` 幂等；读取输出用 cursor 保证不重复。
- 记忆写入：`call_id` + `expected_version` 防重复和冲突。
- Skill 激活/停用：`(session_id, skill_id, version)` 幂等。
- MCP 连接：`server_id + endpoint` 幂等；重复 connect 返回已有连接。
- 子 Agent：`spawn` 使用幂等键，重复请求返回同一子 Agent。
- 事件消费：`event_id` 去重；重复投递不重复应用。

### 11.5 恢复

- `PendingApproval`：重新询问，不能自动批准。
- `PendingQuestion`：重新询问，不能自动使用旧答案。
- `ToolExecution(Started)`：写操作标记 `Unknown`；只读工具可按策略重试。
- `ProcessExecution(Running)`：身份匹配则重新附着，否则标记 `Unknown`。
- `run_command` 超时未决：标记 `Unknown`，不盲目重跑写命令。
- Plan 和记忆：从各自持久化状态恢复；不依赖重放副作用。
- `ActiveSkillSet`：恢复绑定；Skill 缺失时标记 `Missing`，不自动替换。
- MCP 工具：恢复时重新连接并注册；server 不可达时工具不可见，不自动重试危险调用。
- 子 Agent：恢复父子关系；未完成的子 Agent 按 checkpoint 恢复或标记 `Unknown`，父 Agent 可取消。

## 12. 代码落地建议

```text
src/domain/
  agent/
    session.rs        # AgentSession 聚合
    plan.rs           # Plan / PlanStep
    question.rs       # PendingQuestion / UserQuestion
    pending.rs        # PendingToolCall / PendingApproval
  tooling/
    descriptor.rs     # ToolDescriptor / ToolKind / ToolAccess / ToolBackend
    registry.rs       # ToolRegistry
    execution.rs      # ToolExecution
    process.rs        # ProcessExecution
    policy.rs         # 路径/命令/审批策略
    events.rs
  workspace/
    path.rs           # WorkspacePath
    change.rs         # FileChange
    operations.rs     # 文件/目录领域服务
  context/
    memory.rs         # MemoryEntry / MemoryLayer / MemoryKind
    search.rs         # MemorySearch / 分层注入
  extension/
    skill.rs          # SkillManifest / SkillKind / SkillActivation
    mcp.rs            # McpServerConnection / MCP ToolDescriptor 注册
  code_intelligence/
    server.rs         # LspServerInstance
    document.rs       # LspDocument
    diagnostic.rs     # DiagnosticsSnapshot
    config.rs         # LspServerConfig
  collaboration/
    group.rs          # AgentGroup / AgentMessage / SubagentSpec
    events.rs
  shared/
    ids.rs
    artifact.rs

src/application/
  agent/
    tool_router.rs    # 按 kind 分流
    orchestration.rs  # plan / ask_user / memory / skill / mcp 编排
  tooling/
    executor.rs       # 能力工具执行器
    process_manager.rs
    memory_service.rs
  extension/
    skill_service.rs
    mcp_manager.rs
  code_intelligence/
    lsp_manager.rs
    lsp_service.rs
  collaboration/
    supervisor.rs     # Future

src/ports/
  workspace.rs
  process.rs
  web_search.rs
  memory.rs
  skill_loader.rs
  mcp_client.rs
  lsp_client.rs
  approval_ui.rs
  artifact.rs

src/infrastructure/
  fs.rs
  process.rs
  web/tavily.rs
  memory.rs
  skills/
  mcp/
  lsp/
  persistence/
```

与当前代码的差距：

| 当前 | 目标 |
|---|---|
| `AgentState` 只有 `context`、`inputs_batch` | 扩展为 `AgentSession`，加入 plan、pending question、pending tool calls、budget、version |
| `ToolResultStatus` 已扩展 6 值 | 持久化前验证 genai 有损映射和旧数据迁移 |
| `ToolCallHandler` 已改 per-call | 已保证一调用一结果，混合成功/失败有测试覆盖 |
| `ToolExecutor` 只返回 String | 返回 `ToolOutput`，支持 artifact、状态、元数据 |
| 无 ToolRegistry | 增加 descriptor、schema、策略、路由 |
| 无真实工具 | 按本文目录实现文件、终端、Web、编排工具 |
| 无持久化账本 | 增加 `tool_executions`、`processes`、`memory_entries`、outbox |
| 无 Skill/MCP | 增加 SkillCatalog、McpServerConnection，以及 MCP 工具到普通 ToolRegistry 的注册 |
| 无 LSP | 增加 Code Intelligence、LspServerInstance、诊断缓存和 LSP 工具 |
| 无多 Agent | 增加 AgentGroup、AgentMessage、Supervisor 和只读子 Agent profile（后置） |
| 无三层记忆 | `MemoryScope` 改为 `MemoryLayer`，实现 Device/Norm/Project 和冲突规则 |

## 13. 演进顺序

1. 冻结术语、ToolDescriptor、ToolKind/Access/Backend、命令和事件名。
2. 扩展 `AgentSession`：plan、pending question、pending tool calls、version。
3. 实现 `ToolRegistry` + `ToolRouter` + 参数校验。
4. 实现编排工具：`plan_*`、`ask_user`。
5. 实现工作区只读工具：`list_dir`、`read_file`、`stat_path`、`find_files`、`search_text`。
6. 实现工作区写工具：`write_file`、`edit_file`、`create_dir`、`copy_path`、`move_path`、`delete_path`，接入审批和 FileChange。
7. 实现短命令 `run_command`，再实现 `start_process`/输出/等待/终止。
8. 接入 Tavily `web_search`，保留 provider 端口。
9. 实现三层长期记忆 `memory_*`，接入 Context Engineering、分层注入和冲突规则。
10. 实现 Skill 系统：Catalog、ActiveSkillSet、Markdown 注入、Functional 工具注册。
11. 实现 MCP 管理面：连接/发现；MCP 工具注册进普通 ToolRegistry，与内置能力工具平级执行。
12. 实现 Code Intelligence：LSP server、文档同步、诊断、定义/引用/符号，与普通能力工具平级；可与迭代 2 的只读工具阶段并行。
13. 接入 SQLite、事件日志、outbox、artifact、恢复流程。
14. 补齐测试矩阵：审批、超时、取消、恢复、幂等、路径逃逸、进程树、记忆冲突、Skill 缺失、MCP 断开、LSP 过期诊断。
15. 最后实现多 Agent：AgentGroup、Supervisor、只读子 Agent、消息和结果汇总。

## 14. 待决策

| 编号 | 问题 | 当前建议 |
|---|---|---|
| T1 | `ToolResultStatus` 是否扩展为 Denied/Cancelled/TimedOut/Unknown？ | 是，在持久化前扩展 |
| T2 | 文件更新是否同时需要 `edit_file` 和 `apply_patch`？ | v1 先 `write_file` + `edit_file`，patch 后续 |
| T3 | 删除是否默认进回收站？ | 是；永久删除需额外审批 |
| T4 | 终端命令用字符串 shell 还是 argv？ | v1 字符串 + shell；后续支持 argv |
| T5 | `run_command` 超时默认 kill 还是 detach？ | 默认 kill；`on_timeout=detach` 显式转后台 |
| T6 | 后台进程恢复策略？ | 存活且身份匹配则重新附着，否则 Unknown |
| T7 | `web_search` 是否自动允许？ | 默认自动允许；隐私模式可收紧 |
| T8 | 是否第一版实现 `web_fetch`？ | 先只做 `web_search`，fetch 预留 |
| T9 | 长期记忆固定三层 Device/Norm/Project 是否确认？ | 是；不引入第四层，User/Team 作为未来维度 |
| T10 | 三层记忆的写入权限？ | Device 用户/配置写；Norm 需确认/配置；Project Agent 可写 |
| T11 | 多工具调用是否并行？ | v1 顺序执行；结果按 call_id 关联，后续再并行 |
| T12 | 计划是否允许多个 InProgress？ | 第一版不允许 |
| T13 | `ask_user` 默认是否超时？ | 交互模式默认不超时；可配置 timeout |
| T14 | Skill 激活是会话级还是全局？ | 会话级，写入 AgentSession.ActiveSkillSet |
| T15 | Functional Skill 激活是否需要用户确认？ | 首次激活需要确认或配置放行 |
| T16 | Markdown Skill 如何注入？ | 默认摘要 + 按需章节；受 token 预算 |
| T17 | MCP 管理面与工具面是否按本文拆分？ | 是：连接/发现是编排，连接后工具与普通工具平级 |
| T18 | MCP 工具是否单独建模？ | 否：进入同一 ToolRegistry，使用同一执行/审批/账本；profile 只做可见性过滤 |
| T19 | 子 Agent 是否允许嵌套/并行？ | 第一版不嵌套，最多 4 个并行；只读 profile |
| T20 | 子 Agent 能否 ask_user/执行只读命令？ | 默认不能 ask_user；命令默认禁止，后续白名单 |
| T21 | LSP 工具是否按普通能力工具接入？ | 是；只读、`backend = Lsp`，详见 `lsp-system.md` L1–L12 |

## 15. 与现有文档的差异

1. `docs/agent-architecture.md` 已有 `ToolKind`、`ToolBackend`、`ToolDescriptor`；本文补充 `ToolAccess`、`ExecutionMode`、`DataScope`、`ToolSource`、`TrustLevel` 和完整工具目录。
2. `docs/minimal-react-agent.md` 第一版不包含 plan、记忆、多 Agent；本文按用户要求把 plan、ask_user、三层记忆纳入设计，并把多 Agent 作为业务的一部分建模；实现顺序仍分阶段，不要求一次全部落地。
3. `docs/ddd-analysis.md` 的 `ToolExecution`、`Approval`、`Checkpoint` 边界与本文一致；本文把 ProcessExecution、MemoryEntry、Skill/MCP 连接和 AgentGroup 独立成账本/聚合，但 MCP 工具本身与普通能力工具平级。
4. `ToolCallHandler` 已于 2026-12-04 对齐为 per-call 结果，一调用一结果；混合成功/失败有测试覆盖。
5. `ToolResultStatus` 已扩展为 6 值；持久化前仍需验证 genai 边界有损映射和旧数据迁移。
6. 多 Agent 已完成业务建模，但第一版不实现；设计见 `docs/multi-agent-system.md`。
7. Skill 和 MCP 都区分“管理层”和“工具面”：管理层是编排工具；连接后的 MCP 工具与普通能力工具平级，统一走 `ToolExecution`。
8. Skill 激活状态已改为会话级 `ActiveSkillSet`，与 `agent-architecture.md` 的旧描述对齐并更新。
9. LSP 已作为代码智能能力纳入工具目录：只读、与普通能力工具平级，详细模型见 `docs/lsp-system.md`。

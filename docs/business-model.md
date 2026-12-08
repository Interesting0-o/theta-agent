# theta 业务分析建模（对账整合版）

状态：重构期基准模型，2026-12-04。
方法：以 [ddd-analysis.md](./ddd-analysis.md)（2026-12-03）为主线骨架，逐条对账四份子系统 DDD 建模稿（[tool-system.md](./tool-system.md)、[context-engineering.md](./context-engineering.md)、[lsp-system.md](./lsp-system.md)、[multi-agent-system.md](./multi-agent-system.md)）及其余设计文档与真实代码，分歧处按下列优先级裁决，并将每处裁决登记在 [第 6 节](#6-对账裁决记录)。

裁决优先级：

1. **文档 > 代码**：代码进度落后于文档时，以文档为准（唯一例外见 8.1：D13/D14 会话 IR 已落地，代码与文档一致）。
2. **子系统建模稿 > 全局分析**：在其所属主题内，tool-system / context-engineering / lsp-system / multi-agent-system 四稿比 ddd-analysis 更具体、更新，以其为准。
3. **已拍板决策 > 旧倾向**：`decisions-20261204.md` 覆盖 `open-decisions.md` 中对应的旧“倾向”。
4. **无法从文档裁决的**：明确标注为未决问题，不擅自发明。

事实来源：`README.md`、`docs/`全部文档（含本索引，2026-12-04）、`src/`与`tests/`现状扫描（2026-12-04）。

本文的定位：

- **冻结**：统一术语、限界上下文、聚合形态、状态机、不变量、命令/事件目录与稳定名称。
- **不复制**：工具参数明细见 tool-system §6，压缩策略见 context-engineering §6，多 Agent 细节见 multi-agent-system §3–10；本文只保留裁决后的规范形态。
- **登记**：所有跨文档分歧的裁决依据集中在第 6 节；未决问题集中在第 7 节。

---

## 0. 结论摘要

theta 的业务本质不是"聊天"，而是：

> 把开发者的自然语言意图，转化为对代码工作区的可验证、可审计、可恢复的变更。

重构期的四大基石决策（继承 ddd-analysis 最终结论，经对账后全部成立）：

1. **`AgentSession` 是唯一的业务核心聚合根**，承载状态机、pending（LLM/工具/审批/问询）、budget、version 与核心不变量。
2. **Tooling、Approval、Continuity 是独立支撑上下文**，各自拥有账本与生命周期，不直接修改 `AgentSession`。
3. **Command / Domain Event / Integration Event 三分**，持久化前冻结稳定事件名与版本。
4. **事务 + 事件日志 + outbox + 幂等消费**保证状态与发布一致性，在此基础上再实现恢复与评估。

对账新增的两项修订（详见第 6 节 A-01、A-02）：

- `AgentSession` 的规范形态以 tool-system §7.1 为主体，回补 ddd-analysis 的 `pending_llm` 与 `workspace` 字段。
- `AgentStatus` 状态机需要补一个**问询态** `WaitingUser`（U-1 已 accepted），因为 tool-system 引入了 `ask_user`/`PendingQuestion`，但 ddd-analysis 与 minimal-react-agent 的状态机均无对应状态。

---

## 1. 业务本质与业务能力

### 1.1 业务全景

```text
用户意图
  -> 理解代码库
  -> 规划（显式 Plan）
  -> 调用工具执行变更（能力工具 / 编排工具）
  -> 观察结果（一调用一结果）
  -> 迭代（ReAct 循环）
  -> 交付

横向保障：安全审批（控制面）、上下文工程（派生面）、状态恢复（连续性）、审计评估
```

### 1.2 业务能力清单（合并版）

| 业务能力 | 业务结果 | 主要参与者 | 归属上下文 |
|---|---|---|---|
| Agent 会话与决策循环 | 有状态、有 pending、有预算的任务执行 | AgentActor（单写者）、用户 | Agent Orchestration |
| 显式计划管理 | Agent 维护可更新的步骤计划 | Agent、AgentSession | Agent Orchestration |
| 用户澄清（ask_user） | 拿不准时向用户结构化提问并得到回答 | Agent、用户、CLI | Agent Orchestration + Interaction |
| 上下文动态组装 | 每次请求按预算压缩、排序、组装上下文 | ContextAssembler 等 | Context Engineering |
| 长期记忆（三层） | 设备层/范式层/项目层知识的存取与注入 | MemoryRetriever | Context Engineering（Memory 子域） |
| 工作区操作 | 文件/目录被安全地读取与变更 | ToolExecutor、PathPolicy | Workspace & Tooling |
| 终端执行 | 短命令同步执行，长任务可后台管理 | ProcessManager | Workspace & Tooling |
| Web 检索 | 获得可引用的外部资料 | WebSearchProvider | Capability Extension → Workspace & Tooling |
| 代码智能（LSP） | 通过诊断/定义/引用/符号减少通读文件 | LspManager | Code Intelligence |
| 工具治理 | 注册、发现、校验、路由、审计 | ToolRegistry、Safety | Workspace & Tooling |
| 安全审批 | 高风险操作的显式控制面决策 | Approval、Policy | Safety & Approval |
| 连续性 | checkpoint、恢复、副作用账本 | RecoveryPlanner | Continuity & Evaluation |
| 评估 | 隔离环境中的可复现衡量 | ReplayEngine、Grader | Continuity & Evaluation |
| Skill 扩展 | 功能性/Markdown 型 Skill 按会话激活 | SkillCatalog、ActiveSkillSet | Capability Extension + Agent Orchestration |
| MCP 扩展 | 外部 MCP 服务连接后以普通能力工具调用 | McpServerConnection、同一 ToolRegistry | Capability Extension + Workspace & Tooling |
| Command 系统 | `init/build/run` 等请求/响应型操作 | CommandRegistry | Capability Extension |
| 多 Agent 协作 | 父 Agent 委派只读子 Agent 调研并汇总 | Supervisor、AgentGroup | Collaboration（实现后置） |

核心业务规则（合并四稿后仍然全局有效的十七条）：

1. 能力工具读写外部世界，必须进入 `ToolExecution` 副作用账本；编排工具只操作 Agent 自有状态/知识/控制流，不进入外部 ToolExecutor。
2. 一个 tool call 恰好一个 result；result 必须匹配已知且未完成的 `call_id`。
3. `ask_user` 是任务澄清，不是审批；审批是安全控制面，两者不能混用。
4. Plan 属于 `AgentSession`；记忆属于 Context Engineering；两者不能互相替代。
5. 长期记忆固定三层（Device/Norm/Project）；`Device.SafetyRule` 是硬约束不可被低层覆盖。
6. Skill 激活是会话级（`ActiveSkillSet`）；MCP 连接成功后其工具与内置能力工具平级，走同一执行账本与审批。
7. 编排工具永远不通过 MCP 暴露；MCP 是部署边界不是安全边界，本地策略兜底。
8. 上下文是派生视图，`AgentSession` 是唯一事实来源；每次 LLM 请求动态组装。
9. tool call/result 必须成对保留或成对删除；压缩确定性、可回放、不静默丢失。
10. 大输出只保存摘要和 artifact 引用，不进入上下文和聚合。
11. 恢复时：pending approval/question 重新询问；写操作 `Started` 无结果标记 `Unknown`，不盲目重试。
12. 审批绑定 `approval_id + call_id + args_hash`，执行前重新校验 hash（防 TOCTOU）；超时/EOF 默认拒绝。
13. 工具失败是 observation，不是系统崩溃；基础设施错误才终止 run。
14. 事件总线 at-least-once；消费方按 `event_id` 幂等；持久化事件用稳定名称+版本，禁止 `type_name`。
15. 一个事务只修改一个聚合；聚合保存、事件追加、outbox 同事务；先提交再发布；effect 提交后执行。
16. 多 Agent 不共享可变 AgentSession；子 Agent 默认只读、不能 ask_user、审批不继承（模型已冻结，实现后置）。
17. LSP 是只读代码智能能力，与普通能力工具平级；只使用配置内可信 server，不提供格式化/重命名/应用 code action。

---

## 2. 统一语言

基础术语表以 [ddd-analysis §0.2](./ddd-analysis.md) 为准（约 40 条），命名约定继承其 §0.3：领域事件过去时、命令祈使式、稳定名称带版本、一词一义。以下只登记四份子系统建模稿**新增**的术语（增量术语表）：

| 术语 | 定义 | 归属上下文 |
|---|---|---|
| Plan / PlanStep | AgentSession 内的计划实体集合与有状态步骤，非独立聚合 | Agent Orchestration |
| PendingQuestion / UserQuestion | 一次待回答的结构化用户提问，会话内同时最多一个 | Agent Orchestration |
| MemoryEntry / MemoryLayer / MemoryKind | 长期记忆条目；固定三层 Device/Norm/Project；`(layer, key)` 唯一，版本 CAS | Context Engineering（Memory） |
| ToolAccess / ExecutionMode / DataScope / TrustLevel / ToolSource | 工具的只读/变更、同步/后台、数据作用域、可信级别、来源等独立维度；`ToolKind` 只表达路由边界 | Workspace & Tooling |
| ProcessExecution | 一条被启动的 OS 进程及其生命周期账本，独立于 ToolExecution | Workspace & Tooling |
| FileChange | 一次文件修改的前后 hash、操作与 diff 引用 | Workspace & Tooling |
| LspServerInstance / LspDocument | 一个 workspace+language 的语言服务器实例 / 已同步文档版本 | Code Intelligence |
| DiagnosticsSnapshot / LspLocation / LspSymbol | 文件版本对应的诊断缓存 / 定义/引用位置 / 文件或工作区符号 | Code Intelligence |
| ContextDraft / ContextSegment / SourceRef | 一次组装中的可变草稿；可排序可压缩的片段；上游内容引用 | Context Engineering |
| ContextManifest / OmissionReason / CompressionProfile | 组装来源清单+压缩统计+hash；丢弃原因（禁止静默丢弃）；按工具的压缩策略 | Context Engineering |
| SkillKind（Functional / MarkdownOnly） | 注册可执行物的 Skill / 只注入文档的 Skill | Capability Extension |
| ActiveSkillSet | 当前会话激活的 Skill 集合，属于 AgentSession | Agent Orchestration |
| AgentToolProfile / ReadOnlyProfile | 工具可见集合过滤与只读白名单，只能收窄权限 | Safety & Approval / Collaboration |
| AgentGroup / AgentMember / AgentGroupLimits | 多 Agent 协作的事务边界：成员、父子关系、配额 | Collaboration |
| SubagentSpec / SubagentResult | 创建子 Agent 的任务规格 / 子 Agent 返回的摘要+findings+artifact | Collaboration |
| HopLimit | 消息或委派允许的最大跳数 | Collaboration |
| Artifact / ArtifactRef | 大输出或原始内容的存储引用 | Persistence |

语言冲突的既定裁决（继承 ddd-analysis §0.3，继续有效）：

- `AgentCommand`（业务命令）与 `CommandSystem`（`init/build/run` 扩展命令）分开用词；
- `ToolCall` 不叫 Command；`Checkpoint` 不叫 Snapshot；`Session` 不叫 Context；
- "状态"必须带定语（AgentStatus / ToolExecutionState / ProcessState / ApprovalState / QuestionState / AgentMemberState…）。

---

## 3. 战略设计

### 3.1 子域划分

| 子域 | 类型 | 业务职责 | 投入策略 |
|---|---|---|---|
| Agent 任务编排 | **核心域** | 决策循环、状态机、pending（LLM/工具/审批/问询）、预算、计划、工具路由、完成判断 | 自研，最强建模 |
| 上下文工程 | **核心支撑域** | 动态组装、压缩、预算、记忆注入、来源审计 | 自研，重点投入；可升级为核心域 |
| 工作区与工具 | 支撑域 | 文件/目录、进程、工具注册、执行账本、副作用记录 | 自研 + 复用成熟库 |
| 代码智能 | 支撑域 | LSP server、文档同步、诊断、定义/引用、符号 | 自研薄客户端 + 复用 LSP 协议库 |
| 审批与安全策略 | 支撑域 | 风险分级、审批生命周期、会话授权、工具 profile、非交互策略 | 自研策略 |
| 连续性与评估 | 支撑域 | checkpoint、恢复、录制回放、评估、指标 | 自研核心逻辑；第一版只冻结接口 |
| 能力扩展 | 支撑域 | Web search provider、Skill、MCP 连接、Command 系统 | 薄适配层，协议复用 |
| 多 Agent 协作 | 支撑域（**模型已冻结，实现后置**） | 委派、父子关系、消息路由、结果汇总、配额 | 先冻结模型，后续实现 |
| 运行时投递 | 通用域 | 事件队列、路由、背压、死信、任务生命周期 | 复用现有 runtime |
| 持久化 | 通用域 | 状态、事件日志、outbox、账本、记忆、artifact | SQLite 优先 |
| 模型接入 | 通用域 | 厂商协议、认证、端点、流式 | genai 精确 pin + ACL |
| 交互适配 | 通用域/边缘 | CLI、stdin/stdout、审批 UI、ask_user 提示、非交互模式 | 薄适配 |
| 平台服务 | 通用域 | 配置、密钥、日志、指标、追踪 | 标准库/成熟库 |

### 3.2 限界上下文与状态所有权

| 上下文 | 拥有的状态（聚合/账本） | 不负责 |
|---|---|---|
| **Agent Orchestration**（核心） | AgentSession（含 Plan、PendingQuestion、PendingToolCall、PendingApproval、PendingLlmCall、ActiveSkillSet）、工具结果记录 | 文件/进程执行、审批策略、记忆存储、Skill/MCP 内容、checkpoint 存储 |
| **Context Engineering** | ContextPolicy、CompressionProfile、ContextManifest、记忆缓存；Memory 子域的 MemoryEntry、MemoryIndex | 会话事实、工具执行、模型调用 |
| **Workspace & Tooling** | ToolRegistry、ToolDescriptor、ToolExecution、ProcessExecution、FileChange、WorkspacePath | Agent 决策、审批策略、AgentSession 修改 |
| **Code Intelligence** | LspServerInstance、LspDocument、DiagnosticsSnapshot、LspServerConfig | 文件内容、Agent 决策、上下文压缩 |
| **Safety & Approval** | Approval、PolicyDecision、SessionGrant、AgentToolProfile | 执行工具、修改 AgentSession |
| **Continuity & Evaluation** | Checkpoint（不可变）、Recordings、EvalScenario/EvalRun | 在线 Agent 决策、真实业务副作用 |
| **Capability Extension** | WebSearchProvider 配置、SkillCatalog/SkillManifest、McpServerConnection、动态 ToolDescriptor、CommandRegistry | 执行状态、Agent 会话决策 |
| **Collaboration**（后置） | AgentGroup、AgentMessage、SubagentSpec/Result、配额 | 子 Agent 内部决策、共享可变 AgentSession |
| **Runtime** | 队列、订阅、死信、任务句柄（EventEnvelope） | 业务规则、持久化语义 |
| **Persistence** | agent_states、agent_events、event_outbox、tool_executions、processes、memory_entries、skills、mcp_connections、agent_checkpoints、agent_groups、agent_messages、artifacts、context_manifests | 状态机、审批策略、压缩算法 |
| **Model Gateway** | provider client、认证、模型配置、流式 | 会话状态、审批、工具执行 |
| **Interaction** | 输入队列、输出串行化、ApprovalPrompt、AskUserPrompt | 领域决策 |
| **Platform** | 配置、密钥、日志、指标、追踪 | 业务规则 |
| **Shared Kernel**（会话 IR） | 角色分型 `Message`、`UserPart`/`AssistantPart`、`ToolCall`、`ToolResult`、`ChatRequest`/`ChatResponse`（`CONVERSATION_IR_VERSION = 1`，已落地） | — |

记忆的归属说明（裁决 B-05）：MemoryEntry 的建模与 `memory_*` 工具语义归 Context Engineering；是否把"Memory 存储"独立成第四个存储上下文，保留为未决问题（见 7.2），第一版按 Context Engineering 内部子模块处理。

### 3.3 上下文映射

```text
[Interaction / CLI]
        │ SubmitUserMessage / AnswerUserQuestion / ApprovalDecision
        v
[Agent Orchestration (Core)] ──SessionSnapshot──> [Context Engineering] ──ContextDraft──> [Model Gateway] ──> LLM Providers
   │            │             │
   │            │             ├── Memory CRUD ──> [Context Engineering / Memory]
   │            │             ├── Skill activate ──> [Capability Extension] ──> [Context Engineering]（文档注入）
   │            ├── CapabilityToolCall ──> [Workspace & Tooling]
   │            │                          ├── Workspace Operations（FileChange）
   │            │                          ├── Execution Environment（ProcessExecution）
   │            │                          ├── Code Intelligence（LSP 诊断/定义/引用/符号）
   │            │                          └── Tool Capability（ToolExecution 账本）
   │            ├── ApprovalRequested ──> [Safety & Approval]
   │            └── Checkpoint/Recovery ──> [Continuity & Evaluation]
   │
   └── spawn/wait/cancel/message ──> [Collaboration] ──路由──> [Agent Orchestration: 子 AgentSession]

[Capability Extension] ──ToolDescriptor/SearchProvider/MCP 工具──> [Workspace & Tooling]（同一 ToolRegistry）
[Runtime] [Persistence] [Platform] = 通用支撑，被各上下文使用
[Shared Kernel: 会话 IR] 为 Agent / Context / Model Gateway 提供 Published Language
genai / MCP / CLI 通过各自 ACL（Conformist/防腐层）接入
```

关系模式（与 ddd-analysis §2.4 一致处不再重复，补充四稿细化后的契约）：

| 上游 | 下游 | 关系 | 契约 |
|---|---|---|---|
| Agent Orchestration | Workspace & Tooling | Partnership | `ToolCall` / `ToolResult` / `ToolExecution` 事件 + correlation |
| Agent Orchestration | Safety & Approval | Partnership（控制面） | `ApprovalRequested` / `ApprovalResolved` / `AgentToolProfile` |
| Agent Orchestration | Context Engineering | Customer/Supplier | `SessionSnapshot` / `MemoryCommand` / `MemorySearch` |
| Agent Orchestration | Interaction | Adapter | `AskUserRequested` / `UserQuestionAnswered` |
| Capability Extension | Workspace & Tooling | Customer/Supplier | `ToolDescriptor`（MCP/Skill 工具注册进同一目录） |
| Workspace & Tooling | Code Intelligence | Customer/Supplier | LSP `ToolCall` / 文件变更通知 |
| Code Intelligence | Context Engineering | Published Language | LSP `ToolOutput`（诊断/位置/符号） |
| Collaboration | Agent Orchestration | Customer/Supplier | `SubagentSpec` / `AgentMessage` / `SubagentResult`（后置） |
| Tooling / Capability Extension | Context Engineering | Published Language | `ToolOutput` 摘要 + `ArtifactRef`；Skill 文档注入 |

### 3.4 核心域判定（结论，论证见 ddd-analysis §2.5）

- Agent Orchestration 是核心域：拥有会话状态与决策不变量，复杂度最高、变化最快，其他域可商品化而决策逻辑不能。
- Context Engineering 是核心支撑域：直接决定任务质量，但不拥有会话事实。
- 通用域（Runtime/Persistence/Model Gateway/Interaction/Platform）不承载任何业务规则。

---

## 4. 战术设计（逐上下文，对账后规范形态）

### 4.1 Agent Orchestration（核心域）

#### 聚合根：AgentSession（裁决 A-01 合并形态）

```rust
pub struct AgentSession {
    pub id: AgentSessionId,
    pub parent_id: Option<AgentSessionId>,     // Collaboration 预留
    pub group_id: Option<AgentGroupId>,          // Collaboration 预留
    pub role: AgentRole,                        // Root | Subagent
    pub version: u64,                           // CAS
    pub last_sequence: Sequence,
    pub status: AgentStatus,
    pub workspace: WorkspaceRef,                // 裁决 A-01：回补自 ddd-analysis
    pub messages: Vec<MessageRef>,              // 摘要+引用，大内容走 artifact（不变量）
    pub turn: TurnState,
    pub budget: Budget,
    pub plan: Plan,                             // 裁决 A-03：进入模型（实现可后置）
    pub pending_llm: Option<PendingLlmCall>,    // 裁决 A-01：回补自 ddd-analysis
    pub pending_tools: BTreeMap<CallId, PendingToolCall>,
    pub pending_approvals: BTreeMap<ApprovalId, PendingApproval>,
    pub pending_question: Option<PendingQuestion>,  // tool-system 新增
    pub active_skills: BTreeSet<SkillId>,           // tool-system 新增
    pub subagent_group: Option<AgentGroupId>,       // tool-system 新增
}
```

拥有的内容：Plan/PlanStep、PendingQuestion、PendingToolCall、PendingApproval、PendingLlmCall、ActiveSkillSet、工具结果记录（摘要）。
不拥有：文件内容、命令输出全文、进程句柄、记忆正文、ToolExecution 状态、Skill 包内容、MCP 连接本身、子 Agent 内部状态、checkpoint 内容（只存引用）。

#### 状态机（裁决 A-02 修正版）

```text
Idle
  -> Thinking            用户消息被接受，开始一轮
Thinking
  -> WaitingApproval     工具需要审批
  -> Acting              工具无需审批，直接执行
  -> WaitingUser         ask_user 问询挂起（裁决 A-02 新增）
  -> Done                最终回答完成
  -> Failed              基础设施错误 / 预算耗尽
  -> Cancelled           用户取消
WaitingApproval
  -> Acting              审批通过
  -> Thinking            审批拒绝，生成失败 observation 继续
  -> Failed / Cancelled  超时按策略 / 取消
WaitingUser
  -> Thinking            回答到达；或非交互模式返回 unavailable 由 Agent 继续
  -> Cancelled / Failed  取消 / 超时按配置
Acting
  -> Observing           工具结果返回
  -> Failed / Cancelled
Observing
  -> Thinking            还有下一步
  -> Done
WaitingApproval/WaitingUser/Acting 期间：不能插入新 user/system 消息，不能发起新的 LLM 请求
Done / Failed / Cancelled = 终态（Done 时不得有任何 pending）
```

#### 实体

- `PendingLlmCall`：一次 in-flight 模型请求（不变量：同时最多一个）。
- `PendingToolCall`：`call_id`、`tool_name`、`kind`、`args_hash`、`PendingToolState`（Requested/WaitingApproval/Executing/Completed/Failed/Denied/Cancelled/TimedOut/Unknown）。
- `PendingApproval`：对审批决定的会话内引用（生命周期归 Approval 聚合）。
- `PendingQuestion`：`question_id`、`call_id`、prompt/options/flags、`QuestionState`（Pending/Answered/TimedOut/Cancelled/Unavailable）、`expires_at`。
- `Plan { plan_id, version, steps }` / `PlanStep { step_id, position, title, detail?, StepStatus }`；`StepStatus` 状态机：Pending→InProgress→Completed/Blocked/Cancelled，Blocked→InProgress/Cancelled；第一版最多一个 `InProgress`；终态不可逆。

#### 核心不变量（合并去重后）

1. `state_id` 与事件 scope 一致；`version`/`last_sequence` 单调递增。
2. 同一时刻最多一个 in-flight LLM 请求。
3. 每个 tool call 恰好一个 result，result 必须匹配已知且未完成的 call。
4. 有 pending tool/approval/question 时不能插入新的 user/system 消息（除非显式排队）。
5. 同一会话最多一个 pending question。
6. 高风险能力工具执行前必须有 approved 决策；审批绑定 `approval_id + call_id + args_hash`。
7. 只有合法状态转移才能修改状态；完成时不能有任何 pending。
8. budget、最大步数、超时必须被强制执行。
9. 事件重放幂等；重复 `event_id` 不重复应用。
10. 大型工具输出只保存摘要和 artifact 引用，不进入聚合。
11. 取消时为所有 pending calls 合成失败结果，保证上下文配对完整。
12. 编排工具不能进入外部 ToolExecutor，也不能通过 MCP 暴露。
13. 只有已安装且可信的 Skill 才能进入 `ActiveSkillSet`；停用只影响可见性，不回滚历史。
14. MCP 工具只能来自 `Connected` 的 server；断开移除工具但不回滚历史。
15. 子 Agent 的 `parent_id` 必须指向存在的父会话；父子关系不得成环。

#### 命令（汇总见第 5 节）与策略

策略：`AgentStateMachine`、`CompletionPolicy`、`BudgetPolicy`、`TurnPolicy`、`CancellationPolicy`、`IdempotencyPolicy`。

### 4.2 Context Engineering（核心支撑域）

定位：上下文是派生视图，不是事实来源；每次 LLM 请求动态组装。无传统聚合根，以值对象+领域服务为主。

核心值对象：`ContextRequest`、`ContextDraft`、`ContextSegment`（含 `SourceRef`/`Priority`/`CompressionResult`/`OmissionReason`）、`ContextBudget`、`ContextManifest`、`ContextPolicy`/`CompressionProfile`。

领域服务：`ContextAssembler`、`ContextCompressor`、`TokenEstimator`（第一版近似估算）、`ContextPolicyEvaluator`、`MemoryRetriever`、`PlanInjector`、`SkillContextInjector`、`ContextValidator`、`ContextManifestBuilder`。

硬规则（裁决 B-02）：当前 `AgentActor` 直接组装 `ChatRequest` 的行为必须改为调用 `ContextAssembler`；上下文不是持久化消息列表的直接复制；每次组装产生可审计的 `ContextManifest`（记录 `policy_version`）。

优先级与预算：系统安全规则/设备层安全约束 > 当前用户输入 > pending question/approval/工具配对 > 当前计划 > 近期对话与工具结果 > 记忆 > Skill 文档 > 旧内容；`input + output_reserve <= model_window` 是硬约束；默认预算比例可配置（见 context-engineering §7.4）。

#### Memory 子域（三层长期记忆）

- `MemoryEntry`：`memory_id`、`layer`（Device/Norm/Project）、`key`、`content`、`tags`、`kind`、`version`、`source`；`(layer, key)` 唯一，版本 CAS。
- 写入权限：`Project` Agent 可写；`Norm` 需用户确认或配置放行；`Device` 默认仅用户/配置可写，Agent 只能建议。
- 冲突规则：`Device.SafetyRule` 硬约束；非安全冲突 `Project > Norm > Device`；无法判断时不得静默覆盖，用 `ask_user`。
- 注入顺序 `Device -> Norm -> Project`；检索结果必须带 `memory_id` 和 `layer`；`MemoryIndex` 可重建，不是事实来源。
- 记忆写入与 `AgentSession` 事务分离；`AgentSession` 只记录工具结果和 `memory_id` 引用。

### 4.3 Workspace & Tooling（支撑域）

#### 工具分类模型

`ToolKind`（Capability/Orchestration）只表达路由与一致性边界；风险与审批由独立维度决定：`ToolAccess`（ReadOnly/Mutating）、`ToolBackend`（InProcess/Sandbox/LocalProcess/Lsp/RemoteApi/Mcp）、`ExecutionMode`（Immediate/LongRunning/Background）、`ApprovalMode`（AutoAllow/Ask/Deny）、`DataScope`（None/Workspace/Device/Norm/Project）、`TrustLevel`（Builtin/LocalTrusted/ExternalUntrusted）、`ToolSource`（Builtin/Skill/Mcp）。

`ToolDescriptor` 是只读元数据；执行状态在 `ToolExecution`。`ToolRegistry` 是目录不是聚合根；`ToolRouter` 是应用服务：校验 schema → 按 kind 分流 → Capability 交 `ToolExecutor`（创建 `ToolExecution` 并执行），Orchestration 交 `AgentActor`；未知工具/非法参数生成 Error 结果不执行。LLM 可见工具列表 = `ToolRegistry` 按 `ActiveSkillSet`、`AgentToolProfile`、连接状态过滤后的集合。

工具目录（12 个工作区工具 + 6 个终端工具 + 2 个 Web 工具 + 8 个 LSP 代码智能工具 + 编排工具 ask_user/plan_*/memory_*/skill_*/mcp_* 与后置 subagent 工具）：完整参数与语义见 tool-system §6、lsp-system §5。

#### 聚合/账本

**ToolExecution**（能力工具副作用账本，裁决 A-04 六态状态机）：

```text
Started -> Succeeded | Failed | Denied | Cancelled | TimedOut | Unknown   （终态不可变）
```

- 只记录能力工具；编排工具不产生 `ToolExecution`。
- `(session_id, call_id)` 唯一；重试复用同一 `idempotency_key`。
- 写操作先记录 `Started` 再执行副作用。
- 审批拒绝**不创建** `ToolExecution`，只产生 `Denied` 的 `ToolResult`；`ToolExecution.Denied` 仅用于执行器在执行阶段被策略拒绝（路径逃逸、沙箱拒绝）。（裁决 A-04 细化，依据 tool-system §7.5 不变量 8）

**ProcessExecution**（终端进程账本，裁决 A-04 新增）：`Starting → Running → Exited/Failed/TimedOut/Killed`；`Starting/Running → Unknown`（恢复无法确认）。进程属于创建它的 `session_id`；`output_cursor` 单调递增；取消清理进程树；恢复时身份匹配重新附着，否则 Unknown。

**FileChange**：路径、操作、旧 hash、新 hash、diff artifact 引用；与 `ToolExecution` 同事务或追加账本。

#### 工作区/终端规则要点

路径不得越出 workspace（防 symlink 逃逸）；写入优先原子替换 + `expected_sha256` 前置条件；删除默认进回收站，永久删除额外审批；命令必须沙箱/受限执行，cwd 在 workspace 内，env 用 allowlist，超时默认 kill（`on_timeout=detach` 显式转后台）；Web 检索只读、记录 provider 与结果支持回放。

### 4.4 Safety & Approval（支撑域）

聚合根 `Approval`：`id`、`session_id`、`call_id`、`args_hash`、`risk`、`state`、`expires_at`。值对象：`ApprovalDecision`（ApprovedOnce/ApprovedForSession/Denied/Cancelled/Expired）、`RiskLevel`、`SessionGrant`（作用域限定 `state_id`）、`AgentToolProfile`。

领域服务：`RiskAssessor`、`ApprovalPolicy`（工具元数据+路径+命令+MCP 信任级别）、`ArgsHasher`、`SessionGrantPolicy`、`NonInteractivePolicy`（非交互默认拒绝）。

第一版审批策略（tool-system §10.1 与 open-decisions D10 候选策略一致）：只读自动允许；workspace 内写/删除询问；workspace 外写默认拒绝；命令询问+沙箱；`web_search` 自动允许（隐私模式可收紧）；编排工具不走审批 UI，由 AgentActor/MemoryPolicy 校验；MCP 工具按风险走同一套审批，`ExternalUntrusted` 默认询问；非交互模式默认拒绝需要审批的操作。

不变量：执行前重新计算 args hash；重复 `ApprovalResolved` 幂等；超时/EOF 默认拒绝；恢复时 pending approval 重新询问；MCP 缺失 annotations 按可能破坏性处理；审批只作用于能力工具。

### 4.5 Continuity & Evaluation（支撑域）

聚合根 `Checkpoint`（不可变，只追加）：`id`、`session_id`、`parent_checkpoint_id`、`sequence`、`kind`（Runtime/Safety/Evaluation/Branch/Context/GlobalEpoch）、`workspace_ref`、`config_ref`、`recordings_ref`、`side_effects_ref`、`last_event_hash`。

领域服务：`CheckpointPolicy`（turn 边界、危险操作前、最终回答/退出前）、`WorkspaceSnapshotter`、`RecoveryPlanner`（重试/等待/人工确认）、`IntegrityVerifier`、`UnknownSideEffectResolver`。

Evaluation：`EvaluationScenario` / `EvaluationRun` 聚合；`LlmMode`（StrictReplay/ControlledLive/Live）；严格回放不重新调用 LLM、不执行危险工具；每次评估新 `state_id` + 独立 workspace；结果记录 checkpoint/配置/事件链 hash。

不变量：checkpoint 落在已提交事件边界；恢复校验 `state_id`/`sequence`/`last_event_hash`；workspace hash 不匹配则无效或只读调查；Safety/Evaluation checkpoint 失败必须阻止危险操作/评估。

实现范围裁决（B-06）：第一版 checkpoint 只做 agent state（open-decisions D3 倾向 A + `tool_executions` 账本），workspace git 快照（临时 index + `write-tree`，D9 倾向）放第二阶段；模型保持完整 Checkpoint 形态不变。

### 4.6 Capability Extension（支撑域）

- **Skill**：`SkillManifest`（id/version/kind/permissions/tools/commands/context_providers/markdown_ref）属 Capability Extension；`SkillActivation`/`ActiveSkillSet` 属当前 `AgentSession`。`Functional` 工具命名空间化（`skill.<id>.<tool>`）并走能力工具执行账本；`MarkdownOnly` 只注入文档；激活/停用幂等；卸载已激活的标记 `Missing` 不静默替换；Skill 不能静默提升权限。
- **MCP**：管理面（`mcp_connect/disconnect/list_*`）是编排工具；连接后发现的工具以 `kind=Capability, backend=Mcp, source=Mcp` 注册进**同一个** `ToolRegistry`，与内置工具平级，共用 `ToolExecutor`/`ToolExecution`/审批/结果格式（裁决 B-04，解决 ddd-analysis DDD-14）；`McpServerConnection` 可跨会话复用，受限会话用 `AgentToolProfile` 过滤可见性；同名工具命名空间隔离 `mcp.<server>.<tool>`；断开只移除工具不回滚历史；第一版只做 MCP client（open-decisions D4 未最终拍板，倾向只做 client）。
- **Command 系统**：请求/响应语义，独立于事件系统；`CommandRegistry` 不依赖 `Dispatcher`，命令执行中可发布事件，失败不自动进 DLQ（command-system §314-326）。归 Capability Extension，用词 `CommandSystem` 与业务命令 `AgentCommand` 区分。

### 4.7 Collaboration（支撑域，模型冻结、实现后置）

聚合根 `AgentGroup`：`root_session_id`、`members`（`AgentMember`：session_id/parent_id/role/state/profile/budget/result_ref）、`status`、`limits`（max_depth=1 / max_parallel=4 / max_total=8 / max_hops=8 / max_message_bytes=64KiB，第一版建议值）。

其余模型：`AgentToolProfile`/`ReadOnlyProfile`（只读白名单，`denied` 优先于 `allowed`，只能收窄）；`SubagentSpec`（task/purpose/profile/budget/result_format/idempotency_key）；`SubagentResult`（summary/findings/citations/artifact_refs/metrics）；`AgentMessage`（写入目标 mailbox，hop 限制，at-least-once + `message_id` 幂等）；`Supervisor` 是领域服务/流程管理器（创建、按 `state_id` 路由、配额、等待、取消、汇总），不是聚合也不是子 Agent 的写者。

子 Agent 默认约束：只读、不能 ask_user、不能写文件/写记忆/执行变更命令、不能激活 Skill/连接 MCP、不嵌套（max_depth=1）、审批不继承；结果以摘要+artifact 进入父上下文。

### 4.8 Code Intelligence（支撑域）

LSP 工具是只读能力工具，`ToolKind=Capability`、`ToolAccess=ReadOnly`、`ToolBackend=Lsp`，与文件/终端/Web/MCP 工具平级，统一走 `ToolRegistry`/`ToolExecutor`/`ToolExecution`/审批。工具集：`lsp_diagnostics`、`lsp_definition`、`lsp_references`、`lsp_hover`、`lsp_document_symbols`、`lsp_workspace_symbols`、`lsp_code_actions`（只查询不应用）、`lsp_status`。

聚合/状态：`LspServerInstance`（workspace+language 一个实例，状态 Stopped/Starting/Running/Failed/Stopping）拥有 `LspDocument`（版本单调）和 `DiagnosticsSnapshot`（可重建读模型）；`LspServerConfig` 属于 Capability Extension，只允许配置内可信 server，不允许 Agent 自动下载或运行任意命令。

规则：路径限制在 workspace；工具层位置 1-based line/column，适配器统一转 LSP 0-based UTF-16；文件变更后同步 `didChange` 或使诊断过期，不能返回旧版本诊断；一个 workspace+language 最多一个活跃 server；server 失败是 observation，可降级到编译/测试/手动读取；第一版不提供格式化、重命名、应用 code action 或写文件；LSP 结果交 Context Engineering 压缩（诊断按严重度分组、位置 TopN 去重、大结果落 artifact）。详细模型见 [lsp-system.md](./lsp-system.md)。

### 4.9 通用上下文（战术要点）

| 上下文 | 关键端口/模型 | 约束 |
|---|---|---|
| Runtime | `EventEnvelope`（event_id/scope/correlation_id/causation_id/sequence/timestamp/payload）、`Dispatcher`、DLQ、`TaskGroup` | 只投递不理解业务；at-least-once 由持久化层补齐 |
| Persistence | StateStore、EventStore、Outbox、ProcessedMessages、各账本存储、ArtifactStore | 事务、CAS、迁移、幂等 |
| Model Gateway | `LlmService`（校验/策略）、`GenaiChatModel`（调用）、domain `ChatRequest/ChatResponse` ↔ genai 双向映射 | genai client 与 `ChatModel` 实现收在 `infrastructure/genai_adapter.rs`；不持有会话 |
| Interaction | `CliInputService`、`CliOutputService`、ApprovalPrompt、AskUserPrompt | 单所有者 stdin/stdout；非交互默认拒绝 |
| Platform | Config、Secret、Tracing、Metrics | 不承载业务规则 |
| Shared Kernel | 角色分型会话 IR（`CONVERSATION_IR_VERSION=1`） | 版本化；domain 禁止出现 `genai::`（CI 守护，`tests/domain_boundary.rs`） |

会话 IR 现状（代码已落地，文档与代码一致）：`Message = System/User/Assistant/Tool` 角色分型；`ToolCall`→Assistant、`ToolResult`→Tool；`ProviderPart` opaque 逃逸口；genai 仅作厂商适配器（D13/D14 已 accepted）。`ToolResultStatus` 已扩展为 Success/Error/Denied/Cancelled/TimedOut/Unknown（裁决 A-05）；genai 边界仍无 `is_error`，编码/解码映射有损，作为已知缺口保留。

---

## 5. 命令与领域事件总目录（稳定名称）

### 5.1 命令（祈使式，合并 ddd-analysis 附录 B、tool-system §9.1、context-engineering §8.1、multi-agent §7.1）

| 命令 | 发起方 | 目标 | 备注 |
|---|---|---|---|
| SubmitUserMessage | 用户/CLI | AgentSession | |
| StartTurn | Agent | AgentSession | |
| RequestLlmCompletion | Agent | AgentSession | |
| RecordLlmCompletion | Model Gateway | AgentSession | |
| RecordToolResult | Tooling/Agent | AgentSession | |
| CompleteAgent / CancelAgent | Agent / 用户/系统 | AgentSession | 取消时合成失败结果 |
| EnforceBudget / CompactContext | Agent/策略 | AgentSession / Context | |
| RequestApproval / ResolveApproval | Agent / 用户/策略 | Approval | |
| ExecuteToolCalls | Agent | ToolRouter | 按 kind 分流 |
| AskUser / AnswerUserQuestion | Agent / 用户 | AgentSession | pending question |
| CreatePlan / UpdatePlanStep / ClearPlan | Agent | AgentSession | |
| WriteMemory / DeleteMemory / SearchMemory | Agent | MemoryStore | 独立事务 |
| ActivateSkill / DeactivateSkill | Agent | AgentSession + Capability Extension | 幂等 |
| ConnectMcpServer / DisconnectMcpServer | Agent | Capability Extension | 编排校验 |
| StartLspServer / StopLspServer / SyncLspDocument | Agent/LSP Manager | Code Intelligence | 按需启动/同步/停止 |
| StartProcess / ReadProcessOutput / WaitProcess / KillProcess | Agent | ProcessManager | |
| AssembleContext / RebuildContext / UpdateContextPolicy | Agent/恢复/配置 | ContextAssembler/ContextPolicy | |
| CreateCheckpoint / ResumeFromCheckpoint | Agent/策略/用户 | Checkpoint / AgentSession | |
| RunEvaluation | 评估者 | Evaluation | |
| SpawnSubagent / WaitSubagent / CancelSubagent / SendAgentMessage / CompleteSubagent / FailSubagent / CancelAgentGroup | 父子 Agent/系统 | AgentGroup | Future，事件名先冻结 |

### 5.2 领域/集成事件（过去时，稳定名称+版本）

Agent 生命周期（`theta.agent.*`）：

| 事件 | 稳定名称 |
|---|---|
| SessionStarted / UserMessageAccepted / TurnStarted / TurnCompleted | `theta.agent.session_started.v1` / `theta.agent.user_message_accepted.v1` / `theta.agent.turn_started.v1` / `theta.agent.turn_completed.v1` |
| LlmCompletionRequested / LlmCompletionRecorded / LlmCompletionFailed | `theta.agent.llm_completion_requested.v1` / `..._recorded.v1` / `..._failed.v1` |
| AgentCompleted / AgentFailed / AgentCancelled / BudgetExceeded | `theta.agent.completed.v1` / `theta.agent.failed.v1` / `theta.agent.cancelled.v1` / `theta.agent.budget_exceeded.v1` |
| UserQuestionAsked / UserQuestionAnswered / UserQuestionTimedOut / UserQuestionCancelled | `theta.agent.question_asked.v1` / `..._answered.v1` / `..._timed_out.v1` / `..._cancelled.v1` |
| PlanCreated / PlanStepUpdated / PlanCleared | `theta.agent.plan_created.v1` / `theta.agent.plan_step_updated.v1` / `theta.agent.plan_cleared.v1` |
| SkillActivated / SkillDeactivated | `theta.skill.activated.v1` / `theta.skill.deactivated.v1`（SkillActivationFailed：`theta.skill.activation_failed.v1`，产生方 Capability Extension） |

工具与执行（`theta.tool.*` / `theta.process.*` / `theta.workspace.*`）：

| 事件 | 稳定名称 |
|---|---|
| ToolCallRequested | `theta.tool.call_requested.v1` |
| ToolExecutionStarted / Succeeded / Failed / Denied / Cancelled / TimedOut / MarkedUnknown | `theta.tool.execution_started.v1` / `..._succeeded.v1` / `..._failed.v1` / `..._denied.v1` / `..._cancelled.v1` / `..._timed_out.v1` / `..._marked_unknown.v1` |
| ToolResultRecorded | `theta.tool.result_recorded.v1` |
| ToolRegistered / ToolUnregistered | `theta.tool.registered.v1` / `theta.tool.unregistered.v1` |
| ProcessStarted / ProcessExited / ProcessTimedOut / ProcessKilled | `theta.process.started.v1` / `theta.process.exited.v1` / `theta.process.timed_out.v1` / `theta.process.killed.v1` |
| FileChanged / FileChangeRejected | `theta.workspace.file_changed.v1` / `theta.workspace.file_change_rejected.v1` |

代码智能（`theta.lsp.*`）：

| 事件 | 稳定名称 |
|---|---|
| LspServerStarted / Stopped / Failed | `theta.lsp.server_started.v1` / `theta.lsp.server_stopped.v1` / `theta.lsp.server_failed.v1` |
| LspDocumentOpened / Changed / Closed | `theta.lsp.document_opened.v1` / `theta.lsp.document_changed.v1` / `theta.lsp.document_closed.v1` |
| LspDiagnosticsUpdated / Stale | `theta.lsp.diagnostics_updated.v1` / `theta.lsp.diagnostics_stale.v1` |

审批（`theta.approval.*`）：`ApprovalRequested` / `ApprovalResolved` / `ApprovalExpired` → `theta.approval.requested.v1` / `..._resolved.v1` / `..._expired.v1`。

上下文与记忆（`theta.context.*` / `theta.memory.*`，裁决 B-03）：

| 事件 | 稳定名称 |
|---|---|
| ContextAssembled / ContextCompressed / ContextBudgetExceeded | `theta.context.assembled.v1` / `theta.context.compressed.v1` / `theta.context.budget_exceeded.v1` |
| ContextSegmentDropped / ContextManifestRecorded / MemoryInjected | `theta.context.segment_dropped.v1` / `theta.context.manifest_recorded.v1` / `theta.context.memory_injected.v1` |
| MemoryEntryWritten / Updated / Deleted / MemorySearchPerformed | `theta.memory.entry_written.v1` / `theta.memory.entry_updated.v1` / `theta.memory.entry_deleted.v1` / `theta.memory.search_performed.v1` |

MCP（`theta.mcp.*`）：`McpConnected` / `McpDisconnected` / `McpConnectionFailed` / `McpToolsChanged`。

连续性与评估（`theta.checkpoint.*`）：`CheckpointCreated` / `AgentRestored` / `RecoveryFailed` / `ToolExecutionMarkedUnknown`（复用 tool 命名空间）/ `EvaluationStarted` / `EvaluationCompleted`。

协作（`theta.collaboration.*`，Future）：`SubagentRequested` / `SubagentSpawned` / `SubagentStarted` / `SubagentCompleted` / `SubagentFailed` / `SubagentCancelled` / `SubagentBudgetExceeded` / `AgentMessageSent` / `AgentMessageReceived` / `AgentGroupCompleted` / `AgentGroupCancelled`。

事件规则（全局）：

1. 所有请求/响应事件必须带 `correlation_id`；工具结果必须带 `call_id`。
2. 同一 `AgentSession` 的事件按 `(state_id, sequence)` 排序；消费方按 `event_id` 幂等。
3. 禁止 `type_name` 作为持久化事件名；schema 变更加版本。
4. 大输出只放 artifact 引用；payload 不暴露内部聚合结构。
5. 命名冲突裁决见 A-06（`SubagentSpawned` 取代 ddd-analysis 的 `AgentSpawned`；`ContextCompressed` 取代 `ContextCompacted`；`MemoryIndexUpdated` 由 `theta.memory.*` 家族取代）。

---

## 6. 对账裁决记录

对账范围：ddd-analysis.md（主线）× tool-system.md / context-engineering.md / lsp-system.md / multi-agent-system.md（四稿）× agent-architecture.md / minimal-react-agent.md / command-system.md / checkpoint-evaluation.md / infrastructure-findings.md / open-decisions.md / decisions-20261204.md / research-20261204.md（支撑文档）× 代码现状。

| 编号 | 分歧点 | 涉及文档 | 裁决 | 依据 |
|---|---|---|---|---|
| A-01 | `AgentSession` 字段清单不一致：主线有 `pending_llm`、`workspace`、`plan: Vec<PlanStep>`（Plan 第一版可选）；tool-system 无 `pending_llm`/`workspace`，但有 `pending_question`、`active_skills`、`subagent_group`、`plan: Plan` | ddd-analysis §3.1 vs tool-system §7.1 | 以 tool-system §7.1 为主体，**回补**主线的 `pending_llm` 与 `workspace`；`plan` 采用 tool-system 的 `Plan` 实体形态 | 单 in-flight LLM 是主线核心不变量，删除会破坏状态机；`workspace` 为 checkpoint（`workspace_ref`）与审批路径策略所必需；Plan 具体化是四稿一致方向 |
| A-02 | `ask_user`/`PendingQuestion` 无对应 AgentStatus 状态：主线与 minimal-react-agent 的状态机均只有 Idle/Thinking/WaitingApproval/Acting/Observing/Done/Failed/Cancelled | tool-system §6.4、§7.3 vs ddd-analysis §3.1、minimal-react-agent §57-130 | 状态机**新增问询态** `WaitingUser`（Thinking→WaitingUser→Thinking/Cancelled/Failed）；命名已由 U-1 accepted | tool-system 明确"提问期间挂起 turn、不能发起新 LLM 请求"，必须有一个可校验的状态承载该不变量；两份状态机成文早于 ask_user 引入 |
| A-03 | Plan/Step 是否第一版引入：主线标"第一版可选"（DDD-09）；minimal-react-agent 第一版不含 plan/记忆/多 Agent；tool-system 按"用户要求"把 plan、ask_user、三层记忆纳入设计 | ddd-analysis 附录 D vs tool-system §15 | **模型冻结**：Plan/PendingQuestion/Memory 全部进入目标模型（第 4 节）；**实现分期**：按 tool-system §13 演进顺序（plan_*/ask_user 在只读文件工具之前），minimal-react-agent 的"第一版范围"仅指最小闭环里程碑 | 裁决规则 2（子系统稿在其主题内为准）；tool-system §15 明确记录了这一变更来源 |
| A-04 | `ToolExecutionState` 状态数不一致：主线 4 态（Succeeded/Failed/Cancelled/Unknown）；tool-system 7 态（+Denied/TimedOut）并细化"审批拒绝不创建 ToolExecution"；主线无 `ProcessExecution` 账本 | ddd-analysis §3.3.3 vs tool-system §7.5-7.6 | 采用 tool-system：六终态状态机 + "审批拒绝只产生 Denied ToolResult"的语义 + 独立 `ProcessExecution` 账本 | tool-system 更新且更具体；超时/拒绝是 theta 一等语义（D13 理由同源）；后台进程与短命令生命周期不同，塞进 ToolExecution 会破坏状态机纯度 |
| A-05 | `ToolResultStatus` 表达力：主线 6 值，代码仅 Success/Error 两值 | ddd-analysis §3.3.3、tool-system §6/T1 vs 代码 `domain/conversation.rs` | 已对齐：IR 扩展为 6 值（Success/Error/Denied/Cancelled/TimedOut/Unknown）；genai 边界有损映射（无 is_error）保留为已知缺口 | 裁决规则 1（文档>代码）；tool-system T1 建议"是"；2026-12-04 已落地 IR 与测试 |
| A-06 | 事件命名冲突：主线 `ContextCompacted`/`MemoryIndexUpdated`/`AgentSpawned` vs context-engineering `ContextCompressed`/`MemoryInjected`、tool-system `theta.memory.*`、multi-agent `SubagentSpawned` | 四稿 vs ddd-analysis 附录 B | 上下文事件采 context-engineering §8.2（`ContextCompressed` 等 6 事件）；记忆 CRUD 事件采 tool-system `theta.memory.*`；注入侧保留 `theta.context.memory_injected.v1`；协作事件采 multi-agent `Subagent*` 家族 | 各主题内专用稿为准（裁决规则 2）；两套事件职责不同（组装审计 vs 记忆 CRUD），保留两套命名空间不冲突 |
| B-02 | 上下文组装职责归属：代码 `AgentActor` 直接构建 `ChatRequest` | context-engineering §14.5 vs 代码 `agent_actor.rs` | AgentActor 只编排，组装下沉到 Context Engineering 的 `ContextAssembler`；每次组装产生 `ContextManifest` | 裁决规则 1；两文档（主线 §4.6 与 context-engineering §14.5）一致指向同一目标 |
| B-03 | （并入 A-06）上下文/记忆事件命名与归属 | 同上 | 同 A-06 | |
| B-04 | MCP 工具是否单独建模：主线 DDD-14 未决；tool-system T17/T18 已给出结论 | ddd-analysis 附录 D-DDD-14 vs tool-system §6.8/T17/T18 | 连接/发现是编排工具；连接后 MCP 工具注册进同一 `ToolRegistry`，与内置能力工具平级，同一执行/审批/账本；`AgentToolProfile` 只做可见性过滤 | **DDD-14 就此关闭**；tool-system T17/T18 为文档内已拍板结论 |
| B-05 | 记忆的上下文归属：context-engineering 提出记忆存储"可作内部子模块，也可独立成存储上下文" | context-engineering §3.2 备注 vs tool-system §7.7 | 第一版按 Context Engineering 内部 Memory 子域处理（`MemoryEntry` 归其所有，`memory_*` 语义由 tool-system §6.6 冻结）；是否独立存储上下文留作未决问题 U-2 | 两稿在"检索与注入策略归 Context Engineering"上一致；独立化是结构优化而非模型变更，可后置 |
| B-06 | checkpoint 第一版范围：模型要求完整 Checkpoint（state+workspace+recordings+side_effects）；infrastructure-findings/主线路线建议第一版只做 agent state | checkpoint-evaluation §29-60 vs infrastructure-findings §274-328、open-decisions D3 | 模型保持完整 Checkpoint 聚合形态；实现按 D3 倾向（agent state + tool_executions 账本起步，workspace git 快照后置） | 模型与实现分期是既定模式（同 A-03）；避免为第一版裁剪牺牲恢复语义 |
| B-07 | LSP/代码智能是否纳入业务模型、如何分类 | lsp-system §1-15 vs ddd-analysis/tool-system 旧版 | 纳入 Code Intelligence 支撑域；LSP 工具是只读能力工具（`backend=Lsp`），与普通能力工具平级；server 生命周期归 Code Intelligence，结果由 Context Engineering 压缩 | lsp-system 主题内最新且更具体；符合“工具平级”和“上下文投影”原则 |
| C-01 | 事件信封字段：主线描述信封携带 `state_id`，代码实际为 `scope` | ddd-analysis §0.2 vs 代码 `messaging/event.rs` | 语义等同：`scope` 承载 `state_id`；重构时在文档与代码统一用词（倾向保留 `scope` 以兼容多 Agent 路由，重命名待定 U-3） | 代码事实 + runtime-architecture 的路由设计；非模型冲突，仅命名问题 |
| C-02 | 命令总线 vs 事件总线（DDD-03）：`LLMRequest`/`ToolCallRequest` 在代码中是事件 | ddd-analysis §1.6 vs 代码 `domain/events/agent.rs`、command-system §314-326 | 目标形态：Command（应用层同步处理，可发事件）与 Domain/Integration Event 分离；CommandRegistry 不依赖 Dispatcher；重构期将命令语义从事件枚举中拆出（第 5.1 节命令目录） | 裁决规则 1；command-system 明确"命令失败不自动进 DLQ"，证明命令路径独立于事件总线已在文档层面拍板 |
| C-03 | `run_worker` 全局队头阻塞与 TypeId 路由退化（D1） | open-decisions D1 vs 代码 `runtime/dispatcher.rs` | 已决（U-4 accepted）：第一版单一 `AgentEvent` 枚举；过滤逻辑重复≥3 处升 topic 路由，多 Agent 时升 Supervisor | decisions-20261204 U-4；与 D5 模型能力实验解耦 |
| C-04 | `ToolCallHandler` 全有或全无失败策略 | tool-system §15.4 vs 代码 `handlers/tool_call.rs` | 已对齐：per-call 结果（一调用一结果），失败调用生成 Error 结果，其余调用继续执行 | 2026-12-04 已落地 `ToolCallHandler` + 混合成功/失败测试 |
| C-05 | `AgentState` → `AgentSession` 重命名（DDD-01） | ddd-analysis 附录 D vs 四稿全部使用 `AgentSession` | 视为已决：重构期执行重命名，仓储同步加 version/CAS | 四份建模稿一致采用新名，主线附录 D 的疑问实际已被后续文档回答 |
| C-06 | 会话 IR：主线建议自有 IR + 角色分型 | ddd-analysis、domain-conversation-ir-typed-draft vs 代码 | **已落地且一致**（D13/D14 accepted）：角色分型 IR + genai 仅作适配器 + `infrastructure/genai_adapter.rs`/`genai_mapping.rs` + `tests/domain_boundary.rs` 守护 | 代码与文档在此点无分歧，是重构的地基而非差距 |

未在对账表中发现分歧、直接确认有效的主线结论：13 个限界上下文划分与核心域判定（四稿的上下文表与主线 §2.3 同构，Code Intelligence 为新增支撑上下文）；审批与 ask_user 分离；一调用一结果；artifact 引用；outbox 事务模式；AgentGroup/Supervisor/AgentMessage 的方向性设计（multi-agent 稿在主线骨架上做加法而非推翻）。

---

## 7. 决策状态登记

### 7.1 已关闭的模型级问题（对应 ddd-analysis 附录 D）

| 原编号 | 问题 | 处置 |
|---|---|---|
| DDD-01 | AgentState→AgentSession 重命名 | 已决（C-05），重构期执行 |
| DDD-02 | Session/Run/Turn 边界 | 已决：Session/Turn 已定义；Run 暂以 `run_id` 元数据承载，不建聚合（U-5 accepted） |
| DDD-03 | 命令总线独立于事件总线 | 已决（C-02）：命令独立路径，失败不进 DLQ |
| DDD-04 | 领域/集成事件是否同构 | 已决：不同构，集成事件稳定名称+版本（§5.2） |
| DDD-05 | ToolExecution 独立聚合 | 已决：是 |
| DDD-06 | Approval 独立聚合；pending approval 双记录 | 已决：Approval 拥有生命周期；AgentSession 持引用与 pending 状态 |
| DDD-07 | Context 核心域还是支撑域 | 已决：核心支撑域，四稿一致 |
| DDD-08 | Workspace 聚合还是外部资源 | 已决：外部资源 + FileChange/PathPolicy 账本，非聚合 |
| DDD-09 | 第一版是否引入 Plan/Step | 已决（A-03）：模型冻结，实现按演进顺序分期 |
| DDD-10 | 流式 delta 是否入事件日志 | 已决（D7 accepted）：delta 走 UI 通道，事件日志只存最终响应 |
| DDD-11 | 读模型只消费已提交事件 | 已决（ADR-010 继续有效） |
| DDD-12 | 多 Agent 是否预留 Supervisor 接口 | 已决：模型全量冻结（multi-agent 稿），实现最后落地 |
| DDD-13 | 评估是否第一版进入范围 | 已决：模型冻结，实现后置（同 A-03 模式） |
| DDD-14 | MCP/Skill 上下文边界 | 已决（B-04） |

### 7.2 决策状态（2026-12-04 回填）

模型级 U-1~U-5 已在 [decisions-20261204.md](./decisions-20261204.md) 拍板：

| 编号 | 问题 | 状态 | 结论 |
|---|---|---|---|
| U-1 | 问询态命名 | accepted | `WaitingUser` |
| U-2 | Memory 是否独立存储上下文 | accepted | 第一版作为 Context Engineering 子域 |
| U-3 | 事件信封 `scope` 与 `state_id` 用词 | accepted | 保留 `scope`，`state_id` 作为语义注释 |
| U-4 | 事件模型 D1（枚举/topic/Supervisor） | accepted | 第一版单一 `AgentEvent` 枚举；多 Agent 时再升 Supervisor |
| U-5 | Run 聚合语义 | accepted | 暂以 `run_id` 元数据承载，不建聚合 |
| U-6 | 实现级 D2/D3/D5/D6/D7/D8/D9/D10 | D5 only open | D2/D3/D4/D6/D7/D8/D9/D10 已决；D5 模型策略等 tool-call 探测实验 |

实现级决策摘要见 [decisions-20261204.md](./decisions-20261204.md)；仍 open 的模型/实现问题见 [open-decisions.md](./open-decisions.md) 与各子系统稿末尾的 T/C/M/L 列表。子系统稿自带的 T1-T21、C1-C12、M1-M12、L1-L12 与第 4 节模型一致，作为“当前倾向”继续有效，不在此重复。

---

## 8. 代码现状基线（2026-12-04 扫描）

### 8.1 已落地（与文档一致，作为重构地基）

| 能力 | 位置 |
|---|---|
| 角色分型会话 IR（System/User/Assistant/Tool + ToolCall/ToolResult 自有类型 + serde v1 + golden tests） | `src/domain/conversation.rs`、`tests/conversation_ir.rs` |
| genai 双向映射、`ChatModel` 传输实现 + domain 边界守护 | `src/infrastructure/genai_mapping.rs`、`src/infrastructure/genai_adapter.rs`、`tests/domain_boundary.rs` |
| 事件信封（event_id/scope/correlation_id/causation_id/sequence/timestamp） | `src/messaging/event.rs` |
| 事件总线：TypeId 路由、订阅者隔离队列、背压、flush、统计、有界死信 | `src/runtime/dispatcher.rs` 等 |
| AgentMailbox 按 state_id 串行化；单写者 AgentActor；统一入站 ContextEvent | `src/service/mailbox.rs`、`src/application/agent_actor.rs` |
| 无状态 LlmRequestHandler + LlmService（校验/策略）+ GenaiChatModel（调用）；LLM/工具失败事件回传 | `src/application/handlers/`、`src/service/llm.rs`、`src/infrastructure/genai_adapter.rs` |
| per-call 工具结果（一调用一结果，混合成功/失败） | `src/application/handlers/tool_call.rs`、`tests/tool_call_handler.rs` |
| `ToolResultStatus` 6 值（Success/Error/Denied/Cancelled/TimedOut/Unknown） | `src/domain/conversation.rs`、`tests/conversation_ir.rs` |
| TaskGroup 生命周期、App 装配、stdin/stdout 适配 | `src/runtime/task_group.rs`、`src/app.rs`、`src/adapters/` |

### 8.2 主要差距（模型 → 代码）

| 模型概念 | 状态 | 差距 |
|---|---|---|
| AgentSession 聚合 | **缺失** | `AgentState` 仅 `state_id`/`context`/`inputs_batch`，贫血；无状态机、pending、budget、version、plan、question、skills |
| 仓储版本/CAS、事件日志、outbox | **缺失** | `AgentStateRepository` 仅 CRUD；无 SQLite、无幂等表 |
| Command/Event 分离 | **缺失** | `LLMRequest`/`ToolCallRequest` 以事件形态存在 |
| ToolRegistry/ToolRouter/ToolDescriptor | **缺失** | 仅有 `ToolExecutor` trait + 占位实现（返回 "not implemented"）；per-call 结果已对齐 |
| ToolResultStatus 6 值 | **已对齐 IR** | IR 已扩展；genai 边界仍无 is_error，编码时只发送 content（有损映射已知） |
| ContextAssembler/预算/压缩/记忆/Manifest | **缺失** | AgentActor 直接组装 ChatRequest，无 token 估算 |
| LSP/Code Intelligence | **缺失** | 无 LSP server、文档同步、诊断缓存和 `lsp_*` 工具 |
| 审批、checkpoint、评估、Skill、MCP、Command 系统、多 Agent | **缺失** | 模型已冻结，待按迭代落地 |
| 稳定事件名 | **缺失** | 事件以 Rust 类型 + TypeId 路由，无 `theta.*.v1` 命名 |

---

## 9. 重构落地顺序

与 ddd-analysis §5.4、tool-system §13、context-engineering §12、multi-agent §12 对账后无冲突，合并为五个迭代：

1. **迭代 1：核心聚合与事务地基（P0）**——`AgentState`→`AgentSession` 重命名与聚合化（状态机+pending+budget+version）；拆分 Command/Domain Event/Integration Event；冻结 `theta.*.v1` 稳定事件名；仓储加版本 CAS；SQLite + 事件日志 + outbox（先按 D2 倾向 sqlx）。工具结果 per-call 与 `ToolResultStatus` 6 值已于 2026-12-04 提前对齐。
2. **迭代 2：工具与审批**——ToolRegistry/ToolDescriptor/schema/ToolRouter；编排工具 `plan_*`、`ask_user`（含 `WaitingUser` 状态）；工作区只读工具 + LSP 只读代码智能；工作区写工具 + 审批聚合与策略 + FileChange；短命令 `run_command` 再进程族工具；非交互默认拒绝。
3. **迭代 3：连续性与上下文**——ContextAssembler 抽取 + TokenEstimator + 按工具压缩策略 + ContextManifest；三层记忆与注入；checkpoint 基础表（Runtime/Safety）+ agent state 恢复 + Unknown 副作用处理；workspace git 快照后置。
4. **迭代 4：评估与 Command 系统**——EvaluationScenario/Run、严格回放、隔离 workspace、指标；`CommandSystem`（init/build/run）。
5. **迭代 5：扩展与协作**——MCP client（rmcp spike，工具注册进同一目录）、Skill（Catalog/ActiveSkillSet/文档注入）、AgentGroup/Supervisor/只读子 Agent/消息路由；流式输出与 provider 录制回放补齐。

验收标准（继承 ddd-analysis §5.5，7 条不变）：术语表/上下文图/聚合图/事件目录可脱离代码解释业务；每个聚合的不变量有测试；跨上下文契约有稳定名称和版本；每个上下文明确"拥有什么、不负责什么"；pending/审批/恢复/评估场景可走通；事务在聚合边界内完成；新需求能明确归属上下文。

---

## 附：文档关系

- 本文档取代各文档间相互冲突处的效力，成为重构期唯一基准模型；冲突裁决见第 6 节。
- [docs/README.md](./README.md)：文档索引、权威优先级与阅读顺序。
- [ddd-analysis.md](./ddd-analysis.md)：方法论全景与论证过程，继续有效。
- [tool-system.md](./tool-system.md) / [context-engineering.md](./context-engineering.md) / [lsp-system.md](./lsp-system.md) / [multi-agent-system.md](./multi-agent-system.md)：各子系统实现级细节的唯一权威。
- [decisions-20261204.md](./decisions-20261204.md)：2026-12-04 已拍板决策；U-1~U-5 与 D2/D3/D4/D6-D10 已回填到本文第 7 节。
- [open-decisions.md](./open-decisions.md)：实现级决策的登记处；D5 仍 open，其余已决项以 decisions-20261204 为准。
- [research-20261204.md](./research-20261204.md)：MCP/Skill/上下文/LSP 的调研依据，不是规范。
- 代码现状快照（第 8 节）基于 2026-12-04 扫描，随迭代 1 落地后应更新。

# 上下文工程设计（DDD 建模稿）

状态：设计草案，尚未实现。  
定位：上下文工程是 theta 的核心支撑域，负责把会话事实、工具观测、记忆、计划、Skill 文档和系统指令，按预算压缩并动态组装成每次 LLM 请求的上下文。  
目标：冻结上下文来源、压缩策略、动态组装流程、预算规则、审计清单和不变量，避免把“消息列表直接发给模型”当成上下文工程。

相关文档：

- [工具系统设计（DDD 建模稿）](./tool-system.md)
- [代码智能与 LSP 支持设计](./lsp-system.md)
- [多 Agent 协作设计（DDD 建模稿）](./multi-agent-system.md)
- [Coding Agent 架构设计](./agent-architecture.md)
- [最小 ReAct Agent 与审核链路](./minimal-react-agent.md)
- [完整 DDD 分析](./ddd-analysis.md)
- [LLM 上下文协议与 Rust 中间表示设计](./LLM上下文协议与Rust中间表示设计.md)

## 1. 业务定位

上下文工程不是“保存聊天记录”，而是：

> 每次调用 LLM 前，从当前会话事实和外部知识中，动态选择、压缩、排序并组装出满足模型窗口和任务需要的上下文；上下文是派生视图，不是事实来源。

三个面：

```text
上游 Token 源面
  用户输入 / 工具结果 / assistant 历史 / 记忆 / 计划 / Skill 文档 / MCP 结果
        │
        ▼
压缩面
  按来源和工具类型做简单压缩：保留头尾、裁剪中间、去重、错误优先、artifact 落盘
        │
        ▼
整合面
  动态选择、排序、预算分配、工具配对校验、来源追踪、生成 LLM 请求
```

核心原则：

1. **动态组装**：每次 LLM 请求都重新组装，不直接发送持久化的完整消息列表。
2. **上下文是投影**：`AgentSession` 是事实来源，上下文可以随时从状态和存储重建。
3. **简单压缩优先**：第一版不做 LLM 摘要，不做语义压缩；用确定性、可回放的裁剪策略。
4. **不同工具不同策略**：工具输出按工具类型压缩，不能一律截断。
5. **配对完整**：tool call 和 tool result 必须成对保留或成对删除。
6. **来源可追溯**：每个保留和丢弃的内容都有 ID、原因和 token 估算。
7. **预算硬约束**：输入 + 输出预留不得超过模型窗口。
8. **大输出落 artifact**：上下文只放摘要和引用，细节按需读取。

## 2. 业务抽取

### 2.1 上游 Token 源

| 来源 | 典型内容 | 是否必须 | 压缩方式 |
|---|---|---|---|
| 系统指令 | 基础 system、工具使用规则、安全规则 | 必须 | 稳定排序，基本不压缩 |
| 设备层记忆 | 用户偏好、设备级安全规则 | 必须 | 限额注入，安全规则优先 |
| 范式层记忆 | 架构、语言、测试、评审规范 | 编码任务必须 | 按任务/语言过滤，摘要注入 |
| 项目层记忆 | 项目事实、术语、决策、约定 | 相关时必须 | 相关性检索，Top-N |
| 计划 | 当前计划、当前步骤 | 有则必须 | 计划摘要 + 当前步骤 |
| 用户输入 | 当前任务、补充说明 | 当前输入必须 | 基本不压缩 |
| assistant 历史 | 推理、决定、工具调用说明 | 近期必须 | 保留近期，旧内容摘要/丢弃 |
| 工具结果 | 文件、命令、搜索、Web、MCP、LSP | 配对必须 | 按工具类型压缩 |
| LSP 结果 | 诊断、定义、引用、悬停、符号 | 查询后按需 | TopN/分组/去重，保留位置和片段 |
| Skill 文档 | Markdown 指令、流程、知识 | 激活时注入 | 标题/摘要 + 相关章节 |
| 子 Agent 结果 | 摘要、findings、artifact 引用 | 需要时 | 只注入摘要和引用 |
| 错误/拒绝/超时观测 | 工具失败、审批拒绝、恢复 Unknown | 配对必须 | 保留错误摘要和关键行 |

### 2.2 业务能力

| 业务能力 | 业务结果 | 主要参与者 |
|---|---|---|
| 来源选择 | 决定本轮上下文包含哪些来源 | ContextAssembler、AgentSession |
| 简单压缩 | 裁剪冗余 token，保留头尾和关键信息 | ContextCompressor、ToolContextPolicy |
| 动态组装 | 按优先级和预算生成 LLM 请求 | ContextAssembler、TokenEstimator |
| 工具配对 | 保证 tool call/result 完整 | ContextValidator |
| 预算控制 | 不超模型窗口，预留输出 token | BudgetPolicy |
| 记忆注入 | 按三层记忆和相关性注入 | MemoryRetriever |
| 计划注入 | 注入计划摘要和当前步骤 | PlanInjector |
| 来源审计 | 记录保留/丢弃/压缩的来源和原因 | ContextManifest |

### 2.3 核心业务规则

1. 当前用户消息、当前 pending question/approval 必须包含，不能被压缩掉。
2. 工具结果和对应的 tool call 必须成对保留；不能只保留结果或只保留调用。
3. 设备层安全规则和系统指令优先级最高，不能被项目层或压缩策略覆盖。
4. 压缩是确定性的：相同输入、相同策略、相同预算产生相同上下文。
5. 压缩不允许静默丢失：必须记录丢弃原因和原始引用。
6. 大输出先落 artifact，再在上下文放摘要和引用；Agent 需要细节时通过工具读取。
7. 旧历史可以被摘要或丢弃，但当前任务相关的事实、决定和工具结果必须保留。
8. 上下文组装不得修改 `AgentSession`；只生成一次请求的 `ContextDraft`。
9. 每次上下文组装产生可审计的 `ContextManifest`，用于回放和排障。
10. 领域层不得出现 provider 私有类型；provider 差异由 Model Gateway/ACL 处理。

### 2.4 三个面的责任映射

| 面 | 责任 | 主要模型 | 主要归属 |
|---|---|---|---|
| 上游 Token 源面 | 提供用户输入、工具结果、历史、记忆、计划、Skill 文档等原始内容 | `SourceRef`、`ContextSegment`、`Priority` | Agent Orchestration / Tooling / Memory |
| 压缩面 | 按来源和工具类型裁剪冗余 token，保留头尾和关键信息 | `CompressionProfile`、`CompressionResult`、`OmissionReason` | Context Engineering |
| 整合面 | 动态选择、排序、预算分配、配对校验、生成请求 | `ContextDraft`、`ContextBudget`、`ContextManifest` | Context Engineering |

## 3. 子域与限界上下文

### 3.1 子域

| 子域 | 类型 | 负责 | 投入策略 |
|---|---|---|---|
| 上下文工程 | **核心支撑域** | 来源选择、压缩、预算、动态组装、记忆注入、审计 | 自研，重点投入 |
| Agent 任务编排 | 核心域 | 会话事实、计划、pending、工具结果记录 | 自研 |
| 工作区与工具 | 支撑域 | 工具输出、artifact、进程输出 | 自研 + 复用 |
| 能力扩展 | 支撑域 | Skill 文档、MCP 工具描述、工具元数据 | 薄适配 |
| 模型接入 | 通用域 | 模型窗口、tokenizer、provider 协议 | genai + ACL |
| 持久化 | 通用域 | 上下文清单、摘要、artifact、记忆 | SQLite 优先 |
| 连续性与评估 | 支撑域 | 上下文回放、录制、评估 | 后续接入 |

### 3.2 限界上下文

| 上下文 | 拥有的状态 | 核心语言 | 不负责 |
|---|---|---|---|
| **Context Engineering** | ContextPolicy、CompressionProfile、ContextManifest、摘要缓存、记忆检索缓存 | ContextDraft、ContextBudget、CompressionResult、SourceRef | 会话事实、工具执行、模型调用 |
| **Agent Orchestration** | AgentSession、Plan、PendingQuestion、PendingToolCall | Message、Turn、ToolCall、ToolResult | 上下文压缩、token 估算 |
| **Workspace & Tooling** | ToolExecution、ProcessExecution、FileChange、ArtifactRef | ToolOutput、Artifact、Execution | 上下文排序、预算 |
| **Context / Memory** | MemoryEntry、MemoryIndex | MemoryLayer、MemorySearch | 会话事实、工具执行 |
| **Model Gateway** | provider client、模型窗口、tokenizer 适配 | ChatRequest、TokenCount | 上下文选择、压缩策略 |
| **Persistence** | context_manifests、summaries、artifacts、memory_entries | ContextStore、SummaryStore、ArtifactStore | 压缩算法、预算策略 |

> Context Engineering 是逻辑限界上下文；记忆存储（Context / Memory）可以作为其内部子模块，也可以独立成存储上下文，但记忆的检索和注入策略归 Context Engineering。

### 3.3 上下文映射

```text
[Agent Orchestration]
   │ SessionSnapshot / ToolResult / Plan / Pending
   v
[Context Engineering] ── ContextDraft ──> [Model Gateway] ──> LLM
   ▲        │
   │        ├── MemorySearch ──> [Memory Store]
   │        ├── Skill Docs ────> [Capability Extension]
   │        └── Artifacts ─────> [Persistence]
   │
   └── ContextManifest / CompressionStats
```

| 上游 | 下游 | 关系 | 契约 |
|---|---|---|---|
| Agent Orchestration | Context Engineering | Customer/Supplier | `SessionSnapshot`、`ToolResult`、`Plan`、`Pending` |
| Context Engineering | Model Gateway | Customer/Supplier | `ContextDraft` / `ChatRequest` |
| Context Engineering | Memory Store | Customer/Supplier | `MemorySearch` / `MemoryEntry` |
| Context Engineering | Capability Extension | Customer/Supplier | `SkillContext` / `ToolDescriptor` |
| Context Engineering | Persistence | Shared Infrastructure | `ContextManifest`、摘要、artifact 引用 |
| Tooling | Context Engineering | Published Language | `ToolOutput` 摘要 + `ArtifactRef` |

## 4. 统一语言

| 术语 | 定义 | 反例 / 边界 |
|---|---|---|
| Context | 本次 LLM 请求的派生输入 | 不是会话事实来源 |
| ContextDraft | 一次组装中的可变上下文草稿 | 不是持久化状态 |
| ContextWindow | 模型可接受的输入/输出窗口 | 不是 token 预算本身 |
| ContextBudget | 本次请求允许使用的 token/消息/工具结果预算 | 不是 Agent 的步数/时间预算 |
| ContextManifest | 本次上下文的来源清单、压缩统计和 hash | 不是事件日志的替代品 |
| SourceRef | 上游内容的引用：消息、事件、工具执行、记忆、artifact | 不要只存文本副本 |
| ContextSegment | 一个可排序、可压缩的上下文片段 | 不是消息本身 |
| CompressionProfile | 某个工具/来源的压缩策略 | 不是全局截断规则 |
| CompressionResult | 压缩后的文本、丢弃统计、保留范围 | 不是原始输出 |
| TokenEstimate | 对输入/输出 token 的估算 | 不是计费账单 |
| OmissionReason | 内容被丢弃/裁剪的原因 | 不能静默丢弃 |
| Priority | 来源在预算竞争中的优先级 | 不是执行顺序 |
| ArtifactRef | 大输出或原始内容的存储引用 | 不是上下文正文 |
| Prompt Cache | provider 侧缓存策略 | 不是 theta 的上下文缓存 |

## 5. 战术设计：模型与服务

上下文工程没有传统业务聚合根，因为上下文是派生视图。核心是值对象、领域服务和策略。

### 5.1 核心值对象

```rust
pub struct ContextRequest {
    pub session_id: AgentSessionId,
    pub request_id: LlmRequestId,
    pub model_window: ContextWindow,
    pub output_reserve: TokenCount,
    pub policy_version: u32,
}

pub struct ContextDraft {
    pub segments: Vec<ContextSegment>,
    pub estimated_input_tokens: TokenCount,
    pub output_reserve: TokenCount,
    pub policy_version: u32,
}

pub struct ContextSegment {
    pub segment_id: SegmentId,
    pub source: SourceRef,
    pub role: ContextRole,
    pub priority: Priority,
    pub content: String,
    pub original_tokens: TokenCount,
    pub final_tokens: TokenCount,
    pub compression: Option<CompressionResult>,
    pub artifact_ref: Option<ArtifactRef>,
    pub omission: Option<OmissionReason>,
}

pub enum ContextRole {
    System,
    User,
    Assistant,
    Tool,
    Memory,
    Plan,
    Skill,
    Subagent,
}

pub enum SourceRef {
    Message(MessageId),
    Event(EventId),
    ToolExecution(ToolExecutionId),
    Memory(MemoryId),
    Artifact(ArtifactRef),
    Skill(SkillId),
    Plan(PlanId),
    Subagent(AgentSessionId),
}

pub struct ContextBudget {
    pub model_window: TokenCount,
    pub output_reserve: TokenCount,
    pub system_limit: TokenCount,
    pub memory_limit: TokenCount,
    pub plan_limit: TokenCount,
    pub conversation_limit: TokenCount,
    pub tool_result_limit: TokenCount,
    pub skill_limit: TokenCount,
}

pub struct CompressionResult {
    pub strategy: CompressionStrategy,
    pub original_bytes: usize,
    pub final_bytes: usize,
    pub original_tokens: TokenCount,
    pub final_tokens: TokenCount,
    pub kept_head: Option<Range>,
    pub kept_tail: Option<Range>,
    pub omitted_lines: usize,
    pub omitted_reason: OmissionReason,
}

pub struct ContextManifest {
    pub request_id: LlmRequestId,
    pub session_id: AgentSessionId,
    pub policy_version: u32,
    pub model_window: TokenCount,
    pub estimated_input_tokens: TokenCount,
    pub output_reserve: TokenCount,
    pub included: Vec<SourceRef>,
    pub omitted: Vec<OmittedSource>,
    pub compression_stats: Vec<CompressionStat>,
    pub manifest_hash: ContentHash,
}

pub struct CompressionStat {
    pub source: SourceRef,
    pub result: CompressionResult,
}

pub struct OmittedSource {
    pub source: SourceRef,
    pub reason: OmissionReason,
    pub original_tokens: TokenCount,
}

pub enum OmissionReason {
    Budget,
    Duplicate,
    Superseded,
    Irrelevant,
    ArtifactAvailable,
    MissingSource,
    PolicyDenied,
    PairRemoved,
}
```

### 5.2 领域服务

| 服务 | 职责 |
|---|---|
| `ContextAssembler` | 从会话、记忆、计划、Skill、工具结果动态组装 `ContextDraft` |
| `ContextCompressor` | 按 `CompressionProfile` 执行简单压缩 |
| `TokenEstimator` | 估算文本 token；第一版可用近似估算，后续接 tokenizer |
| `ContextPolicyEvaluator` | 选择策略、计算预算、决定保留/丢弃 |
| `MemoryRetriever` | 按三层记忆、任务相关性和预算检索 |
| `PlanInjector` | 注入计划摘要和当前步骤 |
| `SkillContextInjector` | 注入激活 Skill 的 Markdown 摘要/章节 |
| `ContextValidator` | 校验工具配对、角色合法性、预算和来源 |
| `ContextManifestBuilder` | 生成来源清单、压缩统计和 hash |

### 5.3 上下文策略

```rust
pub struct ContextPolicy {
    pub version: u32,
    pub default_compression: CompressionProfile,
    pub tool_profiles: BTreeMap<ToolName, CompressionProfile>,
    pub source_priorities: BTreeMap<ContextRole, Priority>,
    pub budget: BudgetPolicy,
    pub artifact_threshold_bytes: usize,
}

pub struct CompressionProfile {
    pub strategy: CompressionStrategy,
    pub max_tokens: TokenCount,
    pub head_ratio: f32,
    pub tail_ratio: f32,
    pub preserve_lines: bool,
    pub preserve_errors: bool,
    pub collapse_repeated_lines: bool,
    pub artifact_threshold_bytes: usize,
}

pub enum CompressionStrategy {
    None,
    HeadTail,
    TailOnly,
    TopN,
    SummaryOnly,
    DiffSummary,
    MarkdownSections,
    JsonShape,
}
```

规则：

1. `ContextPolicy` 属于 Context Engineering，可按项目/模型版本化。
2. 工具压缩策略按 `ToolName` 查找；缺失时按 `ToolKind`/`Backend` 回退到默认策略。
3. 策略必须确定性；同输入同策略同预算产生同结果。
4. 策略变更要版本化；`ContextManifest` 记录 `policy_version`。
5. 压缩不能改变工具结果的状态和 `call_id`；只改变文本呈现。

## 6. 上游来源与压缩策略

### 6.1 通用压缩算法

第一版只做简单压缩：

1. 规范化空白和 ANSI 控制字符；保留代码行号。
2. 按 token/字节预算计算保留窗口。
3. 保留头部和尾部，中间插入明确标记，例如 `[... 1234 tokens omitted ...]`。
4. 行级裁剪优先于字符级，避免截断 UTF-8 和代码行。
5. 错误/异常行优先保留；重复日志折叠并计数。
6. 大输出先落 artifact，再压缩摘要。
7. 不调用 LLM 做摘要；后续再评估语义压缩。

### 6.2 按工具类型的压缩

| 工具/来源 | 默认策略 | 保留重点 | 丢弃/折叠 |
|---|---|---|---|
| `read_file` | `HeadTail` | 文件头、导入/声明、文件尾 | 中间大段内容；保留行号和省略标记 |
| `list_dir` | `TopN` | 顶层结构、关键目录、总数 | 超量条目折叠为统计 |
| `find_files` | `TopN` | 最相关路径、总数 | 超出数量截断 |
| `search_text` | `TopN` | 匹配行、上下文、文件分组、总数 | 低相关/重复匹配 |
| `run_command` | `HeadTail + 错误优先` | 命令行、退出码、stderr、首尾输出、错误行 | 中间重复日志 |
| `read_process_output` | `TailOnly` | 最近输出、错误行、cursor | 历史输出（artifact 保留） |
| `write_file` / `edit_file` / `apply_patch` | `DiffSummary` | 路径、操作、前后 hash、变更统计 | 完整文件内容 |
| `web_search` | `TopN` | 标题、URL、snippet、发布日期 | 重复结果和低相关结果 |
| `memory_search` | `TopN` | layer、key、摘要、更新时间 | 低相关条目 |
| `ask_user` | `None` | 问题、选项、回答、补充 | 基本不压缩 |
| `skill_read` | `MarkdownSections` | 标题、摘要、当前任务相关章节 | 无关章节 |
| `spawn_subagent` / `SubagentResult` | `SummaryOnly` | 摘要、findings、citations、artifact | 完整轨迹 |
| `lsp_diagnostics` | `TopN + 分组` | error 优先、文件分组、位置、总数 | 低严重度/重复诊断；完整列表落 artifact |
| `lsp_definition` / `lsp_references` | `TopN + 去重` | 文件路径、范围、关键片段、引用数 | 重复位置和低相关位置 |
| `lsp_hover` | `SummaryOnly` | 类型、签名、关键文档 | 大段说明 |
| `lsp_document_symbols` | `树形摘要` | 顶层符号、关键子符号、总数 | 深层/大量符号 |
| `lsp_workspace_symbols` | `TopN` | 名称匹配度、路径、范围 | 低相关符号 |
| `lsp_code_actions` | `TopN` | 标题、kind、关联诊断 | 完整 edit |
| MCP 工具（未知） | `HeadTail` | 首尾、错误、结构化顶层字段 | 中间内容；标记 unknown profile |
| JSON 输出 | `JsonShape` | 顶层键、计数、关键字段、错误 | 大数组和重复结构 |

### 6.3 用户输入

- 当前用户输入必须完整保留，不压缩。
- 同一轮多个用户输入可按顺序合并，但保留各自 ID。
- 旧用户输入可按相关性保留；与当前任务无关的旧输入可以丢弃，但记录原因。
- 用户输入中的大段粘贴内容可按 `HeadTail` 压缩，并落 artifact；当前任务的关键部分必须保留。

### 6.4 工具结果

- 每个工具结果必须与对应 tool call 成对出现。
- 工具结果被压缩时保留 `call_id`、状态、错误码和 artifact 引用。
- 工具失败、拒绝、取消、超时、Unknown 必须保留状态和简短原因。
- 大输出落 artifact；上下文只放摘要和引用。
- 同一工具多次调用的重复输出可以折叠，但保留调用次数和最后一次结果。

### 6.5 记忆注入

- 三层记忆按 `Device → Norm → Project` 注入；设备层安全规则优先。
- `Device` 层常驻但限额；`Norm` 层只在编码任务注入；`Project` 层按 workspace 相关性和最近更新检索。
- 记忆条目有 token 限额；超出时按优先级/相关性裁剪。
- 记忆内容必须带 `memory_id` 和 `layer`，便于追溯。
- 记忆冲突按 `Project > Norm > Device` 处理，设备层安全规则不可覆盖。

### 6.6 计划注入

- 有 Plan 时注入计划摘要和当前步骤。
- 大计划只注入当前步骤、下一步和总进度，不注入全部历史步骤。
- 计划变更后，下一次组装使用最新计划。

### 6.7 Skill 注入

- `MarkdownOnly` Skill 激活后注入 Markdown 摘要和相关章节。
- `Functional` Skill 注入简短使用说明；工具 schema 通过工具列表提供，不重复塞入上下文。
- 多个 Skill 按激活顺序和优先级注入；冲突时记录并让 Agent 决策。
- Skill 文档受 token 预算限制；超出时只保留标题、摘要和当前任务相关章节。

## 7. 动态组装流程

### 7.1 输入

```text
AgentSession snapshot
  + Plan
  + Pending question/tool/approval
  + Tool results
  + Memory search results
  + Active skills / MCP tools
  + Model window / output reserve
  + Context policy version
```

### 7.2 步骤

```text
1. 读取会话快照和预算
2. 收集必须段：系统指令、设备层安全规则、当前用户输入、pending 问题/审批
3. 收集工具调用和结果，校验配对
4. 收集计划、记忆、Skill 文档、子 Agent 结果
5. 为每个来源选择 CompressionProfile，执行简单压缩
6. 计算 token 估算和预算占用
7. 按优先级保留/压缩/丢弃
8. 校验工具配对、角色顺序、预算和来源完整性
9. 生成 ContextDraft + ContextManifest
10. 交给 Model Gateway 转成 provider 请求
```

### 7.3 优先级

从高到低：

1. 系统安全规则、设备层安全约束；
2. 当前用户输入；
3. pending question / approval / 当前工具调用配对；
4. 当前计划和当前步骤；
5. 最近对话和最近工具结果；
6. 项目层记忆和范式层记忆；
7. 激活 Skill 文档；
8. 旧对话、旧工具结果、低相关记忆；
9. 可丢弃的摘要和缓存。

规则：

- 高优先级来源先占预算。
- 低优先级来源只能使用剩余预算。
- 不允许为了保留低优先级内容而丢弃当前用户输入或工具配对。
- 超预算时先压缩，再丢弃；丢弃必须记录 `OmissionReason`。

### 7.4 预算分配

默认预算建议（可配置）：

| 部分 | 默认比例 | 说明 |
|---|---|---|
| 输出预留 | 20% | 至少保留 `min_output_tokens` |
| 系统 + 设备安全 | 10% | 硬约束 |
| 当前用户输入 + pending | 15% | 必须完整 |
| 计划 | 5% | 摘要 + 当前步骤 |
| 近期对话 + 工具结果 | 30% | 按配对和优先级 |
| 记忆 | 15% | 三层记忆 |
| Skill / 其他 | 5% | 文档摘要 |

说明：

1. 比例是默认值，不是硬编码；按模型窗口和任务类型调整。
2. 必须保证 `input + output_reserve <= model_window`。
3. 当前用户输入超出预算时，优先保留其关键部分并落 artifact，不能静默截断。
4. 工具结果超预算时优先压缩，不直接丢弃配对。

### 7.5 动态性要求

1. 每次 LLM 请求都重新组装；不能把上一次的 `ContextDraft` 直接复用。
2. 会话状态、工具结果、记忆、计划、Skill 激活状态变化后，下一次组装必须反映变化。
3. 流式输出不改变上下文事实；只影响显示。
4. 重放时使用已记录的上下文清单和响应，不重新调用模型；严格回放可复用 `ContextManifest`。
5. Prompt cache 只是 provider 优化，不改变上下文内容。

## 8. 命令与事件

### 8.1 命令

| 命令 | 发起方 | 目标 | 说明 |
|---|---|---|---|
| `AssembleContext` | Agent/LLM 节点 | ContextAssembler | 为一次 LLM 请求组装上下文 |
| `CompactContext` | Agent/策略 | ContextCompressor | 主动压缩当前上下文 |
| `RebuildContext` | 恢复/评估 | ContextAssembler | 从会话和存储重建上下文 |
| `UpdateContextPolicy` | 配置/管理员 | ContextPolicy | 更新策略并版本化 |

### 8.2 事件

| 事件 | 产生方 | 稳定名称 |
|---|---|---|
| ContextAssembled | Context Engineering | `theta.context.assembled.v1` |
| ContextCompressed | Context Engineering | `theta.context.compressed.v1` |
| ContextBudgetExceeded | Context Engineering | `theta.context.budget_exceeded.v1` |
| ContextSegmentDropped | Context Engineering | `theta.context.segment_dropped.v1` |
| ContextManifestRecorded | Context Engineering | `theta.context.manifest_recorded.v1` |
| MemoryInjected | Context Engineering | `theta.context.memory_injected.v1` |

事件规则：

1. `ContextAssembled` 携带 `request_id`、`session_id`、`policy_version`、`manifest_ref`、token 统计。
2. `ContextSegmentDropped` 必须携带来源、原因和原始引用。
3. 大文本不进入事件；使用 manifest/artifact 引用。
4. 同一 `request_id` 的组装事件幂等；重复消费忽略。

## 9. 不变量

1. 上下文是派生视图，不是事实来源；`AgentSession` 才是事实来源。
2. 当前用户输入和 pending question/approval 必须包含。
3. tool call 和 tool result 必须成对保留或成对删除。
4. 系统安全规则和设备层安全约束优先级最高，不能被低层覆盖。
5. 输入 token + 输出预留不得超过模型窗口。
6. 压缩必须确定性、可回放，并记录策略版本。
7. 压缩不允许静默丢失；每个丢弃都有 `OmissionReason` 和来源引用。
8. 大输出只保留摘要和 artifact 引用。
9. 上下文组装不得修改 `AgentSession` 或其他聚合。
10. 每次组装产生 `ContextManifest`，记录来源、压缩、预算和 hash。
11. 记忆注入必须带 `memory_id` 和 `layer`。
12. 计划注入必须反映最新计划；旧计划不能覆盖新计划。
13. Skill 文档注入受激活状态和 token 预算限制。
14. 领域层不出现 provider 私有类型；provider 映射在 Model Gateway/ACL。
15. 重放使用已记录响应和上下文清单，不重新调用模型。

## 10. 事务、一致性与恢复

### 10.1 事务边界

| 操作 | 事务 |
|---|---|
| 上下文组装 | 无业务事务；读取会话快照/记忆/artifact，生成草稿 |
| 上下文清单持久化 | `context_manifests` 追加写 |
| 摘要/压缩缓存 | `summaries` 可重建，不作为事实来源 |
| 记忆检索 | 只读；不修改 MemoryEntry |
| LLM 请求 | 由 AgentSession 记录请求/响应事件 |

原则：

1. 上下文组装不修改 `AgentSession`。
2. 组装使用快照，避免读取到半更新状态。
3. `ContextManifest` 与 LLM 请求事件通过 `request_id` 关联。
4. 摘要/缓存丢失可从原始内容重建。

### 10.2 恢复

- 恢复时重新组装上下文，不直接复用旧草稿。
- 严格回放使用已记录的 `ContextManifest` 和 LLM 响应，不重新调用模型。
- 如果原始 artifact 丢失，记录 `ContextSourceMissing`，不能静默编造内容。
- pending question/approval 在恢复时必须重新询问，相关上下文重新注入。
- 大输出 artifact 缺失时，上下文只保留摘要和缺失标记。

## 11. 代码落地建议

```text
src/domain/
  context/
    budget.rs          # ContextBudget / BudgetPolicy
    policy.rs          # ContextPolicy / CompressionProfile
    segment.rs         # ContextSegment / SourceRef / Priority
    compression.rs     # CompressionResult / OmissionReason
    manifest.rs        # ContextManifest / ContextManifestBuilder
    events.rs
  context/memory/      # 或独立 memory 模块
    entry.rs
    search.rs

src/application/
  context/
    assembler.rs       # ContextAssembler
    compressor.rs      # ContextCompressor
    token_estimator.rs # TokenEstimator
    policy.rs          # ContextPolicyEvaluator
    memory_retriever.rs
    plan_injector.rs
    skill_injector.rs

src/ports/
  token_estimator.rs
  context_store.rs
  artifact_store.rs
  memory_search.rs

src/infrastructure/
  context/
    heuristic_tokenizer.rs
    sqlite_context_store.rs
    summary_store.rs
```

与当前代码的差距：

| 当前 | 目标 |
|---|---|
| `AgentActor` 直接组装 `ChatRequest` | 抽出 `ContextAssembler`，按策略动态组装 |
| 工具结果直接进入上下文 | 按工具类型压缩，保留配对和 artifact |
| 无 token 估算 | 增加 `TokenEstimator` 和预算控制 |
| 无记忆注入 | 增加三层记忆检索和注入 |
| 无 Skill 文档注入 | 增加激活 Skill 的 Markdown 注入 |
| 无上下文清单 | 增加 `ContextManifest` 和审计事件 |
| 无压缩策略 | 增加 `ContextPolicy` / `CompressionProfile` |

## 12. 演进顺序

1. 冻结 `ContextSegment`、`SourceRef`、`ContextBudget`、`ContextManifest` 和策略版本。
2. 抽出 `ContextAssembler`，先做动态组装，不改变现有行为。
3. 增加 `TokenEstimator` 和预算检查。
4. 实现工具结果压缩策略：`read_file`、`list_dir`、`search_text`、`run_command`、`web_search`、`lsp_diagnostics` / `lsp_definition` / `lsp_references`。
5. 增加 artifact 阈值和摘要 + 引用。
6. 接入三层记忆注入。
7. 接入 Plan 和 Skill 文档注入。
8. 持久化 `ContextManifest`，支持回放和排障。
9. 再评估语义压缩/LLM 摘要，不作为第一版前提。

## 13. 待决策

| 编号 | 问题 | 当前建议 |
|---|---|---|
| C1 | Token 估算用近似还是 provider tokenizer？ | 第一版近似 + 可注入 tokenizer，后续精确化 |
| C2 | 压缩按字符还是按行/ token？ | 行级优先，token 预算控制 |
| C3 | 是否允许 LLM 摘要？ | 第一版不允许；只做确定性压缩 |
| C4 | 工具压缩策略配置放在哪里？ | Context Engineering 的 `ContextPolicy`，按工具名查找 |
| C5 | 默认预算比例是否固定？ | 可配置；第一版用文档默认值 |
| C6 | `ContextManifest` 是否入事件日志？ | 是，记录引用和统计，不入大文本 |
| C7 | 旧对话何时摘要/丢弃？ | 先按近期窗口保留，超预算再摘要/丢弃 |
| C8 | 是否支持 prompt cache？ | 支持 provider cache，但不改变上下文语义 |
| C9 | 子 Agent 结果如何压缩？ | 只注入摘要 + findings + artifact |
| C10 | 流式输出是否进入上下文？ | 否；只记录最终响应或摘要 |
| C11 | 记忆检索失败如何降级？ | 降级为无记忆，记录失败，不阻塞 LLM 请求 |
| C12 | artifact 缺失如何恢复？ | 标记 `ContextSourceMissing`，保留摘要和缺失标记 |

## 14. 与现有文档的关系

1. `docs/ddd-analysis.md` 已把 Context Engineering 标为核心支撑域；本文把上下文压缩、预算和动态组装具体化。
2. `docs/tool-system.md` 的工具输出、artifact、记忆三层和 Skill/MCP 注入由本文统一消费；工具侧只负责产生 `ToolOutput` 摘要和引用。
3. `docs/multi-agent-system.md` 的子 Agent 结果必须以摘要 + artifact 进入父上下文；完整轨迹不进入。
4. 当前 `AgentActor` 直接构建 `ChatRequest` 的行为应改为调用 `ContextAssembler`；上下文不是持久化消息列表的直接复制。
5. 本文把“每次 LLM 请求动态组装上下文”作为硬规则；任何缓存都只能是可重建的派生缓存。

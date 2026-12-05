# 代码智能与 LSP 支持设计（DDD 建模稿）

状态：设计草案，尚未实现。  
定位：LSP 是代码智能能力，不是替代编译器/测试，也不是让 Agent 绕过 workspace 读文件。  
目标：让 Agent 在排查错误、理解调用关系和定位符号时，用语言服务器获取精确、少量、可引用的信息，而不是逐个文件通读。

相关文档：

- [工具系统设计（DDD 建模稿）](./tool-system.md)
- [上下文工程设计（DDD 建模稿）](./context-engineering.md)
- [多 Agent 协作设计（DDD 建模稿）](./multi-agent-system.md)
- [Coding Agent 架构设计](./agent-architecture.md)
- [完整 DDD 分析](./ddd-analysis.md)

## 1. 业务定位

排查错误时，逐文件阅读的代价很高：上下文大、token 贵、容易遗漏调用关系。LSP 提供的价值是：

1. **精确定位**：直接返回错误位置、定义、引用、类型和符号，而不是把整个文件塞进上下文。
2. **缩小阅读范围**：先看 diagnostics，再按定义/引用打开少量相关位置。
3. **结构化观测**：诊断、位置、符号是结构化数据，便于压缩、去重和引用。
4. **编辑后验证**：文件修改后刷新 diagnostics，形成“编辑 → 诊断 → 修复”的闭环。
5. **少读文件**：Agent 可以先查 LSP，再决定是否 `read_file`，减少无目的读取。

边界：

- LSP 是观测来源，不是最终裁判；编译/测试结果仍优先。
- LSP 不负责修改代码；格式化、重命名、应用 code action 暂不进入第一版。
- LSP server 是受管理的本地进程，不是 MCP server，也不是安全边界。
- LSP 结果不直接成为事实；进入上下文前由 Context Engineering 压缩。

## 2. 业务抽取

### 2.1 业务能力

| 业务能力 | 业务结果 | 主要参与者 |
|---|---|---|
| 诊断查询 | 返回文件/工作区的 error、warning、info | Agent、LSP Manager |
| 定义跳转 | 返回符号定义位置 | Agent、LSP Manager |
| 引用查询 | 返回符号被引用位置 | Agent、LSP Manager |
| 悬停信息 | 返回类型、文档、签名 | Agent、LSP Manager |
| 文档符号 | 返回文件结构树 | Agent、LSP Manager |
| 工作区符号 | 按名称搜索符号 | Agent、LSP Manager |
| Code Action 查询 | 返回可用修复建议，不自动应用 | Agent、LSP Manager |
| Server 管理 | 启动、初始化、同步文档、停止、崩溃恢复 | LSP Manager、Workspace & Tooling |
| 结果压缩 | 诊断/位置/符号按策略裁剪 | Context Engineering |

### 2.2 核心业务规则

1. LSP 查询是只读能力，默认自动允许；不修改 workspace。
2. LSP server 只能来自配置的、可信的本地命令；不允许 Agent 自动下载或运行任意 server。
3. 路径必须位于 workspace 内；位置必须合法。
4. 文件变更后必须同步文档或使缓存失效；diagnostics 不能返回过期版本。
5. 一个 workspace + language 最多一个活跃 server 实例。
6. LSP 失败是 observation，不是 Agent 崩溃；可降级到编译/测试/手动读取。
7. LSP 结果必须带文件路径、范围和版本/时间，便于追溯。
8. 大结果截断并落 artifact；上下文只放摘要和引用。
9. LSP 工具与普通能力工具平级：同一 `ToolRegistry`、`ToolExecutor`、`ToolExecution` 和审批链路。
10. 第一版 LSP 工具只读，不提供格式化、重命名、应用 code action、写文件。

## 3. 子域与限界上下文

### 3.1 子域

| 子域 | 类型 | 负责 | 投入策略 |
|---|---|---|---|
| 代码智能 | **支撑域** | LSP server 生命周期、文档同步、诊断、符号、位置查询 | 自研薄客户端 + 复用 LSP 协议库 |
| 工作区与工具 | 支撑域 | 文件读写、路径策略、工具执行、artifact | 自研 + 复用 |
| 上下文工程 | 核心支撑 | LSP 结果压缩、去重、预算、注入 | 自研 |
| 能力扩展 | 支撑域 | LSP server 配置、语言映射、未来 Skill/MCP | 薄适配 |
| 运行时投递 | 通用域 | 事件、任务、生命周期 | 复用 runtime |
| 持久化 | 通用域 | server 配置、诊断缓存（可重建）、artifact | SQLite 优先 |

### 3.2 限界上下文

| 上下文 | 拥有的状态 | 核心语言 | 不负责 |
|---|---|---|---|
| **Code Intelligence** | LspServerInstance、LspDocument、DiagnosticsSnapshot、ServerCapabilities | LspServer、LspDocument、Diagnostic、Location、Symbol | 文件内容、Agent 决策、上下文压缩 |
| **Workspace & Tooling** | ToolExecution、WorkspacePath、FileChange、Artifact | Path、FileChange、ToolOutput | LSP 协议、server 生命周期 |
| **Context Engineering** | CompressionProfile、ContextManifest | ContextSegment、CompressionResult | LSP 请求、server 状态 |
| **Agent Orchestration** | AgentSession、ToolCall、ToolResult | ToolCall、ToolResult | LSP 实现、诊断缓存 |
| **Capability Extension** | LspServerConfig、LanguageMapping | LspServerId、LanguageId、RootMarker | server 运行时状态 |
| **Persistence** | lsp_servers、lsp_diagnostics_cache、artifacts | LspStore、ArtifactStore | LSP 决策、上下文策略 |

### 3.3 上下文映射

```text
[Agent Orchestration]
  │ ToolCall(lsp_*)
  v
[Workspace & Tooling / ToolRouter] ──> [Code Intelligence]
                                      ├── LSP server 进程
                                      ├── 文档同步
                                      └── diagnostics / locations / symbols
                                            │
                                            v
                                   [Context Engineering] ──> LLM

[Workspace & Tooling] ──FileChanged/FileWritten──> [Code Intelligence]
[Capability Extension] ──LspServerConfig──> [Code Intelligence]
[Context Engineering] ──CompressionProfile──> LSP ToolOutput
```

| 上游 | 下游 | 关系 | 契约 |
|---|---|---|---|
| Agent Orchestration | Workspace & Tooling | Partnership | `ToolCall(lsp_*)` / `ToolResult` |
| Workspace & Tooling | Code Intelligence | Customer/Supplier | LSP 查询请求、文件变更通知 |
| Capability Extension | Code Intelligence | Customer/Supplier | `LspServerConfig`、语言映射 |
| Code Intelligence | Context Engineering | Published Language | `ToolOutput`（诊断/位置/符号） |
| Code Intelligence | Persistence | Shared Infrastructure | server 配置、可重建缓存 |

## 4. 统一语言

| 术语 | 定义 | 反例 / 边界 |
|---|---|---|
| LSP | Language Server Protocol，编辑器/语言服务器之间的标准协议 | 不是 MCP，不是编译器 |
| LSP Server | 提供语言智能的本地进程 | 不是 Agent，不是工具调用本身 |
| LSP Client | theta 侧的协议客户端，由 LSP Manager 使用 | 不直接改 AgentSession |
| LspServerInstance | 一个 workspace + language 的 server 实例 | 不是全局单例 |
| LspDocument | 已打开/同步到 server 的文件版本 | 不是 workspace 文件本身 |
| DiagnosticsSnapshot | 某个文件版本在某个时刻的诊断结果 | 不是永久事实 |
| Diagnostic | 错误/警告/信息及其范围和代码 | 不是编译/测试的最终结论 |
| Location | 文件路径 + 范围 | 不是文件内容 |
| Symbol | 文件/工作区中的命名符号 | 不是稳定跨版本 API |
| CodeAction | 针对诊断的修复建议 | 第一版不自动应用 |
| Position | 工具输入的行/列位置 | 需要明确 1-based 和 UTF-16 转换 |
| LSP Tool | 一组只读代码智能能力工具 | 不是编排工具 |

## 5. 工具目录

LSP 工具属于 `ToolKind::Capability`，`ToolAccess::ReadOnly`，`ToolBackend::Lsp`，与普通能力工具平级。

| 工具 | 参数 | 结果 | 说明 |
|---|---|---|---|
| `lsp_diagnostics` | `path?`, `severity?`, `limit?` | diagnostics[] + 文件/版本 | 有 path 查文件；无 path 查已缓存工作区诊断 |
| `lsp_definition` | `path`, `line`, `column` | locations[] | 定义位置 |
| `lsp_references` | `path`, `line`, `column`, `include_declaration?` | locations[] | 引用位置 |
| `lsp_hover` | `path`, `line`, `column` | markdown/plaintext + range | 类型/文档/签名 |
| `lsp_document_symbols` | `path` | symbol tree | 文件结构 |
| `lsp_workspace_symbols` | `query`, `limit?` | symbols[] | 工作区符号搜索 |
| `lsp_code_actions` | `path`, `range`, `kinds?` | code actions[] | 只返回建议，不应用 |
| `lsp_status` | `path?` | server 状态、语言、root、capabilities | 只读状态视图 |

### 5.1 位置约定

- 工具输入使用 **1-based line、1-based column**。
- `column` 按 Unicode scalar（Rust `char`）计数，不是字节。
- 适配器转换为 LSP 的 0-based UTF-16 `Position`；转换必须集中在一个模块。
- 范围 `end` 为排他；越界位置返回参数错误，不做静默修正。
- 结果中的位置统一转换回 workspace-relative path + 1-based line/column。

### 5.2 结果对象

```rust
pub struct LspLocation {
    pub path: WorkspacePath,
    pub range: LspRange,
    pub snippet: Option<String>,
}

pub struct LspRange {
    pub start_line: u32,
    pub start_column: u32,
    pub end_line: u32,
    pub end_column: u32,
}

pub struct LspDiagnostic {
    pub path: WorkspacePath,
    pub range: LspRange,
    pub severity: LspSeverity,
    pub code: Option<String>,
    pub source: Option<String>,
    pub message: String,
    pub related: Vec<LspLocation>,
}

pub enum LspSeverity {
    Error,
    Warning,
    Information,
    Hint,
}

pub struct LspSymbol {
    pub name: String,
    pub kind: LspSymbolKind,
    pub path: Option<WorkspacePath>,
    pub range: Option<LspRange>,
    pub children: Vec<LspSymbol>,
}
```

规则：

1. 所有路径都必须是 workspace-relative；绝对路径和越界路径拒绝。
2. 结果带 `server_id`、`language_id` 和必要时 `document_version`。
3. 结果大小有上限；超限截断并落 artifact。
4. diagnostics 按严重度、文件、位置稳定排序；同一诊断去重。
5. 位置结果附带少量代码片段，避免 Agent 再读整个文件。
6. LSP 不可用时返回 `Unavailable` 观测，并提示降级到编译/测试/手动读取。

## 6. 战术设计：聚合与实体

### 6.1 LspServerInstance（聚合根）

```rust
pub struct LspServerInstance {
    pub server_id: LspServerId,
    pub workspace_id: WorkspaceId,
    pub language_id: LanguageId,
    pub root_path: WorkspacePath,
    pub command: LspCommand,
    pub state: LspServerState,
    pub capabilities: LspServerCapabilities,
    pub documents: BTreeMap<WorkspacePath, LspDocument>,
    pub started_at: Option<Timestamp>,
    pub last_error: Option<String>,
}

pub enum LspServerState {
    Stopped,
    Starting,
    Running,
    Failed,
    Stopping,
}

pub struct LspDocument {
    pub path: WorkspacePath,
    pub language_id: LanguageId,
    pub version: u64,
    pub state: LspDocumentState,
    pub last_diagnostics_version: Option<u64>,
}

pub enum LspDocumentState {
    Closed,
    Open,
    Synced,
}
```

不变量：

1. 一个 workspace + language 最多一个 `LspServerInstance`。
2. 只有 `Running` 状态可以处理请求。
3. 文档版本单调递增；`Open/Synced` 的版本必须与文件内容一致。
4. 文件修改后先同步文档或使诊断失效，再允许返回 diagnostics。
5. 文档路径必须位于 workspace 内。
6. server 崩溃只影响该实例；后续请求可以重启。
7. `LspServerInstance` 不持有 AgentSession 状态，也不修改 workspace 文件。

### 6.2 DiagnosticsSnapshot（读模型）

```rust
pub struct DiagnosticsSnapshot {
    pub path: WorkspacePath,
    pub document_version: Option<u64>,
    pub diagnostics: Vec<LspDiagnostic>,
    pub generated_at: Timestamp,
    pub source: DiagnosticSource, // Push | Pull | Cache
}
```

- 诊断缓存是可重建读模型，不是事实来源。
- `document_version` 与当前文档版本不一致时，缓存视为过期。
- 文件变更、文档关闭、server 重启时使缓存失效。
- 工作区级诊断可以聚合多个文件的 snapshot，但必须标注来源和生成时间。

### 6.3 LspServerConfig

```rust
pub struct LspServerConfig {
    pub server_id: LspServerId,
    pub language_id: LanguageId,
    pub command: String,
    pub args: Vec<String>,
    pub root_markers: Vec<String>,
    pub initialization_options: Option<serde_json::Value>,
    pub trust: TrustLevel,
    pub enabled: bool,
}
```

规则：

1. 只允许配置中声明的 server 命令；Agent 不能自动下载或执行任意命令。
2. `root_markers` 用于确定 workspace root（如 `Cargo.toml`、`package.json`、`pyproject.toml`）。
3. `trust` 决定是否允许自动启动；`ExternalUntrusted` 默认需要用户确认或配置放行。
4. server 配置变更需要重启实例；版本化配置便于排障。

### 6.4 LSP Manager（领域服务）

| 职责 | 说明 |
|---|---|
| 选择 server | 按语言/文件路径/root marker 选择配置 |
| 启动/初始化 | 启动进程、发送 `initialize`、记录 capabilities |
| 文档同步 | `didOpen` / `didChange` / `didClose` |
| 查询路由 | diagnostics、definition、references、hover、symbols、code actions |
| 诊断缓存 | 接收 push 诊断或主动 pull，维护 snapshot |
| 生命周期 | 停止、重启、崩溃回收、进程树清理 |
| 结果转换 | 原始 LSP 类型 → domain 类型（不泄漏 `lsp-types`） |
| 预算/截断 | 按配置限制结果数量，交给 Context Engineering 压缩 |

## 7. 状态机

### 7.1 LspServerInstance

```text
Stopped -> Starting -> Running
Starting -> Failed
Running -> Stopping -> Stopped
Running -> Failed
Failed -> Starting（重试）
```

### 7.2 LspDocument

```text
Closed -> Open -> Synced
Open -> Closed
Synced -> Closed
Synced -> Synced（版本递增）
```

### 7.3 DiagnosticsSnapshot

```text
Missing -> Current
Current -> Stale（文件变更/版本不匹配）
Stale -> Current（重新诊断）
Current -> Missing（server 停止/文档关闭）
```

## 8. 命令与事件

### 8.1 命令

| 命令 | 发起方 | 目标 | 说明 |
|---|---|---|---|
| `StartLspServer` | LSP Manager/Agent | LspServerInstance | 按需启动 |
| `StopLspServer` | LSP Manager/系统 | LspServerInstance | 停止并清理 |
| `OpenLspDocument` | LSP Manager | LspServerInstance | 同步文件到 server |
| `ChangeLspDocument` | LSP Manager | LspServerInstance | 文件变更后同步 |
| `CloseLspDocument` | LSP Manager | LspServerInstance | 关闭文档 |
| `RequestDiagnostics` | Agent | LSP Manager | 查询诊断 |
| `RequestDefinition` | Agent | LSP Manager | 查询定义 |
| `RequestReferences` | Agent | LSP Manager | 查询引用 |
| `RequestHover` | Agent | LSP Manager | 查询悬停信息 |
| `RequestSymbols` | Agent | LSP Manager | 文件/工作区符号 |
| `RequestCodeActions` | Agent | LSP Manager | 查询修复建议，不应用 |

### 8.2 事件

| 事件 | 产生方 | 稳定名称 |
|---|---|---|
| LspServerStarted | Code Intelligence | `theta.lsp.server_started.v1` |
| LspServerStopped | Code Intelligence | `theta.lsp.server_stopped.v1` |
| LspServerFailed | Code Intelligence | `theta.lsp.server_failed.v1` |
| LspDocumentOpened | Code Intelligence | `theta.lsp.document_opened.v1` |
| LspDocumentChanged | Code Intelligence | `theta.lsp.document_changed.v1` |
| LspDocumentClosed | Code Intelligence | `theta.lsp.document_closed.v1` |
| LspDiagnosticsUpdated | Code Intelligence | `theta.lsp.diagnostics_updated.v1` |
| LspDiagnosticsStale | Code Intelligence | `theta.lsp.diagnostics_stale.v1` |
| LspCodeActionsReturned | Code Intelligence | `theta.lsp.code_actions_returned.v1` |

事件规则：

1. 事件携带 `server_id`、`language_id`、`workspace_id`；诊断事件还要带 `path` 和 `document_version`。
2. 大结果不进入事件，使用 `ToolExecution` + artifact 引用。
3. 诊断更新事件只表示缓存变化，不代表 Agent 已读取。
4. 同一版本诊断重复推送按 `path + version + hash` 幂等。

## 9. 策略与不变量

### 9.1 审批与安全

| 操作 | 默认策略 |
|---|---|
| `lsp_diagnostics` / `lsp_definition` / `lsp_references` / `lsp_hover` / `lsp_document_symbols` / `lsp_workspace_symbols` / `lsp_code_actions` | 自动允许（只读） |
| `lsp_status` | 自动允许（只读） |
| 启动配置中可信的 LSP server | 配置放行或首次确认 |
| 启动未配置/不可信 server | 默认拒绝 |
| 格式化/重命名/应用 code action | 第一版不提供 |

规则：

1. LSP server 命令只来自配置；不允许 Agent 任意执行 shell 命令来启动 server。
2. server 进程属于 Code Intelligence，不属于某个工具调用；工具调用只记录查询的 `ToolExecution`。
3. LSP 查询不修改 workspace；不触发文件写入。
4. server 进程可能读取 workspace；路径仍然受 workspace 边界约束。
5. LSP 失败和崩溃不影响 Agent 主循环。

### 9.2 文件同步

1. 文件写入/编辑/删除后，Workspace & Tooling 发布 `FileChanged`；Code Intelligence 使对应诊断失效并同步文档。
2. 查询前如果文档未打开，先 `didOpen`；文档版本从 1 开始。
3. 文件变化后 `didChange` 版本递增；不能用旧版本诊断响应新查询。
4. 删除文件时 `didClose` 并清除诊断。
5. server 重启后重新打开必要文档，诊断缓存重建。
6. 不同语言 server 对同一文件由语言映射决定，不重复打开。

### 9.3 结果与压缩

1. diagnostics 按 severity、path、range 排序；同一诊断去重。
2. definitions/references 去重并按文件分组；默认限制数量，超出落 artifact。
3. hover 只保留类型/签名/关键文档；超长文档截断。
4. document symbols 保留树形摘要，限制深度和子节点数量。
5. workspace symbols 按名称匹配和数量限制。
6. code actions 只返回标题、kind、诊断和编辑摘要，不返回完整 edit。
7. 所有结果由 Context Engineering 按 `CompressionProfile` 再次裁剪；LSP 侧先做结构限制。

### 9.4 不变量

1. LSP 工具是只读能力工具，与普通工具平级。
2. 路径必须位于 workspace 内。
3. 位置必须合法；1-based/UTF-16 转换集中处理。
4. 诊断必须带 document version 或生成时间；版本不匹配视为过期。
5. 一个 workspace + language 最多一个活跃 server。
6. server 失败不终止 Agent；工具返回失败观测。
7. 大结果必须截断并落 artifact。
8. 第一版不提供写操作；格式化/重命名/应用 code action 后续再设计。
9. LSP 不替代编译/测试；最终结论以编译/测试为准。
10. LSP 结果进入上下文前必须经过 Context Engineering。

## 10. 上下文工程与 LSP

LSP 结果是工具结果的一种，统一进入 Context Engineering。建议压缩策略：

| 结果 | 压缩策略 | 保留重点 |
|---|---|---|
| `lsp_diagnostics` | `TopN + 分组` | error 优先、文件分组、首尾位置、总数；完整列表落 artifact |
| `lsp_definition` | `TopN` | 最相关定义、文件路径、范围、片段 |
| `lsp_references` | `TopN + 去重` | 按文件分组、引用数量、关键片段 |
| `lsp_hover` | `SummaryOnly` | 类型/签名、关键文档；去掉大段说明 |
| `lsp_document_symbols` | `树形摘要` | 顶层符号、关键子符号、总数 |
| `lsp_workspace_symbols` | `TopN` | 名称匹配度、路径、范围 |
| `lsp_code_actions` | `TopN` | 标题、kind、关联诊断；不注入完整 edit |

规则：

1. LSP 结果和普通工具结果使用同一 `ToolResult` / `ToolOutput` 通道。
2. diagnostics 优先保留 error，其次 warning；info/hint 可折叠。
3. 位置结果必须带片段或可快速读取的路径；否则 Agent 仍需要 `read_file`。
4. 完整诊断/引用列表落 artifact，上下文只放摘要和引用。
5. 版本/时间信息必须保留，避免把旧诊断当成新事实。

## 11. 事务、一致性与恢复

### 11.1 事务边界

| 操作 | 事务 |
|---|---|
| LSP server 启动/停止 | `LspServerInstance` 内存状态 + 事件；不写 AgentSession |
| 文档同步 | 内存文档状态；版本单调 |
| 诊断缓存更新 | 读模型更新，可重建 |
| LSP 工具调用 | `ToolExecution` 事务 + 结果事件 |
| 配置变更 | `lsp_servers` 配置事务 |

原则：

1. LSP 状态不进入 `AgentSession`；只通过工具结果影响 Agent。
2. 诊断缓存不是事实来源，可随时重建。
3. 工具调用仍然记录输入、输出摘要、错误和 artifact。
4. server 状态和文件变更通过事件同步，不共享内存锁。

### 11.2 恢复

1. 恢复会话时不恢复 LSP server 进程；首次查询时按需重启。
2. 诊断缓存可以重建；不能把旧进程的诊断直接当成当前事实。
3. 文件已变化但诊断未刷新时，返回 `Stale` 或触发重新诊断。
4. server 无法启动时返回 `Unavailable`，Agent 可降级到编译/测试/手动读取。
5. pending LSP 请求在取消/超时后清理，不泄漏请求 ID。

## 12. 代码落地建议

```text
src/domain/
  code_intelligence/
    server.rs          # LspServerInstance / LspServerState
    document.rs        # LspDocument / DocumentState
    diagnostic.rs      # DiagnosticsSnapshot / LspDiagnostic
    location.rs        # LspLocation / LspRange
    symbol.rs          # LspSymbol
    config.rs          # LspServerConfig / LanguageMapping
    events.rs
    repository.rs

src/application/
  code_intelligence/
    lsp_manager.rs     # 生命周期、文档同步、请求路由
    lsp_service.rs     # 查询用例
    compression.rs     # LSP 结果结构限制（上下文压缩在 Context Engineering）
  tooling/
    lsp_tools.rs       # lsp_* 工具适配

src/ports/
  lsp_client.rs        # 协议客户端端口
  lsp_process.rs       # server 进程端口
  lsp_store.rs

src/infrastructure/
  lsp/
    client.rs          # LSP 协议实现/适配
    process.rs         # 子进程、stdio、进程树
    rust_analyzer.rs   # Rust 配置示例
    typescript.rs      # TypeScript 配置示例
    config.rs
```

与当前代码的差距：

| 当前 | 目标 |
|---|---|
| 无 LSP | 增加 Code Intelligence 上下文和 LSP Manager |
| 无文档同步 | 文件变更后 didOpen/didChange/didClose |
| 无诊断缓存 | 增加 DiagnosticsSnapshot 和过期策略 |
| 无位置转换 | 增加 1-based/UTF-16 统一转换 |
| 无 LSP 工具 | 增加 diagnostics/definition/references/hover/symbols/code actions |
| 无上下文压缩 | 在 Context Engineering 增加 LSP 压缩策略 |

## 13. 演进顺序

1. 冻结 LSP 工具契约、位置约定和结果对象。
2. 实现 `LspServerConfig`、语言映射和进程管理。
3. 实现 `didOpen/didChange/didClose` 和 `lsp_diagnostics`。
4. 实现 `lsp_definition`、`lsp_references`、`lsp_hover`。
5. 实现 `lsp_document_symbols`、`lsp_workspace_symbols`。
6. 接入 `lsp_code_actions`（只返回建议，不应用）。
7. 接入 Context Engineering 的 LSP 压缩策略和 artifact。
8. 接入多 Agent 只读 profile（可选）。
9. 再评估格式化/重命名/应用 code action。

## 14. 待决策

| 编号 | 问题 | 当前建议 |
|---|---|---|
| L1 | 第一版支持哪些语言/server？ | 先 Rust + TypeScript，配置化扩展 |
| L2 | 诊断用 push 还是 pull？ | 优先 push 缓存；支持 pull 的 server 用 pull |
| L3 | 是否支持工作区级诊断？ | 支持缓存视图；全量刷新需显式请求 |
| L4 | 位置参数用 1-based 还是 0-based？ | 工具层 1-based；内部转换 UTF-16 |
| L5 | LSP server 自动启动还是显式启动？ | 首次查询按需自动启动（仅可信配置） |
| L6 | 未配置 server 是否允许 Agent 安装？ | 不允许；只能使用配置声明的 server |
| L7 | Code Action 是否第一版应用？ | 第一版只查询，不应用 |
| L8 | 多 Agent 子 Agent 是否允许 LSP 只读查询？ | 允许配置内只读查询；禁止写操作 |
| L9 | 诊断缓存是否持久化？ | 可持久化但可重建；默认内存缓存 |
| L10 | LSP 不可用时如何降级？ | 提示编译/测试/手动读取，不阻塞 Agent |
| L11 | LSP 结果压缩阈值？ | 先按 TopN/分组，细节落 artifact |
| L12 | monorepo 多 root 如何选择？ | 按 root marker 选择最近的 server root |

## 15. 与现有文档的关系

1. `docs/tool-system.md` 把 LSP 工具列为普通能力工具，与文件/终端/Web/MCP 工具平级。
2. `docs/context-engineering.md` 负责 LSP 结果的最终压缩和预算；LSP 侧只做结构限制。
3. `docs/multi-agent-system.md` 的只读子 Agent 可以使用配置内 LSP 只读查询，但不能写文件或应用修复。
4. `docs/agent-architecture.md` 的 Workspace & Tooling 边界扩展到 Code Intelligence；LSP 不直接修改 AgentSession。
5. 当前没有 LSP 实现；本设计不影响现有单 Agent 闭环，可作为下一阶段能力接入。

# 待决策清单

状态：部分已决，2026-12-05。

相关文档：[基础设施调研结论](./infrastructure-findings.md)、[Coding Agent 架构设计](./agent-architecture.md)、[2026-12-04 决策记录](./decisions-20261204.md)。

本文保留决策背景、选项与影响面；**已拍板结论以 [decisions-20261204.md](./decisions-20261204.md) 为准**。D1–D10 中除 D5 外均已回填为已决；D11–D15 已 accepted。新增未决项继续追加到本文。

---

## 0. 总览

| ID | 决策 | 优先级 | 状态/结论 | 主要影响 |
|---|---|---|---|---|
| D1 | 事件模型：枚举 / topic / Supervisor | P0 | 已决：单一 `AgentEvent` 枚举 | `runtime/dispatcher.rs`、所有消费者 |
| D2 | 持久化选型：sqlx / rusqlite | P0 | 已决：sqlx 0.9 + SQLite | StateStore、迁移、测试 |
| D3 | Checkpoint 范围 | P1 | 已决：agent state + 写操作账本 | 恢复流程、schema |
| D4 | MCP 范围 | P1 | 已决：只做 client，tools-only | MCP 模块、ToolRegistry |
| D5 | 模型策略 | P0 | **open**：待 qwen2.5:7b tool-call 探测 | Tool loop、并行调用、审批 |
| D6 | 状态序列化 | P2 | 已决：JSON + 版本化 wrapper | `state_json`、事件 payload |
| D7 | 流式 delta 是否入事件日志 | P2 | 已决：delta 走 UI 通道，不入事件日志 | 事件量、UI、replay |
| D8 | `rmcp` 版本 | P1 | 已决：pin `=3.12.0`，待 spike | MCP 兼容性 |
| D9 | Workspace 快照方式 | P1 | 已决：临时 index + `write-tree`（休眠） | Checkpoint、评估 |
| D10 | 审批策略细则 | P1 | 已决：候选表 + 三条补充 | 安全、CLI、非交互模式 |
| D11 | LLM 协议层：自研 vs genai | P0 | 已决：genai 0.7.6 + 薄隔离 | `Cargo.toml`、`service/llm.rs`、配置文档 |
| D12 | 会话/事件模型：自研 IR vs genai 抽象 | P0 | 已决：D13 部分反转，当前自有 IR | `domain/agent`、`application/`、`tests` |
| D13 | 领域会话 IR：genai 类型 vs 自有 IR | P0 | 已决：自有会话 IR，genai 仅作适配器 | `domain`、`service/llm`、`infrastructure/genai_adapter`、`genai_mapping`、事件与持久化 |
| D14 | 会话 IR 角色分型 | P0 | 已决：角色分型 IR 已落地 | `domain/conversation`、validator、genai 映射、测试 |
| D15 | conversation 作为 LLM 上下文 ACL | P0 | 已决：ACL 与契约归 conversation；细项待定 | `domain/conversation`、`service/llm`、`infrastructure/genai_adapter`、`genai_mapping`、事件与状态 |

优先级含义：

- P0：不决定就无法开始实现。
- P1：影响模块边界，但可以先做局部 spike。
- P2：可以在实现过程中再定。

---

> 以下 D1–D10 详细章节保留决策前的背景、选项和影响面；已决结论以 [decisions-20261204.md](./decisions-20261204.md) 为准，D5 仍 open。

## 1. D1：事件模型

### 背景

当前 `Dispatcher` 按 `TypeId` 路由，并把 `Arc<dyn Event>` downcast 回具体类型。引入 `EventEnvelope` 后，如果总线只传 envelope，`TypeId` 路由会退化。

另外，`run_worker` 是单任务，任何一个订阅者通道满都会阻塞整个 worker，存在全局 head-of-line blocking。

### 选项

| 方案 | 做法 | 优点 | 缺点 |
|---|---|---|---|
| A. 单一 `AgentEvent` 枚举 | 总线只传 `Arc<AgentEvent>`；订阅者 match 变体 | 不改 Dispatcher；与 DB 的 `kind` 字段天然对应；实现最快 | 每个订阅者收到所有事件；过滤逻辑分散 |
| B. Dispatcher 增加 topic 路由 | 按稳定字符串（如 `tool.call.requested`）路由 | 类型安全、可扩展、支持多订阅者过滤 | 需要改 `HashMap<TypeId, ...>` 和 downcast 机制 |
| C. Supervisor 转发 | 全局总线 → Supervisor 按 `state_id` → 每个 Actor 的 mpsc | 多 agent 隔离最好；Actor 串行处理自己的事件 | 多一层；v1 单 agent 用不上 |

### 决定前需要的信息

- 单 agent 第一版是否真的需要多订阅者按类型过滤？
- `LlmNode` / `ToolExecutor` 是否愿意接收并忽略无关事件？
- 是否计划在第一版就支持多 agent？

### 影响面

- `src/runtime/dispatcher.rs` 的订阅表结构
- `src/messaging/event.rs` 的 trait 设计
- 所有 `Consumer` 实现
- `event_outbox.kind` 的取值约定

### 倾向（未定）

第一版选 A；多 agent 时再引入 Supervisor（C）。如果发现过滤逻辑重复太多，再升级到 B。

---

## 2. D2：持久化选型

### 背景

需要 `agent_states`、`agent_events`、`event_outbox`、`tool_executions`、`agent_checkpoints` 的事务一致性。

### 选项

| 方案 | 优点 | 缺点 |
|---|---|---|
| sqlx 0.9 + SQLite | async、内置池、`migrate!`、`query!`、`#[sqlx::test]` | MSRV 1.94；SQLite 连接一个 OS 线程；WAL 需显式开启 |
| rusqlite 0.42 + `spawn_blocking` | 简单直接、bundled SQLite 更新 | 无内置 async/池/迁移；所有调用要包阻塞线程 |
| sea-orm / diesel | ORM/查询构建 | 依赖更重；diesel 核心同步 |

### 决定前需要的信息

- 是否接受 sqlx 的 MSRV 1.94（当前 1.98.1，满足）。
- 是否需要 `query!` 的编译期检查，还是运行时 `query()` 就够。
- 是否愿意维护 `.sqlx/` offline 缓存。

### 影响面

- `Cargo.toml`
- 迁移文件目录
- StateStore 的 API 形态
- 测试基础设施

### 倾向（未定）

sqlx 0.9 + SQLite。第一版使用运行时 `query()`，避免 `query!` 的构建期依赖；后续再决定是否启用离线缓存。

---

## 3. D3：Checkpoint 范围

### 背景

Agent 状态快照和 workspace 快照是两种东西。第一版是否要同时做？

### 选项

| 方案 | 内容 | 成本 | 恢复能力 |
|---|---|---|---|
| A. 只做 agent state | `agent_checkpoints` + `state_json` + 事件日志 | 低 | 能恢复对话/pending calls，不能恢复文件 |
| B. state + 写操作 undo 记录 | 在 A 基础上记录每次文件写入的前后 hash | 中 | 能逐文件回滚，不能整体回滚 |
| C. state + workspace git 快照 | 在 B 基础上用 git 快照整个工作区 | 高 | 能整体恢复/分支 |

### 决定前需要的信息

- 第一版的核心价值是“恢复对话继续跑”，还是“恢复代码状态”？
- 是否接受 agent 修改用户工作区后无法整体回滚？
- 评估场景是否第一版就需要可复现 workspace？

### 影响面

- `agent_checkpoints` schema
- `WorkspaceSnapshotter` trait
- 恢复流程
- artifact store

### 倾向（未定）

第一版 A + `tool_executions` 账本（相当于 B 的最小版）；workspace 快照放第二阶段。

---

## 4. D4：MCP 范围

### 背景

`rmcp` 同时支持 client 和 server。theta 第一版是否需要对外暴露自己的工具？

### 选项

| 方案 | 内容 | 成本 | 风险 |
|---|---|---|---|
| A. 只做 client | 连接外部 MCP server，把工具注册进 ToolRegistry | 低 | 需要处理 server 生命周期、命名冲突 |
| B. client + server | 额外把 theta 能力工具暴露为 MCP server | 高 | 多一层协议/认证/沙箱；编排工具绝不能暴露 |

### 决定前需要的信息

- 是否有“让其他 agent/客户端调用 theta 工具”的需求？
- 第一版是否只需要本地 CLI？

### 影响面

- `rmcp` feature 选择
- 模块划分（`mcp.rs` 是否包含 server）
- 安全策略

### 倾向（未定）

只做 client（A）。Server 等有明确消费方再做。

---

## 5. D5：模型策略

### 背景

当前 `.env` 使用 `qwen2.5:7b`，通过 Ollama 的 OpenAI-compatible `/v1` 端点。小模型的 tool-calling 稳定性、流式分片、并行调用能力需要实测。

### 选项

| 方案 | 优点 | 风险 |
|---|---|---|
| A. 继续 qwen2.5:7b 本地 | 免费、隐私、低延迟 | 工具调用质量不稳定；并行/长上下文可能受限 |
| B. 换更大的本地模型 | 保持本地 | 需要更多显存/延迟 |
| C. 云端模型（Claude/GPT 等） | 工具调用成熟 | 成本、隐私、网络 |

### 决定前需要的信息

- qwen2.5:7b 在以下场景的实际表现：
  - 单工具调用
  - 流式 tool call 分片
  - 多工具/并行调用
  - 参数 JSON 合法性
  - 长上下文下的工具选择
- 是否允许把代码发送到云端。

### 影响面

- Tool loop 复杂度
- 并行工具调用是否第一版支持
- 上下文预算
- 评估基线

### 倾向（未定）

先做 A 的能力探测；如果单工具调用都不稳定，再考虑 B/C。不要把“并行工具调用”作为第一版前提。

---

## 6. D6：状态序列化

### 背景

`state_json` 和事件 payload 需要选择序列化格式。

### 选项

| 方案 | 优点 | 缺点 |
|---|---|---|
| JSON | 可读、调试方便、SQLite 文本函数可用 | 体积大、无 schema 演进保证 |
| MessagePack | 紧凑、快 | 不可读、需要额外 crate |
| Protobuf | 强 schema、跨语言 | 工具链重、调试成本高 |

### 决定前需要的信息

- 是否需要人肉查看事件日志？
- 状态大小是否成为瓶颈？
- 是否需要跨语言/跨版本兼容？

### 影响面

- `state_json` / `payload_json` 列类型
- 事件回放
- 迁移策略

### 倾向（未定）

第一版 JSON；如果 WAL/DB 体积成为问题，再考虑 zstd 压缩而不是换格式。

---

## 7. D7：流式 delta 是否入事件日志

### 背景

LLM 流式输出会产生大量 `LlmDelta`。全部写入事件日志会放大 DB/WAL 和回放成本。

### 选项

| 方案 | 内容 | 优点 | 缺点 |
|---|---|---|---|
| A. 只记录最终响应 | 事件日志只存 `LlmResponse` + 摘要 | 事件量小、回放简单 | 无法逐字重放 |
| B. 记录所有 delta | 每个 delta 一条事件 | 完整轨迹 | 事件量巨大、DB 压力大 |
| C. delta 走 UI 通道，不落库 | 流式输出单独通道；DB 只存最终 | 兼顾体验和成本 | 需要额外 UI channel |

### 决定前需要的信息

- 评估是否需要逐字重放？
- UI 是否要实时显示 token 流？

### 影响面

- 事件类型设计
- `Dispatcher` 负载
- DB 写入量
- 回放工具

### 倾向（未定）

C（或 A）。不建议 B。

---

## 8. D8：`rmcp` 版本

### 背景

`rmcp 3.10.0` 于 2026-11-12 发布，距调研仅两天；3.x 发布节奏快，生态实际 pin 落后。

### 选项

| 方案 | 优点 | 风险 |
|---|---|---|
| A. pin `=3.10.0` | 最新协议支持（`2026-07-28`、`Auto` 生命周期） | 太新，可能有未发现的回归 |
| B. pin `=3.9.0` | Goose 等实际项目在用，相对成熟 | 可能缺少 3.10 的修复 |
| C. 范围依赖 `3` | 自动升级 | API/行为漂移风险 |

### 决定前需要的信息

- 目标 MCP server 使用的协议版本分布。
- 3.10.0 与 3.9.0 的 changelog 差异。
- 是否有阻塞性 issue（discovery timeout、OAuth、capability 字段）。

### 影响面

- `Cargo.toml`
- MCP client 代码
- 兼容性测试矩阵

### 倾向（未定）

2026-12-04 已拍板 pin `=3.12.0` 做 spike；如果遇到阻塞问题，回退到 `=3.11` / `=3.10`。不要用范围依赖。

---

## 9. D9：Workspace 快照方式

### 背景

如果是 D3 的方案 C，需要选择 workspace 快照方式。

### 选项

| 方案 | 覆盖范围 | 优点 | 缺点 |
|---|---|---|---|
| `git stash create` | tracked 修改 | 简单、不改变工作区 | 不含 untracked；dangling commit 需要管理 |
| 临时 index + `git write-tree` | tracked + untracked（遵守 .gitignore） | 不污染真实 index/worktree；可生成 tree/commit | 需要额外实现；二进制大文件仍占 object DB |
| `git worktree` | 独立工作区 | 适合评估/分支 | 全量 checkout；不适合每 turn |
| overlayfs / 容器 | 整个文件系统 | 回滚快 | Linux-only、权限、inode 坑 |

### 决定前需要的信息

- 第一版是否需要恢复 untracked 文件？
- 是否接受 `target/`、`node_modules/` 等被排除？
- 评估是否需要独立 worktree？

### 影响面

- `WorkspaceSnapshotter`
- checkpoint artifact
- 恢复流程
- 评估 runner

### 倾向（未定）

Checkpoint 用临时 index + `write-tree`；评估用 worktree。第一版可以只实现前者。

---

## 10. D10：审批策略细则

### 背景

需要确定哪些操作自动允许、哪些询问、哪些默认拒绝，以及非交互模式的行为。

### 待定规则

| 操作 | 候选策略 |
|---|---|
| 只读工具（`list_dir` / `read_file` / `search`） | 自动允许 |
| workspace 内写文件 | 询问 |
| workspace 外写文件 | 默认拒绝 |
| 命令执行 | 询问 + 沙箱 + 超时 |
| 高风险命令 | 默认拒绝或显式白名单 |
| MCP 写操作 | 询问 + server 信任校验 |
| 编排工具（step/memory/askuser） | 由 AgentActor 校验，不走审批 UI |
| 非交互模式 | 默认拒绝需要审批的操作；`--yes` 只放宽低风险 |

还需要确定：

- `ApprovedForSession` 的作用域和过期规则。
- `args_hash` 如何计算、何时校验（防 TOCTOU）。
- 审批超时/EOF 的默认值（必须是拒绝）。
- 审批恢复时如何重新询问。

### 影响面

- `ApprovalService`
- `CliInputService`
- ToolRegistry 元数据
- checkpoint 中的 pending approval

### 倾向（未定）

采用上表的候选策略作为第一版默认值；所有“缺失 annotations”的 MCP 工具按可能破坏性处理。

---

## 11. 建议先做的验证实验

这些实验用于给上面的决策提供依据，不代表已经决定实现顺序。

| 实验 | 前置 | 通过标准 | 输出 |
|---|---|---|---|
| qwen2.5:7b tool-call 探测 | Ollama 可达 | 单工具调用成功；流式分片能拼出合法 JSON | 能力矩阵、失败样本 |
| edgequake 适配回放 | 录制或构造请求 | Anthropic/OpenAI/Gemini 的 tool_use/tool_result 配对正确 | 兼容性记录 |
| SQLite CAS + outbox spike | sqlx 0.9 | CAS 冲突回滚；outbox 重放去重；`BEGIN IMMEDIATE` 无 517 | 最小可运行 schema + 测试 |
| rmcp stdio client spike | `rmcp 3.10` | `Auto` 生命周期兼容新旧 server；`list_all_tools`/`call_tool` 正常 | 兼容性矩阵 |
| git 临时 index 快照 spike | git 仓库 | 捕获 tracked + untracked；不污染真实 index/worktree | 快照/恢复脚本或说明 |

---

## 12. 决策依赖关系

```text
D5（模型能力）
  └─> 影响 Tool loop 复杂度、并行调用、D1 的消费者设计

D2（DB 选型）
  ├─> D3（Checkpoint 范围）
  ├─> D6（序列化）
  └─> D7（delta 是否入日志）

D8（rmcp 版本）
  └─> D4（MCP 范围）

D1（事件模型）
  ├─> D7（delta 通道）
  └─> D10（审批事件的路由）

D3（Checkpoint 范围）
  └─> D9（workspace 快照方式）
```

建议决策顺序：

1. **D5**：先确认模型能不能稳定 tool calling；这会影响后面所有设计。
2. **D2**：确定持久化基础。
3. **D1**：确定事件模型，避免消费者返工。
4. **D8 + D4**：MCP spike 和范围。
5. **D3 + D9**：checkpoint 与 workspace。
6. **D6 / D7 / D10**：随实现推进逐步定稿。

---

## 13. 决策记录模板

拍板后，在本文末尾追加一条：

```markdown
### Dx: <标题>

- 日期：YYYY-MM-DD
- 状态：accepted / rejected / superseded
- 决定：<一句话>
- 理由：<关键依据>
- 备选：<被否掉的选项及原因>
- 影响：<需要改的模块/文档>
- 后续：<需要补的验证或实现>
```

### 决策记录

### D11: LLM 协议层采用 genai + 薄隔离

- 日期：2026-11-30
- 状态：accepted
- 决定：删除自研 OpenAI Chat 编解码与上下文编译器，改用 `genai 0.7.6` 承担厂商协议、认证、端点、重试和流式；theta 只保留 `LanguageModel` 端口、Canonical Context、工具配对校验和事件流语义。
- 理由：协议覆盖广（OpenAI/Anthropic/Gemini/Ollama/DeepSeek 等）、维护活跃、减少自研；不以“已被充分证明是最稳定的生产基础设施”为依据。
- 备选：继续自研完整协议层（维护成本高、厂商差异长尾）；仅替换 OpenAI 传输层（无法解决多厂商）。
- 风险与兜底：genai < 1.0，升级可能有破坏性变更；精确 pin `=0.7.6`，领域层和持久化不直接依赖 genai 的 serde 结构，升级前用映射测试和录制回放验证。
- 影响：`Cargo.toml`、`src/service/llm.rs`、`src/bin/cli.rs`、README 配置说明。
- 后续：补真实 provider 的录制回放测试；需要流式时在 `LlmService` 上增加独立方法，不把流式细节带进会话状态。
- 后续（2026-11-30）：D12 已进一步删除 Canonical Context 和 `LanguageModel`，直接采用 genai 类型。

### D12: 会话与事件模型直接采用 genai 抽象

- 日期：2026-11-30
- 状态：accepted
- 决定：删除 `domain/llm.rs` 的 `ContextItem` / `ModelRequest` / `ModelResponse` / `LanguageModel`；`AgentState.context` 改为 `Vec<ChatMessage>`，事件直接携带 `ChatRequest`、`ChatResponse`、`ToolCall`、`ToolResponse`。只保留薄 `ChatModel` 封装和 `ContextValidator`。
- 理由：genai 的中立模型已经覆盖会话、工具、reasoning 和 custom part 需求；继续维护第二套 IR 只增加映射和同步成本，当前阶段不需要多 SDK 或独立持久化格式。
- 备选：保留 Canonical IR 作为长期存档格式（多一层映射和版本管理）；只替换传输层（这次已验证映射层本身也没有足够价值）。
- 风险与兜底：genai 类型进入状态、事件和持久化，pre-1.0 升级会影响全局；精确 pin，升级前跑集成与录制回放测试，上 SQLite 前决定 DTO 或接受迁移。
- 影响：`src/domain/agent/`、`src/application/`、`src/service/llm.rs`、`tests/`、文档。
- 后续：补流式端口；决定持久化格式；补真实 provider 验收。
- 后续（本轮）：进一步删除 `ChatModel` trait 和 `GenaiModel` 适配器，`LlmService` 直接持有 genai client；测试通过 `LlmService::with_config` 注入独立配置和 mock 端点。
- 后续（2026-12-01）：D13 部分反转本条中“genai 类型进入状态/事件”的决定；genai 仍作为适配器，但持久化会话和事件应使用 theta 自有 IR。
- 后续（2026-12-02）：D13 已落地；`AgentState.context` 与事件不再使用 genai 类型。

### D13: 领域会话 IR 自有化，genai 仅作适配器

- 日期：2026-12-01
- 状态：accepted（已落地，2026-12-02）
- 决定：在 domain 定义自己的会话消息、工具调用和工具结果 IR；`LlmService` 继续持有 genai `Client`，但在 domain 类型与 genai 类型之间转换；`infrastructure/genai_mapping` 成为全项目唯一 import `genai::chat` 的地方；状态、事件和 `ContextValidator` 使用 domain 类型。
- 理由：
  - genai 的 `ChatRequest` / `ChatResponse` 是厂商字段并集，不是领域模型：`previous_response_id` / `store`、`ToolCall.thought_signatures`、`ToolResponse.fn_name`、`reasoning_content`、`ContentPart::Custom` / `Binary`、`model_iden`、`usage`、`captured_raw_body`、`response_id` 等字段都服务于适配器输入/输出。
  - 当前 `AgentState.context: Vec<ChatMessage>` 把 genai 扩散到事件、AgentActor、ContextValidator；事件系统只是放大器，不是根因。
  - `ToolResponse.content: String` 无法表达“工具执行失败”，而失败/超时/审批拒绝是 theta 的一等语义。
  - 持久化一旦按 genai serde 落盘，后续替换 provider 或升级 genai 的成本会很高。
- 备选：
  - A. 继续把 genai 当共享内核：原型期可接受，但持久化后锁定；必须明确记录为临时决策。
  - C. 对 genai 类型做 newtype：不推荐；仍暴露 genai API，付出映射成本但没获得解耦。
- 边界：
  - `domain/conversation`（或等价模块）：`Message`、`Role`、`ContentPart`、`ToolCall`、`ToolResult`；`provider_meta` 用 opaque 结构承载厂商私有字段。
  - `service/llm`：输入/输出使用 domain 类型，内部仍使用 genai。
  - `infrastructure/genai_mapping`：唯一引用 `genai::chat` 的模块，负责 `to_genai` / `from_genai`。
  - 事件：携带 domain 类型，不再直接携带 `ChatRequest` / `ChatResponse` / `ToolCall` / `ToolResponse`。
  - `ContextValidator`：基于 domain 类型校验工具配对和未完成事务。
- 触发条件（任一满足即先做 D13）：
  - SQLite / checkpoint / 事件日志开始落地；
  - 需要替换 genai 或接入非 genai provider；
  - 需要持久化 provider-specific replay 字段；
  - 工具失败/超时/审批拒绝需要一等语义。
- 当前优先级：已完成；domain IR 位于 `src/domain/conversation.rs`，映射位于 `src/infrastructure/genai_mapping.rs`，并增加了 domain 边界测试。
- 风险与兜底：
  - 映射面比 `thought_signatures` 大：reasoning、custom/binary、message options、usage、stop reason、response id、流式增量都要明确“持久化 / 透传 / 丢弃”。
  - provider 私有字段不要硬塞进 domain 语义，用 opaque `provider_meta` 或 side-table。
  - domain IR 需要稳定的 serde 表示和版本策略。
  - 加 CI 检查：`src/domain` 与 `src/service` 中不允许出现 `genai::`。
- 影响：`src/domain/agent/state.rs`、`src/domain/events/agent.rs`、`src/domain/agent/validator.rs`、`src/service/llm.rs`、`src/infrastructure/`、`tests/`、`docs/llm-implementation-status.md`、`docs/runtime-architecture.md`。
- 实现（2026-12-02）：`domain/conversation.rs` 定义 `Message` / `ContentPart` / `ToolCall` / `ToolResult` / `ChatRequest` / `ChatResponse` 等类型；`infrastructure/genai_mapping.rs` 负责双向映射；`ToolResult.status` 表达成功/失败；domain 边界由 `tests/domain_boundary.rs` 守护。
- 后续：进入 SQLite/checkpoint 前补 IR schema 版本与迁移策略；真实 provider 录制回放仍待补。
- 调整（2026-12-08）：`ChatModel` 的 genai 传输实现下沉到 `infrastructure/genai_adapter.rs` 的 `GenaiChatModel`；`LlmService` 改为依赖 `Arc<dyn ChatModel>` 的策略装饰器，只负责校验与后续重试/超时策略。
- 后续（2026-12-02）：D14 将 `Message` / `ContentPart` 进一步替换为角色分型 `Message` / `UserPart` / `AssistantPart`。

### D14: domain 会话 IR 改为角色分型

- 日期：2026-12-02
- 状态：accepted（已落地）
- 决定：把 `Message { role, content: Vec<ContentPart> }` 替换为 `Message::System / User / Assistant / Tool` 角色分型 IR；每个角色只允许合法内容类型，`ChatRequest.system` 删除，system 指令统一为 `Message::System`。
- 理由：
  - 弱类型 IR 允许 system 带 tool call、user 带 tool result 等非法组合，问题只能在运行期发现。
  - 类型分型后，`AgentActor`、`ContextValidator`、`PrintOutput` 和 genai adapter 不再重复遍历通用 part。
  - 当前 IR 尚未落盘，可以直接冻结强类型 v1，避免先持久化弱类型 JSON 再迁移。
- 备选：
  - 保持弱类型 IR：映射简单，但非法组合和持久化风险继续存在。
  - 恢复旧 `ContextItem` 序列：顺序最强，但会重新引入 `ItemMeta`、`ProviderState`、`ContextCompiler` 等过重结构。
- 边界：
  - 保留 provider opaque 入口 `ProviderPart`，但不把厂商私有字段结构化进 domain。
  - 不引入 `ContextCompiler`、`ConversionReport` 或每厂商 Codec；协议差异继续由 genai 承担。
  - `ToolResult.content` 保持字符串；`ToolResultStatus` 表达成功/失败。
- 影响：`src/domain/conversation.rs`、`src/infrastructure/genai_adapter.rs`、`src/infrastructure/genai_mapping.rs`、`src/domain/agent/validator.rs`、`src/application/agent_actor.rs`、`src/adapters/output/print.rs`、`tests/`。
- 后续：
  - 进入 SQLite/checkpoint 前补 `CONVERSATION_IR_VERSION` 对应的持久化 wrapper、golden fixtures 和迁移入口。
  - 真实 provider 录制回放仍需覆盖 reasoning 顺序、tool result 状态和 provider opaque 内容。

### D15: conversation 作为 LLM 上下文 ACL

- 日期：2026-12-05
- 状态：accepted（核心定位、契约与 conversation 内值对象已落地；AgentState 聚合和工具 schema/可见性校验待后续）
- 决定：
  - `domain::conversation` 是 theta 面向第三方 LLM 上下文的完整 ACL：canonical context、上游契约和不变量都归它所有，不再只是 Shared Kernel 的类型集合。
  - `conversation` 对外提供稳定的 `ChatModel` 契约与语义化操作；`infrastructure::genai_adapter` 实现传输契约，`infrastructure::genai_mapping` 是 ACL 内部的 wire translation，二者都不是上游契约。
  - 契约形态为 `ChatModel::complete(ChatRequest) -> Result<ChatResponse, ChatModelError>`；流式后续作为独立方法增量加入；`ChatModelError` 不携带 `genai::Error`。
  - 上游（Agent/Context/Application）不依赖 `genai`、不直接调用 `infrastructure::genai_mapping` 的映射函数、不直接操作 `Vec<Message>` 或角色内部 parts。
  - 行为归属：
    - conversation：消息与角色不变量、工具调用/结果配对、turn 语义、受校验的事实快照、持久化校验；
    - genai adapter：wire 编解码、provider/model 映射、provider opaque/replay 字段；
    - service：配置、重试、超时、限流、流式策略。
  - 贫血模型治理：引入 `Conversation` 聚合、工具调用/结果批次和 turn 结果类型；上游不再手工构造 `Message`、`ToolResult`、`ChatRequest`，也不重复实现校验。
  - provider 专有字段以 opaque hints/sidecar 形式保留，上游只透传不解释；`raw_body` 等排障数据不进入领域事件语义。
  - 目录使用 `conversation.rs` + `conversation/`（不使用 `mod.rs`），内部子模块私有，稳定 API 由门面 re-export。
- 理由：
  - 多次反复拉扯的根因是“类型在 conversation，行为在 upstream/adapter”，导致 conversation 贫血、上游为抽象付出代价并产生泄漏。
  - 上游运行稳定需要的是稳定契约，而不是 `infrastructure::genai_mapping` 的公开自由函数；当前 6 个公开映射函数实际成了事实端口。
  - 文档中 conversation 的 Shared Kernel 定位与 genai ACL 定位容易再次摇摆；D15 明确 ACL 面向上游、genai 面向 wire。
- 备选：
  - 保持现状：conversation 仅存数据，上游继续直接依赖 service/infra。拒绝：契约不可替换、校验可绕过、genai 类型继续泄漏。
  - 把契约拆到独立 `domain/chat` 或根目录 crate。暂不采用：当前规模下会让 ACL 被切成两处；先在 conversation 内部收敛，未来需要时再整体提升为 crate。
  - 恢复旧 `LanguageModel` / `ContextCompiler` / 每厂商 Codec。拒绝：D11/D13/D14 已证明过重。
- 边界：
  - `src/domain` 仍不得出现 `genai::`；`genai::chat` 仍只出现在 `infrastructure/genai_mapping.rs`。
  - 不新增 `ContextCompiler`、`ConversionReport`、每厂商 Codec、`ItemMeta`。
  - `ChatRequest` 由 Context Engineering 的 `ContextAssembler` 组装；conversation 只提供受校验的事实快照，不承担 token 预算、压缩或记忆注入。
- 已定（2026-12-05）：
  - 空 assistant 响应用 `ChatResponse.message: Option<AssistantMessage>`，由 `ModelTurn` 表达空 turn；
  - 事件与工具处理器使用 `ToolCallBatch` / `ToolResultBatch`，`ToolMessage` 持久化仍保持 per-result 追加（v1 形状不变）；
  - `ToolMessage`、`AssistantMessage` 构造和反序列化统一走批次校验；`ToolSpec::try_new` 与 `ChatRequest::with_tools` 校验名称非空和唯一；
  - provider 专有元数据收进 crate 私有的 `ProviderRequestHints` / `ToolProviderHints` / `ProviderResponseHints`，serde 使用扁平形状保持 v1 字段位置；
  - `ModelTurn` 携带 `model` / `provider_model`，上游只消费 turn 时仍可审计模型。
  - `Usage` token 数改为非负 `TokenCount`。
- 待定（不阻塞）：
  - provider hints 内部是否需要进一步 sidecar 化；
  - `AgentState` 何时从 `Vec<Message>` 切换到 `Conversation`；
  - 工具参数 schema 校验与可见性过滤，依赖 ToolRegistry/ToolRouter 落地。
  - conversation 内的具体剩余项见 [llm-implementation-status.md §4](./llm-implementation-status.md#domain-conversationd15-剩余项)。
- 影响：`src/domain/conversation.rs`、`src/domain/conversation/`、`src/application/agent_actor.rs`、`src/domain/agent/state.rs`、`src/domain/events/agent.rs`、`src/service/llm.rs`、`src/infrastructure/genai_adapter.rs`、`src/infrastructure/genai_mapping.rs`、`src/app.rs`、`tests/`、`docs/llm-implementation-status.md`、`docs/ddd-analysis.md`。
- 实施（2026-12-05）：
  - 完成 `conversation.rs` + `conversation/` 目录拆分，`ContextValidator` 移入 `conversation/validator.rs`。
  - 新增 `ChatModel` / `ChatModelError`，`LlmService` 实现契约，`LlmRequestHandler` / `App` 依赖 trait object；genai 映射降为 crate 私有。
  - 新增 `ModelTurn`、`ToolCallBatch`、`ToolResultBatch`；空响应可表示，工具配对与名称校验进入批类型。
  - 消息构造和反序列化接入批次校验；`ToolSpec` 与工具列表增加结构不变量。
  - provider 元数据收口为 crate 私有 hints，`ChatModel` 及 canonical 类型是唯一对外契约。
  - `ModelTurn` 增加模型标识；`Usage` 使用非负 `TokenCount`。
- 调整（2026-12-08）：`ChatModel` 的 genai client/传输实现移到 `infrastructure/genai_adapter.rs` 的 `GenaiChatModel`；`genai_mapping` 仅保留 wire translation，`LlmService` 作为策略装饰器实现契约并负责校验与后续重试/超时策略。

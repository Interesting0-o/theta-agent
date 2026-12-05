# 决策记录：2026-12-04

状态：已拍板（除特别标注项）。
关系：本文是 [open-decisions.md](./open-decisions.md) §13 模板的批量决策记录，覆盖其 D1~D10 中可回答项与 [business-model.md](./business-model.md) §7.2 的 U-1~U-5。2026-12-04 已回填：open-decisions 总览状态与 business-model §7.2 已标记为已决；本文保留完整决策理由。
依据：docs/business-model.md（2026-12-04 基准模型）、[research-20261204.md](./research-20261204.md)（重构期技术调研报告：MCP/Skill/上下文分批/LSP）、代码现状扫描（business-model §8）。

---

## 模型级决策（U-1 ~ U-5）

### U-1: 问询态命名为 `WaitingUser`

- 日期：2026-12-04
- 状态：accepted
- 决定：AgentStatus 增加问询态 `WaitingUser`。
- 理由：与 `WaitingApproval` 构词一致（现在分词 + 等待对象），状态机语义对称；`Asking` 缺少"等谁"的信息量。
- 备选：`Asking`（语义模糊）；`AwaitingUserInput`（冗长）。
- 影响：`AgentStatus`、状态机测试、tool-system 的 ask_user/PendingQuestion 对应状态。
- 后续：迭代 2 实现 `ask_user` 时落地。

### U-2: Memory 第一版作为 Context Engineering 子域

- 日期：2026-12-04
- 状态：accepted
- 决定：第一版不建独立记忆存储上下文；Memory 归 Context Engineering 子域。
- 理由：分段式记忆研究（arXiv 2502.05589）证明"按段检索原文"与上下文组装天然一体；独立记忆产品（Letta/MemGPT 形态）服务跨会话人格/长期记忆，theta 当前无此需求。
- 备选：独立 Memory 上下文 + 独立存储（多一层模块边界与持久化表，收益当前不存在）。
- 影响：模块边界、持久化表归属；三层记忆注入仍在迭代 3 范围。
- 后续：出现跨会话记忆/用户偏好沉淀需求时重新评估。

### U-3: 事件信封保留 `scope` 用词

- 日期：2026-12-04
- 状态：accepted
- 决定：统一用 `scope`，文档中 `state_id` 作为其语义注释。
- 理由：代码事实是 `scope` 已承载 state_id 并兼容多 Agent 路由（runtime-architecture 路由设计）；重命名是纯 churn，收益只有审美一致性。
- 备选：重命名为 `state_id`（破坏多 Agent 路由前瞻）。
- 影响：messaging、文档术语表。
- 后续：business-model 术语表回填时注明。

### U-4: 事件模型采用单一 `AgentEvent` 枚举（open-decisions D1 方案 A）

- 日期：2026-12-04
- 状态：accepted
- 决定：第一版总线只传 `Arc<AgentEvent>`，订阅者 match 变体过滤。
- 理由：第一版单 Agent、订阅者少（AgentActor/LlmRequestHandler/PrintOutput），过滤重复不构成痛点；与 outbox 的 `kind` 字段天然对应，实现最快。
- 备选：topic 路由（B，扩展成本前置）；Supervisor 转发（C，v1 单 Agent 用不上）。
- 影响：`runtime/dispatcher.rs` 订阅表、`messaging/event.rs`、所有 Consumer、`event_outbox.kind`。
- 后续：升级触发条件写死——过滤逻辑重复 ≥3 处升 B（topic 路由）；多 Agent 落地升 C（Supervisor）。解决 `run_worker` 全局队头阻塞问题随升级一并处理。

### U-5: Run 语义暂以 `run_id` 元数据承载，不建聚合

- 日期：2026-12-04
- 状态：accepted
- 决定：Run 仅作为事件/快照上的关联元数据，不建 Run 聚合。
- 理由：当前 Run 唯一职责是关联一次执行尝试的事件与快照；"按 Run 查询/重放"的真实需求要等评估上下文（迭代 4）落地。
- 备选：Run 聚合 + 快照关系建模（超前）。
- 影响：checkpoint、恢复、评估。
- 后续：迭代 4 若出现按 Run 重放/评估的查询需求，再升格为聚合。

---

## 实现级决策（open-decisions D 系列）

### D2: 持久化选型 sqlx 0.9 + SQLite

- 日期：2026-12-04
- 状态：accepted
- 决定：sqlx 0.9 + SQLite；第一版使用运行时 `query()`，不启用 `query!` 编译期检查与 `.sqlx/` 离线缓存；WAL 显式开启。
- 理由：MSRV 1.94 已满足（当前 1.98.1）；`#[sqlx::test]` 与 `migrate!` 直接服务迭代 1 的 CAS/outbox 测试；避免构建期 offline 缓存依赖。
- 备选：rusqlite + spawn_blocking（无 async/池/迁移）；sea-orm/diesel（依赖重）。
- 影响：`Cargo.toml`、迁移目录、StateStore API、测试基础设施。
- 后续：按 open-decisions §11 做 CAS + outbox spike（`BEGIN IMMEDIATE` 无 517 验证）。

### D3: Checkpoint 范围为方案 A + 写操作账本

- 日期：2026-12-04
- 状态：accepted
- 决定：第一版只做 agent state 快照（`agent_checkpoints` + `state_json` + 事件日志）+ `tool_executions` 写操作账本（含文件写入前后 hash）。
- 理由：第一版核心价值是"恢复对话继续跑"；写操作账本等价方案 B 的最小版，可逐文件回滚；workspace git 快照（方案 C）成本高且依赖评估场景的真实需求。
- 备选：B（同此决定的超集语义）；C（整体回滚，第一版不需要）。
- 影响：`agent_checkpoints` schema、恢复流程、artifact store。
- 后续：workspace 快照激活条件见 D9 记录。

### D4: MCP 只做 client，且 tools-only

- 日期：2026-12-04
- 状态：accepted
- 决定：只实现 MCP client；原语范围收敛为 tools（resources 降级为 read-only 引用）；不做 sampling/roots（2026-07-28 规范已弃用）；MCP 工具与内置工具平级进入 ToolRegistry。
- 理由：无"外部 agent 调用 theta 工具"的消费方，server 侧无需求；规范弃用 sampling/roots 后不做即合规；工具 schema 按需展开（Tool Search 模式）防 Tools Tax（实证：4-6 server 每轮 15k-55k token）。
- 备选：client + server（多一层协议/认证/沙箱，编排工具暴露风险）；支持全原语（已弃用项）。
- 影响：rmcp feature 选择（`transport-child-process`、`transport-streamable-http-client(-reqwest)`）、`mcp.rs` 模块、ToolRegistry 命名空间清洗规则 `mcp__<server>__<tool>`。
- 后续：与 D8 spike 一并验证；`tools/list_changed` 与 Tasks 扩展句柄映射为集成事件。

### D6: 状态与事件序列化为 JSON + 版本化 wrapper

- 日期：2026-12-04
- 状态：accepted
- 决定：`state_json` 与事件 payload 使用 JSON；持久化 wrapper 显式携带 `CONVERSATION_IR_VERSION`。
- 理由：人肉可读对调试事件回放价值最高；体积问题先用 zstd 压缩列而非换格式；版本化 wrapper 正好接上 D14 遗留 TODO（IR schema 版本与迁移入口）。
- 备选：MessagePack（不可读）；Protobuf（工具链重）。
- 影响：`state_json`/`payload_json` 列类型、事件回放、迁移策略。
- 后续：golden fixtures 随 SQLite 落地一并补。

### D7: 流式 delta 走 UI 通道，不入事件日志

- 日期：2026-12-04
- 状态：accepted
- 决定：方案 C——LLM 流式 delta 单独 UI 通道；事件日志只存最终 `LlmResponse`。
- 理由：事件日志服务回放/审计/评估，逐字重放无消费方；全量 delta 落库放大 DB/WAL 与回放成本；保持"日志只含最终响应"的确定性（对照反例：Codex 服务端加密压缩不可审计）。
- 备选：记录所有 delta（事件量巨大）；只记录最终响应无 UI 通道（损失体验）。
- 影响：事件类型设计、Dispatcher 负载、DB 写入量、回放工具。
- 后续：UI channel 随输出适配器重构设计。

### D8: rmcp pin `=3.12.0` 做 spike

- 日期：2026-12-04
- 状态：accepted（待 spike 验证）
- 决定：pin `=3.12.0`（更新原 3.10.0 倾向）；spike 验证通过后固定；遇阻塞性回归回退 `=3.11`/`=3.10`；不使用范围依赖。
- 理由：3.12.0 为当前版，支持 2026-07-28 规范（无状态化、Tasks、缓存字段）；Codex CLI（codex-rs）生产使用 rmcp 3.x 线；生态大量 server 仍停留 2025 版，`Auto` 生命周期兼容性是 spike 重点。
- 备选：pin `=3.9.0`（缺 3.10+ 修复）；范围依赖 `3`（API/行为漂移）。
- 影响：`Cargo.toml`、MCP client 代码、兼容性测试矩阵。
- 后续：open-decisions §11 的 rmcp stdio client spike；记录新旧 server 兼容矩阵。

### D9: Workspace 快照方式（休眠）

- 日期：2026-12-04
- 状态：accepted（技术上）/ dormant（实施上）
- 决定：技术选型定为临时 index + `git write-tree`（checkpoint 用，含 untracked、不污染真实 index/worktree）；评估场景用 `git worktree`。第一版不实施。
- 理由：D3 选 A，第一版无 workspace 快照需求；选型提前锁死避免届时重议。
- 备选：`git stash create`（不含 untracked）；overlayfs（Linux-only）。
- 影响：`WorkspaceSnapshotter`、checkpoint artifact、评估 runner。
- 后续：激活条件 = D3 升级到方案 C（评估需要可复现 workspace 时）。

### D10: 审批策略细则采用候选表 + 三条补充

- 日期：2026-12-04
- 状态：accepted
- 决定：open-decisions §10 候选表全量采用为第一版默认值，另补三条：
  1. MCP 审批两步制：全局 server 开关 + 每工具 always-allow（业界共识形态）；
  2. 缺失 annotations 的 MCP 工具一律按可能破坏性处理；
  3. MCP 工具输出设 token 上限（参考 25k token），超限落盘转 artifact 引用。
- 理由：候选表与基准模型审批规则（args_hash 防 TOCTOU、审批超时/EOF 即拒绝、编排工具不走审批 UI）一致；补充三条均有业界实践背书。
- 备选：更宽松默认（非交互模式不可接受）；按 server 信任级别自动放行只读（留待 annotations 生态成熟）。
- 影响：`ApprovalService`、`CliInputService`、ToolRegistry 元数据、checkpoint 中的 pending approval。
- 后续：`ApprovedForSession` 作用域/过期规则、`args_hash` 计算细节随迭代 2 实现定稿。

---

## 留置项

### D5: 模型策略（仍 open）

- 日期：2026-12-04
- 状态：open
- 决定：无法纸面拍板；gating 实验 = open-decisions §11 第一项（qwen2.5:7b tool-call 探测：单调用 → 流式分片拼 JSON → 多工具 → 长上下文工具选择）。
- 已定的边界：**并行工具调用正式从第一版前提中移除**。
- 失败路径倾向：单工具调用不稳定时优先 B（更大本地模型）而非 C（云端），理由是迭代 4 评估基线需要可复现性，本地模型占优。
- 后续：跑探测实验后按 §13 模板补记录。

---

## 回填清单（2026-12-04 已执行）

- [x] open-decisions.md §0 总览表：D1/D2/D3/D4/D6/D7/D8/D9/D10 状态改为已决，指向本文；D5 标注 gating 实验。
- [x] business-model.md §7.2：U-1~U-5 标记已决并指向本文；U-6 收敛为仅剩 D5。
- [x] 术语表（ddd-analysis §0.2）：`WaitingUser`、`scope`（=state_id 语义注释）。

# theta 文档索引

状态：文档导航，2026-12-04。  
用途：说明每份文档的定位、权威级别、阅读顺序和维护规则，避免把设计稿、调研、决策记录和实现状态混在一起读。

## 0. 先看哪几份

按目标选择入口：

| 目标 | 阅读顺序 |
|---|---|
| 快速了解业务与 DDD 模型 | [business-model.md](./business-model.md) → [ddd-analysis.md](./ddd-analysis.md) |
| 实现 Agent 主循环 | [business-model.md](./business-model.md) → [agent-architecture.md](./agent-architecture.md) → [minimal-react-agent.md](./minimal-react-agent.md) |
| 实现工具/上下文/多 Agent/LSP | [business-model.md](./business-model.md) → 对应子系统稿 |
| 查当前实现状态 | [llm-implementation-status.md](./llm-implementation-status.md)、[runtime-architecture.md](./runtime-architecture.md)、[business-model.md §8](./business-model.md#8-代码现状基线2026-12-04-扫描) |
| 查已拍板决策 | [decisions-20261204.md](./decisions-20261204.md) |
| 查仍待决策项 | [open-decisions.md](./open-decisions.md)，以及各子系统稿末尾的 T/C/M/L 列表 |
| 查技术调研依据 | [research-20261204.md](./research-20261204.md)、[infrastructure-findings.md](./infrastructure-findings.md) |

## 1. 权威优先级

发生冲突时按以下顺序判断，而不是按文件新旧猜测：

1. **`business-model.md`**：重构期唯一基准模型；它裁决跨文档分歧。
2. **子系统 DDD 稿**：在所属主题内优先于全局分析：
   - [tool-system.md](./tool-system.md)：工具、Skill、MCP、审批接入、执行账本。
   - [context-engineering.md](./context-engineering.md)：上下文来源、压缩、动态组装、三层记忆。
   - [lsp-system.md](./lsp-system.md)：代码智能、LSP server、诊断/定义/引用/符号。
   - [multi-agent-system.md](./multi-agent-system.md)：AgentGroup、Supervisor、子 Agent、消息。
3. **`ddd-analysis.md`**：方法论全景、事件风暴、战略/战术论证；与 business-model 冲突处以 business-model 为准。
4. **已拍板决策**：[decisions-20261204.md](./decisions-20261204.md) 覆盖 [open-decisions.md](./open-decisions.md) 中对应的旧“倾向”。
5. **实现状态文档**：[llm-implementation-status.md](./llm-implementation-status.md)、[runtime-architecture.md](./runtime-architecture.md)；只描述代码现状，不代表目标模型。
6. **调研与历史资料**：[research-20261204.md](./research-20261204.md)、[infrastructure-findings.md](./infrastructure-findings.md)、两份 LLM 协议/IR 长文；只作为依据和背景，不是规范。

原则：**文档描述目标模型时优先于代码；代码必须按已拍板决策逐步对齐，不能反过来用临时实现否定模型。**

## 2. 文档分类

### 2.1 基准与全局模型

| 文档 | 状态 | 作用 | 备注 |
|---|---|---|---|
| [business-model.md](./business-model.md) | 当前基准，2026-12-04 | 业务能力、统一语言、子域/上下文、聚合形态、命令/事件目录、裁决记录 | 跨文档冲突以此为准 |
| [ddd-analysis.md](./ddd-analysis.md) | 分析稿，2026-12-03 | 事件风暴、完整 DDD 分析、方法论与论证 | 提供论证过程，不裁决新冲突 |

### 2.2 子系统 DDD 设计稿

| 文档 | 状态 | 作用 | 实现状态 |
|---|---|---|---|
| [tool-system.md](./tool-system.md) | 设计草案 | 能力/编排工具、文件、终端、Web、Skill、MCP、LSP 边界、工具账本 | 未实现 |
| [context-engineering.md](./context-engineering.md) | 设计草案 | 上游 Token 源、压缩面、动态整合面、三层记忆注入、ContextManifest | 未实现 |
| [lsp-system.md](./lsp-system.md) | 设计草案 | Code Intelligence、LSP server、文档同步、诊断/定义/引用/符号 | 未实现 |
| [multi-agent-system.md](./multi-agent-system.md) | 设计草案 | 多 Agent 业务模型、AgentGroup、只读子 Agent、消息与配额 | 模型冻结，实现后置 |

### 2.3 Agent 与运行时架构

| 文档 | 状态 | 作用 | 备注 |
|---|---|---|---|
| [agent-architecture.md](./agent-architecture.md) | 设计草案 | Agent 节点、状态管理、事件信封、多 Agent 路由方向 | 与 business-model 冲突时以后者为准 |
| [minimal-react-agent.md](./minimal-react-agent.md) | 设计草案 | 单 Agent 最小 ReAct 闭环、审核、CLI stdin/stdout | “第一版”指最小闭环里程碑 |
| [runtime-architecture.md](./runtime-architecture.md) | 实现说明，2026-12-02 | Dispatcher、mailbox、TaskGroup、App 生命周期现状 | 描述代码现状 |
| [command-system.md](./command-system.md) | 设计草案 | `init/build/run` 请求/响应型 CommandRegistry | 未实现 |
| [checkpoint-evaluation.md](./checkpoint-evaluation.md) | 设计草案 | checkpoint、恢复、回放、评估场景 | 第一版按 D3 范围 |

### 2.4 决策、调研与基础设施

| 文档 | 状态 | 作用 | 备注 |
|---|---|---|---|
| [decisions-20261204.md](./decisions-20261204.md) | 已拍板，2026-12-04 | 模型级 U-1~U-5 与实现级 D2/D3/D4/D6-D10 的决策记录 | 覆盖 open-decisions 对应旧倾向；D5 仍 open |
| [open-decisions.md](./open-decisions.md) | 部分已决，2026-12-04 | 待决策清单与历史选项 | 已决项已回填；仅 D5 等仍 open |
| [research-20261204.md](./research-20261204.md) | 调研报告，2026-12-04 | MCP、Skill、上下文分批、LSP 的业界依据 | 决策输入，不是规范 |
| [infrastructure-findings.md](./infrastructure-findings.md) | 调研结论，2026-11-14 | 本地/外部核实的基础设施事实 | 旧 edgequake 记录保留为历史 |

### 2.5 LLM 与 IR

| 文档 | 状态 | 作用 | 备注 |
|---|---|---|---|
| [llm-implementation-status.md](./llm-implementation-status.md) | 实现状态，2026-12-02 | 当前 LLM 层、domain IR、genai 映射状态 | 以代码为准的现状说明 |
| [domain-conversation-ir-typed-draft.md](./domain-conversation-ir-typed-draft.md) | 已采纳并实施，2026-12-02 | 角色分型会话 IR 的设计与落地记录 | 当前 IR 的事实来源 |
| [LLM上下文协议与Rust中间表示设计.md](./LLM上下文协议与Rust中间表示设计.md) | 调研/参考，部分历史 | 协议调研与 IR 概念参考 | 不等于当前实现 |
| [LLM中间表示双向编解码设计方向.md](./LLM中间表示双向编解码设计方向.md) | 历史设计，2026-11-29 | 自研 Codec/ContextCompiler 方向 | 已被 D13 部分取代，仅作历史 |

## 3. 文档维护规则

1. 新增决策先写入 `decisions-YYYYMMDD.md`，再回填 `open-decisions.md` 总览和 `business-model.md` 的决策登记；不要只散落在聊天或代码注释里。
2. 新增子系统设计稿时，同步更新本索引、根 `README.md` 和 `business-model.md` 的“文档关系”。
3. 事件名、聚合名、状态名以 `business-model.md` 和子系统稿为准；代码中的临时命名视为差距，不是反向权威。
4. 实现落地后更新 `business-model.md §8`、`llm-implementation-status.md` 或 `runtime-architecture.md`，不要修改历史调研稿来“伪造一致”。
5. 过期文档不删除，标记为“历史/参考”，保留决策依据；被取代的结论在对应文档顶部注明替代链接。

## 4. 当前整理结论

- `business-model.md` 是重构期主线；`ddd-analysis.md` 保留论证过程。
- 四份子系统稿是各自主题的唯一权威：工具、上下文、LSP、多 Agent。
- `decisions-20261204.md` 已拍板内容已于 2026-12-04 回填到 `open-decisions.md` 总览与 `business-model.md §7`；两处不再把 U-1~U-5 / D1-D4 / D6-D10 标为未定。
- 代码侧已完成对齐：`ToolResultStatus` 已扩展为 6 值，`ToolCallHandler` 已改为 per-call 结果，并补了混合成功/失败测试。
- 仍需按迭代推进的代码：`AgentSession` 聚合、SQLite/事件日志/outbox、ToolRegistry/ToolRouter、ContextAssembler、审批、LSP/MCP/Skill、多 Agent。

# theta 完整 DDD 分析

> 分析对象：theta（用 Rust 编写的本地事件驱动 coding agent）  
> 分析范围：README、`docs/`、`src/`、`tests/`  
> 分析日期：2026-12-03  
> 方法：按“阶段 0 准备 → 阶段 1 事件风暴 → 阶段 2 战略设计 → 阶段 3 战术设计 → 阶段 4 架构落地 → 阶段 5 持续演进”执行。  
> 说明：theta 没有传统业务方，本文用“开发者用户、Agent 产品负责人、安全/审批负责人、评估负责人、平台负责人”作为领域专家角色；这是一次基于现有文档和代码的建模复盘，后续应通过真实用户访谈校正。

---

## 0. 分析结论摘要

theta 的业务本质不是“聊天”，而是：

> 把开发者的自然语言意图，转化为对代码工作区的可验证、可审计、可恢复的变更。

当前项目已经具备较好的通用基础设施和会话语言：

- 事件信封、事件总线、mailbox、TaskGroup 等运行时能力；
- 厂商无关的角色分型会话 IR；
- genai 防腐层；
- 单写者 AgentActor 雏形；
- 最小 LLM 对话闭环。

但从 DDD 视角看，项目最大的缺口是**业务核心模型还没有立起来**：

- `AgentState` 是贫血聚合，只有 `state_id`、`context`、`inputs_batch`；
- ReAct 状态机、pending calls、pending approvals、budget、version/sequence 都缺失；
- 命令与事件混用；
- 工具执行仍是占位；
- 审批、checkpoint、恢复、评估几乎没有进入领域模型；
- 状态提交、事件日志、outbox、effect 发布之间没有事务一致性。

本文的最终建议是：

1. 保留现有分层方向和通用基础设施；
2. 把 `AgentSession` 建成真正的聚合根，承载状态机与核心不变量；
3. 把 Tooling、Approval、Continuity 拆成独立支撑上下文；
4. 在 SQLite/工具循环/checkpoint 落地前，先冻结命令、领域事件和集成事件目录；
5. 用聚合包和上下文边界组织代码，而不是继续按技术层堆模块。

---

# 阶段 0：准备——领域专家与统一语言

## 0.1 领域专家角色

| 角色 | 关心的问题 | 在本次分析中的代表 |
|---|---|---|
| 开发者用户 | 任务能否完成、操作是否安全、失败后能否继续 | 主要业务方 |
| Agent 产品负责人 | Agent 如何决策、如何扩展能力、如何评估质量 | 核心域负责人 |
| 安全/审批负责人 | 哪些操作必须审批、如何防止越权和重复副作用 | 安全域负责人 |
| 评估负责人 | 如何复现任务、比较模型和策略 | 评估域负责人 |
| 平台负责人 | 运行时、持久化、模型接入是否稳定可替换 | 通用域负责人 |

## 0.2 术语表

术语表从第一场讨论开始积累，并在代码、事件名、文档中保持一致。

| 术语 | 英文 | 定义 | 反例 / 歧义 | 归属域 |
|---|---|---|---|---|
| Agent | Agent | 代表用户执行任务的自主实体，拥有会话状态和决策循环 | 不要把 Agent 等同于“模型”；模型只是能力提供方 | Agent 编排 |
| 会话 | Session | 一段持续的任务上下文和状态，拥有唯一 `state_id` | 不要把 Session 叫成 Context；Context 是派生输入 | Agent 编排 |
| 事件作用域 | EventScope / scope | 事件信封中承载 `state_id`、`run_id` 等路由元数据的字段；`state_id` 是其语义核心 | 不要把 `scope` 与 Session 本身混用 | 运行时/各域 |
| 运行 | Run | 对同一个会话的一次执行尝试，拥有 `run_id` | 不要把 Run 当成 Session；同一 Session 可以有多次 Run | Agent 编排 |
| 轮次 | Turn | 一次“模型思考 + 工具执行 + 观察”的循环 | 不要把一次用户输入当成完整 Turn | Agent 编排 |
| 任务 / 目标 | Task / Goal | 用户希望完成的业务目标 | 当前代码只有 UserInput，没有 Task 实体 | Agent 编排 |
| 消息 | Message | 会话中的一条系统/用户/助手/工具消息 | 不要把 Message 与 Event 混用；消息是上下文，事件是事实 | 会话语言 |
| 上下文 | Context | 从会话状态派生、发给模型的输入 | 不要把 Context 持久化为第二份事实来源 | 上下文工程 |
| 上下文预算 | Context Budget | 一次模型调用允许使用的 token/消息预算 | 不要与 Agent 的步数/时间预算混为一谈 | 上下文工程 |
| 计划 / 步骤 | Plan / Step | Agent 对任务的显式分解 | 第一版可以没有，但不能把“消息列表”当计划 | Agent 编排 |
| 工具 | Tool | Agent 可以调用的能力 | 不要把工具调用当成命令系统 | 工具能力 |
| 能力工具 | Capability Tool | 改变外部世界、扩展 Agent 能力的工具 | 例如读文件、写文件、执行命令、MCP 工具 | 工具能力 |
| 编排工具 | Orchestration Tool | 只改变 Agent 自身状态或控制流的工具 | 例如 step CRUD、记忆写入、askuser；不能走 MCP | Agent 编排 |
| 工具调用 | ToolCall | 模型提出的一次工具执行请求 | 不要把 ToolCall 叫成 Command | 会话语言 |
| 工具结果 | ToolResult | 一次工具调用的结果，包括成功、失败、拒绝、取消 | 不要把“工具失败”当成系统崩溃 | 会话语言 |
| 工具执行 | ToolExecution | 工具调用在外部世界的实际执行记录 | 与 ToolResult 不同：执行记录是副作用账本 | 工具能力 |
| 副作用 | Side Effect | 文件修改、命令执行、MCP 写入等不可重建的外部影响 | 不能靠重放事件重建，必须记账 | 工具能力 |
| 审批 | Approval | 对高风险操作的显式控制面决策 | 审批不是工具，不能注册成 MCP 工具 | 安全与审批 |
| 审批决定 | Approval Decision | 本次允许、本会话允许、拒绝、取消、过期 | 不要把“未审批”默认当成允许 | 安全与审批 |
| 问询态 | WaitingUser | Agent 等待用户回答 `ask_user` 的状态 | 不要与 WaitingApproval 混用 | Agent 编排 |
| 代码智能 | LSP Tool | 通过语言服务器获取诊断/定义/引用/符号的只读能力工具 | 不是编排工具，不修改 workspace | 代码智能 |
| 长期记忆层 | MemoryLayer | 长期记忆的 Device / Norm / Project 三层 | 不要用单一 scope 混装三层语义 | 上下文工程 |
| 策略 | Policy | 判断是否允许、是否需要审批、是否压缩、是否 checkpoint 的规则 | 策略不是硬编码在消费者里的 if | 各域 |
| 风险等级 | Risk Level | 工具操作的危险程度 | 注解只是提示，不能替代本地策略 | 安全与审批 |
| 工作区 | Workspace | Agent 可以读写的代码目录及其边界 | 不要让路径越出 workspace | 工作区 |
| 文件变更 | File Change | 一次文件修改的前后状态和 hash | 不要只记录“写了文件”，要记录可回滚信息 | 工作区 |
| 命令执行 | Command Run | 一次外部进程执行 | 不要与 Command 系统混淆 | 执行环境 |
| 检查点 | Checkpoint | 某个确定事件边界上的完整可恢复状态 | 不要把 Checkpoint 当成事件日志或普通快照 | 连续性与评估 |
| 快照 | Snapshot | 某个状态在某一刻的投影，可用于加速恢复 | 快照不一定是完整可恢复状态 | 连续性与评估 |
| 恢复 | Recovery | 从 checkpoint 重建 Agent 状态和 workspace | 恢复时不能自动批准 pending approval | 连续性与评估 |
| 评估 | Evaluation | 用可复现场景衡量 Agent 能力 | 评估不能直接在用户工作区执行 | 连续性与评估 |
| 回放 | Replay | 使用录制结果重放一次执行 | 严格回放不应重新调用模型或执行危险工具 | 连续性与评估 |
| 预算 | Budget | 步数、token、时间、费用的限制 | 预算不是业务目标，是安全阀 | Agent 编排 |
| 领域事件 | Domain Event | 聚合内已经发生的事实，过去时 | 不要把命令伪装成领域事件 | 各业务域 |
| 命令 | Command | 调用方希望系统执行的动作，祈使式 | 不要把命令命名为 `XxxCompleted` | 各业务域 |
| 集成事件 | Integration Event | 跨上下文发布的稳定契约 | 不要直接把内部领域事件暴露给外部 | 各业务域 |
| 模型提供商 | Provider | OpenAI、Anthropic、Gemini、Ollama 等外部模型服务 | 不要把 provider 字段塞进核心聚合 | 模型接入 |
| MCP | Model Context Protocol | 外部能力工具的接入协议 | MCP 是部署边界，不是安全边界 | 能力扩展 |
| Skill | Skill | 可加载的扩展包，注册工具/命令/上下文提供者 | Skill 的安装/清单属于能力注册表；激活绑定属于会话的 ActiveSkillSet | 能力扩展 |
| 命令系统 | Command System | `init/build/run` 等请求/响应型操作 | 不要与业务命令（Command）混淆 | 能力扩展 |
| 读模型 | Read Model / Projection | 从已提交事件派生的查询视图 | 不要用未提交事件驱动终端输出 | 持久化 / 交互 |

## 0.3 统一语言约定

1. **领域事件用过去时**：`UserMessageAccepted`、`ToolResultRecorded`、`AgentCompleted`。
2. **命令用祈使式**：`SubmitUserMessage`、`ExecuteToolCalls`、`ResolveApproval`。
3. **事件名稳定且带版本**：例如 `theta.agent.user_message_accepted.v1`，禁止依赖 `type_name`。
4. **一个词只在一个上下文里有一个含义**：
   - `Command` 在业务域表示“意图”，在扩展域表示“CLI/agent 可执行的命令系统”；
   - 建议在代码和文档中分别使用 `AgentCommand` 与 `CommandSystem`，避免歧义。
5. **禁止使用的模糊词**：
   - “处理一下”；
   - “状态”单独使用（必须说明是 AgentStatus、RunStatus、ToolExecutionStatus 还是 ContextState）；
   - “完成”单独使用（必须说明是 TurnCompleted、ToolExecutionCompleted 还是 AgentCompleted）。

---

# 阶段 1：理解业务全貌——事件风暴

## 1.1 业务全景

```text
用户意图
  -> 理解代码库
  -> 规划
  -> 调用工具执行变更
  -> 观察结果
  -> 迭代
  -> 交付
```

横向保障：

```text
安全审批
状态恢复
审计评估
```

## 1.2 事件风暴方法

先从业务结果倒推，再整理成正向流程。

以“正常完成一个编码任务”为例，倒推链：

```text
AgentCompleted
  <- 最终 LLM 响应已记录，且没有 pending tool/approval
  <- ToolResultRecorded
  <- ToolExecutionSucceeded / ToolExecutionFailed
  <- ExecuteToolCalls
  <- ApprovalResolved（如果需要审批）
  <- ApprovalRequested
  <- LlmCompletionRecorded(tool_calls)
  <- RequestLlmCompletion
  <- TurnStarted
  <- UserMessageAccepted
```

事件风暴记号：

| 标记 | 含义 | 颜色隐喻 |
|---|---|---|
| `[E]` | 领域事件 | 橙色 |
| `[C]` | 命令 | 蓝色 |
| `[P]` | 角色 / 策略 | 黄色 |
| `[A]` | 聚合 | 黄色分组 |

## 1.3 事件风暴墙：正常流程

| # | 命令 [C] | 角色 / 策略 [P] | 聚合 [A] | 领域事件 [E] |
|---|---|---|---|---|
| 1 | 提交用户消息 `SubmitUserMessage` | 用户；只有空闲会话可接受新任务 | AgentSession | `SessionStarted`、`UserMessageAccepted` |
| 2 | 开始轮次 `StartTurn` | 策略：接受用户消息后开始新一轮 | AgentSession | `TurnStarted` |
| 3 | 请求模型补全 `RequestLlmCompletion` | Agent；上下文不得超过预算 | AgentSession / Context | `LlmCompletionRequested` |
| 4 | 记录模型响应 `RecordLlmCompletion` | Model Gateway；响应必须带回 correlation | AgentSession | `LlmCompletionRecorded` |
| 5 | 请求审批 `RequestApproval` | 策略：工具风险需要审批时 | Approval / AgentSession | `ApprovalRequested` |
| 6 | 解决审批 `ResolveApproval` | 用户 / 策略；超时或 EOF 默认拒绝 | Approval | `ApprovalResolved` |
| 7 | 执行工具调用 `ExecuteToolCalls` | Agent；已审批或无需审批 | ToolExecution | `ToolCallsIssued`、`ToolExecutionStarted` |
| 8 | 记录工具结果 `RecordToolResult` | Tooling；真实执行结果 | ToolExecution / AgentSession | `ToolResultRecorded` |
| 9 | 继续轮次 `ContinueTurn` | 策略：工具结果齐全后继续思考 | AgentSession | `TurnCompleted`（仅最终轮） |
| 10 | 完成 Agent `CompleteAgent` | Agent；无 pending 且模型给出最终答复 | AgentSession | `AgentCompleted` |
| 11 | 创建检查点 `CreateCheckpoint` | 策略：turn 边界、危险操作前、结束前 | Checkpoint | `CheckpointCreated` |
| 12 | 发布输出 `PublishOutput` | 策略：只输出已提交的事件/读模型 | Read Model | `OutputProjected` |

## 1.4 事件风暴墙：异常与补偿流程

| 场景 | 命令 [C] | 角色 / 策略 [P] | 聚合 [A] | 领域事件 [E] |
|---|---|---|---|---|
| 审批拒绝 | `ResolveApproval(Denied)` | 用户拒绝；生成拒绝 observation，不执行工具 | Approval / AgentSession | `ApprovalResolved(Denied)`、`ToolResultRecorded(Error)` |
| 审批过期 | `ExpireApproval` | 超时默认拒绝；不能隐式放行 | Approval | `ApprovalExpired`、`ApprovalResolved(Expired)` |
| 工具失败 | `RecordToolFailure` | 工具错误是给模型的数据，不是系统崩溃 | ToolExecution / AgentSession | `ToolExecutionFailed`、`ToolResultRecorded(Error)` |
| 工具取消 | `CancelToolExecution` | 取消时为未完成调用合成失败结果 | ToolExecution | `ToolExecutionCancelled`、`ToolResultRecorded(Cancelled)` |
| LLM 失败 | `RecordLlmFailure` | 不自动重试、不修改上下文；等待用户或上层决定 | AgentSession | `LlmCompletionFailed` |
| Agent 取消 | `CancelAgent` | 取消所有 pending 调用并合成结果 | AgentSession | `AgentCancelled` |
| 预算超限 | `EnforceBudget` | 步数/token/时间超限则终止或转入等待 | AgentSession | `BudgetExceeded`、`AgentFailed` |
| 上下文超预算 | `CompactContext` | 压缩上下文，保留工具配对和关键事实 | AgentSession / Context | `ContextCompacted` |
| 恢复 | `RestoreAgent` | pending approval 重新询问；pending write 标记 Unknown | AgentSession / Checkpoint | `AgentRestored`、`ToolExecutionMarkedUnknown` |
| 评估 | `RunEvaluation` | 隔离 workspace；严格回放不执行真实危险操作 | Evaluation | `EvaluationStarted`、`EvaluationCompleted` |

## 1.5 策略清单

事件风暴中识别出的核心策略：

1. 当用户消息被接受且会话空闲时，开始新一轮。
2. 当模型响应包含 tool calls 时，按工具风险和审批策略决定是执行还是先审批。
3. 当工具需要审批时，挂起当前 turn，等待 `ApprovalResolved`。
4. 当审批被拒绝或过期时，把拒绝作为失败结果返回模型，而不是终止 Agent。
5. 当工具失败、超时或被取消时，把失败作为 observation 返回模型。
6. 当所有工具结果齐全时，继续下一轮 LLM 调用。
7. 当模型给出最终答复且没有 pending tool/approval 时，完成任务。
8. 当上下文超过预算时，先压缩再调用模型。
9. 当到达 turn 边界、危险操作前、最终回答或退出前时，创建 checkpoint。
10. 当恢复时发现 pending approval，必须重新询问，不能自动批准。
11. 当恢复时发现 started 但没有结果的写操作，标记为 `Unknown`，不能盲目重试。
12. 当工具高风险时，必须在沙箱中执行，并记录完整审计。
13. 当 MCP 工具缺少可信注解时，按可能破坏性处理。
14. 当评估处于严格回放模式时，不重新调用 LLM，不执行危险工具。
15. 当同一 `event_id` 重复投递时，消费方必须幂等忽略。

## 1.6 热点与歧义

| 热点 | 问题 | 影响 | 初步结论 |
|---|---|---|---|
| Session / Run / Turn / Task | 目前只有 `state_id`、`run_id` 和消息列表 | 无法表达“任务”“轮次”“执行尝试” | 引入 Session、Run、Turn；Task 可在后续加入 |
| 命令 vs 事件 | `LLMRequest`、`ToolCallRequest` 是命令还是事件？ | 事件日志、命名、幂等都会混乱 | 明确 Command / Domain Event / Integration Event 三分 |
| ToolCall vs Command | 工具调用与 Command 系统都叫 command | 语言冲突 | 业务域用 `ToolCall`，扩展域用 `CommandSystem` |
| Tool 失败 vs 系统错误 | 工具失败是否终止 Agent？ | 影响可靠性和用户体验 | 工具失败是 observation；基础设施错误才终止 |
| Checkpoint vs Snapshot vs Event Log | 三者是否是一回事？ | 恢复和评估设计会混乱 | 事件日志记录事实，状态记录当前，checkpoint 记录可恢复点 |
| 审批 vs 权限 | 审批是否是工具权限的一部分？ | 安全边界不清 | 审批是控制面；权限策略属于审批上下文 |
| 能力工具 vs 编排工具 | 哪些工具可以走 MCP？ | 可能破坏状态一致性 | MCP 管理面可作为编排工具；连接后 MCP 工具注册为普通能力工具，与内置工具平级，编排工具永远本侧执行 |
| Context vs State | 上下文是否等于 Agent 状态？ | 可能产生第二份事实来源 | Context 是派生，AgentSession 是事实来源 |
| Workspace 边界 | 谁拥有工作区路径策略？ | 安全与工具实现耦合 | 安全策略定规则，工作区/工具执行约束 |
| MCP 信任 | MCP server 是否可信？ | 可能越权执行 | MCP 不是安全边界，本地策略必须兜底 |
| 评估隔离 | 评估是否在用户工作区跑？ | 污染用户环境、结果不可复现 | 独立 workspace，严格回放不执行危险操作 |
| 事件命名 | 稳定名称还是 `type_name`？ | 事件日志不可回放 | 所有持久化事件必须有稳定名称和版本 |

## 1.7 事件风暴结论

事件风暴支持以下初步判断：

1. **核心业务不是“调用模型”，而是“管理一个有状态、有 pending、有预算、有审批的 Agent 会话”。**
2. **工具执行是外部世界边界，必须与 Agent 会话状态分离。**
3. **审批是独立控制面，不能作为普通工具。**
4. **checkpoint/恢复/评估是独立生命周期，不能塞进 Agent 聚合。**
5. **命令、领域事件、集成事件必须分开，否则事件日志和幂等无法设计。**
6. **最强的聚合候选是 AgentSession；最强的独立账本是 ToolExecution；最强的独立控制实体是 Approval；最强的不可变实体是 Checkpoint。**

---

# 阶段 2：战略设计——子域与限界上下文

## 2.1 从词汇边界到子域

事件风暴墙上的便签按“天然聚在一起的词汇”分组：

| 词汇群 | 典型词汇 | 推导出的子域 |
|---|---|---|
| 会话、轮次、状态、pending、预算、完成 | Session、Turn、AgentStatus、PendingCall、Budget、Completion | Agent 任务编排 |
| 消息、上下文、token、压缩、摘要、记忆 | Message、Context、TokenBudget、Summary、Memory | 上下文工程 |
| 工具、调用、执行、文件、命令、沙箱、产物 | ToolCall、ToolExecution、Workspace、FileChange、CommandRun、Sandbox、Artifact | 工作区与工具 |
| 审批、风险、策略、授权、拒绝 | Approval、RiskLevel、Policy、Grant、Deny | 审批与安全策略 |
| checkpoint、恢复、回放、评估、指标 | Checkpoint、Recovery、Replay、Evaluation、Metric | 连续性与评估 |
| Command、MCP、Skill、注册、发现 | CommandSystem、McpServer、SkillManifest、ToolRegistered | 能力扩展 |
| 父子、路由、消息、委派 | Supervisor、AgentMessage、ParentId、HopLimit | 多 Agent 协作 |
| 队列、订阅、背压、死信、任务 | EventEnvelope、Dispatcher、Subscriber、DLQ、TaskGroup | 运行时投递 |
| 状态存储、事件日志、outbox、产物 | StateStore、EventStore、Outbox、ArtifactStore | 持久化 |
| Provider、模型、协议、认证、流式 | ChatRequest、ChatResponse、Adapter、Streaming | 模型接入 |
| CLI、输入、输出、审批提示 | Stdin、Stdout、ApprovalPrompt | 交互适配 |
| 配置、密钥、日志、指标、追踪 | Config、Secret、Log、Metric、Trace | 平台服务 |

这些词汇群在含义变化的地方形成边界。例如：

- “书”在图书馆的编目语境和借还语境中含义不同；theta 中类似的是“命令”在业务编排和 Command 系统中含义不同。
- “状态”在 Agent 状态、工具执行状态、审批状态、checkpoint 状态中含义不同。
- “结果”在 LLM 响应、工具结果、命令输出、评估结果中含义不同。

## 2.2 子域划分与投入策略

| 子域 | 类型 | 业务职责 | 投入策略 |
|---|---|---|---|
| Agent 任务编排 | **核心域** | 决策、状态机、pending 调用、预算、完成判断 | 自研，最强建模，最快迭代 |
| 上下文工程 | **核心支撑域** | 上下文组装、压缩、记忆、token 预算 | 自研，重点投入；未来可升级为核心域 |
| 工作区与工具 | **支撑域** | 文件、搜索、补丁、命令、沙箱、工具注册、副作用账本 | 自研 + 复用成熟库；安全要求高 |
| 代码智能 | **支撑域** | LSP server、文档同步、诊断、定义/引用、符号 | 自研薄客户端 + 复用 LSP 协议库 |
| 审批与安全策略 | **支撑域** | 风险分级、审批生命周期、会话授权、非交互策略 | 自研策略；审批交互可复用 CLI |
| 连续性与评估 | **支撑域** | checkpoint、恢复、录制回放、指标、轨迹评估 | 自研核心逻辑；存储复用 |
| 能力扩展 | **支撑域** | Command、MCP、Skill、能力发现 | 薄适配层；协议和传输尽量复用 |
| 多 Agent 协作 | **支撑域（未来）** | Supervisor、消息路由、父子关系、任务委派 | 第一版不做，保留接口 |
| 运行时投递 | **通用域** | 事件队列、路由、背压、死信、任务生命周期 | 自研轻量运行时，避免过度 Actor 化 |
| 持久化 | **通用域** | 状态、事件日志、outbox、artifact、checkpoint 存储 | SQLite 优先，薄封装 |
| 模型接入 | **通用域** | 厂商协议、认证、端点、流式、重试 | 复用 genai，精确 pin |
| 交互适配 | **通用域 / 边缘** | CLI、stdin/stdout、审批 UI、非交互模式 | 薄适配 |
| 平台服务 | **通用域** | 配置、密钥、日志、指标、追踪 | 标准库/成熟库 |

## 2.3 限界上下文

| 上下文 | 类型 | 拥有的状态 | 核心语言 | 不负责 |
|---|---|---|---|---|
| Agent Orchestration | 核心 | AgentSession、AgentStatus、pending LLM/tool/approval、Budget、Plan | Session、Turn、PendingCall、Completion | 工具执行、审批策略、checkpoint 存储、厂商协议 |
| Context Engineering | 核心支撑 | 上下文动态组装/压缩、摘要、三层长期记忆索引、token 预算 | ContextBudget、Summary、MemoryLayer、MemoryRef | 会话事实、模型调用 |
| Workspace & Tooling | 支撑 | ToolExecution 账本、ToolRegistry、workspace 路径/文件元数据、进程表 | ToolExecution、ToolDescriptor、WorkspacePath、SideEffect | Agent 决策、审批策略、AgentSession 修改 |
| Code Intelligence | 支撑 | LSP server 实例、文档版本、诊断缓存、语言映射 | LspServer、LspDocument、Diagnostic、Location、Symbol | 文件内容、Agent 决策、上下文压缩 |
| Safety & Approval | 支撑 | Approval、PolicyDecision、SessionGrant | RiskLevel、ApprovalDecision、ArgsHash | 工具执行、AgentSession 修改 |
| Continuity & Evaluation | 支撑 | Checkpoint、WorkspaceRef、Recordings、EvalScenario/EvalRun、Metric | CheckpointKind、EventHash、ReplayMode、Grader | 在线 Agent 决策、真实业务副作用 |
| Capability Extension | 支撑 | ToolRegistry 注册项、MCP 连接、Skill manifest、CommandRegistry | CapabilityId、ToolSchema、ServerId、SkillId | 工具执行、Agent 状态 |
| Collaboration | 支撑（未来） | Supervisor 路由表、父子关系、Agent 消息 | AgentMessage、ParentId、HopLimit | 共享可变状态、子 Agent 决策 |
| Runtime | 通用 | 队列、订阅、死信、任务句柄 | EventEnvelope、Subscriber、DLQ、TaskGroup | 业务规则、持久化语义 |
| Persistence | 通用 | agent_states、agent_events、event_outbox、tool_executions、agent_checkpoints、artifacts | StateStore、EventStore、Outbox、ArtifactStore | 状态机、审批策略、工具策略 |
| Model Gateway | 通用 | provider client、认证、模型配置、流式状态 | ChatRequest、ChatResponse、Adapter、Streaming | 会话状态、审批、工具执行 |
| Interaction | 边缘 | 输入队列、输出串行化 | CliInput、CliOutput、ApprovalPrompt | 领域决策 |
| Platform | 通用 | 配置、密钥、日志、指标、追踪 | Config、Secret、Metric、Trace | 业务规则 |

## 2.4 上下文映射

```text
[Interaction / CLI]
        │ SubmitUserMessage / ApprovalDecision
        v
[Agent Orchestration (Core)] ───────> [Context Engineering] ───────> [Model Gateway] ───> LLM Providers
   │        │        │
   │        │        └─────────────────────────────────────────────> [Continuity & Evaluation]
   │        │
   │        └──────────────────────────────────────────────────────> [Safety & Approval]
   │
   └───────────────────────────────────────────────────────────────> [Workspace & Tooling]
                                                                          │
                                                                          ├── Workspace Operations
                                                                          ├── Execution Environment
                                                                          └── Tool Capability

[Capability Extension] ──注册能力──> [Workspace & Tooling]
[Collaboration]        ──消息路由──> [Agent Orchestration]

[Runtime] [Persistence] [Platform] = 通用支撑，被各上下文使用
```

### 上下文映射关系

| 上游 | 下游 | 关系模式 | 契约 | 集成方式 |
|---|---|---|---|---|
| Interaction | Agent Orchestration | Adapter（边缘适配） | `SubmitUserMessage`、`ApprovalDecision` | 同步命令 / 输入队列 |
| Agent Orchestration | Context Engineering | Customer / Supplier | `SessionSnapshot -> ContextDraft` | 同步调用 |
| Agent Orchestration | Model Gateway | Customer / Supplier + ACL | `ChatRequest` / `ChatResponse` | 同步调用，厂商差异由 ACL 隔离 |
| Agent Orchestration | Workspace & Tooling | **Partnership** | `ToolCall` / `ToolResult` | 命令 + 事件 + correlation |
| Agent Orchestration | Safety & Approval | **Partnership（控制面）** | `ApprovalRequested` / `ApprovalResolved` / `PolicyDecision` | 异步控制面事件 |
| Agent Orchestration | Continuity & Evaluation | Customer / Supplier | `Checkpoint`、`Restore`、`Replay` | 同步保存/读取 + 异步评估 |
| Capability Extension | Workspace & Tooling | Customer / Supplier | `ToolDescriptor`、`ToolRegistered` | 启动注册 + 动态事件 |
| Collaboration | Agent Orchestration | Customer / Supplier | `AgentMessage`、`Spawn/Cancel` | 消息路由（未来） |
| Runtime / Persistence / Platform | 所有上下文 | Separate Ways / Shared Infrastructure | 通用端口 | 依赖注入 |
| Conversation Language | Agent / Context / Model Gateway | **Shared Kernel / Published Language** | `Message`、`ToolCall`、`ToolResult`、`ChatRequest` | 版本化 IR |
| genai / MCP / CLI | 对应上下文 | **ACL / Conformist** | 外部协议 | 防腐层转换 |

## 2.5 边界决策

**为什么 Agent Orchestration 是核心域？**

- 它拥有会话状态和决策不变量；
- 它决定 Agent 是否安全、可靠、可恢复；
- 它的复杂度最高，变化最快；
- 其他域可以商品化或复用，但 Agent 决策逻辑不能。

**为什么 Context Engineering 是核心支撑域？**

- 上下文质量直接决定任务质量；
- 但它不拥有会话事实，属于派生能力；
- 独立成域便于评估、替换和升级；
- 如果未来竞争点在上下文，可升级为核心域。

**为什么 Workspace & Tooling 是支撑域但必须独立？**

- 文件、命令、沙箱、MCP 都是外部世界边界；
- 副作用不可重建，必须独立记账；
- 安全策略必须能独立于 Agent 强制执行；
- 工具执行失败不应污染 Agent 状态。

**为什么 Safety & Approval 必须独立？**

- 审批是控制面，不是能力工具；
- 安全策略需要独立审计和演进；
- 模型和 MCP 都不可信，不能把安全责任交给它们；
- 恢复时 pending approval 必须重新询问。

**为什么 Continuity & Evaluation 必须独立？**

- checkpoint 生命周期长、不可变、需要完整性校验；
- 评估需要隔离环境和回放，不应影响在线会话；
- 两者共享 workspace/recording/artifact 等概念；
- 与 Agent 在线决策解耦。

**为什么通用域不应承载业务规则？**

- Runtime 只负责投递，不知道 Agent/工具/审批；
- Persistence 只负责存储，不知道状态机；
- Model Gateway 只负责协议，不知道会话；
- Interaction 只负责输入输出，不知道决策。

---

# 阶段 3：战术设计——逐上下文建模

## 3.1 Agent Orchestration

### 聚合

**聚合根：AgentSession**

```rust
// 伪代码：领域层，不依赖框架和基础设施
pub struct AgentSession {
    pub id: AgentSessionId,
    pub parent_id: Option<AgentSessionId>,
    pub version: u64,
    pub last_sequence: Sequence,
    pub status: AgentStatus,
    pub workspace: WorkspaceRef,
    pub messages: Vec<MessageRef>, // 大内容按引用保存，完整内容在外部存储
    pub turn: TurnState,
    pub budget: Budget,
    pub pending_llm: Option<PendingLlmCall>,
    pub pending_tools: BTreeMap<CallId, PendingToolCall>,
    pub pending_approvals: BTreeMap<ApprovalId, PendingApproval>,
    pub plan: Vec<PlanStep>,
}
```

**实体：**

- `PendingLlmCall`：一次 in-flight 模型请求；
- `PendingToolCall`：一次等待执行/结果的工具调用；
- `PendingApproval`：一次等待决定的审批；
- `PlanStep`：计划步骤（第一版可选）。

**值对象：**

- `AgentSessionId`、`RunId`、`TurnId`、`CallId`、`ApprovalId`；
- `AgentStatus`：`Idle / Thinking / WaitingUser / WaitingApproval / Acting / Observing / Done / Failed / Cancelled`；
- `Sequence`、`Version`；
- `Budget`：步数、token、时间、费用；
- `WorkspaceRef`；
- `MessageRef`：消息 ID + 角色 + 摘要/引用；
- `ToolCallSummary`：工具名 + 参数 hash + 风险等级。

### 状态机

```text
Idle
  -> Thinking           用户消息被接受，开始一轮

Thinking
  -> WaitingUser        ask_user 需要用户回答
  -> WaitingApproval    工具需要审批
  -> Acting             工具正在执行
  -> Observing          工具结果已记录
  -> Thinking           继续下一轮
  -> Done               最终回答完成
  -> Failed             基础设施错误或预算耗尽
  -> Cancelled          用户取消

WaitingUser
  -> Thinking           用户已回答
  -> Cancelled          用户取消
  -> Failed             超时/不可用（按策略）

WaitingApproval
  -> Acting             审批通过
  -> Thinking           审批拒绝，生成失败 observation
  -> Cancelled          用户取消
  -> Failed             审批超时/过期（按策略）

Acting
  -> Observing          工具结果返回
  -> Failed             基础设施错误
  -> Cancelled          用户取消

Observing
  -> Thinking           还有下一步
  -> Done               最终回答完成
  -> Failed             预算/上下文错误
```

### 不变量

1. `state_id` 必须与事件 scope 一致。
2. `version` 单调递增；`last_sequence` 单调递增。
3. 同一时刻最多一个 in-flight LLM 请求。
4. 每个 tool call 恰好一个 result。
5. tool result 必须引用已知且未完成的 call。
6. 有 pending tool call/approval 时不能插入新的 user/system 消息，除非显式排队。
7. 高风险工具执行前必须有 approved 决策。
8. 审批决定必须绑定 `approval_id`、`call_id`、`args_hash`。
9. 只有合法状态转移才能修改状态。
10. 完成时不能有 pending LLM/tool/approval。
11. budget、最大步数、超时必须被强制执行。
12. 事件重放必须幂等；重复 `event_id` 不重复应用。
13. 大型工具输出只保存摘要和 artifact 引用，不进入聚合。
14. 取消时为所有 pending calls 合成失败结果，保证上下文配对完整。

### 命令

- `SubmitUserMessage`
- `StartTurn`
- `RequestLlmCompletion`
- `RecordLlmCompletion`
- `RequestApproval`
- `ResolveApproval`
- `RecordToolResult`
- `CompleteAgent`
- `CancelAgent`
- `ResumeFromCheckpoint`
- `CompactContext`
- `EnforceBudget`

### 领域事件

- `SessionStarted`
- `UserMessageAccepted`
- `TurnStarted`
- `LlmCompletionRequested`
- `LlmCompletionRecorded`
- `LlmCompletionFailed`
- `ApprovalRequested`
- `ApprovalResolved`
- `ToolCallsIssued`
- `ToolResultRecorded`
- `TurnCompleted`
- `AgentCompleted`
- `AgentFailed`
- `AgentCancelled`
- `BudgetExceeded`
- `ContextCompacted`
- `CheckpointRequested`

### 领域服务 / 策略

- `AgentStateMachine`：状态转移校验；
- `CompletionPolicy`：判断是否完成；
- `BudgetPolicy`：步数/token/时间/费用限制；
- `TurnPolicy`：决定下一轮动作；
- `CancellationPolicy`：取消时合成失败结果；
- `IdempotencyPolicy`：事件去重。

### 仓储 / 端口

- `AgentSessionRepository`：
  - `create(session)`
  - `load(session_id)`
  - `save(session, expected_version)`
  - `find_by_status(status)`（可选）
- `UnitOfWork`：聚合保存 + 事件追加 + outbox 同事务；
- `EventPublisher`：提交后发布；
- `EffectExecutor`：执行 LLM/工具命令（应用层端口）。

### 边界说明

- AgentSession 不持有完整工具输出、命令日志、文件内容；只持有摘要和引用。
- AgentSession 不执行 I/O；只产生命令/effect。
- AgentSession 不决定审批策略；只发起审批请求并消费决定。
- AgentSession 不存储 checkpoint；只请求 checkpoint 并保存引用。

## 3.2 Context Engineering

上下文是派生状态，不需要复杂聚合，但需要明确的服务和预算模型。

### 值对象

- `ContextBudget`：token/消息/工具结果预算；
- `TokenCount`；
- `ContextPolicy`：压缩阈值、保留策略、系统消息优先级；
- `Summary`：摘要文本 + 引用的事件/消息 ID；
- `MemoryRef`：记忆索引引用；
- `ContextWindow`：本次请求的实际上下文。

### 领域服务 / 策略

- `ContextAssembler`：从 AgentSession 组装 `ChatRequest`；
- `ContextCompressor`：超预算时压缩；
- `MemoryRetriever`：检索长期记忆；
- `TokenEstimator`：估算 token；
- `ContextPolicyEvaluator`：判断是否需要压缩、裁剪、注入记忆。

### 领域事件

- `ContextCompacted`
- `ContextBudgetExceeded`
- `MemoryIndexUpdated`

### 仓储 / 存储

- `MemoryStore`：长期记忆索引（可重建）；
- `SummaryStore`：摘要（可重建）；
- `ContextCache`：派生缓存（可丢弃）。

### 不变量

1. 上下文不改变会话事实，只是派生视图。
2. 工具调用与结果必须保持配对。
3. system 指令顺序和优先级稳定。
4. 上下文不得超过预算。
5. 摘要必须引用原始事件/消息 ID，便于追溯。
6. 领域层不得出现 provider 私有类型。

## 3.3 Workspace & Tooling

拆成三个子上下文。

### 3.3.1 Workspace Operations

**值对象：**

- `WorkspaceRoot`
- `WorkspacePath`
- `FileHash`
- `FileChange`：路径、旧 hash、新 hash、diff 引用
- `Patch`
- `SearchQuery`

**领域服务：**

- `PathPolicy`：路径必须位于 workspace 内，防止 symlink 逃逸；
- `FileEditor`：原子写、冲突检测、回滚信息；
- `WorkspaceSearch`：搜索/glob；
- `FileChangeRecorder`：记录变更前后 hash。

**领域事件：**

- `FileChanged`
- `FileChangeRejected`
- `PatchApplied`

**不变量：**

1. 路径不得越出 workspace。
2. 写入优先原子替换。
3. 记录旧内容 hash 和新内容 hash。
4. 删除需要审计，必要时进入回收站。
5. 大文件/二进制内容使用 artifact 引用。

### 3.3.2 Execution Environment

**值对象：**

- `CommandLine`
- `Cwd`
- `EnvPolicy`
- `ExitCode`
- `CommandOutput`
- `CommandTimeout`

**领域服务：**

- `CommandRunner`：执行命令；
- `ProcessSupervisor`：超时、取消、进程树清理；
- `OutputTruncator`：输出截断和 artifact 落盘；
- `SandboxPolicy`：沙箱执行约束。

**领域事件：**

- `CommandStarted`
- `CommandExited`
- `CommandTimedOut`
- `CommandCancelled`

**不变量：**

1. 命令必须在沙箱/受限环境执行。
2. 限制 cwd、环境变量、可写路径、网络。
3. 设置超时和输出上限。
4. 取消时清理整个进程树。
5. 记录命令行、cwd、退出码、输出摘要、副作用引用。
6. 高风险命令需要审批或白名单。

### 3.3.3 Tool Capability

**聚合根：ToolExecution**

```rust
pub struct ToolExecution {
    pub session_id: AgentSessionId,
    pub call_id: CallId,
    pub tool_name: ToolName,
    pub idempotency_key: IdempotencyKey,
    pub state: ToolExecutionState, // Started | Succeeded | Failed | Unknown
    pub input_hash: ContentHash,
    pub output_ref: Option<ArtifactRef>,
    pub side_effect_ref: Option<SideEffectRef>,
}
```

**实体 / 读模型：**

- `ToolDescriptor`：名称、描述、kind、backend、risk、schema、timeout、approval metadata；
- `ToolRegistry`：能力目录；
- `SideEffectRecord`：文件/命令/MCP 写操作记录；
- `ArtifactRef`：大输出引用。

**值对象：**

- `ToolName`
- `ToolKind`：`Capability | Orchestration`
- `ToolBackend`：`InProcess | Sandbox | Mcp`
- `ToolArguments`
- `ToolResult`
- `ToolResultStatus`：`Success | Error | Denied | Cancelled | Timeout | Unknown`
- `IdempotencyKey`
- `ContentHash`
- `ArtifactRef`
- `SideEffectRef`

**领域服务：**

- `ToolSchemaValidator`：参数 schema 校验；
- `ToolRouter`：按 `ToolKind` 分流；
- `SideEffectRecorder`：副作用账本；
- `ArtifactStore`：大输出存储；
- `IdempotencyService`：重试复用幂等键；
- `ToolPolicyEvaluator`：与 Safety 协作的风险判断。

**领域事件：**

- `ToolExecutionStarted`
- `ToolExecutionSucceeded`
- `ToolExecutionFailed`
- `ToolExecutionCancelled`
- `ToolExecutionMarkedUnknown`
- `ToolRegistered`
- `ToolUnregistered`
- `SideEffectRecorded`

**仓储：**

- `ToolExecutionRepository`：键 `(session_id, call_id)`；
- `ToolRegistryRepository`；
- `ArtifactStore`；
- `SideEffectStore`。

**不变量：**

1. 一个 tool call 恰好一个 result。
2. 执行状态只能从 `Started` 转移到 `Succeeded / Failed / Cancelled / Unknown`。
3. 重试必须复用同一个 `idempotency_key`。
4. 写操作执行前先记录 `Started`，执行后记录结果。
5. 大输出必须截断并落 artifact。
6. 编排工具不得通过外部 backend 执行。
7. MCP 工具只能以能力工具注册，连接后与内置能力工具平级。
8. 工具执行不得直接修改 AgentSession。

**边界说明：**

- Tooling 不决定是否调用工具；
- Tooling 不决定审批策略；
- Tooling 不拥有会话历史；
- Tooling 拥有副作用账本和执行状态。

## 3.4 Safety & Approval

### 聚合根：Approval

```rust
pub struct Approval {
    pub id: ApprovalId,
    pub session_id: AgentSessionId,
    pub call_id: CallId,
    pub args_hash: ArgsHash,
    pub risk: RiskLevel,
    pub state: ApprovalState,
    pub expires_at: Timestamp,
}
```

### 值对象

- `ApprovalId`
- `ApprovalDecision`：`ApprovedOnce / ApprovedForSession / Denied / Cancelled / Expired`
- `RiskLevel`：`Low / Medium / High / Critical`
- `ArgsHash`
- `ApprovalPolicyDecision`：命中规则、原因、是否允许
- `SessionGrant`：会话内授权，作用域为 `state_id`
- `ApprovalTimeout`

### 领域服务 / 策略

- `RiskAssessor`：根据工具元数据、路径、命令、MCP 信任级别评估风险；
- `ApprovalPolicy`：自动允许/询问/拒绝规则；
- `ArgsHasher`：计算参数 hash；
- `SessionGrantPolicy`：会话级授权的作用域和过期；
- `NonInteractivePolicy`：CI/脚本模式默认拒绝。

### 审批策略（第一版候选）

| 操作 | 策略 |
|---|---|
| 只读工具（list/read/search/glob） | 自动允许 |
| workspace 内写文件 | 询问 |
| workspace 外写文件 | 默认拒绝 |
| 命令执行 | 询问 + 沙箱 + 超时 |
| 高风险命令 | 默认拒绝或显式白名单 |
| MCP 写操作 | 询问 + server 信任校验 |
| 编排工具（step/memory/askuser） | 由 Agent 校验，不走审批 UI |
| 非交互模式 | 默认拒绝需要审批的操作 |
| 审批超时 / EOF | 默认拒绝/取消 |

### 领域事件

- `ApprovalRequested`
- `ApprovalResolved`
- `ApprovalExpired`
- `PolicyEvaluated`
- `SessionGrantIssued`
- `SessionGrantRevoked`

### 仓储

- `ApprovalRepository`
- `PolicyConfigRepository`
- `AuditLog`（可复用持久化）

### 不变量

1. `args_hash` 必须与执行时重新计算的 hash 一致，防 TOCTOU。
2. 重复的 `ApprovalResolved` 必须幂等忽略。
3. 超时/EOF 默认拒绝，不能默认放行。
4. `ApprovedForSession` 只对当前 `state_id` 有效。
5. 恢复时 pending approval 必须重新询问，不能自动批准。
6. 审批决定只作用于对应的 `approval_id` 和 `state_id`。
7. MCP 工具缺少 annotations 时按可能破坏性处理。

## 3.5 Continuity & Evaluation

### 3.5.1 Checkpoint / Recovery

**聚合根：Checkpoint（不可变）**

```rust
pub struct Checkpoint {
    pub id: CheckpointId,
    pub session_id: AgentSessionId,
    pub parent_checkpoint_id: Option<CheckpointId>,
    pub sequence: Sequence,
    pub kind: CheckpointKind,
    pub workspace_ref: WorkspaceRef,
    pub config_ref: ConfigRef,
    pub recordings_ref: RecordingsRef,
    pub side_effects_ref: SideEffectRef,
    pub last_event_hash: EventHash,
    pub created_at: Timestamp,
}
```

**值对象：**

- `CheckpointId`
- `CheckpointKind`：`Runtime / Safety / Evaluation / Branch / Context / GlobalEpoch`
- `Sequence`
- `EventHash`
- `WorkspaceRef`
- `ConfigRef`
- `RecordingsRef`
- `SideEffectRef`
- `ArtifactRef`

**领域服务：**

- `CheckpointPolicy`：何时创建 checkpoint；
- `WorkspaceSnapshotter`：捕获/恢复/校验 workspace；
- `RecoveryPlanner`：根据 pending calls 决定重试/等待/人工确认；
- `IntegrityVerifier`：校验 sequence、hash、manifest；
- `UnknownSideEffectResolver`：处理 `Started` 无结果的写操作。

**领域事件：**

- `CheckpointCreated`
- `AgentRestored`
- `RecoveryFailed`
- `ToolExecutionMarkedUnknown`
- `WorkspaceMismatchDetected`

**仓储：**

- `CheckpointRepository`（只追加）；
- `ArtifactStore`；
- `WorkspaceSnapshotStore`。

**不变量：**

1. checkpoint 必须落在已提交事件边界。
2. checkpoint 不可变。
3. 恢复时校验 `state_id`、`sequence`、`last_event_hash`。
4. pending approval 重新询问。
5. 有 `Started` 无结果的写操作标记 `Unknown`。
6. workspace hash 不匹配则 checkpoint 无效或进入只读调查。
7. Safety/Evaluation checkpoint 失败必须阻止危险操作/评估。

### 3.5.2 Evaluation

**聚合根：EvaluationScenario / EvaluationRun**

```rust
pub struct EvaluationScenario {
    pub id: ScenarioId,
    pub instruction: String,
    pub workspace_fixture: WorkspaceRef,
    pub initial_checkpoint: Option<CheckpointId>,
    pub llm_mode: LlmMode,
    pub tool_mocks: Vec<ToolMock>,
    pub grader: Grader,
}
```

**值对象：**

- `ScenarioId`
- `EvalRunId`
- `LlmMode`：`StrictReplay / ControlledLive / Live`
- `WorkspaceFixture`
- `ToolMock`
- `Grader`
- `Metric`
- `EvalResult`

**领域服务：**

- `ReplayEngine`：严格回放；
- `Grader`：测试/diff/命令/人工评分；
- `MetricsCollector`：成功率、turn 数、工具调用数、token、费用、时间、死信、恢复次数；
- `IsolationManager`：独立 workspace/worktree/容器。

**领域事件：**

- `EvaluationStarted`
- `EvaluationCompleted`
- `ReplayDiverged`
- `MetricRecorded`

**仓储：**

- `EvaluationRepository`
- `RecordingStore`
- `ArtifactStore`。

**不变量：**

1. 每次评估使用新 `state_id` 和独立 workspace。
2. 严格回放不重新调用 LLM，不执行危险工具。
3. 评估结果必须记录 checkpoint ID、配置 hash、workspace hash、事件链 hash。
4. 评估 checkpoint 只读，不随后续运行修改。
5. 共享 MCP 服务使用测试账号或 mock。

## 3.6 Capability Extension

### 实体 / 读模型

- `ToolDescriptor`
- `McpServerConnection`
- `SkillManifest`
- `CommandDescriptor`

### 值对象

- `CapabilityId`
- `CapabilityVersion`
- `ToolSchema`
- `ServerId`
- `SkillId`
- `CommandName`
- `CapabilityBackend`

### 领域服务

- `CapabilityDiscovery`：启动/运行时发现能力；
- `SchemaNormalizer`：裁剪/规范化工具 schema；
- `SkillLoader`：读取 manifest，注册工具/命令/上下文提供者；
- `CommandRegistry`：注册和执行命令系统操作；
- `McpManager`：连接、握手、工具列表变化。

### 领域事件

- `ToolRegistered`
- `ToolUnregistered`
- `McpConnected`
- `McpDisconnected`
- `SkillActivated`
- `SkillDeactivated`
- `CommandRegistered`

### 仓储

- `ToolRegistryRepository`
- `CommandRegistryRepository`
- `SkillRegistryRepository`

### 不变量

1. 编排工具永远不通过 MCP 暴露。
2. MCP 工具只注册为能力工具，并与普通能力工具共用同一工具目录和执行账本。
3. 不同 server 的同名工具必须隔离/命名空间化。
4. 工具 schema 必须规范化后再交给模型。
5. MCP annotations 只是提示，缺失时按可能破坏性处理。
6. 扩展加载失败进入死信或启动错误，不影响已有会话状态。
7. 版本精确 pin，兼容性先 spike。

## 3.7 Collaboration（未来）

### 聚合 / 实体

- `AgentGroup` / `Supervisor`
- `AgentMessage`

### 值对象

- `AgentId`
- `ParentAgentId`
- `MessageId`
- `HopLimit`
- `AgentRole`

### 领域服务

- `AgentRouter`：按 `state_id` 路由；
- `LifecycleManager`：spawn/cancel/wait；
- `LoopGuard`：防循环、防广播风暴；
- `MessagePolicy`：消息大小/hop 限制。

### 领域事件

- `AgentSpawned`
- `AgentMessageSent`
- `AgentMessageReceived`
- `AgentCompleted`
- `AgentCancelled`

### 不变量

1. 不共享可变 AgentState。
2. 消息写入目标 mailbox，不直接修改目标状态。
3. 父子关系写入所有子事件。
4. 消息有大小和 hop 上限。
5. 编排工具只在本侧。

## 3.8 通用上下文的战术要点

| 上下文 | 关键端口 / 模型 | 约束 |
|---|---|---|
| Runtime | `EventEnvelope`、`Publisher`、`Consumer`、`Dispatcher`、`DeadLetterQueue`、`TaskGroup` | 只投递，不理解业务；at-least-once 由持久化层提供 |
| Persistence | `StateStore`、`EventStore`、`Outbox`、`ProcessedMessages`、`ToolExecutionStore`、`CheckpointStore`、`ArtifactStore` | 事务、CAS、迁移、幂等 |
| Model Gateway | `ChatModel` 端口、`ChatRequest`/`ChatResponse`、`Streaming`、`RetryPolicy` | 厂商差异由 ACL 隔离；不持有会话 |
| Interaction | `CliInputService`、`CliOutputService`、`ApprovalPrompt` | 单所有者 stdin/stdout；非交互模式默认拒绝 |
| Platform | `Config`、`Secret`、`Tracing`、`Metrics` | 不泄露密钥；不承载业务规则 |

---

# 阶段 4：架构落地——容器、分层与代码结构

## 4.1 容器选择

**结论：第一版采用模块化单体（Modular Monolith）+ 事件驱动应用层。**

理由：

- 当前是本地 CLI 产品，不是多服务部署；
- 单个进程更容易保证事件顺序、事务和调试；
- 限界上下文已经足够清晰，不需要微服务来强制边界；
- 将来如果需要远程执行、多人协作或分布式评估，再按上下文拆分。

不建议：

- 一开始就拆微服务；
- 一开始就做完整 Actor runtime；
- 一开始就把每个上下文拆成独立 crate。

## 4.2 分层与依赖规则

```text
domain/          领域模型：聚合、实体、值对象、领域服务、领域事件、仓储接口
application/     用例、命令处理、流程管理器、端口编排
ports/           外部能力端口：LLM、工具执行、workspace、审批 UI、时钟、ID、UnitOfWork
infrastructure/  端口实现：SQLite、genai、文件系统、进程、MCP、配置
adapters/        边缘适配：CLI 输入输出、审批提示
runtime/         通用事件投递、任务生命周期、outbox worker
bootstrap/       装配
app/             生命周期 owner
```

| 层 | 可以依赖 | 不可以依赖 |
|---|---|---|
| domain | std、最小共享内核 | application、infrastructure、runtime、adapters |
| application | domain、ports | infrastructure 实现 |
| ports | domain 类型/DTO | 具体实现 |
| infrastructure | ports、domain DTO | application 服务 |
| adapters | application ports、DTO | domain 内部实现 |
| runtime | messaging/共享内核 | domain 业务类型 |
| bootstrap/app | 所有层 | 无（组合根） |

## 4.3 建议目录结构

```text
src/
  domain/
    agent/
      session.rs          # AgentSession 聚合
      status.rs           # AgentStatus / 状态机
      pending.rs          # PendingLlmCall / PendingToolCall / PendingApproval
      commands.rs         # AgentCommand
      events.rs           # 领域事件
      repository.rs       # AgentSessionRepository
    context/
      assembler.rs
      budget.rs
      memory.rs
      events.rs
    tooling/
      execution.rs        # ToolExecution 聚合
      registry.rs         # ToolRegistry / ToolDescriptor
      policy.rs
      events.rs
      repository.rs
    approval/
      approval.rs
      policy.rs
      risk.rs
      events.rs
      repository.rs
    continuity/
      checkpoint.rs
      recovery.rs
      evaluation.rs
      events.rs
      repository.rs
    extension/
      tool_registry.rs
      mcp.rs
      skill.rs
      command.rs
      events.rs
    collaboration/
      supervisor.rs
      message.rs
      events.rs
    shared/
      ids.rs              # 最小共享内核：ID
      conversation.rs     # 会话语言（版本化）
      error.rs
  application/
    agent/
      use_cases.rs
      process_managers.rs
      ports.rs
    tooling/
    approval/
    continuity/
    extension/
  ports/
    llm.rs
    tool_executor.rs
    workspace.rs
    approval_ui.rs
    clock.rs
    id_generator.rs
    unit_of_work.rs
    event_publisher.rs
  infrastructure/
    persistence/
      sqlite/
      in_memory/
    llm/
      genai_adapter.rs
    tools/
      fs.rs
      process.rs
      mcp.rs
    config/
  adapters/
    cli/
      input.rs
      output.rs
      approval.rs
  runtime/
    dispatcher.rs
    task_group.rs
    outbox_worker.rs
  bootstrap.rs
  app.rs
  bin/cli.rs
```

## 4.4 聚合与事务边界

```text
Load aggregate
  -> apply command
  -> collect domain events and effects
  -> BEGIN IMMEDIATE
       save aggregate with version CAS
       append agent_events
       insert event_outbox
       optionally insert agent_checkpoints
     COMMIT
  -> outbox worker publishes committed events
  -> execute effects (LLM/tool) after commit
  -> results return as new commands/events with correlation
```

原则：

1. 一个事务只修改一个聚合。
2. 聚合保存、事件追加、outbox 写入必须同事务。
3. 先提交，再发布；outbox 保证崩溃后可补发。
4. 事件总线是 at-least-once；消费者用 `event_id` 或业务键幂等。
5. effect 在提交后执行；effect 失败以结果事件回传，不进入死信。
6. 读模型/终端输出从已提交事件派生，不直接从原始入站事件输出。

## 4.5 DTO / PO 与防腐层

| 边界 | 方案 |
|---|---|
| 领域 ↔ 持久化 | 独立 PO；`state_json` 与 domain 类型通过显式映射；`CONVERSATION_IR_VERSION` 版本化 |
| 领域 ↔ 模型提供商 | `Model Gateway` + `infrastructure/genai_adapter` / `genai_mapping` ACL；domain 不出现 `genai::` |
| 领域 ↔ MCP | `Capability Extension` ACL；MCP 工具映射为 `ToolDescriptor`；编排工具不导出 |
| 领域 ↔ CLI | `adapters/cli` DTO；不把 CLI 参数结构带进 domain |
| 领域事件 ↔ 集成事件 | 内部分离；集成事件有稳定名称、版本、schema |
| 大输出 | `ArtifactStore`；事件只放摘要和引用 |

## 4.6 当前项目到目标结构的映射

| 当前模块 | 目标归属 | 处理建议 |
|---|---|---|
| `src/domain/agent/state.rs` | Agent Orchestration | 升级为 `AgentSession` 聚合，加入状态、版本、pending、budget |
| `src/domain/conversation.rs` | 共享内核 / Published Language | 保留角色分型；拆分 provider 元数据；加版本化 wrapper |
| `src/domain/events/agent.rs` | Agent Orchestration / 集成事件 | 拆分 Command / Domain Event / Integration Event；补稳定事件名 |
| `src/application/agent_actor.rs` | Agent Orchestration 应用服务 | 状态转移下沉到聚合；应用层只做编排 |
| `src/application/handlers/*` | 应用服务 / 流程管理器 | 保留；工具处理器改为 per-call 结果 |
| `src/service/mailbox.rs` | 应用服务 / UnitOfWork | 从 `service` 移出或明确为应用基础设施；移除对 `runtime::TaskGroup` 的直接依赖 |
| `src/service/llm.rs` | Model Gateway 应用服务 / 策略装饰器 | 上下文校验、重试/超时；不持有 client 和会话 |
| `src/infrastructure/genai_adapter.rs` | Provider ACL / `ChatModel` 传输实现 | 持有 genai client，负责模型调用与错误归一化 |
| `src/infrastructure/genai_mapping.rs` | Provider ACL / wire translation | 保留；补齐录制回放与 provider 元数据 sidecar |
| `src/infrastructure/in_memory_repo.rs` | Persistence | 升级为带版本/CAS 的仓储；新增 SQLite、事件日志、outbox |
| `src/runtime/*` | Runtime | 保留；不要塞入业务规则 |
| `src/adapters/*` | Interaction | 扩展为单所有者 CLI 服务、审批 UI、非交互模式 |
| `src/bootstrap.rs` / `src/app.rs` | 组合根 | 保留；负责端口装配和生命周期 |
| `src/config.rs` | Platform | 保持通用；LLM 配置由组合根注入 |

## 4.7 关键架构决策（ADR 摘要）

| 编号 | 决策 | 理由 |
|---|---|---|
| ADR-001 | 第一版采用模块化单体 CLI | 本地产品、事务/顺序简单、调试成本低 |
| ADR-002 | 事件驱动 + outbox | 支持可靠发布、审计、恢复 |
| ADR-003 | 不做全量事件溯源 | 状态快照 + 事件日志足够；降低复杂度 |
| ADR-004 | pending 状态放在 AgentSession 聚合内 | 保证单 in-flight、恢复和审批一致性 |
| ADR-005 | 领域事件与集成事件分离 | 防止内部模型泄漏，支持版本化 |
| ADR-006 | provider 元数据不进核心聚合 | 避免厂商字段污染持久化模型 |
| ADR-007 | 每个 Session 单写者 | 简化并发和不变量 |
| ADR-008 | ToolExecution 独立账本 | 副作用不可重建，需幂等和 Unknown 状态 |
| ADR-009 | 审批策略本侧执行 | MCP 不是安全边界 |
| ADR-010 | 读模型只消费已提交事件 | 避免输出与状态不一致 |

---

# 阶段 5：迭代与演进

## 5.1 模型演进触发条件

出现以下情况时，应重新审视聚合/上下文边界：

1. 一个用例总是需要同时修改两个聚合。
2. 某个聚合频繁出现并发冲突或锁竞争。
3. 新需求让某个概念在不同上下文里含义分裂。
4. 新扩展（MCP/Skill/多 Agent）引入新的语言和生命周期。
5. 安全事故表明审批/沙箱边界不清。
6. 恢复/评估失败表明 checkpoint 边界或副作用账本不完整。
7. 代码里出现业务方听不懂的新词。

## 5.2 语言腐化检查

每个迭代后检查：

- 新增术语是否进入术语表；
- 事件名是否仍为过去时、稳定名称、带版本；
- 是否出现 `type_name` 作为持久化事件名；
- 是否把命令命名为 `XxxCompleted`；
- 是否把 ToolCall 叫成 Command；
- 是否把 Checkpoint 叫成 Snapshot；
- 是否把 Session 叫成 Context；
- 是否把“状态”单独使用而不说明是哪一种状态；
- 关掉 IDE，能否和业务方/用户指着模型图讨论业务。

## 5.3 以聚合为单位演进

演进顺序建议：

1. **聚合内重构**：先把 `AgentState` 升级为 `AgentSession`，行为和不变量内聚。
2. **聚合包迁移**：按上下文移动模块，不做“大爆炸”目录重写。
3. **上下文拆分**：当 Tooling/Approval/Continuity 的语言和状态真正独立时，再拆模块或 crate。
4. **事件版本化**：事件 schema 变化时保留旧版本，增加 upcaster/迁移。
5. **持久化迁移**：先 SQLite + 状态快照 + 事件日志；需要多进程时再考虑 Postgres。
6. **服务拆分**：只有在部署、团队或安全边界真正需要时才拆微服务。

## 5.4 建议迭代路线

### 迭代 1：核心聚合与事务基础

- 引入 `AgentSession` 聚合：状态、version、sequence、pending LLM/tool/approval、budget；
- 拆分 Command / Domain Event / Integration Event；
- 稳定事件名和版本；
- `AgentSessionRepository` 加版本 CAS；
- 引入事件日志 + outbox；
- 修正工具结果语义：一调用一结果。

### 迭代 2：工具与审批

- ToolRegistry / ToolDescriptor / schema；
- ToolExecution 账本和幂等键；
- 最小工具集：list/read/search/write/apply_patch/run_command；
- Approval 聚合、策略、会话授权；
- 非交互模式默认拒绝。

### 迭代 3：连续性与上下文

- Checkpoint 基础表与 Runtime/Safety checkpoint；
- WorkspaceSnapshotter（git patch + manifest）；
- 恢复流程和 Unknown 副作用处理；
- ContextAssembler / TokenBudget / 基础压缩。

### 迭代 4：评估与命令系统

- EvaluationScenario / EvaluationRun；
- 严格回放和实时沙箱；
- 指标、轨迹、隔离 workspace；
- Command 系统（init/build/run）。

### 迭代 5：扩展与协作

- MCP client 和工具注册；
- Skill 加载；
- 多 Agent Supervisor / 消息路由；
- 分支/fork 与全局 epoch checkpoint。

## 5.5 验收标准

一次 DDD 落地是否成功，不看目录有多漂亮，而看：

1. 能否在不看代码的情况下，用术语表、上下文图、聚合图和事件目录解释业务。
2. 每个聚合的不变量是否有对应测试。
3. 每个跨上下文契约是否有稳定名称和版本。
4. 每个上下文是否明确“拥有什么状态、不负责什么”。
5. pending/审批/恢复/评估场景是否能走通。
6. 是否能在聚合边界内完成一次事务，而不是跨聚合强一致。
7. 新需求出现时，是否能判断它属于哪个上下文，而不是随手塞进 `AgentActor`。

---

# 流程全景

| 阶段 | 做什么 | 产出 | 工具 |
|---|---|---|---|
| 0 准备 | 拉领域专家，统一语言 | 术语表 | 工作坊、术语表文档 |
| 1 事件风暴 | 从结果倒推命令/策略/事件/聚合 | 事件风暴墙 | Miro/白板/便利贴 |
| 2 战略设计 | 按词汇边界划分子域和上下文，定义映射 | 限界上下文图 + 上下文映射 | 事件风暴墙、上下文地图 |
| 3 战术设计 | 逐上下文识别实体/值对象/聚合/服务/事件/仓储 | 每个上下文的领域模型 | 聚合画布、不变量清单 |
| 4 架构落地 | 选容器、定分层、目录、DTO/ACL | 项目骨架 + 编码规范 | ADR、依赖图 |
| 5 持续演进 | 回看边界、检查语言腐化、按聚合重构 | 更新后的模型和代码 | 迭代评审、重构 |

theta 对应产出：

- 阶段 0：术语表（本文 0.2）。
- 阶段 1：事件风暴墙（本文 1.3、1.4）。
- 阶段 2：子域/限界上下文/上下文映射（本文 2.2、2.3、2.4）。
- 阶段 3：各上下文聚合/实体/值对象/事件/仓储（本文 3.1–3.8）。
- 阶段 4：模块化单体、分层、目录、事务、ACL（本文 4.1–4.7）。
- 阶段 5：演进触发条件、语言检查、迭代路线（本文 5.1–5.5）。

---

# 两个务实提醒

## 提醒一：这套流程是上限，不是起点

theta 不需要一次做满 DDD：

- 阶段 1 可以只用 1 小时走通正常流程 + 审批拒绝 + 工具失败 + 恢复；
- 阶段 2 第一版只需要 4–6 个上下文，不必拆出十几个；
- 阶段 3 第一版重点画 4 个模型：`AgentSession`、`ToolExecution`、`Approval`、`Checkpoint`；
- 阶段 4 保持模块化单体，不要急着微服务或多 crate；
- 阶段 5 按迭代修正，不要追求一次性完美模型。

**流程的每一步都是按需放大的。** 很多项目死在“试图做全 DDD”，而不是死在模型不够复杂。

## 提醒二：区分两个空间的产出

- 阶段 1–3 的产出是**和业务方共享的模型**：术语表、事件风暴墙、限界上下文图、聚合图。
- 阶段 4–5 的产出是**代码**：目录、分层、DTO、仓储、事务。

如果只做阶段 4，得到的只是“DDD 风味的分层代码”。检验标准很简单：

> 关掉 IDE，你还能和业务方/用户/安全负责人指着模型图讨论 Session、Approval、Checkpoint、ToolResult 吗？

能，说明模型是活的；不能，说明还只是技术驱动。

theta 当前的文档模型其实比代码模型更完整。这次分析的重点不是换目录，而是把文档里的业务模型变成**可讨论、可测试、可落地**的共享模型，然后按聚合边界逐步改造代码。

---

# 附录 A：当前项目差距清单

| 目标域 / 上下文 | 当前状态 | 主要差距 | 优先级 |
|---|---|---|---|
| Agent Orchestration | `AgentState` + `AgentActor` 雏形 | 贫血聚合、无状态机、无 pending、无 budget、无 version | P0 |
| Context Engineering | `build_llm_request` 全量上下文 | 无预算、无压缩、无记忆、无组装策略 | P1 |
| Workspace & Tooling | `ToolCallHandler` + 占位执行器 | 无真实工具、无 registry、无账本、无沙箱 | P0 |
| Safety & Approval | 无 | 无审批、无风险策略、无非交互默认值 | P0 |
| Continuity & Evaluation | 无 | 无 checkpoint、无恢复、无评估、无回放 | P1 |
| Capability Extension | 无 | 无 Command、MCP、Skill | P2 |
| Collaboration | 仅信封 `parent_state_id` | 无 Supervisor、无路由、无父子生命周期 | P2 |
| Runtime | `runtime/` + `messaging/` | 基本可用；顺序/幂等/事务仍需持久化补齐 | P0 部分 |
| Persistence | `in_memory_repo` | 无 SQLite、事件日志、outbox、CAS、幂等表 | P0 |
| Model Gateway | `service/llm`（策略）+ `infrastructure/genai_adapter`（`ChatModel`）+ `genai_mapping`（wire） | 方向正确；缺录制回放、流式、provider 元数据 sidecar | P1 |
| Interaction | `adapters/` 基础 stdin/stdout | 无单所有者输入服务、无审批 UI、无非交互模式 | P1 |
| Platform | `config` + tracing | 缺指标、审计、密钥管理细化 | P2 |

# 附录 B：命令与事件目录（汇总）

## 业务命令

| 命令 | 发起方 | 目标聚合 | 说明 |
|---|---|---|---|
| `SubmitUserMessage` | 用户 / CLI | AgentSession | 提交任务或追加输入 |
| `StartTurn` | Agent | AgentSession | 开始新一轮 |
| `RequestLlmCompletion` | Agent | AgentSession | 请求模型补全 |
| `RecordLlmCompletion` | Model Gateway / Agent | AgentSession | 记录模型响应 |
| `RequestApproval` | Agent | Approval | 请求审批 |
| `ResolveApproval` | 用户 / 策略 | Approval | 批准/拒绝/取消/过期 |
| `ExecuteToolCalls` | Agent | ToolExecution | 执行已批准的工具调用 |
| `RecordToolResult` | Tooling | AgentSession | 记录工具结果 |
| `CompleteAgent` | Agent | AgentSession | 完成任务 |
| `CancelAgent` | 用户 / 系统 | AgentSession | 取消任务 |
| `ResumeFromCheckpoint` | 用户 / 系统 | AgentSession | 从 checkpoint 恢复 |
| `CompactContext` | Agent / 策略 | AgentSession / Context | 压缩上下文 |
| `CreateCheckpoint` | Agent / 策略 | Checkpoint | 创建检查点 |
| `RunEvaluation` | 评估者 | Evaluation | 运行评估场景 |

## 领域事件

| 事件 | 产生方 | 主要载荷 | 持久化 |
|---|---|---|---|
| `SessionStarted` | AgentSession | session_id、workspace_ref | 是 |
| `UserMessageAccepted` | AgentSession | message_id、摘要 | 是 |
| `TurnStarted` | AgentSession | turn_id、sequence | 是 |
| `LlmCompletionRequested` | AgentSession | request_id、context_ref | 是 |
| `LlmCompletionRecorded` | AgentSession | response_ref、tool_calls | 是 |
| `LlmCompletionFailed` | AgentSession | error、request_id | 是 |
| `ApprovalRequested` | AgentSession / Approval | approval_id、call_id、risk、args_hash | 是 |
| `ApprovalResolved` | Approval | approval_id、decision | 是 |
| `ToolCallsIssued` | AgentSession | call_ids | 是 |
| `ToolExecutionStarted` | ToolExecution | call_id、tool_name、idempotency_key | 是 |
| `ToolExecutionSucceeded` | ToolExecution | call_id、output_ref | 是 |
| `ToolExecutionFailed` | ToolExecution | call_id、error、raw_args | 是 |
| `ToolExecutionMarkedUnknown` | ToolExecution | call_id、reason | 是 |
| `ToolResultRecorded` | AgentSession | call_id、status、summary | 是 |
| `TurnCompleted` | AgentSession | turn_id | 是 |
| `AgentCompleted` | AgentSession | result_ref | 是 |
| `AgentFailed` | AgentSession | error | 是 |
| `AgentCancelled` | AgentSession | reason | 是 |
| `BudgetExceeded` | AgentSession | budget_kind、limit | 是 |
| `ContextCompacted` | Context Engineering | summary_ref、before/after_tokens | 是 |
| `CheckpointCreated` | Checkpoint | checkpoint_id、kind、sequence | 是 |
| `AgentRestored` | Recovery | checkpoint_id、sequence | 是 |
| `EvaluationStarted` | Evaluation | scenario_id、run_id | 是 |
| `EvaluationCompleted` | Evaluation | run_id、metrics | 是 |

## 集成事件

集成事件应使用稳定名称和版本，例如：

```text
theta.agent.user_message_accepted.v1
theta.agent.llm_completion_recorded.v1
theta.approval.requested.v1
theta.approval.resolved.v1
theta.tool.execution_started.v1
theta.tool.result_recorded.v1
theta.checkpoint.created.v1
theta.agent.completed.v1
```

要求：

- 不使用 `type_name`；
- schema 变更时增加版本；
- 载荷不直接暴露内部聚合结构；
- 大对象使用 artifact 引用；
- 事件日志与 outbox 使用集成事件 payload。

# 附录 C：核心不变量检查清单

## AgentSession

- [ ] state_id 与事件 scope 一致。
- [ ] version / last_sequence 单调递增。
- [ ] 单一 in-flight LLM。
- [ ] 一调用一结果。
- [ ] result 必须匹配 pending call。
- [ ] pending 时不允许新 user/system 消息。
- [ ] 高风险工具必须先审批。
- [ ] 审批绑定 approval_id + call_id + args_hash。
- [ ] 合法状态转移。
- [ ] 完成时无 pending。
- [ ] 预算/步数/时间限制。
- [ ] 事件重放幂等。
- [ ] 大输出只存摘要/引用。
- [ ] 取消时合成失败结果。

## ToolExecution

- [ ] `Started` 只能转向 `Succeeded / Failed / Cancelled / Unknown`。
- [ ] 重试复用幂等键。
- [ ] 写操作先记账后执行。
- [ ] 大输出截断并落 artifact。
- [ ] 编排工具不走外部 backend。
- [ ] MCP 只注册为能力工具，并与普通能力工具平级。
- [ ] 工具执行不直接修改 AgentSession。

## Approval

- [ ] args_hash 执行前重新校验。
- [ ] 重复决定幂等。
- [ ] 超时/EOF 默认拒绝。
- [ ] SessionGrant 作用域正确。
- [ ] 恢复时重新询问。
- [ ] MCP 缺失 annotations 按破坏性处理。

## Checkpoint

- [ ] 落在已提交事件边界。
- [ ] 不可变。
- [ ] 恢复校验 sequence / hash / manifest。
- [ ] pending approval 重新询问。
- [ ] 写操作 Unknown 处理。
- [ ] workspace hash 不匹配则无效。

# 附录 D：待决策问题

这些问题需要与业务方/团队拍板，建议记录到 `docs/open-decisions.md`：

| 编号 | 问题 | 影响 |
|---|---|---|
| DDD-01 | `AgentState` 是否重命名为 `AgentSession`？ | 术语、代码、持久化 |
| DDD-02 | Session / Run / Turn / Task 的边界如何定义？ | 聚合字段、事件、恢复 |
| DDD-03 | 命令总线是复用事件总线，还是单独端口？ | runtime、幂等、审计 |
| DDD-04 | 领域事件与集成事件是否同构？ | 持久化、外部契约 |
| DDD-05 | ToolExecution 是独立聚合还是 AgentSession 内实体？ | 事务边界、恢复 |
| DDD-06 | Approval 是否独立聚合？pending approval 放哪？ | 安全、恢复 |
| DDD-07 | Context Engineering 是核心域还是支撑域？ | 投入策略、模块边界 |
| DDD-08 | Workspace 是聚合还是外部资源？ | 文件模型、快照 |
| DDD-09 | 第一版是否引入 Plan/Step？ | 核心域复杂度 |
| DDD-10 | 流式 delta 是否进入事件日志？ | 存储、回放、UI |
| DDD-11 | 读模型输出是否只消费已提交事件？ | 输出一致性 |
| DDD-12 | 多 Agent 是否第一版预留 Supervisor 接口？ | 上下文映射 |
| DDD-13 | 评估是否第一版进入范围？ | 连续性域投入 |
| DDD-14 | MCP/Skill 的上下文边界如何切？ | 扩展域 |

# 附录 E：事实来源

- `README.md`
- `docs/agent-architecture.md`
- `docs/minimal-react-agent.md`
- `docs/checkpoint-evaluation.md`
- `docs/command-system.md`
- `docs/runtime-architecture.md`
- `docs/infrastructure-findings.md`
- `docs/llm-implementation-status.md`
- `docs/open-decisions.md`
- `src/` 与 `tests/` 的当前实现

---

## 最终结论

theta 的 DDD 分析应得出四个最重要的落地决策：

1. **把 `AgentSession` 建成真正的聚合根**，承载状态机、pending、budget、version 和核心不变量。
2. **把 Tooling、Approval、Continuity 拆成独立支撑上下文**，各自拥有状态和账本，不直接修改 AgentSession。
3. **拆分 Command / Domain Event / Integration Event**，在持久化前冻结事件目录和稳定命名。
4. **用事务 + 事件日志 + outbox + 幂等消费**保证状态与发布的一致性，再在此基础上实现恢复和评估。

如果这四件事在 SQLite、工具循环和 checkpoint 落地前完成，theta 的后续演进会顺很多；如果跳过它们，后面会在 schema、事件契约和恢复语义上反复返工。

一句话总结：

> theta 现在缺的不是更多分层，而是一个有行为、有不变量的 AgentSession 聚合，以及围绕它的工具、审批、连续性上下文边界。

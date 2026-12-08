# theta

用 Rust 编写的事件驱动 coding agent 原型。

当前仓库处于早期开发阶段：事件总线、Agent 状态仓储和最小的 LLM 对话闭环已经打通，工具调用、持久化和多 agent 仍在规划中。

## 核心特性

- **事件信封**：业务事件外统一携带 `state_id`、`run_id`、`event_id`、`correlation_id`、`causation_id`、`sequence` 和时间戳。
- **异步事件总线**：按事件 `TypeId` 路由；每个订阅者独立队列，慢消费者只背压自己；支持 `flush`、运行统计和有界死信队列。
- **状态服务 mailbox**：`AgentMailbox` 封装 `AgentStateRepository`，按 `state_id` 串行执行状态变更，应用组件不直接操作仓储。
- **单写者 AgentActor**：负责状态机与上下文组装，通过 mailbox 提交状态变更并驱动下游处理器。
- **统一入站事件**：`UserInput`、LLM 完成/失败、工具结果/失败统一为 `ContextEvent`，AgentActor 只保留一个订阅和一条有序事件流。
- **无状态 LLM 请求处理器**：`LlmRequestHandler` 只消费 `LLMRequest`、通过 `LlmService` 调用模型并发布 `ContextEvent::LLMCompleted`，不保存会话历史。
- **effect 失败回传**：LLM 失败发布 `LLMFailed`；工具失败默认转成 per-call `ToolResultStatus::Error`，保留 `ToolCallFailed` 作为执行器级失败通道；失败作为结果回到 Agent 和输出适配器，不只进入死信队列。
- **domain 角色分型 IR**：System/User/Assistant/Tool 各自限定内容类型，工具调用/结果、请求/响应使用 theta 自有类型；genai 只作为厂商适配器，`ChatModel` 传输实现在 `infrastructure/genai_adapter.rs`，wire 映射集中在 `infrastructure/genai_mapping.rs`。
- **统一 LLM 接入**：`GenaiChatModel` 负责配置和模型调用，`LlmService` 负责上下文校验与调用策略；厂商协议、认证和端点仍由 `genai` 承担。
- **可拆分的输出适配器**：`PrintOutput` 消费 `ContextEvent`，负责终端输出。
- **应用生命周期**：`TaskGroup` 统一登记、取消和 join 后台任务；`App` 负责装配、驱动 Producer 与关闭运行时。

## 当前事件流

```text
Stdin
  -> ContextEvent::UserInput
  -> AgentActor          # 通过 mailbox 串行更新 AgentState，组装上下文
  -> LLMRequest
  -> LlmRequestHandler   # 通过 LlmService -> GenaiChatModel 调用配置的 provider
  -> ContextEvent::LLMCompleted | ContextEvent::LLMFailed
  -> AgentActor / PrintOutput

ContextEvent::ToolCallResponse（含 per-call 成功/失败状态） | ContextEvent::ToolCallFailed -> AgentActor
```

事件总线只传递“发生了什么”；`AgentState` 只由 AgentActor 通过 mailbox 写入。
LLM 失败不自动重试，也不修改上下文；工具失败会转换成失败观测，让下一轮 LLM
调用能看到完整配对的工具结果。

## 快速开始

要求：Rust stable（edition 2024）。

```bash
cp .env.example .env
# 填入下面这些配置
cargo run --bin cli
```

配置项：

| 变量 | 说明 |
|---|---|
| `CHAT_MODEL_NAME` | 模型名称，例如 `qwen2.5:7b` |
| `CHAT_MODEL_API_KEY` | API key；本地 Ollama 等无需鉴权的服务可留空 |
| `CHAT_MODEL_BASE_URL` | API 基础地址；留空使用 genai 默认端点，例如 `http://localhost:11434/v1` |
| `CHAT_MODEL_PROVIDER` | genai adapter，例如 `openai`、`anthropic`、`gemini`、`ollama`、`deepseek`；留空按 `openai` 处理 |

> `ollama` adapter 使用原生 Ollama API，`CHAT_MODEL_BASE_URL` 留空即可；如果使用 Ollama 的 OpenAI-compatible `/v1` 端点，请把 provider 设为 `openai`。

## 测试与检查

```bash
cargo test --all-targets
cargo clippy --all-targets
```

## 目录结构

```text
src/
  messaging/         # 事件契约、信封、ID、消费者/生产者、发布端口
  domain/            # 会话 IR、具体领域事件、Agent 状态与不变量
  runtime/           # Dispatcher、EventPublisher、TaskGroup、死信与统计
  service/           # AgentMailbox 状态串行化、LlmService 校验/调用策略
  application/       # AgentActor、LLM/tool 事件处理器
  adapters/          # stdin/stdout 等边缘适配器
  infrastructure/    # 状态仓储、GenaiChatModel 与 genai 双向映射
  bootstrap.rs       # 装配层：读配置，构造运行时与服务
  app.rs             # App 生命周期：装配、驱动 Producer、关闭任务
  bin/cli.rs         # CLI 入口
docs/                # 架构、ReAct、checkpoint、基础设施调研
tests/               # 总线、mailbox、Actor、effect 失败、TaskGroup、IR 映射与 LLM 集成测试
```

## 设计文档

完整索引与权威优先级见 [docs/README.md](./docs/README.md)。

- **基准模型**：[业务分析建模（重构期基准）](./docs/business-model.md)、[完整 DDD 分析](./docs/ddd-analysis.md)
- **子系统设计**：[工具系统](./docs/tool-system.md)、[上下文工程](./docs/context-engineering.md)、[代码智能与 LSP](./docs/lsp-system.md)、[多 Agent 协作](./docs/multi-agent-system.md)
- **Agent/运行时**：[Coding Agent 架构](./docs/agent-architecture.md)、[最小 ReAct Agent](./docs/minimal-react-agent.md)、[Runtime 架构](./docs/runtime-architecture.md)、[Command 系统](./docs/command-system.md)、[Checkpoint 与评估](./docs/checkpoint-evaluation.md)
- **决策/调研**：[2026-12-04 决策记录](./docs/decisions-20261204.md)、[待决策清单](./docs/open-decisions.md)、[重构期技术调研](./docs/research-20261204.md)、[基础设施调研结论](./docs/infrastructure-findings.md)
- **LLM/IR**：[LLM 层实现状态](./docs/llm-implementation-status.md)、[Domain 会话 IR 草案](./docs/domain-conversation-ir-typed-draft.md)、[LLM 上下文协议与 Rust 中间表示设计](./docs/LLM上下文协议与Rust中间表示设计.md)（参考）、[LLM 中间表示双向编解码设计方向](./docs/LLM中间表示双向编解码设计方向.md)（历史）

## Roadmap

- [x] 事件信封、唯一 ID、因果链元数据
- [x] 订阅者隔离、背压、死信队列
- [x] Agent 状态仓储 CRUD 与内存实现
- [x] AgentActor 单写者闭环
- [x] 无状态 LLM 请求处理器与独立输出适配器
- [x] 通过 genai 接入 OpenAI/Anthropic/Gemini/Ollama 等协议
- [x] effect 失败回传（`LLMFailed` / per-call 工具错误结果 / `ToolCallFailed` 通道）
- [x] TaskGroup 与 App 生命周期
- [x] domain 会话 IR 与 genai 双向映射
- [ ] 真实工具执行循环（`ToolCallRequested` / `ToolCallCompleted`）
- [ ] SQLite 持久化、事件日志与 outbox
- [ ] 流式输出
- [ ] Checkpoint 与恢复
- [ ] MCP 能力工具
- [ ] 多 agent 路由与 Supervisor

早期原型，API 与模块边界可能继续调整。

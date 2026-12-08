# LLM 层实现状态

> 更新日期：2026-12-04
> 决策记录：[D11：LLM 协议层采用 genai + 薄隔离](./open-decisions.md#d11-llm-协议层采用-genai--薄隔离)、[D12：会话与事件模型直接采用 genai 抽象](./open-decisions.md#d12-会话与事件模型直接采用-genai-抽象)、[D13：领域会话 IR 自有化](./open-decisions.md#d13-领域会话-ir-自有化genai-仅作适配器)、[D15：conversation 作为 LLM 上下文 ACL](./open-decisions.md#d15-conversation-作为-llm-上下文-acl)
> 设计背景：[LLM 上下文协议与 Rust 中间表示设计](./LLM上下文协议与Rust中间表示设计.md)（IR 部分为概念参考）

## 1. 当前架构

```text
AgentActor
  -> AgentState.context: Vec<domain::conversation::Message>
  -> domain::conversation::ChatRequest
  -> LlmService（应用服务）
       - ContextValidator：工具配对与未完成事务
       - 校验与后续超时、重试、限流策略
  -> infrastructure::genai_adapter（ChatModel 传输实现）
       - 配置解析：client / provider / endpoint
       - genai_mapping 双向映射
  -> genai（厂商协议、认证、端点、流式）
  -> domain::conversation::ChatResponse
  -> LLMCompleted | LLMFailed
```

原则：

- 会话事实来源是 theta 自有 domain IR：角色分型 `Message`、`UserPart` / `AssistantPart`、`ToolCall`、`ToolResult`、`ChatRequest`、`ChatResponse`。
- system 指令统一为 `Message::System`，`ChatRequest` 不再有独立 `system` 字段。
- `infrastructure/genai_mapping.rs` 是全项目唯一引用 `genai::chat` 的模块，负责角色化双向映射，并在非法角色内容上显式报错；genai client 与 `ChatModel` 传输实现位于 `infrastructure/genai_adapter.rs`。
- 事件、状态、validator 和 AgentActor 只使用 domain 类型。
- 上游通过 `domain::conversation::ChatModel` 契约调用模型；`LlmRequestHandler` 和 `App` 依赖契约而非具体服务。
- `infrastructure::genai_adapter::GenaiChatModel` 实现 `ChatModel` 并持有 genai client，负责 wire 映射与错误归一化；输入/输出是 domain 类型。
- `LlmService` 作为策略装饰器实现 `ChatModel`，依赖 `Arc<dyn ChatModel>`，负责调用前校验与后续超时、重试和限流策略；测试通过 `LlmService::with_config` 注入独立配置。
- `infrastructure::genai_mapping` 的映射函数与 `genai_adapter` 的传输实现均为 crate 私有，外部测试改为走契约或模块内单元测试。
- domain IR 提供稳定的 serde 表示；持久化不再直接使用 genai serde。

## 2. 已实现

| 模块 | 状态 | 位置 |
| --- | --- | --- |
| domain 角色分型上下文 `Vec<Message>` | 完成 | `src/domain/conversation.rs`、`src/domain/agent/state.rs` |
| 事件携带 domain `ChatRequest` / `ChatResponse` / `ToolCall` / `ToolResult` | 完成 | `src/domain/events/agent.rs` |
| domain ↔ genai 角色化消息、内容、工具、请求、响应双向映射 | 完成 | `src/infrastructure/genai_mapping.rs` |
| domain IR serde v1 表示、golden JSON 与映射往返测试 | 完成 | `src/domain/conversation.rs`、`tests/conversation_ir.rs` |
| 禁止 domain/service 依赖 genai 的边界测试 | 完成 | `tests/domain_boundary.rs` |
| `ChatModel` 契约与 `ChatModelError` 归一化 | 完成 | `src/domain/conversation/contract.rs`、`src/infrastructure/genai_adapter.rs`、`src/service/llm.rs` |
| `ModelTurn` 与空 assistant 响应表示 | 完成 | `src/domain/conversation/turn.rs`、`response.rs` |
| `ToolCallBatch` / `ToolResultBatch` 配对、去重与名称校验 | 完成 | `src/domain/conversation/transaction.rs`、事件、handler、actor |
| `ToolMessage` / `AssistantMessage` 构造与反序列化批次校验 | 完成 | `src/domain/conversation/message.rs` |
| `ToolSpec::try_new`、工具名称唯一性与空名校验 | 完成 | `src/domain/conversation/tool.rs`、`request.rs` |
| provider 元数据 opaque hints（请求/工具/响应） | 完成 | `src/domain/conversation/provider.rs` |
| `ModelTurn` 携带模型标识 | 完成 | `src/domain/conversation/turn.rs`、`response.rs` |
| `Usage` 非负 `TokenCount` | 完成 | `src/domain/conversation/usage.rs`、`infrastructure/genai_mapping.rs` |
| `GenaiChatModel` 配置 client / provider / endpoint 并实现 `ChatModel` | 完成 | `src/infrastructure/genai_adapter.rs` |
| `LlmService` 校验 domain 上下文并作为策略装饰器调用模型 | 完成 | `src/service/llm.rs` |
| `LlmService::with_config` 构造 `GenaiChatModel`，供测试注入独立配置 | 完成 | `src/service/llm.rs` |
| `LlmRequestHandler` 只做事件转换与发布 | 完成 | `src/application/handlers/llm_request.rs` |
| OpenAI / Anthropic / Gemini / Ollama / DeepSeek 等协议接入 | 由 genai 提供 | `genai 0.7.6` |
| 自定义端点、空 API key、provider 别名 | 完成 | `GenaiChatModel::with_config`、`LlmService::with_config`、CLI |
| 工具配对与未完成事务校验 | 完成 | `src/domain/conversation/validator.rs` |
| AgentActor 工具调用闭环 | 完成 | `src/application/agent_actor.rs` |
| `ToolCallHandler` 生成 per-call domain `ToolResult`（混合成功/失败） | 完成 | `src/application/handlers/tool_call.rs`、`tests/tool_call_handler.rs` |
| LLM 失败作为 `ContextEvent::LLMFailed` 回传 | 完成 | `src/application/handlers/llm_request.rs` |
| 工具失败默认作为 per-call `ToolResultStatus::Error` 回传 | 完成 | `src/application/handlers/tool_call.rs` |
| `ContextEvent::ToolCallFailed` 保留为执行器级失败通道 | 完成 | `src/domain/events/agent.rs`、`src/application/agent_actor.rs` |
| 工具失败转换为失败观测并继续 LLM 循环 | 完成 | `src/application/agent_actor.rs` |
| 第二次请求回放集成测试 | 完成 | `tests/llm_loop.rs` |

## 3. 已删除 / 已取代

- 旧的 `src/domain/llm.rs` IR 实现：`ContextItem`、`ModelRequest` / `ModelResponse`、`LanguageModel`、`LlmError` 已删除；D15 以薄契约形式恢复 `ChatModel`，不再恢复旧的 `LanguageModel`。
- 旧的 `GenaiModel` 适配器：删除；当前由 `infrastructure/genai_adapter` 的 `GenaiChatModel` 实现 `ChatModel`，`LlmService` 作为策略装饰器，handler/app 依赖 trait object，domain IR 与 genai 类型仍在基础设施层分离。
- “状态和事件直接使用 genai 类型”的临时方案：已由 D13 的 domain IR 取代。
- 弱类型 `MessageContent` / 通用 `ContentPart`：已由 D14 的角色分型 `UserPart` / `AssistantPart` 取代。
- `ItemId` / `ToolCallId`：domain 当前使用 `String` 作为 call id，未引入额外 newtype。
- `src/infrastructure/llm/openai_chat/`：手写 OpenAI Chat encoder/decoder/client/profile。
- `src/infrastructure/llm/compiler.rs`、`conversion.rs`：自研轮次编译与转换报告。
- `tests/llm.rs`、`tests/id.rs`、`tests/context_compiler.rs`、`tests/openai_chat_codec.rs`。
- 两份 IR 设计文档保留为概念与历史参考；D13 已落地 domain IR，但未恢复早期 `ContextItem` / `ProviderState` 结构。

## 4. TODO

### P0

- [ ] 用真实 provider 做录制回放验收（环境变量门控，覆盖 OpenAI-compatible、Anthropic、Gemini 中实际使用的组合）。
- [ ] 流式输出：在 `ChatModel` 契约上增加独立流式方法，由 `GenaiChatModel` 实现、`LlmService` 透传策略；不要把流式状态塞进 `ChatResponse`。
- [ ] 工具结果状态在 genai 边界仍是有损映射：domain `ToolResultStatus` 已扩展为 Success/Error/Denied/Cancelled/TimedOut/Unknown，但 genai `ToolResponse` 没有 `is_error`，编码时只发送 content；解码时只能还原为 Success。
- [ ] 不完整工具事务的应用层处理策略（继续、取消、失败结果、截断、人工处理）。

### P1

- [ ] genai 升级策略：保持精确 pin，升级前跑映射/集成测试和真实 provider 录制回放。
- [ ] `CustomPart` 和 provider 特有字段的验收与回放。
- [ ] 多模态内容、流式工具调用和并行工具调用的验收。
- [ ] domain IR 持久化 wrapper 与迁移策略（`CONVERSATION_IR_VERSION = 1` 已冻结，SQLite 落地前补 wrapper）。
- [ ] 重试、超时和限流策略。

### Domain conversation（D15 剩余项）

- [ ] `Conversation` 聚合：有序消息序列 + `try_from_messages` / `append_system` / `append_user` / `apply_response` / `apply_tool_results` / `fail_pending_tool_calls` / `validate`，把 `ContextValidator` 收为内部实现。
- [ ] `ChatRequest` 受控构造：增加 `try_new` 校验消息序列；主路径从 `Conversation` 生成，减少非法请求。
- [ ] `PersistedConversation` 语义校验：`new` 和反序列化复用会话校验，覆盖工具配对与重复 call id；补迁移入口。
- [ ] `ToolResult` 大输出表达：增加摘要 + artifact 引用，避免只保存 `String`。
- [ ] `ChatResponse` 版本化：冻结 serde 形状或增加 wrapper，覆盖空 message 与 provider hints。
- [ ] `Usage` 一致性校验：校验 `total_tokens` 与 prompt/completion 明细的关系。
- [ ] 错误类型稳定性：`ConversationError` 加 `#[non_exhaustive]`，为 published language 扩展留余地。
- [ ] provider hints sidecar 评估：当前 crate 私有 hints 已收口，后续评估是否拆独立 sidecar/回放存储。

> 不在本清单：ContextAssembler/token 预算、ToolRegistry/ToolRouter、ToolExecution/审批、AgentSession 状态机、SQLite/事件日志/回放、流式、重试/超时。这些属于其他层或其他域。

## 5. 已知风险

- genai 仍是 1.0 之前的版本，API、错误类型和 serde 形状可能变化；domain IR 隔离了业务层，但映射层仍需随升级维护。
- 通用中立模型会隐藏部分厂商细节；domain `ProviderPart` 保留 opaque 内容，但未知 provider 无法还原为 genai `ModelIden` 时会显式报错。
- 当前没有结构化转换报告，映射损失主要依赖错误、测试和代码注释发现。

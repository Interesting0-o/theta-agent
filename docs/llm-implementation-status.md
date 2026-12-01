# LLM 层实现状态

> 更新日期：2026-12-01
> 决策记录：[D11：LLM 协议层采用 genai + 薄隔离](./open-decisions.md#d11-llm-协议层采用-genai--薄隔离)、[D12：会话与事件模型直接采用 genai 抽象](./open-decisions.md#d12-会话与事件模型直接采用-genai-抽象)
> 设计背景：[LLM 上下文协议与 Rust 中间表示设计](./LLM上下文协议与Rust中间表示设计.md)（IR 部分为概念参考）

## 1. 当前架构

```text
AgentActor
  -> AgentState.context: Vec<genai::chat::ChatMessage>
  -> ChatRequest
  -> LlmService（应用服务）
       - 配置解析：client / provider / endpoint
       - ContextValidator：工具配对与未完成事务
  -> genai（厂商协议、认证、端点、流式）
  -> ChatResponse
  -> LLMCompleted
```

原则：

- 会话、事件和状态直接使用 genai 的 `ChatMessage`、`ChatRequest`、`ChatResponse`、`ToolCall`、`ToolResponse`。
- 不再维护 `ContextItem` / `ModelRequest` / `ModelResponse` / `LanguageModel` 这一套并行 IR。
- 只保留 `LlmService` 作为 LLM 接入 seam：它直接持有 genai client，组合 `ContextValidator`，节点只依赖服务；测试通过 `LlmService::with_config` 注入独立配置。
- genai 的 wire 类型和 serde 结构不转换成 theta 自有格式；持久化暂时直接使用 genai 的 serde。

## 2. 已实现

| 模块 | 状态 | 位置 |
| --- | --- | --- |
| 会话上下文直接使用 `Vec<ChatMessage>` | 完成 | `src/domain/agent/state.rs` |
| 事件直接携带 genai 类型 | 完成 | `src/domain/events/agent.rs` |
| `LlmService` 配置 client / provider / endpoint、校验上下文并调用模型 | 完成 | `src/service/llm.rs` |
| `LlmService::with_config` 供测试注入独立配置 | 完成 | `src/service/llm.rs` |
| `LlmRequestHandler` 只做事件转换与发布 | 完成 | `src/application/handlers/llm_request.rs` |
| OpenAI / Anthropic / Gemini / Ollama / DeepSeek 等协议接入 | 由 genai 提供 | `genai 0.7.6` |
| 自定义端点、空 API key、provider 别名 | 完成 | `LlmService::with_config`、CLI |
| 工具配对与未完成事务校验 | 完成 | `src/domain/agent/validator.rs` |
| AgentActor 工具调用闭环 | 完成 | `src/application/agent_actor.rs` |
| ToolCallHandler 生成 `ToolResponse` | 完成 | `src/application/handlers/tool_call.rs` |
| 第二次请求回放集成测试 | 完成 | `tests/llm_loop.rs` |

## 3. 已删除 / 已取代

- 旧的 `src/domain/llm.rs` IR 实现：`ContextItem`、`ModelRequest` / `ModelResponse`、`LanguageModel`、`LlmError`；该文件以及后续的 `ChatModel` 薄端口均已删除，LLM 接入统一由 `service/llm.rs` 承担。
- `ChatModel` trait 与 `GenaiModel` 适配器：删除；genai 同时作为会话 IR 和厂商适配器，不再保留一层假的 provider 抽象。
- `ItemId` / `ToolCallId`：genai 直接使用 `String` 作为 call id。
- `src/infrastructure/llm/openai_chat/`：手写 OpenAI Chat encoder/decoder/client/profile。
- `src/infrastructure/llm/compiler.rs`、`conversion.rs`：自研轮次编译与转换报告。
- `tests/llm.rs`、`tests/id.rs`、`tests/context_compiler.rs`、`tests/openai_chat_codec.rs`。
- 两份 IR 设计文档保留为概念与历史参考，不代表当前实现。

## 4. TODO

### P0

- [ ] 用真实 provider 做录制回放验收（环境变量门控，覆盖 OpenAI-compatible、Anthropic、Gemini 中实际使用的组合）。
- [ ] 流式输出：在 `LlmService` 上增加独立流式方法，不要把流式状态塞进 `ChatResponse`。
- [ ] 按 [D13](./open-decisions.md) 定义 domain 自有会话 IR；在 SQLite/checkpoint 前完成，不直接把 genai serde 作为持久化 schema。
- [ ] 明确工具错误语义：genai `ToolResponse` 没有 `is_error`，当前只能把错误文本写进 content。
- [ ] 不完整工具事务的应用层处理策略（继续、取消、失败结果、截断、人工处理）。

### P1

- [ ] genai 升级策略：保持精确 pin，升级前跑映射/集成测试和真实 provider 录制回放。
- [ ] `CustomPart` 和 provider 特有字段的验收与回放。
- [ ] 多模态内容、流式工具调用和并行工具调用的验收。
- [ ] 重试、超时和限流策略。

## 5. 已知风险

- genai 仍是 1.0 之前的版本，API、错误类型和 serde 形状可能变化；现在这些类型直接进入状态、事件和持久化，升级影响面比之前更大。
- 通用中立模型会隐藏部分厂商细节；需要时通过 `CustomPart` 保留，不能假设所有字段都无损。
- 当前没有结构化转换报告，映射损失主要依赖 `Unsupported`、tracing 和测试发现。

# LLM 上下文 IR 实现状态与待办

> 更新日期：2026-11-29
> 设计依据：[LLM 上下文协议与 Rust 中间表示设计](./LLM上下文协议与Rust中间表示设计.md)、[LLM 中间表示双向编解码设计方向](./LLM中间表示双向编解码设计方向.md)

## 1. 当前状态

### 已实现

| 模块 | 状态 | 位置 |
| --- | --- | --- |
| Canonical Context / ContextItem | 完成 | `src/domain/llm.rs` |
| Item / ToolCall / ToolResult / Reasoning 独立建模 | 完成 | `src/domain/llm.rs` |
| ProviderState / ItemMeta / ItemId | 完成 | `src/domain/llm.rs`、`src/domain/id.rs` |
| `LanguageModel` 非流式端口 | 完成 | `src/domain/llm.rs` |
| AgentState / 事件迁移到 ContextItem | 完成 | `src/domain/agent/` |
| ContextCompiler 逻辑轮次与工具事务分组 | 完成（基础版） | `src/infrastructure/llm/compiler.rs` |
| ContextValidator 工具配对与未完成事务校验 | 完成 | `src/infrastructure/llm/validator.rs` |
| ConversionReport / ConversionWarning | 完成（编码侧） | `src/infrastructure/llm/conversion.rs` |
| OpenAI Chat Codec（encoder / decoder / profile / client） | 完成 | `src/infrastructure/llm/openai_chat/` |
| OpenAI 拆分/折叠规则 | 完成 | `OpenAiChatCodec` |
| 第二次请求回放集成测试 | 完成 | `tests/llm_loop.rs` |
| 无网络 codec golden fixture 测试 | 完成 | `tests/openai_chat_codec.rs` |

### 部分完成

- `ConversionReport` 目前只挂在 `EncodedRequest` 上，并通过 tracing 输出；`ModelResponse` / `LLMCompleted` 还拿不到报告。
- `ProviderState` 已有结构，但只有 OpenAI Chat 的响应级状态；Item 级回放、修改失效判断未实现。
- `OpenAiChatProfile` 目前只承载推理回放策略；能力表、DeepSeek 等 Provider Profile 尚未建立。
- `ContextCompiler` 只做基础分组；Instructions、编码模式、服务端会话位置等逻辑单元尚未实现。
- 未知字段只保存在 `ModelResponse.raw`，尚未逐项转成 `NonStandard` / `ProviderOpaque`。
- `ToolResult.is_error` 在 OpenAI Chat 路径只记录警告，没有业务语义上的等价编码。

## 2. TODO

### P0：继续闭环

- [ ] 把 `ConversionReport` 暴露到应用层（`ModelResponse`、`LLMCompleted` 或独立结果类型）。
- [ ] 实现 Item 级 `ProviderState` 的保存、读取与失效判断。
- [ ] 建立 canonical / provider / part ID 映射，区分 Response ID、Item ID、ToolCall ID、Part ID。
- [ ] 设计并实现流式 `StreamEvent` 与每请求 `StreamDecoder`。
- [ ] 补齐不完整工具事务在 Application 层的处理策略（继续、取消、失败结果、截断、人工处理）。

### P1：多厂商与治理

- [ ] 实现 Anthropic Messages Codec。
- [ ] 实现 Gemini GenerateContent Codec，包括无 id `functionCall` 的稳定合成 id。
- [ ] 建立 ProviderProfile 能力表与显式降级策略。
- [ ] 增加 DeepSeek `reasoning_content` 等 OpenAI-compatible Profile。
- [ ] 实现跨厂商语义投影与 `ConversionWarning`。
- [ ] 实现服务端会话续接模式，以及失效时回退到完整历史。
- [ ] 将未知字段逐项映射为 `NonStandard` / `ProviderOpaque`，减少对 `raw` 的依赖。
- [ ] 增加真实提供商的第二次请求集成验收（环境变量门控）。

### P2：文档与依赖

- [ ] 更新 `docs/infrastructure-findings.md` 中关于 `edgequake-llm` 的过时结论。
- [ ] 决定 `async-openai` 从 0.34.0 升级到最新版本的时机。
- [ ] 为 Provider Profile、流式聚合和编码模式补充决策记录。

## 3. 未办事项与已知缺口

- 编解码目前只覆盖 OpenAI Chat Completions；OpenAI Responses、Anthropic、Gemini、Bedrock 均未实现。
- `LanguageModel` 只有 `complete`，没有 `stream`；流式增量、取消和中断恢复未实现。
- `ModelRequest.system` 仍是单条字符串，尚未支持多条 Instructions / developer 消息。
- `ContextCompiler` 还不区分完整历史、服务端续接、跨厂商切换三种编码模式。
- 转换报告尚未进入持久化或事件日志，应用层无法编程读取降级信息。
- 回放状态与业务字段的版本/失效关系尚未建模，修改历史后无法判断旧状态是否仍可复用。
- OpenAI Chat 对未知 `finish_reason` 等字段的反序列化容错仍依赖 async-openai 类型，缺少 Provider Profile 兜底。

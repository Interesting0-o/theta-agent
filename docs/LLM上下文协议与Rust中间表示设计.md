# LLM 上下文协议调研与 Rust Agent 中间表示设计

> 文档类型：协议调研、架构推断与接口草案  
> 资料核对日期：2026-11-29  
> 适用结构：Domain → Application Service → Infrastructure → Agent 编排  
> 说明：文中的“协议事实”来自文内所引资料；“架构推断”“设计建议”和 Rust 类型是为了适配多提供商 Agent 项目而提出的设计，不是任何厂商的强制规范，也不是可直接编译的完整 crate。
> 实现状态与待办：[LLM 层实现状态](./llm-implementation-status.md)
>
> **实现更新（2026-11-30）**：协议层交由 `genai 0.7.6`，手写 Provider Codec／ContextCompiler／ConversionReport 被 [D11](./open-decisions.md#d11-llm-协议层采用-genai--薄隔离) 取代。
>
> **实现更新（2026-12-02）**：D13 已落地。theta 在 `domain::conversation` 定义自有会话 IR，`infrastructure/genai_adapter` 实现 `ChatModel` 传输，`infrastructure/genai_mapping` 负责与 genai 双向映射；AgentState 和事件不再直接保存/携带 genai `ChatMessage` / `ChatRequest` / `ChatResponse`。本文的 `ContextItem` IR 仍保留为概念参考，但当前实现采用更贴近 genai 中立模型的 domain 类型。
>
> **调整（2026-12-08）**：`ChatModel` 的 genai 实现下沉到 infrastructure；`LlmService` 改为依赖 `Arc<dyn ChatModel>` 的策略装饰器，只负责校验与后续重试/超时策略。

## 1. 结论摘要

多提供商 Agent 的防腐层不应只是“返回结果提取器”，而应是一个**双向协议编解码器**：

1. 向内解码：把提供商响应和流式事件转换成统一的中间表示。
2. 向外编码：把统一上下文重新转换成各提供商请求。
3. 同时保存两类信息：
   - **可移植语义**：文本、媒体、工具调用、工具结果、结束原因和用量等，供 Service／Agent 使用。
   - **同源回放状态**：推理 Item、签名、提供商 Item ID、Response ID 等不透明数据，只由原提供商适配器解释。

核心设计结论：

> 历史建议：曾推荐使用有序的 `Vec<ContextItem>`，Item 内使用 LangChain 风格的内容块，并允许每个 Item 携带仅供同源适配器读取的回放状态。当前实现使用 `domain::conversation` 自有 IR，见 [D13](./open-decisions.md#d13-领域会话-ir-自有化genai-仅作适配器)。

可以概括为：

```text
domain Message[]（会话事实来源）
    + domain ChatRequest / ChatResponse（事件）
    + ContextValidator（工具配对）
    + LlmService（校验与调用策略 seam）
    + infrastructure/genai_adapter（ChatModel 传输实现）
    + infrastructure/genai_mapping（domain ↔ genai 映射）
```

> 实际实现不再维护 `ContextItem` 或 `ProviderState`；genai 的 `ReasoningContent`、`ThoughtSignature` 和 `CustomPart` 已经覆盖当前需要的回放和未知内容场景。

## 2. 范围与术语

本文优先覆盖以下协议：

- OpenAI Responses API；
- OpenAI Chat Completions、Azure OpenAI 及 OpenAI-compatible 协议族；
- Anthropic Messages API；
- Google Gemini GenerateContent；
- AWS Bedrock Converse，作为后续扩展对象。

术语约定：

| 术语 | 本文含义 |
|---|---|
| 上下文协议 | 请求历史、消息角色、内容块、工具调用闭环、推理状态、流式事件和响应元数据的组合 |
| IR / 中间表示 | 项目内部与提供商无关的 Canonical Model |
| 防腐层 / ACL | Domain 契约与提供商 SDK、JSON 协议之间的双向转换边界 |
| 同源回放 | 某提供商产生的 opaque 状态，仅在回到兼容的同一提供商及协议时使用 |
| 语义投影 | 跨提供商切换时，只保留文本、工具语义等可移植内容，并有策略地处理不可移植状态 |

## 3. 已核实的提供商协议事实

### 3.1 OpenAI Responses API

Responses API 的上下文不是单纯的 Message 列表，而是有序的 Item 序列：

- 请求包含 `instructions`、`input[]` 等字段。
- 常见 Item 包括 `message`、`reasoning`、`function_call`、`function_call_output`。
- 工具调用包含 `name`、`call_id` 和 JSON 字符串形式的 `arguments`。
- 工具结果通过 `function_call_output.call_id` 关联原工具调用。[^openai-function-calling]
- 流式接口提供 `response.output_item.added`、`response.output_text.delta`、`response.function_call_arguments.delta`、`response.output_item.done` 等语义事件。[^openai-function-calling]

手动维护多轮上下文时，不能只把 `output_text` 或 assistant message 加回历史。对于无状态推理请求，OpenAI 文档要求保留响应 `output` 中的所有 Item，包括加密推理项；否则可能丢失推理连续性或影响后续工具调用。[^openai-conversation-state]

协议示意：

```text
instructions
input:
  message(user)
  message(assistant)
  reasoning?
  function_call(call_id, name, arguments)
  function_call_output(call_id, output)
  message(user)
```

### 3.2 OpenAI Chat Completions／Azure／OpenAI-compatible

Chat Completions 的典型工具闭环为：

```text
system / developer
user
assistant(content + tool_calls)
tool(tool_call_id + content)
assistant
user
```

工具调用位于 assistant message 的 `tool_calls[]`；应用将每个工具结果作为 `role = "tool"` 的独立消息返回，并用 `tool_call_id` 关联原调用。Azure OpenAI 的函数调用文档也采用这一模式。[^openai-chat-azure]

其流式响应通常围绕以下字段聚合：

```text
choices[].delta.content
choices[].delta.tool_calls[].function.arguments
choices[].finish_reason
```

与 Responses API 相比：

| 维度 | Chat Completions | Responses |
|---|---|---|
| 工具调用位置 | assistant message 的 `tool_calls[]` | 独立 `function_call` Item |
| 工具结果 | 独立 `role=tool` message | 独立 `function_call_output` Item |
| 流式聚合 | 主要依赖 choice 和 tool call index | 具有明确的 Item 生命周期事件 |
| 推理状态 | 依具体提供商扩展 | reasoning Item 是一等协议对象 |

“OpenAI-compatible”只代表基础 HTTP 和常见消息结构兼容，不代表多轮语义完全一致。例如 DeepSeek 当前文档规定：请求携带 `tools` 时，之前轮次的 `reasoning_content` 必须完整回传，否则可能出现 400；不携带 `tools` 时又有不同的上下文处理规则。[^deepseek-reasoning]

因此，通用 OpenAI Chat 适配器之下仍需要厂商差异层，以承载 DeepSeek 等厂商的扩展语义；当前实现由 genai 的 adapter/profile 承担这一层。

### 3.3 Anthropic Messages API

Anthropic Messages API 的典型结构为：

- 顶层 `system`；
- `messages[]` 中主要使用 `user`、`assistant`；
- `content` 是有序内容块；
- assistant 通过 `tool_use` 内容块发起工具调用；
- 工具结果放在后续 user message 的 `tool_result` 内容块中，通过 `tool_use_id` 关联。[^anthropic-tools]

典型上下文：

```text
system

assistant:
  thinking?
  text?
  tool_use
  tool_use

user:
  tool_result
  tool_result
```

主要流式事件包括：

```text
message_start
content_block_start
content_block_delta
content_block_stop
message_delta
message_stop
```

工具参数可以通过 `input_json_delta` 分片返回。[^anthropic-messages]

Claude 的 `thinking` 不能简单视为普通文本。其 `signature` 是不透明字段；需要回传 thinking blocks 时，必须保持原内容和原顺序。Anthropic 文档明确说明，修改应原样回传的 thinking blocks 可能导致 `invalid_request_error`。[^anthropic-messages]

### 3.4 Google Gemini GenerateContent

Gemini GenerateContent 的典型结构为：

- 顶层 `systemInstruction`；
- 上下文为 `contents[]`；
- 每个 Content 包含 `role` 和有序 `parts[]`；
- 工具声明位于 `tools[].functionDeclarations`；
- 模型通过 `functionCall` Part 调用工具；
- 应用通过 `functionResponse` Part 返回结果；当前官方 Python SDK 示例将其放在 `role = "tool"` 的 Content 中。[^gemini-sdk]

Gemini 需要特别处理 `thoughtSignature`：

- 它是 Part 级别的 opaque 状态，不等于可读推理文本。
- 它可能出现在 `functionCall` Part，也可能出现在普通文本甚至空文本 Part。
- 多轮工具调用回放时，需要保留签名及其所在 Part 的位置；Gemini 3 的相关函数调用缺少签名可能导致请求失败。[^gemini-thought-signatures]

因此，Gemini 适配器不能随意：

1. 合并所有文本 Part；
2. 丢弃空文本 Part；
3. 把签名移动到另一个工具调用；
4. 只保存 `functionCall` 而丢弃同一 Part 的其他字段。

### 3.5 AWS Bedrock Converse

Bedrock Converse 与 Anthropic Messages 在抽象上较接近：

- 顶层 `system`；
- `messages[]` 使用 user／assistant 和内容块；
- 工具配置为 `toolConfig`；
- 工具调用和结果分别为 `toolUse`、`toolResult`；
- 可以包含 `reasoningContent`；
- 流式调用使用 ConverseStream 系列事件。[^bedrock-converse]

但它不是 Anthropic Messages 的简单改名。请求参数、事件结构、模型能力和验证规则仍应独立封装。

## 4. 横向对比

| 维度 | OpenAI Responses | OpenAI Chat | Anthropic Messages | Gemini GenerateContent | Bedrock Converse |
|---|---|---|---|---|---|
| 指令 | `instructions`／developer Item | system／developer message | 顶层 `system` | `systemInstruction` | 顶层 `system` |
| 普通历史 | message Item | message | user／assistant content blocks | user／model Content | user／assistant content blocks |
| 工具调用 | `function_call` Item | assistant `tool_calls[]` | assistant `tool_use` | model `functionCall` Part | assistant `toolUse` |
| 工具结果 | `function_call_output` Item | `role=tool` message | user `tool_result` | tool `functionResponse` Part | user `toolResult` |
| 关联 ID | `call_id` | `tool_call_id` | `tool_use_id` | 函数名及可用 ID，依协议版本 | `toolUseId` |
| 推理状态 | reasoning Item | 厂商扩展为主 | `thinking`／`redacted_thinking` | thought Part／`thoughtSignature` | `reasoningContent` |
| 流式主单位 | Item 生命周期事件 | choice delta | content block 事件 | streamed Content／Part | ConverseStream 事件 |
| 主要回放风险 | 丢失 reasoning／output Item | 忽略厂商扩展字段 | 修改 thinking 或 signature | 丢失或移动 `thoughtSignature` | 丢失模型特有推理字段 |

## 5. 两种参考抽象

### 5.1 LangChain：适合业务内容视图

LangChain 的消息抽象包括：

- `SystemMessage`；
- `HumanMessage`；
- `AIMessage`；
- `ToolMessage`；
- `AIMessageChunk`。

其中 `AIMessage` 可以包含工具调用、用量和提供商元数据，`ToolMessage` 使用 `tool_call_id` 关联工具调用。[^langchain-messages]

其 `content_blocks` 提供跨提供商标准内容块，包括：

- `text`；
- `reasoning`；
- `refusal`；
- `image`、`audio`、`video`、`file`；
- `tool_call`；
- `non_standard`。

LangChain 同时保留原始 `content`，标准内容块是从原始内容计算得到的统一视图；`extras` 和 `non_standard` 则提供扩展出口。[^langchain-messages]

**可借鉴部分**：内容块、标准 FinishReason、ToolMessage、流式 Chunk 聚合。

**不宜直接照抄的部分**：如果只保留标准内容块而丢弃原始响应，可能丢失同源回放所需的状态。

### 5.2 Open Responses：适合持久化上下文和流式协议

Open Responses 是多提供商互操作规范，采用：

- Item 作为上下文原子单位；
- 统一工具调用和 Agent Loop；
- 语义化流式事件；
- 可扩展的提供商 Item。[^open-responses-repo]

规范中的每个 Item 至少具有：

- `id`；
- `type`；
- `status`。

扩展 Item 必须带实现方前缀，客户端可以把未知扩展当成 opaque record，而不是强行解析。[^open-responses-spec]

其 Reasoning Item 明确区分：

- 可读 `content`；
- `summary`；
- 可回传的 `encrypted_content`。

三者都是可选的，不能假设所有提供商都会返回原始推理文本。[^open-responses-spec]

### 5.3 架构推断

> **架构推断**：Open Responses 更接近本项目需要的持久化上下文和流式协议；LangChain 更接近 Service／Agent 需要的消息与内容块视图。两者应组合使用，而不是简单二选一。

建议形成以下关系：

```text
持久化格式：ContextItem[]
       │
       ├── 同源编码：genai adapter → genai 请求
       │
       └── 业务投影：MessageView／ContentBlock → Service／Agent
```

## 6. 架构推断：推荐的 Rust 中间表示

以下定义是设计草案，重点表达边界和不变量。新类型、错误类型、序列化版本及异步 Stream 封装可在实现时进一步收紧。

### 6.1 核心上下文 Item

```rust
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub type ItemId = String;
pub type ToolCallId = String;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContextItem {
    Message {
        meta: ItemMeta,
        role: Role,
        parts: Vec<ContentBlock>,
    },
    ToolCall {
        meta: ItemMeta,
        call_id: ToolCallId,
        name: String,

        // 已完成、校验后的参数，供业务执行工具。
        arguments: Value,

        // 可选：保留原始 JSON 字符串，便于同源回放和排查。
        raw_arguments: Option<String>,
    },
    ToolResult {
        meta: ItemMeta,
        call_id: ToolCallId,
        output: Vec<ContentBlock>,
        is_error: bool,
    },
    Reasoning {
        meta: ItemMeta,
        summary: Vec<String>,

        // 可读推理不是所有提供商都会提供。
        content: Option<String>,

        // 不解析、不展示，仅供同源回放。
        encrypted_content: Option<String>,
    },

    // 未识别的提供商 Item 不得直接丢弃。
    ProviderOpaque {
        meta: ItemMeta,
        payload: Value,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ItemMeta {
    pub id: ItemId,
    pub status: ItemStatus,

    // Service 可以保存和传递，但不得解释其中内容。
    pub replay_state: Vec<ProviderState>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemStatus {
    InProgress,
    Completed,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProviderState {
    // 例如 "openai" / "anthropic" / "gemini"。
    pub provider: String,

    // 例如 "responses" / "chat_completions" / "messages"。
    pub protocol: String,

    pub model: Option<String>,

    // 保存原始 Item ID、签名、缓存标记或其他回放字段。
    // 只有对应 Infrastructure Adapter 可以读取。
    pub data: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    System,
    Developer,
    User,
    Assistant,
    // 不设置 Tool：ToolResult 已经是独立 Item。
}
```

### 6.2 内容块

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentBlock {
    Text {
        text: String,
        annotations: Vec<Annotation>,
    },
    Image(Media),
    Audio(Media),
    Video(Media),
    File(Media),

    // 主要用于工具结果或结构化数据。
    Json {
        value: Value,
    },

    Refusal {
        reason: Option<String>,
    },

    // 业务层可忽略，但持久化时不能丢失。
    NonStandard {
        namespace: String,
        payload: Value,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Media {
    pub source: MediaSource,
    pub mime_type: Option<String>,
    pub filename: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MediaSource {
    Url { url: String },
    Base64 { data: String },
    ExternalRef { id: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Annotation {
    pub kind: String,
    pub payload: Value,
}
```

### 6.3 为什么持久化模型不把工具调用放进 ContentBlock

LangChain 可以把工具调用暴露成内容块，但本项目的持久化 IR 更适合把 `ToolCall` 和 `ToolResult` 作为独立 Item：

1. 与 OpenAI Responses 自然对应。
2. 流式工具调用有独立生命周期。
3. 工具调用与结果的配对、取消、失败和重试更容易表达。
4. Anthropic／Gemini 适配器可以在编码时重新把 Item 折叠成内容块。
5. 避免一个 assistant message 同时维护 `content` 和 `tool_calls` 两套顺序。

如果业务层更喜欢 LangChain 风格，可以生成派生只读视图：

```rust
pub struct AssistantMessageView<'a> {
    pub content: Vec<&'a ContentBlock>,
    pub tool_calls: Vec<&'a ContextItem>,
    pub reasoning: Vec<&'a ContextItem>,
}
```

这个 View 不作为持久化格式。

### 6.4 请求、响应、结束原因和用量

```rust
pub struct ModelRequest {
    pub instructions: Vec<Instruction>,
    pub input: Vec<ContextItem>,

    pub tools: Vec<ToolSpec>,
    pub tool_choice: ToolChoice,
    pub output: OutputSpec,
    pub sampling: SamplingParams,

    pub max_output_tokens: Option<u32>,
}

pub struct ModelResponse {
    pub provider_response_id: Option<String>,
    pub candidates: Vec<Candidate>,
    pub usage: Usage,

    // previous_response_id、conversation id 等，仅供适配器使用。
    pub replay_state: Vec<ProviderState>,
}

pub struct Candidate {
    pub items: Vec<ContextItem>,
    pub finish_reason: FinishReason,
    pub raw_finish_reason: Option<String>,
}

pub enum FinishReason {
    Stop,
    Length,
    ContextExceeded,
    ToolCalls,
    ContentFilter,
    Refusal,
    Error,
    Other,
}

#[derive(Default)]
pub struct Usage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub total_tokens: Option<u64>,
    pub cached_input_tokens: Option<u64>,
    pub reasoning_tokens: Option<u64>,

    // 不同厂商的扩展用量不要强行套入统一公式。
    pub details: Option<Value>,
}
```

设计说明：

- Agent 默认可以只处理一个 Candidate，但响应模型不宜从一开始就写死成单条 Message。
- 所有 token 字段均可选，不能假设每家提供商都返回相同口径。
- `raw_finish_reason` 用于排障和协议演进，标准枚举用于业务分支。
- `ProviderState` 是 opaque envelope；如果希望 Domain 更纯净，可以只保存 ID 和序列化数据，把具体解码结构完全留在 Infrastructure。

## 7. 架构推断：统一流式事件

不建议只定义：

```rust
enum Chunk {
    Text(String),
    ToolCall(Value),
}
```

这种结构无法可靠表达并行工具调用、多个内容块、推理状态和响应完成时机。建议使用 Item／Part 生命周期：

```rust
pub struct StreamEvent {
    pub sequence: u64,
    pub kind: StreamEventKind,
}

pub enum StreamEventKind {
    ResponseStarted {
        response_id: Option<String>,
    },

    ItemAdded {
        output_index: usize,
        item: ContextItem, // status = InProgress
    },

    ContentPartAdded {
        item_id: ItemId,
        part_id: String,
    },

    TextDelta {
        item_id: ItemId,
        part_id: String,
        delta: String,
    },

    ReasoningDelta {
        item_id: ItemId,
        delta: String,
    },

    ToolArgumentsDelta {
        item_id: ItemId,
        call_id: ToolCallId,
        delta: String,
    },

    ItemCompleted {
        output_index: usize,
        item: ContextItem, // 完整 Item
    },

    UsageUpdated {
        usage: Usage,
    },

    ResponseCompleted {
        response: ModelResponse, // 完整聚合结果
    },

    ResponseFailed {
        error: ModelError,
    },
}
```

必须遵守两条规则：

1. 只有收到完整 `ToolCall` 且参数 JSON 校验成功后，才能执行工具。
2. 持久化以 `ResponseCompleted` 的聚合结果为准；增量事件主要用于 UI、审批和过程监控。

适配器内部各自维护聚合状态：

| 提供商协议 | 推荐聚合键 |
|---|---|
| OpenAI Chat | `tool_call.index -> call accumulator` |
| OpenAI Responses | `output_index/item_id -> item accumulator` |
| Anthropic | `content_block.index -> block accumulator` |
| Gemini | Part 顺序及 `thoughtSignature -> part` 对应关系 |

## 8. 防腐层接口建议

Domain／Application 只依赖统一契约：

```rust
pub trait LanguageModel: Send + Sync {
    fn complete(
        &self,
        request: ModelRequest,
    ) -> impl Future<Output = Result<ModelResponse, ModelError>> + Send;

    fn stream(
        &self,
        request: ModelRequest,
    ) -> impl Future<Output = Result<ModelEventStream, ModelError>> + Send;
}
```

当前实现（2026-12-02）使用 domain 自有会话 IR：

```text
AgentActor
  -> AgentState.context: Vec<domain::conversation::Message>
  -> domain::conversation::ChatRequest
  -> LlmService
       - ContextValidator 校验工具配对
       - 后续超时、重试、限流策略
  -> infrastructure::genai_adapter
       - 配置 client / provider / endpoint
       - genai_mapping 双向映射
  -> genai（厂商协议、认证、端点、流式）
  -> domain::conversation::ChatResponse
```

保留的设计约束：

- Domain 不依赖具体厂商 wire type；`infrastructure::genai_mapping` 是唯一 `genai::chat` 引用点。
- genai 的 adapter／wire 细节不能泄漏到 Agent 编排。
- 流式能力应作为独立方法增量加入，当前只有非流式 `complete`。
- domain IR 提供 serde 表示，不再直接把 genai serde 作为持久化 schema。

早期设想的每厂商 `ProviderCodec` trait、完整 `ContextItem` / `ProviderState` 结构、共享 `ContextCompiler` 和 `ConversionReport` 都没有实现；工具配对校验保留为 `ContextValidator`。

## 9. 防腐层映射规则

> 下表描述 theta 仍需理解的语义映射；具体 wire 编码由 genai 的对应 adapter 完成。未显式列出的能力和厂商差异以 genai 支持为准。

| 中间表示 | OpenAI Responses | OpenAI Chat | Anthropic | Gemini |
|---|---|---|---|---|
| `instructions` | `instructions`／developer Item | system／developer message | 顶层 `system` | `systemInstruction` |
| 普通 Message | message Item | message | user／assistant content blocks | user／model Content |
| `ToolCall` | `function_call` | assistant `tool_calls[]` | assistant `tool_use` | model `functionCall` Part |
| `ToolResult` | `function_call_output` | `role=tool` | user `tool_result` | tool `functionResponse` Part |
| `Reasoning` | reasoning Item | adapter/profile 扩展 | `thinking`／`redacted_thinking` | thought Part／`thoughtSignature` |
| 不透明状态 | 完整 output Item、response ID | 厂商扩展字段 | signature、原始 block | Part 原始字段及签名 |

### 9.1 OpenAI Chat

- 相邻的 assistant `ToolCall` Item 折叠到同一个 assistant message 的 `tool_calls[]`。
- 每个 `ToolResult` 转为独立 `role=tool` 消息。
- `call_id` 必须保持稳定，不能在 decode／encode 时重新生成。
- DeepSeek 等扩展语义由 genai 的 adapter/profile 处理；theta 只负责把 reasoning Item 放回正确顺序。

### 9.2 Anthropic／Bedrock

- 相邻的 Reasoning、assistant Message、ToolCall 按原顺序折叠成 assistant content blocks。
- 同一轮的多个 ToolResult 聚合成一个 user message 中的多个结果块，而不是随意穿插普通 user 文本。
- `thinking` 与签名按原顺序回放。
- Anthropic 和 Bedrock 的 wire 差异由 genai 对应 adapter 吸收，theta 不共享或解释厂商类型。

### 9.3 Gemini

- assistant Message 和 ToolCall 转成 model Content 的有序 Parts。
- ToolResult 转成 `functionResponse`。
- 不能为了“清洗上下文”而合并文本 Parts 或删除空 Part。
- `thoughtSignature` 必须绑定回原来的 Part 位置。
- 协议版本或 SDK 行为变化应由 Gemini Adapter 吸收，不能传导到 Domain。

### 9.4 跨提供商切换

`ProviderState` 采用同源回放原则：

```text
OpenAI 产生的 replay_state
  -> 可以交给相同 provider/protocol 的兼容适配器
  -> 不得直接发送给 Anthropic 或 Gemini
```

切换提供商时，只投影可移植语义：

- 保留用户文本、assistant 最终文本、工具调用和工具结果。
- 推理摘要是否保留，由明确策略决定。
- 加密推理、签名、response ID 等状态不跨厂商传递。
- 映射损失通过错误或 tracing 警告暴露；结构化 `ConversionReport` 尚未实现，当前依赖测试和日志发现静默降级。

## 10. DDD 分层落地

推荐目录职责（当前实现）：

```text
messaging/
  event.rs              // Event / EventEnvelope / EventScope
  id.rs                 // EventId / AgentStateId / RunId
  consumer.rs           // Consumer
  producer.rs           // Producer
  publisher.rs          // Publisher / PublishError

domain/
  conversation.rs       // Message / UserPart / AssistantPart / ToolCall / ToolResult / ChatRequest / ChatResponse
  agent/
    state.rs            // AgentState.context: Vec<Message>
    validator.rs        // 工具配对与未完成事务校验
  events.rs             // 具体事件目录入口
  events/
    agent.rs            // domain ChatRequest / ChatResponse / ToolCall / ToolResult

service/
  llm.rs                // LlmService：校验与后续超时/重试策略
  mailbox.rs            // AgentMailbox：状态写入串行化

infrastructure/
  in_memory_repo.rs     // AgentStateRepository 内存实现
  genai_adapter.rs      // GenaiChatModel：genai client 与 ChatModel 实现
  genai_mapping.rs      // domain IR ↔ genai 双向映射
```

依赖方向：

```text
Agent 编排
   -> AgentActor / LlmRequestHandler
      -> LlmService（校验与策略装饰器）
         -> GenaiChatModel（genai client）
            -> genai（厂商 adapter / client）
```

`Message` / `ChatRequest` / `ChatResponse` 等 domain 类型进入 `domain/conversation`；genai 映射集中在 `infrastructure/genai_mapping.rs`，genai client 与配置集中在 `infrastructure/genai_adapter.rs`，`LlmService` 只保留校验与策略。

### 10.1 Service 与 Adapter 的职责边界

| 组件 | 应负责 | 不应负责 |
|---|---|---|
| AgentState / Events | 会话顺序、工具配对、事件因果 | 厂商 JSON 字段和 transport 配置 |
| Application Service | Agent Loop、工具执行、审批、重试、裁剪 | `tool_use`／`functionCall` 等协议判断 |
| LlmService | 上下文校验、超时/重试/限流策略、向上游暴露 `ChatModel` | 厂商协议判断和 wire 字段 |
| GenaiChatModel | genai client 配置、模型调用、错误归一化 | 上下文策略和业务工具执行 |
| genai adapter / client | 厂商协议、网络、模型调用 | 业务工具执行和 Agent 策略 |
| genai | 厂商协议、网络、认证、限流、流式 | 业务上下文持久化 |
| Agent 编排 | 任务规划、节点跳转、人工介入 | 直接读取厂商 wire 响应 |

## 11. 必须建立的上下文不变量

1. **ID 稳定**：ToolResponse 必须引用原 ToolCall 的 canonical `call_id`。
2. **无孤儿**：不能有没有 ToolCall 的 ToolResponse，也不能在继续普通对话时遗留未处理 ToolCall。
3. **顺序稳定**：不能把所有文本提前、所有工具调用后置。
4. **原子裁剪**：上下文压缩不能从 ToolCall 与 ToolResponse 中间截断，也不能只删除关联的推理项。
5. **不丢未知字段**：无法理解的 Part 由 genai 的 `CustomPart` 保留，不能直接忽略。
6. **不跨厂商解释 opaque 数据**：签名和加密状态只用于同源回放；genai 的 `ThoughtSignature` / `CustomPart` 不跨厂商投影。
7. **能力不支持要显式报告**：不支持的能力应返回 `Unsupported` 错误或记录 tracing warning，禁止静默丢字段；结构化降级报告仍待补。
8. **原始参数与解析参数分离**：流式阶段保存 raw delta，完成后才解析和执行。
9. **响应与 Call ID 分离**：提供商 Response ID、工具 Call ID、Part 顺序不是同一概念。
10. **状态版本化**：持久化 genai `ChatMessage` 时应记录 schema/版本策略，升级 genai 前需要迁移或兼容方案。

## 12. 能力协商与错误策略

> 以下能力表和 `ConversionWarning` 是早期设计建议。当前实现由 genai 的 adapter 负责厂商能力差异，theta 侧只保留 `LlmError::Unsupported` 和 tracing 警告；结构化能力表与转换报告尚未落地。

建议为每个 Provider Profile 建立能力表：

```rust
pub struct ModelCapabilities {
    pub client_tools: bool,
    pub parallel_tool_calls: bool,
    pub structured_output: bool,
    pub json_schema: bool,
    pub reasoning: bool,
    pub encrypted_reasoning: bool,
    pub server_side_conversation: bool,
    pub tool_result_media: bool,
    pub input_modalities: Vec<Modality>,
    pub output_modalities: Vec<Modality>,
}
```

对于无法无损转换的字段，建议返回：

```rust
pub enum UnsupportedPolicy {
    Error,
    WarnAndDrop,
    Degrade,
}

pub struct ConversionWarning {
    pub code: String,
    pub item_id: Option<ItemId>,
    pub message: String,
}
```

默认策略建议：

- 工具调用 ID、工具结果、签名、推理回放状态丢失：`Error`；
- 不影响核心语义的展示性元数据丢失：`WarnAndDrop`；
- JSON Schema 降级为普通 JSON 指令：只有调用方明确允许时才 `Degrade`。

## 13. 测试清单

### 13.1 协议单元测试

- 每家提供商的非流式 golden fixtures。
- decode → encode → decode 的语义一致性测试。
- 同源回放测试，验证签名、Item ID、原始扩展字段没有丢失。
- 文本与工具调用混合、并行工具调用、工具失败、空 content。
- 非法或未完成 JSON 参数不能进入工具执行。
- 未知 Item／Part 必须进入 opaque 扩展，而不是消失。

### 13.2 流式测试

- 任意分片边界下的文本聚合。
- 多工具调用参数交错到达。
- 流式与最终非流式响应的一致性。
- Item／Part 顺序一致性。
- 流中断后保留可诊断的部分状态，但不把未完成 ToolCall 标记为可执行。
- Usage 与 FinishReason 只到达一次或在协议允许时正确更新。

### 13.3 集成测试

必须包含**真实执行第二次模型请求**的用例：

```text
第一次请求
  -> 模型返回 reasoning + tool_call
  -> 保存完整 ContextItem 与 ProviderState
  -> 执行工具并追加 ToolResult
  -> 使用保存的上下文发起第二次请求
  -> 验证厂商接受历史并继续任务
```

这类问题通常第一次调用成功，带回工具结果的第二次调用才暴露。

另需覆盖：

- 上下文裁剪后的第二次请求；
- 同协议跨模型请求；
- 跨提供商语义投影；
- OpenAI-compatible adapter（Ollama／vLLM 等）；
- 服务端会话与客户端完整历史两种模式。

## 14. 推荐实施顺序

### 第一阶段：先保证 Agent Loop 无损

- `Message`、`ToolCall`、`ToolResult`、`Reasoning`、`ProviderOpaque`；
- 非流式和流式统一；
- `ProviderState`；
- genai 多厂商适配器（基础版已完成）；
- 并行工具调用及第二次请求集成测试。

### 第二阶段：补齐多模态和提供商工具

- 图片、音频、视频、文件；
- Citation／Annotation；
- Hosted Tool 与 Client Tool 分离；
- genai adapter/profile 升级与真实 provider 验收；
- 跨提供商切换验收；结构化转换报告待定。

### 第三阶段：上下文治理

- 原子裁剪；
- 摘要与压缩；
- IR schema 迁移；
- 持久化加密和敏感信息治理；
- 协议 fixture 定期更新。

## 15. 事实、推断与待验证项

> 下表是 2026-11-29 的分析；其中 `ContextItem` / `ProviderState` 相关行已被 [D12](./open-decisions.md#d12-会话与事件模型直接采用-genai-抽象) 取代。

| 内容 | 属性 |
|---|---|
| 各提供商 Message、Item、ContentBlock、ToolCall、ToolResult 的 Wire Shape | 官方资料核实的协议事实 |
| OpenAI reasoning、Anthropic signature、Gemini thoughtSignature、DeepSeek reasoning_content 的回放要求 | 官方资料核实的协议事实 |
| 使用 `ContextItem[]` 而不是单纯 `Message[]` 作为持久化主线 | 本文架构推断 |
| 使用 `ProviderState` 隔离同源回放状态 | 本文架构推断 |
| 组合 Open Responses 与 LangChain 两种抽象 | 本文架构推断 |
| Rust 类型、Trait、目录结构和流式事件定义 | 可调整的设计草案 |
| 各提供商全部模型、全部参数及所有 Beta 能力的完整能力矩阵 | 未在本文穷举，实施时需按所用模型和 SDK 版本补充 |
| 特定 Rust crate 的类型兼容和 MSRV | 未在本文验证 |

## 16. 最终建议

当前建议（2026-12-02）：AgentState 保存 `Vec<domain::conversation::Message>`，事件携带 domain `ChatRequest` / `ChatResponse`；genai 类型只在 `infrastructure/genai_adapter` / `genai_mapping` 边界出现。以下内容是早期 IR 方案，仅保留为概念参考。

这一结构的核心收益不是“字段看起来统一”，而是：

1. Service 和 Agent 不依赖具体厂商 wire type；
2. 同源多轮请求不会因字段清洗而失效；
3. 映射损失应尽量显式；结构化的可审计报告尚未实现，当前依赖错误、tracing 和测试；
4. 新厂商通常由 genai adapter 覆盖，theta 只调整配置或映射，不需要修改 Agent 编排。

## 参考资料

以下资料用于支持文中的协议事实；架构推断和 Rust 草案不代表这些项目或厂商的官方建议。

[^openai-function-calling]: OpenAI，[Function calling](https://developers.openai.com/api/docs/guides/function-calling)，Responses／Chat 工具调用、工具结果和流式事件说明，核对日期：2026-11-29。

[^openai-conversation-state]: OpenAI，[Conversation state](https://developers.openai.com/api/docs/guides/conversation-state)，`previous_response_id`、完整 output 回放和加密推理项说明，核对日期：2026-11-29。

[^openai-chat-azure]: Microsoft Learn，[Azure OpenAI function calling](https://learn.microsoft.com/en-us/azure/ai-foundry/openai/how-to/function-calling)，assistant `tool_calls` 与 `role=tool` 的多轮调用示例，核对日期：2026-11-29。

[^deepseek-reasoning]: DeepSeek，[Reasoning Model](https://api-docs.deepseek.com/guides/reasoning_model)，`reasoning_content`、工具调用和多轮上下文规则，核对日期：2026-11-29。

[^anthropic-messages]: Anthropic，[Messages API Reference](https://docs.anthropic.com/en/api/messages)，请求／响应内容块、流式事件、thinking 和 signature 说明，核对日期：2026-11-29。

[^anthropic-tools]: Anthropic，[Implement tool use](https://docs.anthropic.com/en/docs/agents-and-tools/tool-use/implement-tool-use)，`tool_use`、`tool_result` 与工具闭环说明，核对日期：2026-11-29。

[^gemini-sdk]: Google Gen AI SDK for Python，[SDK 文档及 Function Calling 示例](https://googleapis.github.io/python-genai/)，`systemInstruction`、Content／Part、`functionCall`、`functionResponse` 示例，核对日期：2026-11-29。

[^gemini-thought-signatures]: Google Gemini API，[Thought signatures](https://ai.google.dev/gemini-api/docs/thought-signatures)，签名用途、Part 位置和多轮回放要求，核对日期：2026-11-29。

[^bedrock-converse]: AWS，[Bedrock Runtime Converse API Reference](https://docs.aws.amazon.com/bedrock/latest/APIReference/API_runtime_Converse.html)，Converse 请求、消息、工具配置和响应结构，核对日期：2026-11-29。

[^langchain-messages]: LangChain，[Messages](https://docs.langchain.com/oss/python/langchain/messages)，标准消息、内容块、工具消息和流式 Chunk 抽象，核对日期：2026-11-29。

[^open-responses-spec]: Open Responses，[Specification](https://www.openresponses.org/specification)，Item、Reasoning、Streaming 与扩展规范，核对日期：2026-11-29。

[^open-responses-repo]: Open Responses，[GitHub 项目及设计原则](https://github.com/openresponses/openresponses)，多提供商互操作目标和 Item-based Context 设计原则，核对日期：2026-11-29。

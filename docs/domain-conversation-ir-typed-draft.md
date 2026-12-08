# Domain 会话 IR 草案：角色分型与窄语义模型

> 状态：已采纳并实施，2026-12-02  
> 关系：替代旧 `Message { role, content: Vec<ContentPart> }` 弱类型 IR  
> 历史背景：[LLM 上下文协议与 Rust 中间表示设计](./LLM上下文协议与Rust中间表示设计.md)、[LLM 中间表示双向编解码设计方向](./LLM中间表示双向编解码设计方向.md)  
> 当前实现：[LLM 层实现状态](./llm-implementation-status.md)

## 1. 结论

当前 IR 直接采用了 genai 消息模型的结构：

```rust
Message {
    role: Role,
    content: MessageContent(Vec<ContentPart>),
}
```

它的问题不是“用了 enum”，而是：

1. `role` 和 `content` 完全解耦，所有 `ContentPart` 对所有角色开放。
2. 非法组合只能在运行期发现，例如 system 带 tool call、user 带 tool result。
3. 每个消费者都要同时 `match role`、`match ContentPart`、再 `for` 一遍：
   - `AgentActor`
   - `ContextValidator`
   - `PrintOutput`
   - `infrastructure/genai_mapping`
   - 测试
4. 复杂度没有消失，只是从协议适配层扩散到了所有业务节点。
5. 持久化后，这些非法组合会成为数据库里的事实，schema 版本无法自动修复语义。

本草案建议改成**角色分型的窄 IR**：

```text
Message
  = UserMessage
  | AssistantMessage
  | ToolMessage
  | SystemMessage
```

每个角色只允许自己合法的内容类型；provider 私有内容通过显式的 opaque 入口保留，而不是混进通用 `ContentPart` 并集。

这不是恢复旧方案。旧方案是：

```text
ContextItem[]
  + ItemMeta / ProviderState
  + ContextCompiler
  + ConversionReport
  + 每厂商 Codec
```

本草案保留旧方案中“角色/Item 分型”的正确部分，但删除编译器、转换报告、每厂商 Codec 和完整回放状态，协议差异继续交给 genai。

## 2. 当前问题

### 2.1 弱类型组合

当前类型允许：

```rust
Message::new(Role::System, MessageContent::from_tool_calls(...))
Message::new(Role::User, MessageContent::from_tool_results(...))
Message::new(Role::Tool, MessageContent::from_text("not a tool result"))
Message::new(Role::Assistant, MessageContent::from_binary(...))
```

这些组合没有业务意义，但类型系统不阻止。

### 2.2 消费者重复解构

`AgentActor` 需要从响应内容里提取工具调用、推理内容和文本；`PrintOutput` 需要提取文本；`ContextValidator` 需要遍历所有 part 判断工具配对；`infrastructure/genai_mapping` 需要把所有 part 再映射回 genai。

结果是每个节点都写类似：

```text
match message.role
  match part
    match tool/tool response/reasoning/custom
```

这与旧方案被否决的“节点多写 match 和 for”问题相同，只是旧方案在 Item 层，新方案在 ContentPart 层。

### 2.3 持久化风险

一旦这种弱类型 JSON 落盘：

```json
{"role":"user","content":[{"type":"tool_result","value":{...}}]}
```

后续只能靠迁移或运行期校验修复。更好的做法是让这种数据**根本构造不出来**。

## 3. 历史教训

旧方案被 D11/D12 否决，原因要拆开看：

| 旧方案组成 | 是否值得保留 |
|---|---|
| 角色/Item 分型 | 值得保留 |
| `ItemMeta` / `ItemStatus` | 当前不需要 |
| `ProviderState` 每 Item 回放状态 | 当前不需要，opaque sidecar 够用 |
| `ContextCompiler` | 不需要；genai 已做协议归一化 |
| `ConversionReport` | 当前不需要；显式错误 + 测试即可 |
| 每厂商 Codec | 不需要；genai 承担 |
| 完整多模态 ContentBlock 并集 | 不需要；只保留当前语义所需的窄集合 |

结论：**旧方案失败在“过重”，不是失败在“分型”。当前方案的问题是“过轻”。**

## 4. 设计目标

1. 角色分型，非法组合不可构造。
2. 常用操作由领域方法提供，消费者不再自己遍历通用 part。
3. 保留 provider 私有内容和顺序回放能力，但边界明确。
4. domain 不依赖 genai；`infrastructure/genai_mapping` 仍是唯一 `genai::chat` 引用点。
5. 可直接序列化为稳定 v1 JSON，为 SQLite 做准备。
6. 不引入 `ContextCompiler`、`ConversionReport`、每厂商 Codec。
7. 不为未来没确定的需求提前建模。

## 5. 非目标

- 不支持多候选响应；当前 genai 非流式响应按单 assistant message 处理。
- 不实现每 Item 的 ID、状态、流式生命周期。
- 不实现跨厂商能力协商。
- 不把 provider 私有字段结构化进 domain。
- 不恢复完整 Open Responses Item 序列。
- 不实现流式 delta 的持久化模型。

## 6. 方案对比

### 方案 A：保持当前弱类型

优点：映射简单，接近 genai 形状。  
缺点：非法组合、节点重复 match、持久化语义弱。  
结论：不推荐。

### 方案 B：角色分型消息 + 角色内有序 parts

```text
Message
  = SystemMessage
  | UserMessage
  | AssistantMessage
  | ToolMessage
```

- `UserMessage` 只允许 text / binary / provider opaque。
- `AssistantMessage` 保留有序 text / reasoning / thought signature / tool call / provider opaque。
- `ToolMessage` 只允许 tool results。
- `SystemMessage` 只允许系统文本。

优点：

- 角色和内容绑定，非法组合消失。
- assistant 内部顺序仍保留。
- 与 genai `ChatMessage` 映射直接。
- 不需要 ContextCompiler。

缺点：

- assistant parts 仍需一个小 enum；但作用域被限制，不会扩散到所有角色。

结论：**推荐**。

### 方案 C：窄版 ContextItem 序列

```text
ConversationItem
  = UserMessage
  | AssistantMessage
  | ToolCall
  | ToolResult
  | Reasoning
  | ProviderOpaque
```

优点：顺序最强，工具调用和结果为独立 Item。  
缺点：需要 turn 分组/编译器才能映射到 OpenAI Chat / Anthropic；接近旧方案失败路径。  
结论：除非后续需要 Item 级流式、审批或回放，否则不采用。

## 7. 推荐类型草案

### 7.1 Message

```rust
pub enum Message {
    System(SystemMessage),
    User(UserMessage),
    Assistant(AssistantMessage),
    Tool(ToolMessage),
}

pub struct SystemMessage {
    pub text: String,
    pub options: Option<MessageOptions>,
}

pub struct UserMessage {
    pub parts: Vec<UserPart>,
    pub options: Option<MessageOptions>,
}

pub struct AssistantMessage {
    pub parts: Vec<AssistantPart>,
    pub options: Option<MessageOptions>,
}

pub struct ToolMessage {
    pub results: Vec<ToolResult>,
    pub options: Option<MessageOptions>,
}
```

`MessageOptions` 仍只承载 `cache_control` 等 provider-neutral 消息级选项。

### 7.2 角色内 Part

```rust
pub enum UserPart {
    Text(String),
    Binary(Binary),
    Provider(ProviderPart),
}

pub enum AssistantPart {
    Text(String),
    Reasoning(String),
    ThoughtSignature(String),
    ToolCall(ToolCall),
    Provider(ProviderPart),
}
```

说明：

- `UserPart` 不允许 tool call / tool result / reasoning。
- `AssistantPart` 允许推理、签名、文本、工具调用，并保持原始顺序。
- `ToolMessage` 不需要 `ToolPart`，直接持有 `Vec<ToolResult>`。
- `ProviderPart` 是明确标注的逃逸口，不承担业务语义。
- 如果后续需要 assistant 多模态（图片/音频），再新增 `AssistantPart::Binary`，不提前建模。

### 7.3 ToolCall / ToolResult

```rust
pub struct ToolCall {
    pub call_id: String,
    pub name: String,
    pub arguments: serde_json::Value,
    pub thought_signatures: Option<Vec<String>>,
}

pub enum ToolResultStatus {
    Success,
    Error,
}

pub struct ToolResult {
    pub call_id: String,
    pub name: Option<String>,
    pub content: String,
    pub status: ToolResultStatus,
}
```

`ToolResult.content` 暂时保持字符串：

- genai `ToolResponse` 只有字符串内容；
- 结构化工具输出可以后续扩展为 `output: Vec<ToolOutputPart>`，但当前没有消费者；
- `status` 表达成功/失败语义，即使映射到 genai 时只能保留 content。

### 7.4 ChatRequest

建议 system 指令只保留一种表示，避免 `ChatRequest.system` 和 `Role::System` 两份事实：

```rust
pub struct ChatRequest {
    pub messages: Vec<Message>,
    pub tools: Vec<ToolSpec>,
    pub previous_response_id: Option<String>,
    pub store: Option<bool>,
}
```

即：

- system 指令就是 `Message::System`；
- 不再有独立的 `ChatRequest.system`；
- 多条 system 消息按顺序保留；
- 映射到 genai 时由 adapter 决定是否折叠成 top-level system，当前可以直接发 `ChatRole::System` 消息。

这是待评审点之一：如果确定永远只有单条 system prompt，也可以保留 `ChatRequest.system: Option<String>` 并删除 `SystemMessage`。

### 7.5 ChatResponse

响应只描述 assistant 输出，不再携带通用 `MessageContent`：

```rust
pub struct ChatResponse {
    pub message: AssistantMessage,
    pub model: Option<ModelId>,
    pub provider_model: Option<ModelId>,
    pub stop_reason: Option<StopReason>,
    pub usage: Usage,
    pub raw_body: Option<serde_json::Value>,
    pub response_id: Option<String>,
}
```

- genai 的 `reasoning_content` 在 adapter 中归一化为 `AssistantPart::Reasoning`。
- 如果 genai content 已经包含 reasoning part，则不重复追加独立字段。
- `model`、`usage`、`stop_reason`、`raw_body`、`response_id` 保持当前语义。

## 8. 节点操作变化

### 8.1 AgentActor

之前：

```text
for part in response.content.parts()
  match part
    ToolCall => ...
    Reasoning => ...
    Text => ...
```

现在：

```text
state.context.push(Message::User(...));
state.context.push(Message::Assistant(response.message));
state.context.extend(tool_results.map(Message::Tool));
```

提取工具调用使用领域方法：

```rust
response.message.tool_calls()
response.message.texts()
response.message.has_reasoning()
```

### 8.2 ContextValidator

之前需要遍历所有 role 和所有 ContentPart。  
现在只需要处理跨消息不变量：

```text
for message in messages:
  match message:
    User      => 如果有 pending call，报错
    Assistant => 记录所有 tool call id
    Tool      => 消耗对应 tool result id
    System    => 忽略
结束仍有 pending => 报错
```

非法角色内容组合在类型层已经不存在。

### 8.3 PrintOutput

之前需要判断 `ContextEvent::LLMCompleted` 并遍历 part。  
现在直接：

```rust
for text in response.message.texts() {
    println!("{text}");
}
```

### 8.4 genai 映射

复杂度集中到 `infrastructure/genai_adapter`（`ChatModel` 传输实现）与 `infrastructure/genai_mapping`（wire 映射）：

- `Message::System/User/Assistant/Tool` 各自映射；
- `UserPart` / `AssistantPart` 映射到 genai `ContentPart`；
- `ProviderPart` 映射到 genai `CustomPart`；
- `AssistantMessage` 映射到 genai assistant message；
- `ToolMessage` 映射到 genai tool message；
- `ChatResponse` 从 genai 响应的 content + reasoning 归一化为 `AssistantMessage`。

业务节点不再需要知道 `ContentPart` 有哪些变体。

## 9. 序列化草案

建议使用角色 tagged enum：

```json
{"role":"system","text":"be concise"}
{"role":"user","parts":[{"type":"text","value":"hello"}]}
{"role":"assistant","parts":[
  {"type":"reasoning","value":"thinking"},
  {"type":"tool_call","value":{"call_id":"call_1","name":"echo","arguments":{}}}
]}
{"role":"tool","results":[
  {"call_id":"call_1","name":"echo","content":"ok","status":"success"}
]}
```

特点：

- role 在顶层，非法组合无法自然表达；
- part 仍使用 `type/value` 的 adjacent tagging；
- provider opaque 使用 `{"type":"provider","value":{...}}`；
- serde 表示作为 v1 冻结，后续只通过版本和迁移演进。

## 10. 校验边界

类型层解决：

- role 与内容类型不匹配；
- system 带工具调用；
- user 带工具结果；
- tool 消息带普通文本；
- assistant 带用户媒体（除非未来明确支持）。

运行期仍需校验：

- ToolResult 的 `call_id` 必须引用之前 Assistant 发出的 ToolCall；
- ToolCall ID 不能重复；
- 新的 User/System 消息出现时不能遗留未完成 ToolCall；
- 请求结束时不能遗留未完成 ToolCall；
- ToolMessage 不能出现在没有对应 ToolCall 的位置。

这些校验从“遍历所有 part”缩减为“遍历消息角色和工具 ID”。

## 11. 持久化与迁移

当前弱类型 IR **尚未落盘**，所以建议：

1. 不保留弱类型 IR 的 v1。
2. 直接把角色分型 IR 冻结为 v1。
3. 在 SQLite 落盘前完成以下内容：
   - `CONVERSATION_IR_VERSION = 1`
   - `AGENT_STATE_SCHEMA_VERSION = 1`
   - `EVENT_SCHEMA_VERSION = 1`
   - `PersistedState` / `PersistedEvent` wrapper
   - v1 golden JSON fixtures
   - v1 → current 的空迁移入口
4. 如果未来修改角色分型结构，再按版本链迁移；事件日志 upcast，不重写历史。

这样可以避免“先落盘弱类型，再迁移到强类型”的不必要成本。

## 12. 测试计划

- 类型/构造测试：非法组合无法构造。
- 序列化测试：v1 JSON roundtrip，golden fixture。
- 映射测试：
  - System/User/Assistant/Tool 各角色往返；
  - Assistant reasoning / thought signature / tool call 顺序；
  - ToolResult success/error；
  - ProviderPart opaque；
  - binary/media；
  - system 折叠策略（如果最终采用 top-level system）。
- Validator 测试：
  - 完整工具事务；
  - 孤儿 ToolResult；
  - 缺失 ToolResult；
  - 重复 call id；
  - pending call 时插入 User/System。
- 节点测试：
  - AgentActor 不再需要遍历通用 part；
  - PrintOutput 只通过领域方法取文本；
  - genai adapter 是唯一集中 match part 的地方。
- 边界测试：
  - `src/domain` 不出现 `genai::`；
  - `genai::chat` 只出现在 `infrastructure/genai_mapping.rs`。

## 13. 实施顺序

1. 评审本草案，确认 `System` 表示、`ToolResult.content` 形状、`ProviderPart` 放置。
2. 替换 domain IR；当前未落盘，不需要兼容旧 JSON。
3. 迁移 adapter、events、AgentActor、validator、PrintOutput、handlers、tests。
4. 冻结 v1 并补版本 wrapper、golden fixtures、迁移入口。
5. 再进入 SQLite + event log + outbox。

## 14. 待定问题

1. system 指令最终用 `Message::System`，还是 `ChatRequest.system: Option<String>`？
2. `ToolResult.content` 继续保持字符串，还是现在改成结构化 output parts？
3. `ProviderPart` 是放在角色 part 列表里，还是作为消息级 sidecar？
4. 是否需要保留 `ToolCall.raw_arguments`？
5. `AssistantPart` 是否需要 `Binary`，还是 assistant 媒体走 provider opaque？
6. 是否允许多个连续 assistant 消息，还是要求合并成一个 assistant turn？
7. 是否需要在 v1 就加 `MessageOptions`，还是等 prompt caching 真正使用再加？
8. `ChatResponse` 是否需要多候选；当前按单 assistant message 设计。

## 15. 实施结果（2026-12-02）

第 14 节问题全部按推荐方向落地：

1. system 指令使用 `Message::System`；`ChatRequest.system` 已删除。
2. `ToolResult.content` 保持字符串，`ToolResultStatus` 继续表达成功/失败。
3. `ProviderPart` 放在 `UserPart` / `AssistantPart` 内，不做消息级 sidecar。
4. 不新增 `ToolCall.raw_arguments`。
5. 暂不新增 `AssistantPart::Binary`；从 genai 解码到 assistant binary 时显式报错。
6. 允许多条连续 assistant 消息。
7. v1 保留 `MessageOptions`。
8. `ChatResponse` 只支持一个 `AssistantMessage`。

实现落点：

- `src/domain/conversation.rs`：角色分型 `Message`、`SystemMessage`、`UserMessage`、`AssistantMessage`、`ToolMessage`，以及 `UserPart` / `AssistantPart`。
- `src/infrastructure/genai_mapping.rs`：按角色映射，非法角色内容显式返回 `ConversionError::InvalidRoleContent`；`reasoning_content` 归一化为 `AssistantPart::Reasoning` 且不重复追加。
- `src/infrastructure/genai_adapter.rs`：`GenaiChatModel` 持有 genai client 并实现 `ChatModel`；`LlmService` 只保留校验与策略（2026-12-08 调整）。
- `src/domain/agent/validator.rs`：只遍历消息角色和工具 ID，不再遍历通用 content part。
- `src/application/agent_actor.rs`：直接持久化 `AssistantMessage`，工具调用不再从通用 part 中提取。
- `src/adapters/output/print.rs`：通过 `AssistantMessage::texts()` 输出。
- `tests/conversation_ir.rs`：冻结角色 tagged v1 JSON，覆盖 reasoning 归一化、assistant binary 错误和 genai 往返。
- `CONVERSATION_IR_VERSION = 1` 已加入 domain；完整持久化 wrapper 仍留到 SQLite/event log/outbox 阶段。

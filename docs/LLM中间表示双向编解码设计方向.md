# LLM 中间表示双向编解码设计方向

> 文档类型：架构设计方向  
> 编写日期：2026-11-29  
> 适用范围：多模型提供商、多轮 Agent、客户端工具调用、流式响应、跨模型切换  
> 配套资料：[LLM 上下文协议调研与 Rust Agent 中间表示设计](./LLM上下文协议与Rust中间表示设计.md)  
> 本文只讨论设计，不给出具体 Rust 实现代码。
> 实现状态与待办：[LLM 层实现状态](./llm-implementation-status.md)
>
> **状态（2026-12-02）：历史设计，部分方向已由 D13 重新采用。**
> 本文描述的自研协议 Codec、ContextCompiler 和 ConversionReport 没有按原计划落地。当前实现由 `domain::conversation` 提供自有会话 IR，`infrastructure/genai_mapping` 负责域类型与 `genai 0.7.6` 的双向映射，`infrastructure/genai_adapter` 的 `GenaiChatModel` 持有 genai client 并实现 `ChatModel`，`LlmService` 作为策略装饰器保留 `ContextValidator`。D13 采用自有 IR，但没有恢复本文的完整 `ContextItem` / `ProviderState` / 每厂商 Codec 结构。当前实现请以 [LLM 层实现状态](./llm-implementation-status.md) 和 [D13](./open-decisions.md#d13-领域会话-ir-自有化genai-仅作适配器) 为准。

## 0. 当前实现（2026-12-02）

```text
AgentActor
  -> AgentState.context: Vec<domain::conversation::Message>
  -> domain::conversation::ChatRequest
  -> LlmService（service/llm.rs）
       - ContextValidator（domain/conversation/validator.rs）
       - 超时、重试、限流策略
  -> infrastructure::genai_adapter（GenaiChatModel）
       - genai client / provider / endpoint
       - genai_mapping 双向映射
  -> genai（厂商协议、认证、端点、流式）
  -> domain::conversation::ChatResponse
```

与本文原设计的关系：

| 原设计 | 当前状态 |
|---|---|
| Canonical `ContextItem` IR | 早期删除；D13 重新引入更贴近中立消息模型的 domain IR，但不恢复完整 `ContextItem` 结构 |
| `LanguageModel` 端口 | 删除；LLM 接入由 `LlmService`（校验/策略）与 `GenaiChatModel`（传输）承担，domain IR 与 genai 在基础设施层映射 |
| 每厂商手写 Codec | 由 genai adapter 承担；theta 只维护 domain ↔ genai 映射 |
| 共享 ContextCompiler | 删除；domain IR 保留消息顺序，结构校验留在 `ContextValidator` |
| Provider Profile 能力表 | genai 内部处理；theta 侧暂不维护 |
| ConversionReport | 未实现；映射错误和已知损失通过显式错误、测试和注释暴露 |
| 每请求 StreamDecoder | 未实现；当前只有非流式 `complete` |

仍然有效的结论：

- 会话上下文使用 domain IR 的有序 `Message[]`；
- 工具调用和工具响应保持 `call_id` 稳定；
- reasoning／signature 必须回到正确的消息顺序；
- Agent 编排不依赖具体厂商 wire type；
- 流式应作为独立方法增量加入，不能污染非流式路径。

## 1. 设计目标

本设计解决的核心问题是：

> 如何将项目内部的 Canonical Context 重新编码为某个模型提供商能够接受的上下文，同时保证工具调用关系、消息顺序和同源回放状态不被破坏。

具体目标：

1. Domain 和 Application 不依赖任何厂商 SDK 或 Wire Type。
2. 同一套中间表示可以编码为不同厂商协议。
3. 同源多轮请求能够保留推理项、签名和提供商 ID。
4. 跨厂商切换时，信息损失必须显式、可审计。
5. 流式聚合状态在并发请求之间完全隔离。
6. 新增厂商时，不修改 Agent 编排和业务工具执行逻辑。
7. 协议转换可以脱离网络进行确定性测试。

## 2. 非目标

第一阶段不追求：

- 所有厂商参数的完全统一；
- 任意上下文都能无损跨厂商转换；
- `decode` 与 `encode` 在对象或 JSON 层面完全可逆；
- 用一个统一 Trait 覆盖网络、重试、工具执行和 Agent 策略；
- 由编解码器自动修补业务上不完整的工具事务；
- 一次性支持所有多模态、服务端工具和厂商 Beta 能力。

## 3. 核心设计决策

### 决策一：统一抽象，协议专属实现

定义统一的编解码职责抽象，为每种协议提供专属实现。

不为 OpenAI、Anthropic、Gemini 分别发明名称不同但职责相同的接口，也不使用一个巨型 Trait 包揽所有工作。

### 决策二：编码与解码不是简单逆运算

编码过程包含：

- 上下文校验；
- 逻辑轮次和工具事务重组；
- 同源状态回放；
- 跨厂商语义投影；
- 能力降级；
- 厂商协议校验。

因此，正确性判断标准是语义、顺序、ID 关系和回放状态是否满足要求，而不是转换前后对象是否完全相等。

### 决策三：增加共享的上下文编译阶段

RequestEncoder 不直接逐项翻译持久化 IR，而是先将 `ContextItem[]` 编译为面向编码的逻辑上下文，再交给具体协议编码器。

### 决策四：同源回放与跨厂商投影严格分离

- 同源且未修改：优先使用原始回放状态。
- 同源但已修改：旧回放状态失效，重新语义编码或报错。
- 跨厂商：只进行语义投影，不传递原厂商 opaque 状态。

### 决策五：协议 Codec 与模型 Profile 分离

Codec 处理协议结构，Profile 处理具体模型和厂商的能力、扩展与降级策略。

OpenAI Chat 与 OpenAI Responses 使用不同 Codec；OpenAI-compatible 厂商优先复用基础 Chat Codec，再叠加专属 Profile。

## 4. 总体架构

```text
Agent 编排
    │
    ▼
Application Service
    │  负责 Agent Loop、工具执行、审批、重试、裁剪
    ▼
Canonical Context / ModelRequest
    │
    ▼
ContextCompiler
    │  校验、分段、构造逻辑消息与工具事务
    ▼
Logical Context
    │
    ▼
ProviderAdapter
    ├── RequestEncoder
    ├── ResponseDecoder
    ├── StreamDecoderFactory
    ├── ProviderProfile
    ├── ContextValidator
    └── ProviderClient
    │
    ▼
Provider SDK / HTTP API
```

反向响应路径：

```text
Provider Response / Stream
    │
    ▼
ResponseDecoder / StreamDecoder
    │
    ▼
Canonical Response / StreamEvent
    │
    ▼
Application Service
    │
    ├── 更新 Canonical Context
    ├── 执行业务工具
    └── 决定是否发起下一轮模型调用
```

## 5. 组件职责

| 组件 | 主要职责 | 不应承担 |
| --- | --- | --- |
| ContextCompiler | 上下文校验、轮次划分、工具事务分组、同源区段识别 | 厂商 JSON 映射、网络调用 |
| RequestEncoder | Logical Context → 厂商请求 | 发明工具结果、执行 Agent 策略 |
| ResponseDecoder | 非流式响应 → Canonical Response | 业务工具执行 |
| StreamDecoder | 流式事件聚合、ID 映射、最终响应构造 | 跨请求共享状态 |
| ProviderProfile | 能力、扩展字段、模型限制、降级策略 | 基础协议结构转换 |
| ContextValidator | 检查目标协议的上下文约束 | 自动修改业务语义 |
| ProviderClient | 网络、认证、限流、SDK 调用 | 上下文持久化和业务重试 |
| ProviderAdapter | 组合上述组件，提供统一入口 | 将所有逻辑集中在一个实现中 |

## 6. RequestEncoder 的输入与输出

### 6.1 输入

编码器需要的不只是 `ContextItem[]`，还包括：

- 完整 Canonical Context 快照；
- 目标提供商、协议和协议版本；
- 目标模型 ProviderProfile；
- 系统／开发者指令；
- 工具声明与 ToolChoice；
- 输出格式和生成参数；
- 编码模式；
- 可用的服务端会话引用；
- 上次已同步的上下文位置。

### 6.2 输出

除厂商 WireRequest 外，还应产生 ConversionReport，记录：

- 转换警告；
- 被丢弃或降级的字段；
- 原回放状态失效情况；
- canonical ID 与厂商 ID 的映射；
- 本次请求采用的编码模式；
- 使用的服务端会话引用；
- 后续响应解码所需的关联信息。

编码器本身尽量无状态。所有状态由本次调用的上下文显式传入，避免全局缓存导致并发污染。

## 7. ContextCompiler 设计

### 7.1 为什么需要它

不同厂商要求的历史分组方式不同：

- OpenAI Responses 可以较自然地保留 Item 序列；
- OpenAI Chat 需要合并相邻 assistant 文本和工具调用；
- Anthropic 需要把推理、文本和工具调用组成有序 assistant blocks；
- 多个工具结果需要构成完整工具结果批次；
- Gemini 需要维持 Part 顺序及签名所在位置。

如果每个 Encoder 都独立实现工具配对、轮次识别和同源判断，会产生多套不一致的业务规则。

### 7.2 输出逻辑单元

ContextCompiler 可以临时构造以下逻辑视图：

| 逻辑单元 | 含义 |
| --- | --- |
| Instructions | 系统和开发者指令 |
| CompletedTurn | 已完成的普通对话轮次 |
| AssistantOutputGroup | 同一轮 assistant 的文本、推理和工具调用 |
| PendingToolCallBatch | 一组等待处理或部分完成的工具调用 |
| ToolResultBatch | 与工具调用批次对应的结果 |
| NewUserInput | 本轮新增用户输入 |
| OpaqueReplayGroup | 同源且必须整体保留的回放区段 |

这些对象只是编码过程中的临时视图，不构成第三套持久化 IR。

### 7.3 编译步骤

```text
Canonical Context
    → 基础结构校验
    → 工具事务边界识别
    → 来源与回放状态识别
    → 选择编码模式
    → 逻辑轮次与批次分组
    → 目标能力预检查
    → Logical Context
```

## 8. 三种编码模式

### 8.1 完整历史模式

将完整 Canonical Context 编码成目标厂商的完整请求。

适用场景：

- 客户端自行保存全部历史；
- 无状态 API 调用；
- 需要精确控制上下文裁剪；
- 跨厂商语义切换。

处理原则：

- 同源未修改 Item 优先使用回放状态；
- 用户输入和本地工具结果按语义编码；
- 不依赖服务端保存的历史；
- 每次请求都可以从持久化快照确定性重建。

建议首先实现此模式。

### 8.2 服务端会话续接模式

使用服务端 Response／Conversation 引用，只发送上次同步之后新增的 Item。

需要保存：

- 服务端会话或响应 ID；
- 已同步到的 canonical Item 位置；
- 提供商、协议和模型信息；
- 服务端状态有效性信息；
- 本次新增输入的起始边界。

必须避免把完整历史再次发送，否则可能产生重复上下文。

服务端状态过期、协议不兼容或模型切换时，应显式回退到完整历史模式，而不是静默发送一个可能缺少历史的请求。

### 8.3 跨厂商语义切换模式

从源厂商历史构造目标厂商可理解的语义上下文。

保留：

- 用户输入；
- assistant 最终可展示回答；
- 工具名称、参数和结果；
- 可移植媒体与引用；
- 必要的业务元数据。

不直接保留：

- 加密推理；
- 原厂商签名；
- 原厂商 Response／Item 内部 ID；
- 原厂商私有服务端会话状态。

推理内容不能伪装成普通 assistant 最终回答。推理摘要是否保留，由调用方明确配置。

所有有损转换必须进入 ConversionReport。

## 9. 同源回放与状态失效

### 9.1 两类数据的权威边界

- Canonical 语义字段是业务事实。
- ProviderState 是用于同源回放的原始状态和缓存。

业务事实被修改后，关联的旧回放状态不能默认继续有效。

### 9.2 状态处理矩阵

| 情况 | 处理方式 |
| --- | --- |
| 同源、Item 未修改 | 优先回放原始状态 |
| 同源、Item 被修改 | 原状态标记失效，尝试重新语义编码 |
| 修改影响签名或推理关联 | 无法保证有效时直接报错 |
| 跨厂商 | 忽略原回放状态，只做语义投影 |
| 状态与语义字段冲突 | 报告状态不一致，不自行猜测 |
| 必需签名或推理状态缺失 | 按目标协议要求报错 |
| 仅展示性元数据缺失 | 可警告并继续 |

### 9.3 修改传播

以下操作可能使回放状态失效：

- 修改工具名称或参数；
- 修改工具结果与调用的关联；
- 重排 assistant 内容块；
- 删除关联推理 Item；
- 合并或拆分带签名的 Part；
- 人工编辑模型原始输出；
- 将 Item 从原工具事务移动到另一个事务。

Application 对 Canonical Context 的修改应带有版本或变更标记，使编码器能够识别哪些回放状态仍可使用。

## 10. ID 与关联关系

必须区分以下 ID：

| ID | 用途 |
| --- | --- |
| Canonical Item ID | 项目内部持久化和流式事件关联 |
| Canonical ToolCall ID | 工具调用与工具结果配对 |
| Provider Response ID | 厂商响应或服务端会话续接 |
| Provider Item ID | 厂商 Item 回放 |
| Provider Tool Call ID | 厂商协议中的工具调用关联 |
| Part ID | 项目内部流式内容块聚合 |

原则：

1. Canonical ToolCall ID 一旦创建，不因编码目标变化而重新生成。
2. 厂商 ID 与 canonical ID 的映射保存在本次调用上下文或回放状态中。
3. 流式 Decoder 使用厂商 index 建立临时映射，最终输出稳定 canonical ID。
4. 工具结果不能只依靠名称关联调用，因为同一名称可能并行调用多次。
5. 跨厂商时保留 canonical 关联，不假设原厂商内部 ID 在目标厂商仍然有效。

## 11. 流式解码设计

### 11.1 每次请求一个 Decoder 实例

StreamDecoder 维护：

- 厂商 output index → canonical Item ID；
- content block index → Part ID；
- 工具调用 index → ToolCall ID；
- 工具参数原始缓冲区；
- 多路并行工具调用状态；
- Item 与 Part 顺序；
- 推理和签名状态；
- 最终响应聚合器。

Adapter 单例不保存这些请求级状态。

### 11.2 事件与持久化分离

- Delta 事件用于 UI、审批和过程监控。
- 完整 Item 事件用于确认某个对象已经聚合完成。
- ResponseCompleted 中的聚合响应是持久化依据。
- 未完成 ToolCall 不得进入业务执行。
- 工具参数只有在完整接收并通过 JSON 与 Schema 校验后才能执行。

### 11.3 流中断

流中断时：

- 保留可诊断的部分状态；
- 将未完成 Item 标记为未完成或失败；
- 不伪造完整工具结果；
- 是否重试由 Application Service 决定；
- 重试时使用明确的上下文版本，避免重复追加同一 Item。

## 12. 不完整上下文的处理

Codec 只负责发现非法上下文，不负责发明业务语义。

例如工具调用批次只返回了部分结果时，Encoder 不得擅自：

- 删除未完成的 ToolCall；
- 构造成功或失败的工具结果；
- 改变普通用户消息的位置；
- 将不完整事务标记为完成。

应将问题报告给 Application Service，由其选择：

1. 继续执行未完成的工具；
2. 明确取消工具调用；
3. 生成业务认可的失败结果；
4. 从最后一个完整事务边界截断；
5. 请求人工处理。

只有 Application 决策完成后，才重新进入编码流程。

## 13. 能力协商与降级

ProviderProfile 至少描述：

- 客户端工具与并行工具调用；
- 结构化输出和 JSON Schema；
- 推理及加密推理；
- 服务端会话；
- 工具结果媒体类型；
- 输入／输出模态；
- 可用采样参数；
- 厂商扩展字段；
- 上下文和工具声明限制。

建议的转换策略：

| 策略 | 使用场景 |
| --- | --- |
| Error | 工具关联、签名、必要回放状态等关键信息无法保留 |
| WarnAndDrop | 不影响核心语义的展示性元数据无法转换 |
| Degrade | 调用方明确允许降低能力，例如放宽结构化输出约束 |

默认不自动降级。任何降级都必须能够被调用方读取和记录。

## 14. DDD 分层位置

```text
Domain
    Canonical Context、Item、ContentBlock、ID、状态和基础不变量

Application
    Agent Loop、工具执行、上下文修改、裁剪、重试、编码模式选择

Infrastructure / Common
    ContextCompiler、Logical Context、ConversionReport、通用聚合设施

Infrastructure / Provider
    RequestEncoder、ResponseDecoder、StreamDecoder、Profile、Client

Agent
    任务规划和节点编排，不接触任何厂商 Wire Type
```

依赖规则：

- Domain 不依赖 Infrastructure。
- Application 依赖 Domain Port，不依赖 Provider SDK。
- ContextCompiler 只处理 Canonical 和 Logical 模型。
- 厂商 WireRequest／WireResponse 仅存在于对应 Provider Adapter 内。
- Agent 不判断 `tool_use`、`function_call` 等厂商字段。

## 15. 测试与验收标准

### 15.1 无网络转换测试

- Canonical Context → 厂商请求 golden snapshots；
- 厂商响应 → Canonical Response golden fixtures；
- decode → encode → decode 的语义一致性；
- Item 顺序与工具事务顺序不变；
- ID 映射稳定；
- 未知字段进入 opaque 扩展，不静默消失。

### 15.2 同源回放测试

- 推理 Item、签名和原始 ID 完整保留；
- 未修改 Item 可以使用原始状态；
- 修改后旧状态会失效；
- 工具结果追加后能够构造合法第二次请求；
- 流式和非流式得到等价聚合结果。

### 15.3 跨厂商测试

- 原厂商 opaque 状态不会发送给目标厂商；
- 工具调用和结果的 canonical 关联仍完整；
- 信息损失产生明确警告；
- 推理内容不会混为 assistant 最终回答；
- 不完整工具事务不会被静默修补。

### 15.4 并发测试

- 多请求流式聚合状态完全隔离；
- 相同 index 在不同请求中不会映射到相同内部对象；
- 重试不会复用上一个请求的参数缓冲区；
- 上下文版本冲突能够被检测。

### 15.5 真实集成验收

每个主要提供商至少通过以下闭环：

```text
第一次模型请求
    → 保存完整模型输出与回放状态
    → 执行工具并追加工具结果
    → 编码第二次请求
    → 厂商接受历史并继续任务
```

仅验证第一次请求成功，不足以证明双向编解码正确。

## 16. 分阶段落地

### 第一阶段：同源完整历史闭环

- 完整历史编码；
- 非流式响应解码；
- ProviderState 保存；
- 工具调用与结果配对；
- 第二次请求集成测试；
- OpenAI Responses、OpenAI Chat、Anthropic、Gemini 基础 Codec。

### 第二阶段：流式与并发

- 每请求 StreamDecoder；
- Item／Part 生命周期事件；
- 并行工具参数聚合；
- 最终响应持久化；
- 流中断和重试边界。

### 第三阶段：跨厂商与能力协商

- ContextCompiler 完善；
- 跨厂商语义投影；
- ProviderProfile；
- ConversionReport；
- 显式降级策略。

### 第四阶段：服务端会话与上下文治理

- 服务端会话续接；
- 已同步位置管理；
- 完整历史回退；
- 原子裁剪、摘要与压缩；
- IR 和回放状态版本迁移。

## 17. 关键验收条件

设计落地后，应满足：

1. 新增提供商不需要修改 Agent 编排。
2. 同源第二次请求不会因清洗推理或签名字段而失败。
3. 跨厂商切换不会泄漏原厂商私有状态。
4. 所有有损转换都可以被审计。
5. 工具参数未完整接收时不会执行。
6. 不完整工具事务不会被 Codec 自动修复。
7. 并发流式请求之间没有共享聚合状态。
8. 不依赖真实网络即可测试绝大多数协议转换。
9. 服务端会话失效时可以显式回退到完整历史。
10. Canonical Context 的修改能够使相关回放状态正确失效。

## 18. 最终方向

> 注：以下为 2026-11-29 的历史结论。当前实现见第 0 节：ContextCompiler、厂商 Codec 和 ConversionReport 已由 `LlmService` + genai 取代。

推荐的最终形态不是“一个双向 Trait 加若干厂商实现”，而是：

> **统一 Canonical Context + 共享 ContextCompiler + 协议专属 Codec + 模型 ProviderProfile + 每请求 StreamDecoder + 显式 ConversionReport。**

其中最重要的边界是：

- Application 决定业务上下文如何变化；
- ContextCompiler 决定上下文如何形成逻辑轮次和工具事务；
- Codec 决定逻辑上下文如何表达为厂商协议；
- Profile 决定具体模型允许什么；
- Client 只负责把请求可靠地发送出去。

这样可以同时避免两个问题：一是所有厂商逻辑泄漏到业务层，二是所有转换规则堆积在一个庞大、不可测试的防腐层实现中。

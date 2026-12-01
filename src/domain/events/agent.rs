//! Agent 会话循环相关事件。
//!
//! 目前 LLM 与工具节点之间的请求/响应契约也放在这里；如果事件数量继续增长，
//! 可以再拆成 `events/llm.rs` 与 `events/tool.rs`，消费者只按需引用。

use crate::messaging::Event;
use genai::chat::{ChatRequest, ChatResponse, ToolCall, ToolResponse};

/// 用户输入事件，由 CLI 或上层入口发布给 agent。
#[derive(Clone)]
pub struct UserInput {
    /// 用户输入的原始文本。
    pub input: String,
}

impl Event for UserInput {
    fn event_name(&self) -> &'static str {
        "theta.agent.user_input.v1"
    }
}

/// 请求 LLM 节点执行一次补全。
///
/// 只携带本次调用所需的完整请求；历史由 `AgentActor` 维护。
pub struct LLMRequest {
    /// 本次调用的完整 chat request。
    pub request: ChatRequest,
}

impl Event for LLMRequest {}

/// 一次 LLM 调用完成事件。
///
/// 响应中的消息由 `AgentActor` 按原顺序追加到上下文；工具调用和推理
/// 内容不能在这里被扁平化。
#[derive(Clone)]
pub struct LLMCompleted {
    /// genai 的补全响应。
    pub response: ChatResponse,
}

impl Event for LLMCompleted {
    fn event_name(&self) -> &'static str {
        "theta.agent.llm_completed.v1"
    }
}

/// 请求工具节点执行模型给出的工具调用。
///
/// 由 `AgentActor` 在持久化包含工具调用的 Item 之后发布，
/// 保证工具结果回到状态时对应的调用已经落库。
pub struct ToolCallRequest {
    /// 本次需要执行的工具调用。
    pub calls: Vec<ToolCall>,
}

impl Event for ToolCallRequest {
    fn event_name(&self) -> &'static str {
        "theta.agent.tool_call_requested.v1"
    }
}

/// 工具调用的集中执行结果。
#[derive(Clone)]
pub struct ToolCallResponse {
    /// 本次执行的工具结果。
    pub results: Vec<ToolResponse>,
}

impl Event for ToolCallResponse {}

/// AgentActor 消费的统一上下文事件。
///
/// 所有会进入上下文组装和状态机的入站事件都通过同一个类型进入总线，
/// 保证 AgentActor 只有一个订阅和一条有序事件流。
pub enum ContextEvent {
    /// 用户输入。
    UserInput(UserInput),
    /// LLM 调用完成。
    LLMCompleted(LLMCompleted),
    /// 工具调用结果。
    ToolCallResponse(ToolCallResponse),
}

impl Event for ContextEvent {
    fn event_name(&self) -> &'static str {
        match self {
            Self::UserInput(event) => event.event_name(),
            Self::LLMCompleted(event) => event.event_name(),
            Self::ToolCallResponse(event) => event.event_name(),
        }
    }
}

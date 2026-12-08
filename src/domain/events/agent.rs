//! Agent 会话循环相关事件。
//!
//! 目前 LLM 与工具节点之间的请求/响应契约也放在这里；如果事件数量继续增长，
//! 可以再拆成 `events/llm.rs` 与 `events/tool.rs`，消费者只按需引用。

use serde::{Deserialize, Serialize};

use crate::domain::conversation::{ChatRequest, ChatResponse, ToolCallBatch, ToolResultBatch};
use crate::messaging::Event;

/// 用户输入事件名。
pub const USER_INPUT_KIND: &str = "theta.agent.user_input.v1";
/// LLM 补全请求事件名。
pub const LLM_REQUEST_KIND: &str = "theta.agent.llm_completion_requested.v1";
/// LLM 补全完成事件名。
pub const LLM_COMPLETED_KIND: &str = "theta.agent.llm_completion_recorded.v1";
/// LLM 补全失败事件名。
pub const LLM_FAILED_KIND: &str = "theta.agent.llm_completion_failed.v1";
/// 工具调用请求事件名。
pub const TOOL_CALL_REQUEST_KIND: &str = "theta.tool.call_requested.v1";
/// 工具结果记录事件名。
pub const TOOL_CALL_RESPONSE_KIND: &str = "theta.tool.result_recorded.v1";
/// 工具执行失败事件名。
pub const TOOL_CALL_FAILED_KIND: &str = "theta.tool.execution_failed.v1";

/// 用户输入事件，由 CLI 或上层入口发布给 agent。
#[derive(Clone, Serialize, Deserialize)]
pub struct UserInput {
    /// 用户输入的原始文本。
    pub input: String,
}

impl Event for UserInput {
    fn event_name(&self) -> &'static str {
        USER_INPUT_KIND
    }
}

/// 请求 LLM 节点执行一次补全。
///
/// 只携带本次调用所需的完整请求；历史由 `AgentActor` 维护。
#[derive(Clone, Serialize, Deserialize)]
pub struct LLMRequest {
    /// 本次调用的完整 chat request。
    pub request: ChatRequest,
}

impl Event for LLMRequest {
    fn event_name(&self) -> &'static str {
        LLM_REQUEST_KIND
    }
}

/// 一次 LLM 调用完成事件。
///
/// 响应中的 `AssistantMessage` 由 `AgentActor` 按原顺序追加到上下文；
/// 工具调用和推理内容不能在这里被扁平化。
#[derive(Clone, Serialize, Deserialize)]
pub struct LLMCompleted {
    /// domain 补全响应；装箱避免 `ContextEvent` 被单个大响应撑大。
    pub response: Box<ChatResponse>,
}

impl Event for LLMCompleted {
    fn event_name(&self) -> &'static str {
        LLM_COMPLETED_KIND
    }
}

/// 一次 LLM 调用失败事件。
///
/// 失败作为 effect 结果回传 Agent，而不是只进入死信队列；`AgentActor`
/// 不自动重试，由上层或用户决定是否重新发起请求。
#[derive(Clone, Serialize, Deserialize)]
pub struct LLMFailed {
    /// 面向用户和日志的错误文本。
    pub error: String,
}

impl Event for LLMFailed {
    fn event_name(&self) -> &'static str {
        LLM_FAILED_KIND
    }
}

/// 请求工具节点执行模型给出的工具调用。
///
/// 由 `AgentActor` 在持久化包含工具调用的 assistant 消息之后发布，
/// 保证工具结果回到状态时对应的调用已经落库。
#[derive(Clone, Serialize, Deserialize)]
pub struct ToolCallRequest {
    /// 本次需要执行的工具调用批次。
    pub calls: ToolCallBatch,
}

impl Event for ToolCallRequest {
    fn event_name(&self) -> &'static str {
        TOOL_CALL_REQUEST_KIND
    }
}

/// 工具调用的集中执行结果。
#[derive(Clone, Serialize, Deserialize)]
pub struct ToolCallResponse {
    /// 本次执行的工具结果批次。
    pub results: ToolResultBatch,
}

impl Event for ToolCallResponse {
    fn event_name(&self) -> &'static str {
        TOOL_CALL_RESPONSE_KIND
    }
}

/// 工具调用失败事件。
///
/// 当前执行器对一次请求采用全有或全无策略：任一工具失败时不返回部分结果，
/// 而是把所有原始调用交给 `AgentActor`，由它为每个调用生成失败观测，保证
/// 下一轮上下文中的工具调用仍然配对完整。
#[derive(Clone, Serialize, Deserialize)]
pub struct ToolCallFailed {
    /// 本次未能完成的工具调用批次。
    pub calls: ToolCallBatch,
    /// 失败原因文本。
    pub error: String,
}

impl Event for ToolCallFailed {
    fn event_name(&self) -> &'static str {
        TOOL_CALL_FAILED_KIND
    }
}

/// AgentActor 消费的统一上下文事件。
///
/// 所有会进入上下文组装和状态机的入站事件都通过同一个类型进入总线，
/// 保证 AgentActor 只有一个订阅和一条有序事件流。
pub enum ContextEvent {
    /// 用户输入。
    UserInput(UserInput),
    /// LLM 调用完成。
    LLMCompleted(LLMCompleted),
    /// LLM 调用失败。
    LLMFailed(LLMFailed),
    /// 工具调用结果。
    ToolCallResponse(ToolCallResponse),
    /// 工具调用失败。
    ToolCallFailed(ToolCallFailed),
}

impl Event for ContextEvent {
    fn event_name(&self) -> &'static str {
        match self {
            Self::UserInput(event) => event.event_name(),
            Self::LLMCompleted(event) => event.event_name(),
            Self::LLMFailed(event) => event.event_name(),
            Self::ToolCallResponse(event) => event.event_name(),
            Self::ToolCallFailed(event) => event.event_name(),
        }
    }
}

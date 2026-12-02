//! Agent 状态机与上下文组装。

use std::sync::Arc;

use crate::domain::agent::state::AgentState;
use crate::domain::conversation::{ChatRequest, ChatResponse, Message, ToolCall, ToolResult};
use crate::domain::events::agent::{
    ContextEvent, LLMCompleted, LLMFailed, LLMRequest, ToolCallFailed, ToolCallRequest,
    ToolCallResponse, UserInput,
};
use crate::messaging::{BoxError, Consumer, EventEnvelope};
use crate::service::mailbox::{AgentMailbox, AgentMailboxError, StateTransition};

/// Agent 状态机与上下文组装点。
///
/// 状态读写通过 [`AgentMailbox`] 串行提交，这里只负责决定状态如何变化，
/// 以及如何把状态组装成发给模型的上下文。
pub struct AgentActor {
    mailbox: AgentMailbox,
}

impl AgentActor {
    /// 注入用于提交状态变更的 mailbox 句柄。
    pub fn new(mailbox: AgentMailbox) -> Self {
        Self { mailbox }
    }

    /// 组装本次发给模型的上下文。
    ///
    /// 当前直接使用完整上下文；后续的 token 裁剪、摘要和检索注入都在这里接入。
    fn build_llm_request(state: &AgentState) -> LLMRequest {
        LLMRequest {
            request: ChatRequest::new(state.context.clone()),
        }
    }

    async fn handle_user_input(
        &self,
        event: UserInput,
        envelope: &EventEnvelope,
    ) -> Result<(), BoxError> {
        let state_id = envelope.scope.state_id;
        let envelope = Arc::new(envelope.clone());
        self.mailbox
            .execute(state_id, move |current| {
                let mut state = current
                    .cloned()
                    .unwrap_or_else(|| AgentState::new(state_id));
                state.context.push(Message::user(event.input.clone()));

                let request = envelope.reply(Self::build_llm_request(&state));
                Ok(StateTransition::new(state).with_effect(request))
            })
            .await
    }

    async fn handle_llm_completed(
        &self,
        event: LLMCompleted,
        envelope: &EventEnvelope,
    ) -> Result<(), BoxError> {
        let state_id = envelope.scope.state_id;
        let envelope = Arc::new(envelope.clone());
        self.mailbox
            .execute(state_id, move |current| {
                let Some(current) = current else {
                    return Err(AgentMailboxError::MissingState(state_id).into());
                };

                let mut state = current.clone();
                let ChatResponse {
                    content,
                    reasoning_content,
                    ..
                } = *event.response;
                let calls: Vec<ToolCall> = content.tool_calls().into_iter().cloned().collect();
                let contains_reasoning = content.contains_reasoning_content();
                let mut assistant = Message::assistant(content);
                if !contains_reasoning {
                    assistant = assistant.with_reasoning_content(reasoning_content);
                }
                if !assistant.content.is_empty() {
                    state.context.push(assistant);
                }

                let mut transition = StateTransition::new(state);
                if !calls.is_empty() {
                    transition = transition.with_effect(envelope.reply(ToolCallRequest { calls }));
                }
                Ok(transition)
            })
            .await
    }

    async fn handle_llm_failed(
        &self,
        event: LLMFailed,
        envelope: &EventEnvelope,
    ) -> Result<(), BoxError> {
        // LLM 失败是 effect 结果，不应进入死信；当前不自动重试，也不修改会话
        // 上下文，等待用户或上层决定是否重新发起请求。
        tracing::warn!(
            state_id = %envelope.scope.state_id,
            error = %event.error,
            "llm request failed"
        );
        Ok(())
    }

    async fn handle_tool_call_failed(
        &self,
        event: ToolCallFailed,
        envelope: &EventEnvelope,
    ) -> Result<(), BoxError> {
        let state_id = envelope.scope.state_id;
        let envelope = Arc::new(envelope.clone());
        self.mailbox
            .execute(state_id, move |current| {
                let Some(current) = current else {
                    return Err(AgentMailboxError::MissingState(state_id).into());
                };

                let mut state = current.clone();
                for call in &event.calls {
                    let content = format!("tool `{}` failed: {}", call.name, event.error);
                    state
                        .context
                        .push(Message::from(ToolResult::failure(call, content)));
                }

                let request = envelope.reply(Self::build_llm_request(&state));
                Ok(StateTransition::new(state).with_effect(request))
            })
            .await
    }

    async fn handle_tool_call_response(
        &self,
        event: ToolCallResponse,
        envelope: &EventEnvelope,
    ) -> Result<(), BoxError> {
        let state_id = envelope.scope.state_id;
        let envelope = Arc::new(envelope.clone());
        self.mailbox
            .execute(state_id, move |current| {
                let Some(current) = current else {
                    return Err(AgentMailboxError::MissingState(state_id).into());
                };

                let mut state = current.clone();
                for result in event.results {
                    state.context.push(Message::from(result));
                }

                let request = envelope.reply(Self::build_llm_request(&state));
                Ok(StateTransition::new(state).with_effect(request))
            })
            .await
    }
}

#[async_trait::async_trait]
impl Consumer<ContextEvent> for AgentActor {
    async fn consume(
        &self,
        event: Arc<ContextEvent>,
        envelope: &EventEnvelope,
    ) -> Result<(), BoxError> {
        match event.as_ref() {
            ContextEvent::UserInput(event) => self.handle_user_input(event.clone(), envelope).await,
            ContextEvent::LLMCompleted(event) => {
                self.handle_llm_completed(event.clone(), envelope).await
            }
            ContextEvent::LLMFailed(event) => self.handle_llm_failed(event.clone(), envelope).await,
            ContextEvent::ToolCallResponse(event) => {
                self.handle_tool_call_response(event.clone(), envelope)
                    .await
            }
            ContextEvent::ToolCallFailed(event) => {
                self.handle_tool_call_failed(event.clone(), envelope).await
            }
        }
    }
}

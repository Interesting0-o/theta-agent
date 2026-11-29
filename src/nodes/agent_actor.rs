use std::sync::Arc;

use crate::domain::agent::events::{
    ContextEvent, LLMCompleted, LLMRequest, ToolCallRequest, ToolCallResponse, UserInput,
};
use crate::domain::agent::state::AgentState;
use crate::domain::consumer::Consumer;
use crate::domain::event::{BoxError, EventEnvelope};
use crate::domain::llm::{ContextItem, LlmError, ModelRequest, ToolCall, UserMessage};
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
            request: ModelRequest::new(state.context.clone()),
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
                state
                    .context
                    .push(ContextItem::UserMessage(UserMessage::text(
                        event.input.clone(),
                    )));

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
                let candidate = event.response.candidates.first().ok_or_else(|| {
                    LlmError::Provider("llm response has no candidate".to_string())
                })?;
                let items = candidate.items.clone();
                state.context.extend(items.iter().cloned());

                let calls: Vec<ToolCall> = items
                    .into_iter()
                    .filter_map(|item| match item {
                        ContextItem::ToolCall(call) => Some(call),
                        _ => None,
                    })
                    .collect();

                let mut transition = StateTransition::new(state);
                if !calls.is_empty() {
                    transition = transition.with_effect(envelope.reply(ToolCallRequest { calls }));
                }
                Ok(transition)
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
                state
                    .context
                    .extend(event.results.iter().cloned().map(ContextItem::ToolResult));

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
            ContextEvent::ToolCallResponse(event) => {
                self.handle_tool_call_response(event.clone(), envelope)
                    .await
            }
        }
    }
}

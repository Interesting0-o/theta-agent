use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde_json::json;
use theta::core::dispatcher::Dispatcher;
use theta::domain::agent::events::{ContextEvent, LLMRequest, ToolCallRequest, UserInput};
use theta::domain::event::{EventEnvelope, EventScope};
use theta::domain::id::{AgentStateId, RunId};
use theta::domain::llm::{
    AssistantMessage, Candidate, ContextItem, FinishReason, LanguageModel, LlmError, ModelRequest,
    ModelResponse, ToolCall, Usage,
};
use theta::nodes::agent_actor::AgentActor;
use theta::nodes::llm_node::LLMNode;
use theta::nodes::tool_node::ToolNode;
use theta::service::mailbox::AgentMailbox;

struct ScriptedModel {
    calls: Mutex<Vec<ModelRequest>>,
}

impl ScriptedModel {
    fn new() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
        }
    }
}

#[async_trait]
impl LanguageModel for ScriptedModel {
    async fn complete(&self, request: &ModelRequest) -> Result<ModelResponse, LlmError> {
        let mut calls = self.calls.lock().unwrap();
        calls.push(request.clone());
        let turn = calls.len();

        if turn == 1 {
            Ok(ModelResponse {
                provider_response_id: Some("resp_1".to_string()),
                candidates: vec![Candidate {
                    items: vec![ContextItem::ToolCall(
                        ToolCall::new("call_1", "echo", json!({ "text": "hi" }))
                            .with_raw_arguments("{\"text\":\"hi\"}"),
                    )],
                    finish_reason: FinishReason::ToolCalls,
                    raw_finish_reason: Some("tool_calls".to_string()),
                }],
                usage: Usage::default(),
                replay_state: Vec::new(),
                raw: None,
            })
        } else {
            Ok(ModelResponse {
                provider_response_id: Some("resp_2".to_string()),
                candidates: vec![Candidate {
                    items: vec![ContextItem::AssistantMessage(AssistantMessage::text(
                        "done",
                    ))],
                    finish_reason: FinishReason::Stop,
                    raw_finish_reason: Some("stop".to_string()),
                }],
                usage: Usage::default(),
                replay_state: Vec::new(),
                raw: None,
            })
        }
    }
}

#[tokio::test]
async fn second_request_replays_tool_call_and_result_without_loss() {
    let dispatcher = Dispatcher::new();
    let mailbox = AgentMailbox::in_memory(dispatcher.publisher());
    let model = Arc::new(ScriptedModel::new());
    let scope = EventScope::new(AgentStateId::new(), RunId::new());

    dispatcher.subscribe::<ContextEvent, _>(AgentActor::new(mailbox.clone()));
    dispatcher
        .subscribe::<LLMRequest, _>(LLMNode::with_model(dispatcher.publisher(), model.clone()));
    dispatcher.subscribe::<ToolCallRequest, _>(ToolNode::new(dispatcher.publisher()));

    dispatcher
        .publish(EventEnvelope::new(
            scope,
            ContextEvent::UserInput(UserInput {
                input: "hi".to_string(),
            }),
        ))
        .await
        .unwrap();
    dispatcher.flush().await;

    {
        let calls = model.calls.lock().unwrap();
        assert_eq!(calls.len(), 2, "agent loop must issue a second request");

        let second_input = &calls[1].input;
        assert_eq!(second_input.len(), 3);
        assert!(matches!(second_input[0], ContextItem::UserMessage(_)));

        let call = second_input[1]
            .as_tool_call()
            .expect("tool call must be replayed");
        assert_eq!(call.call_id.as_str(), "call_1");
        assert_eq!(call.raw_arguments.as_deref(), Some("{\"text\":\"hi\"}"));

        let result = second_input[2]
            .as_tool_result()
            .expect("tool result must be replayed");
        assert_eq!(result.call_id, call.call_id);
    }

    let state = mailbox
        .state(scope.state_id)
        .await
        .unwrap()
        .expect("state saved");
    assert_eq!(state.context.len(), 4);
    assert!(state.context[1].as_tool_call().is_some());
    assert!(state.context[2].as_tool_result().is_some());

    let ContextItem::AssistantMessage(message) = &state.context[3] else {
        panic!("expected final assistant message");
    };
    assert_eq!(
        message.parts[0],
        theta::domain::llm::ContentBlock::text("done")
    );
}

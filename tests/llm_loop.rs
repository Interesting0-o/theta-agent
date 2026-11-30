use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use genai::ModelIden;
use genai::adapter::AdapterKind;
use genai::chat::{
    ChatRequest, ChatResponse, ChatRole, ContentPart, MessageContent, StopReason, ToolCall, Usage,
};
use serde_json::json;
use theta::core::dispatcher::Dispatcher;
use theta::domain::agent::events::{ContextEvent, LLMRequest, ToolCallRequest, UserInput};
use theta::domain::event::{EventEnvelope, EventScope};
use theta::domain::id::{AgentStateId, RunId};
use theta::domain::llm::ChatModel;
use theta::nodes::agent_actor::AgentActor;
use theta::nodes::llm_node::LLMNode;
use theta::nodes::tool_node::ToolNode;
use theta::service::mailbox::AgentMailbox;

struct ScriptedModel {
    calls: Mutex<Vec<ChatRequest>>,
}

impl ScriptedModel {
    fn new() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
        }
    }
}

#[async_trait]
impl ChatModel for ScriptedModel {
    async fn complete(&self, request: ChatRequest) -> genai::Result<ChatResponse> {
        let mut calls = self.calls.lock().unwrap();
        calls.push(request);
        let turn = calls.len();

        let content = if turn == 1 {
            MessageContent::from_parts(vec![ContentPart::ToolCall(ToolCall {
                call_id: "call_1".to_string(),
                fn_name: "echo".to_string(),
                fn_arguments: json!({ "text": "hi" }),
                thought_signatures: None,
            })])
        } else {
            MessageContent::from_text("done")
        };
        let stop_reason = if turn == 1 {
            StopReason::ToolCall("tool_calls".to_string())
        } else {
            StopReason::Completed("stop".to_string())
        };

        Ok(ChatResponse {
            content,
            reasoning_content: None,
            model_iden: ModelIden::new(AdapterKind::OpenAI, "test-model"),
            provider_model_iden: ModelIden::new(AdapterKind::OpenAI, "test-model"),
            stop_reason: Some(stop_reason),
            usage: Usage::default(),
            captured_raw_body: None,
            response_id: Some(format!("resp_{turn}")),
        })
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

        let second_input = &calls[1];
        assert_eq!(second_input.messages.len(), 3);
        assert_eq!(second_input.messages[0].role, ChatRole::User);

        let call = second_input.messages[1]
            .content
            .tool_calls()
            .into_iter()
            .next()
            .expect("tool call must be replayed");
        assert_eq!(call.call_id, "call_1");
        assert_eq!(call.fn_arguments, json!({ "text": "hi" }));

        assert_eq!(second_input.messages[2].role, ChatRole::Tool);
        let result = second_input.messages[2]
            .content
            .tool_responses()
            .into_iter()
            .next()
            .expect("tool result must be replayed");
        assert_eq!(result.call_id, call.call_id);
    }

    let state = mailbox
        .state(scope.state_id)
        .await
        .unwrap()
        .expect("state saved");
    assert_eq!(state.context.len(), 4);
    assert_eq!(state.context[1].content.tool_calls()[0].call_id, "call_1");
    assert_eq!(
        state.context[2].content.tool_responses()[0].call_id,
        "call_1"
    );
    assert_eq!(state.context[3].content.texts(), vec!["done"]);
}

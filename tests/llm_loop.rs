mod common;

use std::sync::Arc;

use common::{MockServer, llm_config, text_response, tool_call_response};
use theta::application::agent_actor::AgentActor;
use theta::application::handlers::llm_request::LlmRequestHandler;
use theta::application::handlers::tool_call::ToolCallHandler;
use theta::bootstrap;
use theta::domain::events::agent::{ContextEvent, LLMRequest, ToolCallRequest, UserInput};
use theta::messaging::{AgentStateId, EventEnvelope, EventScope, RunId, SubscriberId};
use theta::runtime::Dispatcher;
use theta::service::llm::LlmService;

#[tokio::test]
async fn second_request_replays_tool_call_and_result_without_loss() {
    let dispatcher = Dispatcher::default();
    let mailbox = bootstrap::in_memory_mailbox(dispatcher.publisher());
    let scope = EventScope::new(AgentStateId::new(), RunId::new());

    let server = MockServer::start(vec![
        tool_call_response("call_1", "echo", r#"{"text":"hi"}"#),
        text_response("done"),
    ]);
    let llm = LlmService::with_config(llm_config(server.base_url())).unwrap();

    dispatcher.subscribe::<ContextEvent, _>(
        SubscriberId::new("test.agent_actor"),
        AgentActor::new(mailbox.clone()),
    );
    dispatcher.subscribe::<LLMRequest, _>(
        SubscriberId::new("test.llm_handler"),
        LlmRequestHandler::new(Arc::new(dispatcher.publisher()), Arc::new(llm)),
    );
    dispatcher.subscribe::<ToolCallRequest, _>(
        SubscriberId::new("test.tool_handler"),
        ToolCallHandler::new(Arc::new(dispatcher.publisher())),
    );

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

    let requests = server.requests();
    assert_eq!(requests.len(), 2, "agent loop must issue a second request");

    let second_input = &requests[1];
    let messages = second_input["messages"].as_array().expect("messages array");
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[0]["role"], "user");

    let tool_calls = messages[1]["tool_calls"]
        .as_array()
        .expect("tool calls must be replayed");
    let call = &tool_calls[0];
    assert_eq!(call["id"], "call_1");
    assert_eq!(call["function"]["name"], "echo");
    assert_eq!(
        call["function"]["arguments"].as_str(),
        Some(r#"{"text":"hi"}"#)
    );

    assert_eq!(messages[2]["role"], "tool");
    assert_eq!(messages[2]["tool_call_id"], "call_1");

    let state = mailbox
        .state(scope.state_id)
        .await
        .unwrap()
        .expect("state saved");
    assert_eq!(state.context().len(), 4);
    assert_eq!(state.context()[1].tool_calls()[0].call_id(), "call_1");
    assert_eq!(state.context()[2].tool_results()[0].call_id(), "call_1");
    assert_eq!(state.context()[3].texts(), vec!["done"]);
}

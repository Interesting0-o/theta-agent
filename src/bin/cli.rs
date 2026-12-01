use std::sync::Arc;

use theta::adapters::input::stdin::StdinProducer;
use theta::adapters::output::print::PrintOutput;
use theta::application::agent_actor::AgentActor;
use theta::application::handlers::llm_request::LlmRequestHandler;
use theta::application::handlers::tool_call::ToolCallHandler;
use theta::bootstrap;
use theta::domain::events::agent::{ContextEvent, LLMRequest, ToolCallRequest};
use theta::messaging::{AgentStateId, EventScope, RunId};
use theta::service::llm::LlmService;

#[tokio::main]
async fn main() {
    let dispatcher = bootstrap::dispatcher();
    let mailbox = bootstrap::in_memory_mailbox(dispatcher.publisher());
    let actor = Arc::new(AgentActor::new(mailbox));
    let llm = match LlmService::new() {
        Ok(llm) => llm,
        Err(error) => {
            eprintln!("failed to initialize LLM service: {error}");
            return;
        }
    };

    dispatcher.subscribe::<ContextEvent, _>(Arc::clone(&actor));
    dispatcher.subscribe::<LLMRequest, _>(LlmRequestHandler::new(
        Arc::new(dispatcher.publisher()),
        llm,
    ));
    dispatcher.subscribe::<ContextEvent, _>(PrintOutput::new());
    dispatcher
        .subscribe::<ToolCallRequest, _>(ToolCallHandler::new(Arc::new(dispatcher.publisher())));

    let scope = EventScope::new(AgentStateId::new(), RunId::new());
    let producer = StdinProducer::new(scope);

    match dispatcher.run(producer).await {
        Ok(Ok(report)) => eprintln!(
            "done: events={}, delivered={}, dead_lettered={}",
            report.events, report.delivered, report.dead_lettered
        ),
        Ok(Err(error)) => eprintln!("event loop failed: {error}"),
        Err(error) => eprintln!("event loop task failed: {error}"),
    }

    for letter in dispatcher.dead_letters().drain() {
        eprintln!(
            "dead letter: event={}, consumer={}, error={}",
            letter.event_name, letter.consumer, letter.error
        );
    }
}

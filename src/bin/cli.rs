use theta::adapters::input::stdin::StdinProducer;
use theta::app::App;
use theta::messaging::{AgentStateId, EventScope, RunId};

#[tokio::main]
async fn main() {
    let app = match App::start() {
        Ok(app) => app,
        Err(error) => {
            eprintln!("failed to initialize LLM service: {error}");
            return;
        }
    };

    let scope = EventScope::new(AgentStateId::new(), RunId::new());
    let producer = StdinProducer::new(scope);

    match app.run(producer).await {
        Ok(report) => eprintln!(
            "done: events={}, delivered={}, dead_lettered={}",
            report.events, report.delivered, report.dead_lettered
        ),
        Err(error) => eprintln!("event loop failed: {error}"),
    }

    for letter in app.dispatcher().dead_letters().drain() {
        eprintln!(
            "dead letter: event={}, consumer={}, error={}",
            letter.event_name, letter.subscriber, letter.error
        );
    }

    let report = app.shutdown().await;
    for panic in report.panics {
        eprintln!(
            "background task panicked: name={}, error={}",
            panic.name, panic.message
        );
    }
}

use theta::core::dispatcher::Dispatcher;
use theta::domain::agent::state::AgentState;
use theta::domain::id::AgentStateId;
use theta::domain::llm::{ContentBlock, ContextItem, UserMessage};
use theta::service::mailbox::{AgentMailbox, StateTransition};

fn user_text(item: &ContextItem) -> &str {
    let ContextItem::UserMessage(message) = item else {
        panic!("expected user message");
    };
    match message.parts.as_slice() {
        [ContentBlock::Text { text, .. }] => text,
        _ => panic!("expected one text part"),
    }
}

#[tokio::test]
async fn concurrent_operations_on_same_state_are_serialized() {
    let dispatcher = Dispatcher::new();
    let mailbox = AgentMailbox::in_memory(dispatcher.publisher());
    let state_id = AgentStateId::new();

    let first = mailbox.execute(state_id, move |current| {
        let mut state = current
            .cloned()
            .unwrap_or_else(|| AgentState::new(state_id));
        state
            .context
            .push(ContextItem::UserMessage(UserMessage::text("first")));
        Ok(StateTransition::new(state))
    });
    let second = mailbox.execute(state_id, move |current| {
        let mut state = current
            .cloned()
            .unwrap_or_else(|| AgentState::new(state_id));
        state
            .context
            .push(ContextItem::UserMessage(UserMessage::text("second")));
        Ok(StateTransition::new(state))
    });

    let (first, second) = tokio::join!(first, second);
    first.unwrap();
    second.unwrap();

    let state = mailbox.state(state_id).await.unwrap().expect("state saved");
    assert_eq!(state.context.len(), 2);
    let contents: Vec<&str> = state
        .context
        .iter()
        .map(|item| {
            let ContextItem::UserMessage(message) = item else {
                panic!("expected user message");
            };
            match message.parts.as_slice() {
                [ContentBlock::Text { text, .. }] => text.as_str(),
                _ => panic!("expected one text part"),
            }
        })
        .collect();
    assert!(contents.contains(&"first"));
    assert!(contents.contains(&"second"));
}

#[tokio::test]
async fn different_states_use_independent_mailboxes() {
    let dispatcher = Dispatcher::new();
    let mailbox = AgentMailbox::in_memory(dispatcher.publisher());
    let first_state = AgentStateId::new();
    let second_state = AgentStateId::new();

    let first = mailbox.execute(first_state, move |current| {
        let mut state = current
            .cloned()
            .unwrap_or_else(|| AgentState::new(first_state));
        state
            .context
            .push(ContextItem::UserMessage(UserMessage::text("first")));
        Ok(StateTransition::new(state))
    });
    let second = mailbox.execute(second_state, move |current| {
        let mut state = current
            .cloned()
            .unwrap_or_else(|| AgentState::new(second_state));
        state
            .context
            .push(ContextItem::UserMessage(UserMessage::text("second")));
        Ok(StateTransition::new(state))
    });

    let (first, second) = tokio::join!(first, second);
    first.unwrap();
    second.unwrap();

    let first = mailbox
        .state(first_state)
        .await
        .unwrap()
        .expect("first state saved");
    let second = mailbox
        .state(second_state)
        .await
        .unwrap()
        .expect("second state saved");
    assert_eq!(first.context.len(), 1);
    assert_eq!(user_text(&first.context[0]), "first");
    assert_eq!(second.context.len(), 1);
    assert_eq!(user_text(&second.context[0]), "second");
}

#[tokio::test]
async fn failed_operation_does_not_commit_state() {
    let dispatcher = Dispatcher::new();
    let mailbox = AgentMailbox::in_memory(dispatcher.publisher());
    let state_id = AgentStateId::new();

    mailbox.create_state(state_id).await.unwrap();

    let result = mailbox
        .execute(state_id, |_| Err("reject this transition".into()))
        .await;
    assert!(result.is_err());

    let state = mailbox.state(state_id).await.unwrap().expect("state saved");
    assert!(state.context.is_empty());
}

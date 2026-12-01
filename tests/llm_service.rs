mod common;

use common::{MockServer, llm_config, text_response};
use genai::chat::{ChatMessage, ChatRequest, ToolResponse};
use theta::service::llm::{LlmService, LlmServiceError};

#[tokio::test]
async fn valid_request_is_validated_then_forwarded() {
    let server = MockServer::start(vec![text_response("ok")]);
    let service = LlmService::with_config(llm_config(server.base_url())).unwrap();

    let response = service
        .complete(ChatRequest::from_user("hi"))
        .await
        .unwrap();

    assert_eq!(response.content.texts(), vec!["ok"]);
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn invalid_context_is_rejected_before_model_call() {
    let server = MockServer::start(vec![]);
    let service = LlmService::with_config(llm_config(server.base_url())).unwrap();
    let request = ChatRequest::new(vec![ChatMessage::from(ToolResponse::new("missing", "ok"))]);

    let error = service.complete(request).await.unwrap_err();

    assert!(matches!(error, LlmServiceError::InvalidContext(_)));
    assert!(server.requests().is_empty());
}

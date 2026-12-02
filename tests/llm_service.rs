mod common;

use common::{MockServer, llm_config, text_response};
use serde_json::json;
use theta::domain::conversation::{
    ChatRequest, ContentPart, Message, MessageContent, ProviderPart, ToolResult, ToolResultStatus,
};
use theta::infrastructure::genai::ConversionError;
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
    let request = ChatRequest::new(vec![Message::from(ToolResult::new(
        "missing",
        None,
        "ok",
        ToolResultStatus::Success,
    ))]);

    let error = service.complete(request).await.unwrap_err();

    assert!(matches!(error, LlmServiceError::InvalidContext(_)));
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn conversion_error_is_reported_before_model_call() {
    let server = MockServer::start(vec![]);
    let service = LlmService::with_config(llm_config(server.base_url())).unwrap();
    let request = ChatRequest::new(vec![Message::user(MessageContent::from_parts(vec![
        ContentPart::Provider(ProviderPart {
            provider: Some("unknown-provider".to_string()),
            model: Some("model".to_string()),
            data: json!({"type": "custom"}),
        }),
    ]))]);

    let error = service.complete(request).await.unwrap_err();

    assert!(matches!(
        error,
        LlmServiceError::Conversion(ConversionError::UnknownProvider(_))
    ));
    assert!(server.requests().is_empty());
}

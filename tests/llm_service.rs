mod common;

use common::{MockServer, llm_config, text_response};
use serde_json::json;
use theta::domain::conversation::{
    ChatRequest, Message, ProviderPart, ToolResult, ToolResultStatus, UserPart,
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

    assert_eq!(response.message.texts(), vec!["ok"]);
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
    let request = ChatRequest::new(vec![Message::user_parts(vec![UserPart::Provider(
        ProviderPart {
            provider: Some("unknown-provider".to_string()),
            model: Some("model".to_string()),
            data: json!({"type": "custom"}),
        },
    )])]);

    let error = service.complete(request).await.unwrap_err();

    assert!(matches!(
        error,
        LlmServiceError::Conversion(ConversionError::UnknownProvider(_))
    ));
    assert!(server.requests().is_empty());
}

#[test]
fn provider_aliases_map_to_supported_adapters() {
    let mut config = llm_config("http://127.0.0.1:1/v1");

    for provider in [
        "",
        "openai-compatible",
        "openai_chat",
        "chat_completions",
        "claude",
        "google",
        "openrouter",
    ] {
        config.provider = provider.to_string();
        assert!(
            LlmService::with_config(config.clone()).is_ok(),
            "provider `{provider}` should be supported"
        );
    }

    config.provider = "unknown".to_string();
    assert!(LlmService::with_config(config).is_err());
}

#[tokio::test]
async fn base_url_is_normalized_for_endpoint_joining() {
    let server = MockServer::start(vec![text_response("ok"), text_response("ok")]);
    let base_url = server.base_url();

    for base_url in [base_url.clone(), format!("{base_url}/")] {
        let service = LlmService::with_config(llm_config(base_url)).unwrap();
        service
            .complete(ChatRequest::from_user("hi"))
            .await
            .unwrap();
    }

    assert_eq!(
        server.paths(),
        vec![
            "/v1/chat/completions".to_string(),
            "/v1/chat/completions".to_string()
        ]
    );
}

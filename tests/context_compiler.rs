use serde_json::json;
use theta::domain::llm::{
    AssistantMessage, ContextItem, ItemMeta, LlmError, ModelRequest, ProviderOpaque, Reasoning,
    ToolCall, ToolChoice, ToolDefinition, ToolResult, UserMessage,
};
use theta::infrastructure::llm::compiler::{AssistantOutputItem, ContextCompiler, LogicalItem};
use theta::infrastructure::llm::validator::ContextValidator;

fn tool_call(id: &str) -> ContextItem {
    ContextItem::ToolCall(ToolCall::new(id, "echo", json!({})))
}

fn tool_result(id: &str) -> ContextItem {
    ContextItem::ToolResult(ToolResult::text(id, "ok"))
}

#[test]
fn compiler_groups_turns_tool_batches_and_opaque_replay() {
    let request = ModelRequest {
        system: Some("be concise".to_string()),
        input: vec![
            ContextItem::UserMessage(UserMessage::text("hi")),
            ContextItem::AssistantMessage(AssistantMessage::text("calling")),
            tool_call("call_1"),
            tool_call("call_2"),
            ContextItem::Reasoning(Reasoning::new()),
            tool_result("call_1"),
            tool_result("call_2"),
            ContextItem::ProviderOpaque(ProviderOpaque {
                meta: ItemMeta::completed(),
                payload: json!({ "opaque": true }),
            }),
            ContextItem::UserMessage(UserMessage::text("next")),
        ],
        tools: vec![ToolDefinition {
            name: "echo".to_string(),
            description: None,
            parameters: json!({ "type": "object" }),
        }],
        tool_choice: ToolChoice::Auto,
    };

    let compiled = ContextCompiler::new().compile(&request).unwrap();

    assert_eq!(compiled.system.as_deref(), Some("be concise"));
    assert_eq!(compiled.tools.len(), 1);
    assert_eq!(compiled.tool_choice, ToolChoice::Auto);
    assert_eq!(compiled.items.len(), 5);

    assert!(matches!(compiled.items[0], LogicalItem::UserMessage(_)));

    let LogicalItem::AssistantOutput(output) = &compiled.items[1] else {
        panic!("expected assistant output group");
    };
    assert_eq!(output.items.len(), 4);
    assert!(matches!(output.items[0], AssistantOutputItem::Message(_)));
    assert!(matches!(output.items[1], AssistantOutputItem::ToolCall(_)));
    assert!(matches!(output.items[2], AssistantOutputItem::ToolCall(_)));
    assert!(matches!(output.items[3], AssistantOutputItem::Reasoning(_)));

    let LogicalItem::ToolResultBatch(results) = &compiled.items[2] else {
        panic!("expected tool result batch");
    };
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].call_id.as_str(), "call_1");
    assert_eq!(results[1].call_id.as_str(), "call_2");

    let LogicalItem::OpaqueReplay(opaques) = &compiled.items[3] else {
        panic!("expected opaque replay group");
    };
    assert_eq!(opaques.len(), 1);

    assert!(matches!(compiled.items[4], LogicalItem::UserMessage(_)));
    assert!(compiled.report.is_empty());
}

#[test]
fn validator_accepts_complete_tool_transaction() {
    let items = vec![
        tool_call("call_1"),
        tool_call("call_2"),
        tool_result("call_1"),
        tool_result("call_2"),
        ContextItem::UserMessage(UserMessage::text("next")),
    ];
    assert!(ContextValidator.validate(&items).is_ok());
}

#[test]
fn validator_rejects_orphan_tool_result() {
    let items = vec![tool_result("missing")];
    let error = ContextValidator.validate(&items).unwrap_err();
    assert!(matches!(error, LlmError::InvalidRequest(_)));
}

#[test]
fn validator_rejects_missing_tool_result() {
    let items = vec![tool_call("call_1")];
    let error = ContextValidator.validate(&items).unwrap_err();
    assert!(matches!(error, LlmError::InvalidRequest(_)));
}

#[test]
fn validator_rejects_new_user_input_while_call_is_pending() {
    let items = vec![
        tool_call("call_1"),
        ContextItem::UserMessage(UserMessage::text("next")),
    ];
    let error = ContextValidator.validate(&items).unwrap_err();
    assert!(matches!(error, LlmError::InvalidRequest(_)));
}

#[test]
fn validator_rejects_duplicate_tool_call_ids() {
    let items = vec![
        tool_call("call_1"),
        tool_result("call_1"),
        tool_call("call_1"),
        tool_result("call_1"),
    ];
    let error = ContextValidator.validate(&items).unwrap_err();
    assert!(matches!(error, LlmError::InvalidRequest(_)));
}

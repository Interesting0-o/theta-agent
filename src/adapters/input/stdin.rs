//! 标准输入适配器：把终端行转换为 `UserInput` 事件。

use std::io::{self, Write};
use std::sync::Arc;

use async_trait::async_trait;

use crate::domain::events::agent::{ContextEvent, UserInput};
use crate::messaging::{BoxError, EventEnvelope, EventScope, Producer};

/// 从 stdin 逐行读取用户输入并转换为事件。
pub struct StdinProducer {
    scope: EventScope,
}

impl StdinProducer {
    /// 为指定作用域创建输入适配器。
    pub fn new(scope: EventScope) -> Self {
        Self { scope }
    }
}

#[async_trait]
impl Producer for StdinProducer {
    async fn next(&mut self) -> Result<Option<Arc<EventEnvelope>>, BoxError> {
        loop {
            let line = tokio::task::spawn_blocking(|| -> io::Result<Option<String>> {
                print!("> ");
                io::stdout().flush()?;
                let mut input = String::new();
                match io::stdin().read_line(&mut input)? {
                    0 => Ok(None),
                    _ => Ok(Some(input)),
                }
            })
            .await??;

            let Some(input) = line else {
                return Ok(None);
            };
            let input = input.trim_end().to_string();
            if input.is_empty() {
                continue;
            }

            return Ok(Some(Arc::new(EventEnvelope::new(
                self.scope,
                ContextEvent::UserInput(UserInput { input }),
            ))));
        }
    }
}

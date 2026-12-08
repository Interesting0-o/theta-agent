//! theta 的异步事件系统。
//!
//! - [`messaging`]：事件、信封、ID、消费者/生产者与发布端口。
//! - [`domain`]：Agent 状态、不变量与具体领域事件。
//! - [`runtime`]：事件投递、背压、死信与统计。
//! - [`service`]：应用服务，提供状态写入 mailbox 与 LLM 校验/调用策略。
//! - [`application`]：用例、状态机与事件处理器。
//! - [`adapters`]：stdin/stdout 等边缘适配器。
//! - [`bootstrap`]：装配层，负责读取配置并构造运行时、服务与基础设施。
//! - [`app`]：应用生命周期、输入驱动与任务关闭。

pub use async_trait::async_trait;

pub mod adapters;
pub mod app;
pub mod application;
pub mod bootstrap;
pub mod config;
pub mod domain;
pub mod infrastructure;
pub mod messaging;
pub mod runtime;
pub mod service;

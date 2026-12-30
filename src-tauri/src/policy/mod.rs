//! PolicyEngine (S4-S7): the single, pure authority on whether a tool call may run.

pub mod engine;
pub mod paths;
pub mod purchase;
pub mod realpath;
pub mod types;

pub use engine::{evaluate_policy, PolicyRequest};
pub use types::{Decision, Target, ToolCategory};

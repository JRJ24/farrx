//! The agent: system prompt, tool-calling loop, budget, kill switch.

pub mod prompt;
pub mod redact;
pub mod runner;
#[cfg(test)]
mod runner_tests;
#[cfg(test)]
mod testing;
pub mod untrusted;

pub use runner::{AgentRunner, RunnerDeps, StartedTask};

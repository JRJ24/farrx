//! The agent: system prompt, tool-calling loop, budget, kill switch.

#[cfg(test)]
mod e2e_tests;
#[cfg(all(test, windows))]
mod e2e_web_tests;
pub mod prompt;
pub mod redact;
pub mod runner;
#[cfg(test)]
mod runner_tests;
#[cfg(test)]
pub(crate) mod testing;
pub mod untrusted;

pub use runner::{AgentRunner, RunnerDeps, StartedTask, TaskOutcome};

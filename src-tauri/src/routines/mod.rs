//! Routines (S23): saved tasks that run on a schedule through the same AgentRunner,
//! so they get the same policy, confirmations and limits as a chat task.
//!
//! Time model: every schedule and timestamp here is **local wall-clock time**
//! (`chrono::Local`) stored without an offset. Daylight saving: an hour that does
//! not exist (spring forward) is skipped, so a routine set inside it is marked
//! "perdida" that day; a repeated hour (fall back) runs once.

pub mod autostart;
pub mod notify;
pub mod schedule;
pub mod scheduler;
pub mod service;

pub use schedule::Schedule;
pub use scheduler::Scheduler;
pub use service::{Clock, RoutineInput, RoutineService, SystemClock};

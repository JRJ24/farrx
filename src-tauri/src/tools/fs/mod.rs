//! File tools (Phase 2, T6). Every path goes through `policy::realpath` in `prepare()`;
//! the resolved paths are both the policy targets and the only paths `execute()` uses.
//! Confirmation, audit and policy are the runner's job and are not duplicated here.

mod common;
mod delete;
mod mv;
mod read;
mod write;

#[cfg(all(test, windows))]
mod tests;

use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::Value;

use super::{Prepared, Tool, ToolCtx, ToolRegistry, ToolResult};
use crate::policy::ToolCategory;
use crate::types::RiskLevel;

type PrepareFn = fn(&Value) -> Result<Prepared, String>;
type RunFn = for<'a> fn(&'a Prepared, &'a ToolCtx) -> BoxFuture<'a, ToolResult>;

/// A file tool described by data: name, level and the prepare/run functions.
pub(crate) struct FsTool {
    pub name: &'static str,
    pub description: &'static str,
    pub level: RiskLevel,
    pub untrusted: bool,
    pub schema: fn() -> Value,
    pub prepare: PrepareFn,
    pub run: RunFn,
}

impl Tool for FsTool {
    fn name(&self) -> &str {
        self.name
    }
    fn description(&self) -> &str {
        self.description
    }
    fn level(&self) -> RiskLevel {
        self.level
    }
    fn category(&self) -> ToolCategory {
        ToolCategory::Fs
    }
    fn untrusted_output(&self) -> bool {
        self.untrusted
    }
    fn json_schema(&self) -> Value {
        (self.schema)()
    }
    fn prepare(&self, input: &Value) -> Result<Prepared, String> {
        (self.prepare)(input)
    }
    fn execute<'a>(
        &'a self,
        prepared: &'a Prepared,
        ctx: &'a ToolCtx,
    ) -> BoxFuture<'a, ToolResult> {
        (self.run)(prepared, ctx)
    }
}

/// All file tools.
pub fn all() -> Vec<Arc<dyn Tool>> {
    let mut v: Vec<Arc<dyn Tool>> = Vec::new();
    for t in read::tools()
        .into_iter()
        .chain(write::tools())
        .chain(mv::tools())
        .chain(delete::tools())
    {
        v.push(Arc::new(t));
    }
    v
}

/// Registers all file tools.
pub fn register(registry: &mut ToolRegistry) -> Result<(), String> {
    for t in all() {
        registry.register(t)?;
    }
    Ok(())
}

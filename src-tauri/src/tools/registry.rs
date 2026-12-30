use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use futures_util::future::BoxFuture;
use regex::Regex;
use tokio_util::sync::CancellationToken;

use super::Tool;
use crate::llm::LlmToolSpec;

fn name_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-z][a-z0-9_]{1,63}$").expect("tool name regex"))
}

/// A provider of tools that appear and disappear while the app runs (connectors, S20).
/// It is asked once per task (see [`ToolRegistry::snapshot`]).
pub trait ToolSource: Send + Sync {
    fn tools<'a>(&'a self, cancel: &'a CancellationToken) -> BoxFuture<'a, Vec<Arc<dyn Tool>>>;
}

/// Holds the tools the agent may use. Unknown tool names never execute.
#[derive(Default)]
pub struct ToolRegistry {
    tools: BTreeMap<String, Arc<dyn Tool>>,
    sources: Vec<Arc<dyn ToolSource>>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, tool: Arc<dyn Tool>) -> Result<(), String> {
        let name = tool.name().to_string();
        if !name_re().is_match(&name) {
            return Err(format!("Nombre de herramienta inválido: {name}"));
        }
        if self.tools.contains_key(&name) {
            return Err(format!("Herramienta duplicada: {name}"));
        }
        self.tools.insert(name, tool);
        Ok(())
    }

    pub fn add_source(&mut self, source: Arc<dyn ToolSource>) {
        self.sources.push(source);
    }

    /// The registry for ONE task: the fixed tools plus what every source offers right now.
    /// Dynamic tools never replace a built-in one, and invalid or duplicate names are dropped.
    pub async fn snapshot(&self, cancel: &CancellationToken) -> ToolRegistry {
        let mut snap = ToolRegistry {
            tools: self.tools.clone(),
            sources: Vec::new(),
        };
        for source in &self.sources {
            for tool in source.tools(cancel).await {
                let _ = snap.register(tool);
            }
        }
        snap
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.get(name).cloned()
    }

    pub fn specs(&self) -> Vec<LlmToolSpec> {
        self.tools
            .values()
            .map(|t| LlmToolSpec {
                name: t.name().to_string(),
                description: t.description().to_string(),
                input_schema: t.json_schema(),
            })
            .collect()
    }

    /// Registry with the Phase 1 tools (plan and questions only; no PC/web access yet).
    pub fn with_agent_tools() -> Self {
        let mut r = Self::new();
        for t in super::agent_tools::all() {
            r.register(t).expect("built-in tools are valid");
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::agent_tools;

    #[test]
    fn registers_phase_one_tools_with_specs() {
        let r = ToolRegistry::with_agent_tools();
        let names: Vec<_> = r.specs().into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["ask_user", "plan_set", "plan_update"]);
        assert!(r.get("plan_set").is_some());
    }

    struct FixedSource(std::sync::Mutex<Vec<Arc<dyn Tool>>>);
    impl ToolSource for FixedSource {
        fn tools<'a>(&'a self, _: &'a CancellationToken) -> BoxFuture<'a, Vec<Arc<dyn Tool>>> {
            let tools = self.0.lock().unwrap().clone();
            Box::pin(async move { tools })
        }
    }

    #[tokio::test]
    async fn snapshot_follows_the_source_without_changing_built_ins() {
        let dynamic = crate::tools::agent_tools::named_for_test("mcp_demo_echo");
        let clash = crate::tools::agent_tools::named_for_test("plan_set");
        let source = Arc::new(FixedSource(std::sync::Mutex::new(vec![
            dynamic.clone(),
            clash,
        ])));
        let mut r = ToolRegistry::with_agent_tools();
        r.add_source(source.clone());
        let cancel = CancellationToken::new();
        let first = r.snapshot(&cancel).await;
        assert!(first.get("mcp_demo_echo").is_some());
        assert_eq!(first.specs().len(), 4, "built-ins untouched, clash dropped");
        // The base registry itself never gains dynamic tools.
        assert!(r.get("mcp_demo_echo").is_none());
        // Tools disappear from the next snapshot when the source stops offering them.
        source.0.lock().unwrap().clear();
        let second = r.snapshot(&cancel).await;
        assert!(second.get("mcp_demo_echo").is_none());
        assert!(
            first.get("mcp_demo_echo").is_some(),
            "old snapshot is stable"
        );
    }

    #[test]
    fn unknown_names_are_not_found() {
        assert!(ToolRegistry::with_agent_tools().get("fs_delete").is_none());
    }

    #[test]
    fn rejects_duplicates_and_invalid_names() {
        let mut r = ToolRegistry::new();
        let tools = agent_tools::all();
        r.register(tools[0].clone()).unwrap();
        assert!(r
            .register(tools[0].clone())
            .unwrap_err()
            .contains("duplicada"));
        let bad = crate::tools::agent_tools::named_for_test("Bad-Name");
        assert!(r.register(bad).unwrap_err().contains("inválido"));
    }
}

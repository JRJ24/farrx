use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use regex::Regex;

use super::Tool;
use crate::llm::LlmToolSpec;

fn name_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-z][a-z0-9_]{1,63}$").expect("tool name regex"))
}

/// Holds the tools the agent may use. Unknown tool names never execute.
#[derive(Default)]
pub struct ToolRegistry {
    tools: BTreeMap<String, Arc<dyn Tool>>,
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

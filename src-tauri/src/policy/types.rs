/// Where a tool acts. Every tool must declare all its targets so the PolicyEngine can check them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Path(String),
    App(String),
    Url(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolCategory {
    Agent,
    Fs,
    App,
    Shell,
    System,
    Web,
    Connector,
    Screen,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Confirm { reason: String },
    Deny { reason: String },
}

impl Decision {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Confirm { .. } => "confirm",
            Self::Deny { .. } => "deny",
        }
    }
}

use serde::{Deserialize, Serialize};

/// Who made a change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    /// The person editing the document.
    #[default]
    User,
    /// Kernova's built-in AI assistant.
    Ai,
    /// An external agent connected over MCP.
    Mcp,
    /// Kernova itself, such as a migration or an automatic fix.
    System,
}

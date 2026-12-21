//! Kernova's MCP server: tools that let an AI agent read and edit the
//! document open in the Kernova window, or, where no window is open, a
//! document of its own that it opens and saves itself (headless).
//!
//! Agents start `kernova mcp`, which speaks MCP over standard input and
//! output ([`serve_stdio`]). It holds no document itself: it relays each tool
//! call to the running Kernova window over a local socket ([`relay`]), and
//! the window answers it against its open document with [`tools::prepare`].
//! Edits go through the window's editor with [`Origin::Mcp`], so the person
//! sees them at once and can undo each one.
//!
//! ```text
//! agent ──stdio──▶ kernova mcp ──local socket──▶ Kernova window ──▶ Editor
//!                       └──▶ headless document ◀──▶ .knd / .docx / .md files
//! ```
//!
//! [`Origin::Mcp`]: kernova_document::Origin::Mcp

mod headless;
pub mod relay;
pub mod setup;
mod stdio;
pub mod tools;

pub use stdio::serve_stdio;

//! Kernova's MCP server: tools that let an AI agent read and edit the
//! documents, workbooks and presentations open in Kernova's windows, or,
//! where no window is open, files of its own that it opens and saves itself
//! (headless).
//!
//! Agents start `kernova mcp`, which speaks MCP over standard input and
//! output ([`serve_stdio`]). It holds no file itself: it relays each tool
//! call to the running Kernova window over a local socket ([`relay`]), and
//! the window answers it against its open file with [`tools::prepare`].
//! Edits go through the window's editor with [`Origin::Mcp`], so the person
//! sees them at once and can undo each one.
//!
//! ```text
//! agent ──stdio──▶ kernova mcp ──local socket──▶ Kernova window ──▶ Editor
//!                       └──▶ headless files ◀──▶ .knd, .xlsx, .pptx … on disk
//! ```
//!
//! [`Origin::Mcp`]: kernova_document::Origin::Mcp

pub mod agent;
mod headless;
pub mod relay;
pub mod setup;
mod stdio;
pub mod tools;

pub use stdio::serve_stdio;

//! mb-devtools: a local hub that stores app debug events as JSONL, plus the
//! CLI and MCP server that read them.

pub mod cli;
pub mod hub;
pub mod mcp;
pub mod query;
pub mod store;

//! An MCP server whose tools are the project editor's and the job
//! services' operations, generated from their OpenAPI documents. See
//! `book/src/design/mcp-service.md`.

pub mod backend;
pub mod bridge;
pub mod jobs;
pub mod resources;
pub mod tools;

#[cfg(test)]
mod tests;

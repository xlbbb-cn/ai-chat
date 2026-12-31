//! IPC command layer.
//!
//! Every Tauri command lives here and does nothing but forward to the owning
//! domain module. The command names are the frontend contract (`src/api.ts`);
//! the implementations stay next to their business logic.

pub(crate) mod agents;
pub(crate) mod app;
pub(crate) mod asr;
pub(crate) mod chat;
pub(crate) mod config;
pub(crate) mod evolution;
pub(crate) mod figures;
pub(crate) mod history;
pub(crate) mod import;
pub(crate) mod mcp;
pub(crate) mod notify;
pub(crate) mod off_ui;
pub(crate) mod open_target;
pub(crate) mod plan;
pub(crate) mod plugins;
pub(crate) mod plugins_config;
pub(crate) mod research;
pub(crate) mod security;
pub(crate) mod skills;
pub(crate) mod tools;
pub(crate) mod update;
pub(crate) mod workspace;
pub(crate) mod voice_input;

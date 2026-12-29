//! From a project to finished files: speech, mixing, external engines, rendering and encoding.
pub mod blender;
pub mod engine;
pub mod ffmpeg;
pub mod gen;
pub mod mix;
pub mod render;
pub mod speech;
pub mod subs;
pub mod tools;
pub mod web;

use serde::Serialize;

/// Progress reported while preparing and rendering.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "event", rename_all = "camelCase")]
pub enum Event {
    Stage { message: String },
    Progress { done: u64, total: u64, cached: u64 },
    Warning { message: String },
}
pub type Log<'a> = &'a (dyn Fn(Event) + Sync);
pub fn quiet(_: Event) {}
pub fn stage(log: Log, m: impl Into<String>) {
    log(Event::Stage { message: m.into() })
}
pub fn warn(log: Log, m: impl Into<String>) {
    log(Event::Warning { message: m.into() })
}

//! `pill-node` as a library: every part of the node, for its program
//! (`main.rs`) and for tests that drive it in process.
//!
//! - `engine`: every call into the engine. Nothing else names it.
//! - `entries`: the engine's two streams merged into one numbered list.
//! - `store`: what is kept on disk until the hub acknowledges it.
//! - `threads`: one task for each live thread; state, quiet turns, context.
//! - `helpers`: threads an agent wants to start, waiting for the hub's leave.
//! - `lifeline`: a managed node's stop when the hub that started it is gone.
//! - `link`: the connection to the hub.
//! - `drive`: doing what the hub's frames ask.
//! - `asks`: an answer names an option; one that fits none is refused.
//! - `stop`: ending what a stopped turn started.
//! - `stop_watchdog`: the node's stop held to a deadline on a thread of its own (DUR-1).
//! - `tools`: the hub's commands, offered to a thread's harness as tools.
//! - `settings`: what is written for a harness before a run.
//! - `harness_tools`: the node's MCP servers and skills, where each harness
//!   reads them, and where the node may write at all.
//! - `process`: the open-file limit, and processes a crash left behind.
//! - `sessions`: folders of past sessions, their index, and continuing one.
//! - `past`: reading one past session file.
//! - `protobuf`: protocol buffers read with no schema, for sessions kept as them.
//! - `usage`: usage read from harnesses' own transcripts, for the hub.
//! - `run_usage`: usage of the node's own runs the gateway never sees.
//! - `watch`: noticing which files in a folder changed.
//! - `setup`: the harnesses on this machine, and installing one.
//! - `harness_install`: `pill-node install-harness`, the shipped CLI
//!   harnesses installed at their pinned, digest-checked builds.
//! - `shims`: processes run under `pill-shim`, which outlive the node.
//! - `update`: the node's verified update of itself, and its rollback.
//! - `vm`: the Isolated VM: one microVM per isolated thread.
//! - `sandbox_pack`: `pill-node sandbox-pack`, a folder's files packed for a
//!   sandbox without following a link.
//! - `sandbox_server`: `pill-node sandbox-server`, the node in a cloud thread
//!   sandbox, which its hub dials.
//! - `gateway_tunnel`: a sandbox server's loopback gateway, carried to the
//!   hub's gateway over the hub's connection.
//! - `gateway_proxy`: a paired node's loopback proxy to a hub gateway
//!   reached over plain `http://` at a non-loopback address.
//! - `mcp_http`: `pill-node mcp-http` (the address in `PILL_MCP_HTTP_URL`), stdio to an MCP server over HTTP.
//! - `mcp_escaped`: `pill-node mcp-escaped <command>`, a stdio MCP server
//!   started for a harness that reads its errors as a format string.
//! - `connections`: a connection's CLI, MCP server or reader, checked on
//!   this machine for the hub.
//! - `integrations`: an integration this machine keeps, run for a thread
//!   elsewhere (argument vectors only, each profile in its own `HOME`), and
//!   the live steps of an extension's setup.
//! - `integration_egress`: what a call from elsewhere reaches on the network
//!   (a per-run proxy to its manifest's hosts alone, the OS denying the rest)
//!   and what programs it may run.
//! - `data_walls`: Pill's own data kept by the OS from the readers and health
//!   probes the node starts.
//! - `staging`: a turn's files the hub keeps, copied onto this machine.
//! - `routines`: routines' scripts: supervised watchers, one-shot gates and
//!   script actions, each in a process group of its own.
//! - `file_write`: files saved back crash-safe for the hub, and the node's
//!   history of what each save replaced.
//! - `coalition`: on macOS, agents started by launchd workers in coalitions
//!   of their own (`pill-node coalition-worker`), not in the node's.
//! - `systemd_scope`: on Linux, a thread's run, and a job, started in a
//!   systemd scope of its own where the node runs as a service, so what it
//!   leaves running outlives a restart of the node's unit.

pub mod action_label;
pub mod antigravity_ccpa_proxy;
pub mod ask;
pub mod asks;
pub mod brand;
pub mod checkpoints;
pub(crate) mod claude_state;
pub mod clipboard;
pub mod coalition;
pub mod codex_security_scan;
pub mod connections;
pub mod cua;
pub mod data_walls;
pub mod diagnostics;
pub mod drive;
pub mod engine;
pub mod entries;
pub mod file_write;
pub mod files;
pub mod folders;
pub mod fs_probe;
pub mod gateway_proxy;
pub mod gateway_tunnel;
pub mod git;
pub mod git_handoff;
pub mod grants;
pub mod handoff;
pub mod harness_install;
pub mod harness_models;
pub mod harness_tools;
pub mod harness_updates;
#[cfg(test)]
mod held_store;
pub mod helpers;
pub(crate) mod holds;
pub mod host_probes;
pub mod integration_egress;
pub mod integrations;
pub mod jobs;
pub mod lazy_tools;
pub mod lifeline;
pub mod link;
pub mod mcp_escaped;
pub mod mcp_host;
pub mod mcp_http;
pub mod mcp_proxy;
pub mod node;
pub mod node_runtime;
pub mod oauth_capture;
pub mod os_alerts;
pub mod page_action;
pub mod past;
pub mod process;
pub mod protobuf;
pub mod readers;
pub mod responsible;
pub mod retention;
pub mod routines;
pub mod row_hint;
pub mod run_usage;
#[cfg(unix)]
pub mod sandbox_pack;
pub mod sandbox_server;
pub mod session_roots;
pub mod sessions;
pub mod settings;
pub mod setup;
pub mod shims;
pub mod signin;
pub mod skill_sync;
pub mod spotlight;
pub mod staging;
pub mod stderr_log;
pub mod stdio_log;
pub mod stop;
pub mod stop_watchdog;
pub mod store;
pub mod systemd_scope;
pub(crate) mod tasks;
pub mod telemetry;
pub mod terminals;
pub mod threads;
pub mod tool_keys;
pub mod tools;
pub mod update;
pub mod usage;
pub mod vault_fill;
pub mod vault_sync;
pub mod vm;
pub mod watch;
pub mod watchdog;
#[cfg(test)]
pub(crate) mod test_files;
#[cfg(test)]
pub(crate) mod test_log;

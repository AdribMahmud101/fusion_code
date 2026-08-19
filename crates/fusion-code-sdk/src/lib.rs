//! Rust SDK for the fusion_code harness.
//!
//! The API crate (`fusion-code-harness-api`) defines the wire protocol. This crate
//! is what you actually build a client with: connect, drive sessions, stream
//! events, and get told why the connection died in a sentence a user can act
//! on.
//!
//! It is the Rust counterpart of `sdk/typescript`, and deliberately mirrors it
//! capability for capability. Desktop2 is built on this crate rather than on
//! the raw protocol, so the SDK's design is exercised by a real, shipping
//! client every day rather than only by its own examples.
//!
//! ```no_run
//! use fusion_code_sdk::{ConnectOptions, Fusion_codeClient, RunOptions};
//!
//! let client = Fusion_codeClient::connect(ConnectOptions::default())?;
//! let session = client.create_session(None)?;
//! let turn = client.run(&session.session_id, "what is 2 + 2?", RunOptions::default())?;
//! println!("{}", turn.text);
//! # Ok::<(), fusion_code_sdk::Error>(())
//! ```

mod client;
mod diagnostics;
mod errors;
mod launch;
mod structured;

#[cfg(test)]
#[path = "sdk_tests/parity.rs"]
mod parity_tests;

pub use client::{
    ConnectOptions, EventStream, FileContent, FileStatus, GlobalEventStream, GlobalEventsOptions,
    Fusion_codeClient, RunOptions, RuntimeInfo, SearchTextOptions, ToolCall, Transport, TurnResult,
    UnixTransport, Usage,
};
pub use diagnostics::{SocketState, Stage, describe_disconnect, explain, human_duration};
pub use errors::{Error, ErrorKind, Result};
pub use launch::{
    LaunchOptions, LaunchedInstance, ensure_runtime, inherit_credentials, launch_instance,
    socket_accepts, user_app_config_dir, user_fusion_code_home, wait_for_socket,
};
pub use structured::{
    RunStructuredError, RunStructuredOptions, StructuredEventCallback, StructuredOutputAttempt,
    StructuredOutputError, StructuredOutputSchema, StructuredSchemaError, StructuredTurnResult,
    StructuredValidationIssue,
};

/// The protocol types, re-exported so a client needs one dependency, not two.
pub use fusion_code_harness_api as api;
pub use fusion_code_harness_api::{
    ApiEvent, ApiRequest, HistoryMessage, ModelRouteInfo, PermissionDecision, SessionInfo,
    TextMatch, api_socket_path,
};

//! tell の、UI にも通信にも依存しないロジック。
//!
//! 画面（Slint）・通信・OS の API には依存させない。OS から取る値は呼び出し側（tell-app）で取り、
//! 引数で渡す。

pub mod ai;
pub mod app_dirs;
pub mod debug_store;
pub mod electron_config;
pub mod github;
pub mod language;
pub mod pull_request_history;
pub mod pull_request_list;
pub mod pull_request_priority;
pub mod settings;
pub mod settings_recovery;
pub mod settings_screen;
pub mod snapshot_file;
pub mod update;
pub mod view_state;
pub mod window_state;

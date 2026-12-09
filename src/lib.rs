//! Interactive Slack apps for Laravel Rust, as Bolt builds them: slash commands, the Events API,
//! modals, shortcuts, App Home, a typed Web API client, the OAuth install, and Socket Mode, next to
//! the framework's own `laravel::slack`.
//!
//! [`SlackServiceProvider`] registers one request URL, [`events`], for everything Slack sends, and
//! a [`Slack`] that routes each request to your handlers: [`Slack::command`] by slash command,
//! [`Slack::event`] by event type, [`Slack::view`] by modal, [`Slack::shortcut`] by callback ID,
//! and [`Slack::action`] by action ID. Slack signs each request with `SLACK_SIGNING_SECRET`.
//! Handlers that answer run within Slack's three seconds, and event handlers run on the queue,
//! once per event ID. `slack:socket` feeds the same handlers over Socket Mode.
//!
//! Messages are the framework's [`laravel::slack::Message`], and buttons and menus with a
//! `#[slack::action]` still go to `laravel::slack::interactions`. [`View`] builds modals and Home
//! tabs with the framework's blocks and [`Input`]s, and [`ViewSubmission::validate`] checks a
//! submission with Laravel's validation, whose errors Slack shows under the inputs.
//!
//! [`SlackClient`] calls the Web API through Laravel's HTTP client, so `client::fake()` answers it
//! in tests, and waits out a `429`'s `Retry-After`. With the `database` feature,
//! [`DatabaseTokenStore`] keeps each workspace's bot token for apps installed by OAuth, and each
//! handler's client has the token of the workspace it came from.

mod api;
mod config;
mod error;
mod event;
mod http;
mod interactions;
mod job;
mod models;
mod provider;
mod slack;
mod socket;
mod view;

pub use api::chat::{Posted, Scheduled};
pub use api::client::{AuthTest, SlackClient};
pub use api::conversations::{Conversation, Page};
pub use api::files::{File, Upload, UploadUrl};
pub use api::users::{Profile, User};
pub use config::SlackAppConfig;
pub use error::Error;
pub use event::{
    AppHomeOpened, AppMention, Event, EventType, MemberJoinedChannel, MessageEvent, ReactionAdded,
    ReactionItem,
};
pub use http::endpoint::events;
pub use http::oauth::{Callback, exchange, install, redirect};
pub use interactions::action::BlockAction;
pub use interactions::command::{Command, Reply};
pub use interactions::shortcut::Shortcut;
pub use interactions::submission::{ViewClosed, ViewResponse, ViewSubmission};
#[cfg(feature = "database")]
pub use models::database::DatabaseTokenStore;
pub use models::token::{Installation, TokenStore, Workspace};
pub use provider::SlackServiceProvider;
pub use slack::Slack;
pub use view::{Input, View, ViewInfo};

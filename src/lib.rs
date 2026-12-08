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

mod action;
mod chat;
mod client;
mod command;
mod config;
mod conversations;
#[cfg(feature = "database")]
mod database;
mod endpoint;
mod error;
mod event;
mod files;
mod job;
mod oauth;
mod payload;
mod provider;
mod shortcut;
mod signature;
mod slack;
mod socket;
mod submission;
mod token;
mod users;
mod view;

pub use action::BlockAction;
pub use chat::{Posted, Scheduled};
pub use client::{AuthTest, SlackClient};
pub use command::{Command, Reply};
pub use config::SlackAppConfig;
pub use conversations::{Conversation, Page};
#[cfg(feature = "database")]
pub use database::DatabaseTokenStore;
pub use endpoint::events;
pub use error::Error;
pub use event::{
    AppHomeOpened, AppMention, Event, EventType, MemberJoinedChannel, MessageEvent, ReactionAdded,
    ReactionItem,
};
pub use files::{File, Upload, UploadUrl};
pub use oauth::{Callback, exchange, install, redirect};
pub use provider::SlackServiceProvider;
pub use shortcut::Shortcut;
pub use slack::Slack;
pub use submission::{ViewClosed, ViewResponse, ViewSubmission};
pub use token::{Installation, TokenStore, Workspace};
pub use users::{Profile, User};
pub use view::{Input, View, ViewInfo};

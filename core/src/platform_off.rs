//! What is left of `platform` in a build without the servers module (the web
//! and the phones: feature `servers` off).
//!
//! The shape of a server stays, because the overview counts them, and so does
//! the name `Core::platform`, so that whoever leaves a screen or logs out does
//! not have to ask which build this is. There is nothing behind it: no state,
//! no requests.

use crate::stream::ServerEvent;
use crate::Core;

#[allow(dead_code)]
#[path = "platform/servers.rs"]
pub mod servers;

pub use servers::{Server, ServerHealth, ServerKind};

pub(crate) struct Platform;

impl Core {
    pub(crate) fn platform(&self) -> Platform {
        Platform
    }
}

impl Platform {
    pub(crate) fn leave(&self) {}
    pub(crate) fn retire(&self) {}
    pub(crate) fn org_changed(&self) {}
    pub(crate) async fn refresh(&self) {}
    pub(crate) async fn catch_up(&self) {}
    pub(crate) fn deploy_event(&self, _: &ServerEvent) {}
    pub(crate) fn backup_event(&self, _: &ServerEvent) {}
    pub(crate) fn users_changed(&self) {}
    pub(crate) fn activity_event(&self, _: &ServerEvent) {}
}

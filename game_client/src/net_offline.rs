//! `net` in a build without the `net` feature: a [`NetSession`] that cannot
//! exist, so the client's code around `Option<NetSession>` stays as it is and
//! every run is an offline one.

use rust_engine::engine::ecs::game_world::GameWorld;

pub enum NetSession {}

impl NetSession {
    /// Always `None`. Says so when a server was asked for.
    pub fn from_args_or_config(args: &[String]) -> Option<Self> {
        if let Some(addr) = crate::net_config::startup_addr(args) {
            println!(
                "net: this build has no networking (feature `net`); not connecting to {} / {}",
                addr.host, addr.module
            );
        }
        None
    }

    pub fn update(&mut self, _game_world: &mut GameWorld) {
        match *self {}
    }

    pub fn local_pos(&self) -> Option<glam::Vec3> {
        match *self {}
    }

    pub fn world_scene(&self) -> Option<&str> {
        match *self {}
    }

    pub fn is_disconnected(&self) -> bool {
        match *self {}
    }

    #[cfg(not(feature = "editor"))]
    pub fn refuse_world(&mut self) {
        match *self {}
    }

    #[cfg(feature = "editor")]
    pub fn disconnect(&mut self) {
        match *self {}
    }

    pub fn status_line(&self) -> String {
        match *self {}
    }
}

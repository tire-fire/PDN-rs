#![no_std]
#![forbid(unsafe_code)]

pub mod api;
pub mod app;
pub mod shared;

// Keep the pre-split board and CLI imports stable.
pub use api::crash;
pub use app::{game, head, node, ring, ui};
pub use shared::button::Button;
pub use shared::serial::{encode, Hello, Parser};
pub use shared::{discovery, journal, update};

pub mod radio {
    pub use crate::app::messages::*;
    pub use crate::shared::transport::*;
}
pub mod server {
    pub use crate::api::*;
    pub use crate::app::profile::symbol;
    pub use crate::app::registration::{Phase, Registration};
}
pub mod service {
    pub use crate::app::jobs::Job;
    pub use crate::shared::scheduler::*;
}

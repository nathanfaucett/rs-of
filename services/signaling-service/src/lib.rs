#![forbid(unsafe_code)]

mod room_service;

pub use room_service::{Delivery, ErrorCode, RoomLimits, RoomPeer, RoomService};

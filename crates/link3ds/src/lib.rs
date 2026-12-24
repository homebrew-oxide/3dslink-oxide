// SPDX-License-Identifier: GPL-3.0-only
//! The protocol that sends homebrew to a Nintendo 3DS.
#![forbid(unsafe_code)]

pub mod discovery;
pub mod transfer;

/// UDP port of the search for a console, TCP port of the upload and of the output server.
pub const PORT: u16 = 17491;

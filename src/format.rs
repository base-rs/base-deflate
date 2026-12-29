// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The container a DEFLATE stream comes in.

/// The container a DEFLATE stream comes in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Format {
    /// Raw DEFLATE (RFC 1951), with no header or trailer, as in WebSocket's `permessage-deflate`.
    Raw,
    /// The zlib format (RFC 1950): a two-byte header and an Adler-32 trailer, as in HTTP's
    /// `Content-Encoding: deflate`.
    #[default]
    Zlib,
    /// The gzip format (RFC 1952): a ten-byte header and a CRC-32 and size trailer, as in HTTP's
    /// `Content-Encoding: gzip`.
    Gzip,
}

impl Format {
    /// The engine's `wrap`: 0 for raw DEFLATE, 1 for zlib and 2 for gzip.
    pub(crate) fn wrap(self) -> u8 {
        match self {
            Format::Raw => 0,
            Format::Zlib => 1,
            Format::Gzip => 2,
        }
    }
}

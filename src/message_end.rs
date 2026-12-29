// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! How each message ends.

use crate::Tail;

/// How each message of a [`Messages`](crate::Messages) ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MessageEnd {
    /// With a sync flush: everything in the message is decodable, and the stream goes on into the
    /// next message.
    SyncFlush(Tail),
    /// With the end of the stream, so that each message is a complete stream with the format's
    /// header and trailer: one-shot payloads, such as precompressed HTTP assets, or TLS certificate
    /// compression (RFC 8879) in the zlib format.
    Finish,
}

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
    /// The format of an HTTP body sent as `Content-Encoding: deflate`, from its first two bytes:
    /// [`Format::Zlib`] when they are a zlib header without a preset dictionary, as RFC 9110 says
    /// the body is, and [`Format::Raw`] otherwise, which some servers send instead.
    ///
    /// A zlib header (RFC 1950 §2.2) names the DEFLATE method and a window of at most 32 KiB, and
    /// its check bits make the two bytes, read big-endian, a multiple of 31. An HTTP body can't
    /// name a dictionary, so a header that asks for one is not taken as zlib, as Chromium also
    /// decides. No raw stream from zlib or a compressor like it starts with a zlib header: one
    /// that did would begin with a stored block whose padding bits are not all zero, which they
    /// never write. A raw stream from another compressor can, and then decompressing it as zlib
    /// fails; `design/http.md` describes how browsers recover.
    ///
    /// Every DEFLATE stream is at least two bytes, so a shorter body is incomplete in either
    /// format.
    ///
    /// ```
    /// use base_deflate::Format;
    ///
    /// assert_eq!(Format::detect_deflate_body([0x78, 0x9c]), Format::Zlib);
    /// // A fixed-code block, as raw DEFLATE.
    /// assert_eq!(Format::detect_deflate_body([0x4b, 0x49]), Format::Raw);
    /// ```
    pub const fn detect_deflate_body(prefix: [u8; 2]) -> Format {
        let [method_and_window, flags] = prefix;
        let deflate = method_and_window & 0x0f == 8;
        let window_fits = method_and_window >> 4 <= 7;
        let dictionary = flags & 0x20 != 0;
        let checked = ((method_and_window as u16) << 8 | flags as u16) % 31 == 0;
        if deflate && window_fits && !dictionary && checked {
            Format::Zlib
        } else {
            Format::Raw
        }
    }

    /// The engine's `wrap`: 0 for raw DEFLATE, 1 for zlib and 2 for gzip.
    pub(crate) fn wrap(self) -> u8 {
        match self {
            Format::Raw => 0,
            Format::Zlib => 1,
            Format::Gzip => 2,
        }
    }
}

#[cfg(test)]
mod test {
    use super::Format;

    /// Each condition of a zlib header on its own; `tests/http.rs` checks all 65,536 prefixes
    /// against zlib-ng.
    #[test]
    fn a_zlib_header_needs_every_condition() {
        // Default compression, and the fastest and the best.
        assert_eq!(Format::detect_deflate_body([0x78, 0x9c]), Format::Zlib);
        assert_eq!(Format::detect_deflate_body([0x78, 0x01]), Format::Zlib);
        assert_eq!(Format::detect_deflate_body([0x78, 0xda]), Format::Zlib);
        // Each with the check bits right: method 7, a 64 KiB window, and a dictionary.
        assert_eq!(Format::detect_deflate_body([0x77, 0x09]), Format::Raw);
        assert_eq!(Format::detect_deflate_body([0x88, 0x1c]), Format::Raw);
        assert_eq!(Format::detect_deflate_body([0x78, 0xbb]), Format::Raw);
        // The check bits wrong.
        assert_eq!(Format::detect_deflate_body([0x78, 0x9d]), Format::Raw);
    }
}

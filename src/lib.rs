// Released under the zlib License.
// Copyright, 2024, by Andrei Homescu.
// Copyright, 2024, by Folkert.
// Copyright, 2024, by Jonas Kruckenberg.
// Copyright, 2024, by Trifecta Tech Foundation.
// Copyright, 2024-2026, by Folkert de Vries.
// Copyright, 2026, by Aelin Reidel.
// Copyright, 2026, by Alexandr Yusuk.
// Copyright, 2026, by Samuel Williams.

// Altered from zlib-rs 0.6.10 for base-deflate; see `design/upstream.md`.

#![doc = include_str!("../readme.md")]
#![cfg_attr(not(feature = "std"), no_std)]
#![cfg_attr(
    all(any(miri, feature = "altivec"), target_arch = "powerpc64"),
    feature(
        stdarch_powerpc_feature_detection,
        stdarch_powerpc,
        powerpc_target_feature
    )
)]

extern crate alloc;

mod adler32;
mod allocate;
mod cpu_features;
mod crc32;
mod deflate;
mod inflate;
// Only the kernels that need an exact split use it, and its tests run everywhere.
#[cfg(any(
    test,
    target_arch = "x86_64",
    target_arch = "aarch64",
    all(target_arch = "loongarch64", feature = "lsx")
))]
mod split_aligned;
mod weak_slice;

mod compress_error;
mod compressor;
mod compressor_options;
mod decompress_error;
mod decompressor;
mod decompressor_options;
mod flush;
mod format;
mod message_compressor;
mod message_decompressor;
mod message_end;
mod message_progress;
mod messages;
mod options_error;
mod progress;
mod strategy;
mod tail;

pub use compress_error::CompressError;
pub use compressor::Compressor;
pub use compressor_options::CompressorOptions;
pub use decompress_error::DecompressError;
pub use decompressor::Decompressor;
pub use decompressor_options::DecompressorOptions;
pub use flush::Flush;
pub use format::Format;
pub use message_compressor::MessageCompressor;
pub use message_decompressor::MessageDecompressor;
pub use message_end::MessageEnd;
pub use message_progress::MessageProgress;
pub use messages::Messages;
pub use options_error::OptionsError;
pub use progress::Progress;
pub use strategy::Strategy;
pub use tail::Tail;

#[cfg(doctest)]
#[doc = include_str!("../design/interface.md")]
mod interface_design {}

#[cfg(doctest)]
#[doc = include_str!("../design/http.md")]
mod http_design {}

#[cfg(doctest)]
#[doc = include_str!("../design/tests.md")]
mod tests_design {}

/// 256-byte LZ77 window
pub(crate) const MIN_WBITS: i32 = 8;
/// 32 KiB LZ77 window
pub(crate) const MAX_WBITS: i32 = 15;

/// The four bytes that end a sync or full flush: the lengths of an empty stored block.
pub(crate) const SYNC_FLUSH_TAIL: [u8; 4] = [0x00, 0x00, 0xff, 0xff];

macro_rules! traceln {
    ($($arg:tt)*) => {
        #[cfg(zlib_debug)]
        {
            eprintln!($($arg)*)
        }
    };
}
pub(crate) use traceln;

macro_rules! trace {
    ($($arg:tt)*) => {
        #[cfg(zlib_debug)]
        {
            eprint!($($arg)*)
        }
    };
}
pub(crate) use trace;

macro_rules! cfg_select {
    ({ $($tt:tt)* }) => {{
        $crate::cfg_select! { $($tt)* }
    }};
    (_ => { $($output:tt)* }) => {
        $($output)*
    };
    (
        $cfg:meta => $output:tt
        $($( $rest:tt )+)?
    ) => {
        #[cfg($cfg)]
        $crate::cfg_select! { _ => $output }
        $(
            #[cfg(not($cfg))]
            $crate::cfg_select! { $($rest)+ }
        )?
    }
}
use cfg_select;

/// Maximum size of the dynamic table.  The maximum number of code structures is
/// 1924, which is the sum of 1332 for literal/length codes and 592 for distance
/// codes.  These values were found by exhaustive searches using the program
/// examples/enough.c found in the zlib distributions.  The arguments to that
/// program are the number of symbols, the initial root table size, and the
/// maximum bit length of a code.  "enough 286 10 15" for literal/length codes
/// returns 1332, and "enough 30 9 15" for distance codes returns 592.
/// The initial root table size (10 or 9) is found in the fifth argument of the
/// inflate_table() calls in inflate.c and infback.c.  If the root table size is
/// changed, then these maximum sizes would be need to be recalculated and
/// updated.
#[allow(unused)]
pub(crate) const ENOUGH: usize = ENOUGH_LENS + ENOUGH_DISTS;
pub(crate) const ENOUGH_LENS: usize = 1332;
pub(crate) const ENOUGH_DISTS: usize = 592;

/// initial adler-32 hash value
pub(crate) const ADLER32_INITIAL_VALUE: usize = 1;
/// initial crc-32 hash value
pub(crate) const CRC32_INITIAL_VALUE: u32 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum DeflateFlush {
    #[default]
    /// if flush is set to `NoFlush`, that allows deflate to decide how much data
    /// to accumulate before producing output, in order to maximize compression.
    NoFlush = 0,

    /// If flush is set to `PartialFlush`, all pending output is flushed to the
    /// output buffer, but the output is not aligned to a byte boundary.  All of the
    /// input data so far will be available to the decompressor, as for Z_SYNC_FLUSH.
    /// This completes the current deflate block and follows it with an empty fixed
    /// codes block that is 10 bits long.  This assures that enough bytes are output
    /// in order for the decompressor to finish the block before the empty fixed
    /// codes block.
    PartialFlush = 1,

    /// If the parameter flush is set to `SyncFlush`, all pending output is
    /// flushed to the output buffer and the output is aligned on a byte boundary, so
    /// that the decompressor can get all input data available so far.  (In
    /// particular avail_in is zero after the call if enough output space has been
    /// provided before the call.) Flushing may degrade compression for some
    /// compression algorithms and so it should be used only when necessary.  This
    /// completes the current deflate block and follows it with an empty stored block
    /// that is three bits plus filler bits to the next byte, followed by four bytes
    /// (00 00 ff ff).
    SyncFlush = 2,

    /// If flush is set to `FullFlush`, all output is flushed as with
    /// Z_SYNC_FLUSH, and the compression state is reset so that decompression can
    /// restart from this point if previous compressed data has been damaged or if
    /// random access is desired.  Using `FullFlush` too often can seriously degrade
    /// compression.
    FullFlush = 3,

    /// If the parameter flush is set to `Finish`, pending input is processed,
    /// pending output is flushed and deflate returns with `StreamEnd` if there was
    /// enough output space.  If deflate returns with `Ok` or `BufError`, this
    /// function must be called again with `Finish` and more output space (updated
    /// avail_out) but no more input data, until it returns with `StreamEnd` or an
    /// error.  After deflate has returned `StreamEnd`, the only possible operations
    /// on the stream are deflateReset or deflateEnd.
    ///
    /// `Finish` can be used in the first deflate call after deflateInit if all the
    /// compression is to be done in a single step.  In order to complete in one
    /// call, avail_out must be at least the value returned by deflateBound (see
    /// below).  Then deflate is guaranteed to return `StreamEnd`.  If not enough
    /// output space is provided, deflate will not return `StreamEnd`, and it must
    /// be called again as described above.
    Finish = 4,

    /// If flush is set to `Block`, a deflate block is completed and emitted, as
    /// for `SyncFlush`, but the output is not aligned on a byte boundary, and up to
    /// seven bits of the current block are held to be written as the next byte after
    /// the next deflate block is completed.  In this case, the decompressor may not
    /// be provided enough bits at this point in order to complete decompression of
    /// the data provided so far to the compressor.  It may need to wait for the next
    /// block to be emitted.  This is for advanced applications that need to control
    /// the emission of deflate blocks.
    Block = 5,
}

/// How far `inflate` decodes: the decompressor uses only `NoFlush`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum InflateFlush {
    #[default]
    NoFlush = 0,
    Finish = 4,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Code {
    /// operation, extra bits, table bits
    pub op: u8,
    /// bits in this part of the code
    pub bits: u8,
    /// offset in table or code value
    pub val: u16,
}

/// The outcome of an engine call, with zlib's meanings.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) enum ReturnCode {
    Ok,
    StreamEnd,
    NeedDict,
    StreamError,
    DataError,
    BufError,
}

// Released under the zlib License.
// Copyright, 2024, by Folkert.
// Copyright, 2024, by Trifecta Tech Foundation.
// Copyright, 2026, by Folkert de Vries.
// Copyright, 2026, by Samuel Williams.

// Altered from zlib-rs 0.6.10 for base-deflate; see `design/upstream.md`.

#![forbid(unsafe_code)]

use super::flush_block;
use crate::{
    DeflateFlush,
    deflate::{BlockState, DeflateStream, Ending, fill_window},
};

// Not inlined, so `run` stays a jump table of tail calls rather than setting up a frame for this
// algorithm on every call.
#[inline(never)]
pub fn deflate_huff(stream: &mut DeflateStream, flush: DeflateFlush) -> BlockState {
    let ending = loop {
        /* Make sure that we have a literal to write. */
        if stream.state.lookahead == 0 {
            fill_window::<0>(stream);

            if stream.state.lookahead == 0 {
                let Some(ending) = flush.ending() else {
                    return BlockState::NeedMore;
                };
                break ending; /* flush the current block */
            }
        }

        /* Output a literal byte */
        let state = &mut *stream.state;
        let lc = state.window.filled()[state.strstart];
        let bflush = state.tally_lit(lc);
        state.lookahead -= 1;
        state.strstart += 1;
        if bflush {
            flush_block!(stream, false);
        }
    };

    stream.state.insert = 0;

    match ending {
        Ending::Finish => {
            flush_block!(stream, true);
            BlockState::FinishDone
        }
        Ending::Block(kind) => {
            if !stream.state.sym_buf.is_empty() {
                flush_block!(stream, false);
            }
            BlockState::BlockDone(kind)
        }
    }
}

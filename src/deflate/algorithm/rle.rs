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
    deflate::{
        BlockState, DeflateStream, Ending, MIN_LOOKAHEAD, STD_MAX_MATCH, STD_MIN_MATCH,
        compare256::compare256_rle_slice, fill_window,
    },
};

pub fn deflate_rle(stream: &mut DeflateStream, flush: DeflateFlush) -> BlockState {
    let mut match_len = 0;
    let mut bflush;

    let ending = loop {
        // Make sure that we always have enough lookahead, except
        // at the end of the input file. We need STD_MAX_MATCH bytes
        // for the next match, plus WANT_MIN_MATCH bytes to insert the
        // string following the next match.
        if stream.state.lookahead < MIN_LOOKAHEAD {
            fill_window::<0>(stream);
            if stream.state.lookahead < MIN_LOOKAHEAD {
                let Some(ending) = flush.ending() else {
                    return BlockState::NeedMore;
                };
                if stream.state.lookahead == 0 {
                    break ending; /* flush the current block */
                }
            }
        }

        /* See how many times the previous byte repeats */
        let state = &mut *stream.state;
        if state.lookahead >= STD_MIN_MATCH && state.strstart > 0 {
            let scan = &state.window.filled()[state.strstart - 1..][..3 + 256];

            {
                if scan[0] == scan[1] && scan[1] == scan[2] {
                    match_len = compare256_rle_slice(scan[0], &scan[3..]) + 2;
                    match_len = Ord::min(match_len, state.lookahead);
                    match_len = Ord::min(match_len, STD_MAX_MATCH);
                }
            }

            assert!(
                state.strstart - 1 + match_len < state.window_size,
                "wild scan"
            );
        }

        /* Emit match if have run of STD_MIN_MATCH or longer, else emit literal */
        if match_len >= STD_MIN_MATCH {
            // check_match(s, s->strstart, s->strstart - 1, match_len);

            bflush = state.tally_dist(1, match_len - STD_MIN_MATCH);

            state.lookahead -= match_len;
            state.strstart += match_len;
            match_len = 0;
        } else {
            /* No match, output a literal byte */
            let lc = state.window.filled()[state.strstart];
            bflush = state.tally_lit(lc);
            state.lookahead -= 1;
            state.strstart += 1;
        }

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

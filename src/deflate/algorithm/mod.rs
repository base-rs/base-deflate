// Released under the zlib License.
// Copyright, 2024, by Folkert.
// Copyright, 2024, by Trifecta Tech Foundation.
// Copyright, 2024-2026, by Folkert de Vries.
// Copyright, 2026, by Samuel Williams.

// Altered from zlib-rs 0.6.10 for base-deflate; see `design/upstream.md`.

use crate::{
    DeflateFlush,
    deflate::{BlockState, DeflateStream, Strategy},
};

use self::{huff::deflate_huff, rle::deflate_rle, stored::deflate_stored};

mod fast;
mod huff;
mod medium;
mod quick;
mod rle;
mod slow;
mod stored;

macro_rules! flush_block {
    ($stream:expr, $is_last_block:expr) => {
        $crate::deflate::flush_block_only($stream, $is_last_block);

        if $stream.avail_out == 0 {
            return match $is_last_block {
                true => BlockState::FinishStarted,
                false => BlockState::NeedMore,
            };
        }
    };
}
pub(crate) use flush_block;

pub fn run(stream: &mut DeflateStream, flush: DeflateFlush) -> BlockState {
    match stream.state.strategy {
        _ if stream.state.level == 0 => deflate_stored(stream, flush),
        Strategy::HuffmanOnly => deflate_huff(stream, flush),
        Strategy::Rle => deflate_rle(stream, flush),
        Strategy::Default | Strategy::Filtered | Strategy::Fixed => dispatch(stream, flush),
    }
}

/// Runs the level's algorithm with the hash instance for the table's size, chosen once per call:
/// an instance compiled for each size from 12 to 16 bits, and one that reads the size at run time
/// for 8 to 11.
fn dispatch(stream: &mut DeflateStream, flush: DeflateFlush) -> BlockState {
    match stream.state.head.bits() {
        12 => return run_with::<12>(stream, flush),
        13 => return run_with::<13>(stream, flush),
        14 => return run_with::<14>(stream, flush),
        15 => return run_with::<15>(stream, flush),
        16 => return run_with::<16>(stream, flush),
        _ => {}
    }
    run_with::<0>(stream, flush)
}

fn run_with<const B: u32>(stream: &mut DeflateStream, flush: DeflateFlush) -> BlockState {
    match stream.state.level {
        1 => quick::deflate_quick::<B>(stream, flush),
        2 => fast::deflate_fast::<B>(stream, flush),
        3..=6 => medium::deflate_medium::<B>(stream, flush),
        _ => slow::deflate_slow::<B>(stream, flush),
    }
}

type CompressFunc = fn(&mut DeflateStream, flush: DeflateFlush) -> BlockState;

pub struct Config {
    pub good_length: u16, /* reduce lazy search above this match length */
    pub max_lazy: u16,    /* do not perform lazy search above this match length */
    pub nice_length: u16, /* quit search above this match length */
    pub max_chain: u16,
    #[expect(
        dead_code,
        reason = "kept as upstream has it, so that changes to the table cherry-pick cleanly"
    )]
    pub func: CompressFunc,
}

impl Config {
    const fn new(
        good_length: u16,
        max_lazy: u16,
        nice_length: u16,
        max_chain: u16,
        func: CompressFunc,
    ) -> Self {
        Self {
            good_length,
            max_lazy,
            nice_length,
            max_chain,
            func,
        }
    }
}

pub static CONFIGURATION_TABLE: [Config; 10] = {
    [
        Config::new(0, 0, 0, 0, stored::deflate_stored), // 0 /* store only */
        Config::new(0, 0, 0, 0, quick::deflate_quick::<0>), // 1
        Config::new(4, 4, 8, 4, fast::deflate_fast::<0>), // 2 /* max speed, no lazy matches */
        Config::new(4, 6, 16, 6, medium::deflate_medium::<0>), // 3
        Config::new(4, 12, 32, 24, medium::deflate_medium::<0>), // 4 /* lazy matches */
        Config::new(8, 16, 32, 32, medium::deflate_medium::<0>), // 5
        Config::new(8, 16, 128, 128, medium::deflate_medium::<0>), // 6
        Config::new(8, 32, 128, 256, slow::deflate_slow::<0>), // 7
        Config::new(32, 128, 258, 1024, slow::deflate_slow::<0>), // 8
        Config::new(32, 258, 258, 4096, slow::deflate_slow::<0>), // 9 /* max compression */
    ]
};

#[cfg(test)]
mod test {
    use super::*;

    /// The table is built at compile time; built at run time, a level's entry is the same.
    #[test]
    fn config_new_keeps_its_fields() {
        let config = Config::new(32, 128, 258, 1024, slow::deflate_slow::<0>);
        let entry = &CONFIGURATION_TABLE[8];
        assert_eq!(
            (
                config.good_length,
                config.max_lazy,
                config.nice_length,
                config.max_chain
            ),
            (
                entry.good_length,
                entry.max_lazy,
                entry.nice_length,
                entry.max_chain
            )
        );
    }
}

// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

use base_deflate::*;

#[test]
#[cfg_attr(miri, ignore = "slow")]
fn round_trips() {
    let body: Vec<u8> = (0..200_000u32)
        .flat_map(|i| format!("{{\"id\":{i}}}\n").into_bytes())
        .collect();
    for format in [Format::Raw, Format::Zlib, Format::Gzip] {
        for (window_bits, memory_level, hash_bits) in [
            (15, 8, None),
            (12, 5, Some(14)),
            (9, 1, Some(8)),
            (15, 9, Some(16)),
            (10, 3, Some(11)),
        ] {
            for level in 0..=9 {
                let mut c = Compressor::new(CompressorOptions {
                    format,
                    level,
                    window_bits,
                    memory_level,
                    hash_bits,
                    ..Default::default()
                })
                .unwrap();
                let mut out = vec![0; c.bound(body.len())];
                let p = c.compress(&body, &mut out, Flush::Finish).unwrap();
                assert!(p.finished, "{format:?} {level}");
                out.truncate(p.written_size);
                let mut d = Decompressor::new(DecompressorOptions {
                    format,
                    window_bits,
                    size_limit: None,
                })
                .unwrap();
                let mut back = vec![0; body.len() + 1];
                let q = d.decompress(&out, &mut back).unwrap();
                assert!(q.finished);
                assert_eq!(q.read_size, out.len());
                assert_eq!(&back[..q.written_size], &body[..]);
            }
        }
    }
}

#[test]
#[cfg_attr(miri, ignore = "slow")]
fn small_output_chunks() {
    let body: Vec<u8> = (0..50_000u32)
        .flat_map(|i| format!("{i},").into_bytes())
        .collect();
    let mut c = Compressor::new(CompressorOptions {
        format: Format::Gzip,
        ..Default::default()
    })
    .unwrap();
    let mut compressed = Vec::new();
    let mut input = &body[..];
    let mut buf = [0u8; 7];
    loop {
        let p = c.compress(input, &mut buf, Flush::Finish).unwrap();
        input = &input[p.read_size..];
        compressed.extend_from_slice(&buf[..p.written_size]);
        if p.finished {
            break;
        }
    }
    let mut d = Decompressor::new(DecompressorOptions {
        format: Format::Gzip,
        ..Default::default()
    })
    .unwrap();
    let mut out = Vec::new();
    let mut input = &compressed[..];
    loop {
        let p = d.decompress(input, &mut buf).unwrap();
        input = &input[p.read_size..];
        out.extend_from_slice(&buf[..p.written_size]);
        if p.finished {
            break;
        }
    }
    assert_eq!(out, body);
}

#[test]
fn sync_flush_tiny_output_no_duplicate() {
    let mut c = Compressor::new(CompressorOptions {
        format: Format::Raw,
        ..Default::default()
    })
    .unwrap();
    let mut whole = Vec::new();
    let mut buf = [0u8; 1];
    let mut input = &b"hello hello hello"[..];
    loop {
        let p = c.compress(input, &mut buf, Flush::Sync).unwrap();
        input = &input[p.read_size..];
        whole.extend_from_slice(&buf[..p.written_size]);
        if p.finished {
            break;
        }
    }
    assert!(whole.ends_with(&[0, 0, 0xff, 0xff]));
    assert!(
        !whole[..whole.len() - 4].ends_with(&[0, 0, 0xff, 0xff]),
        "{whole:x?}"
    );
    let mut c2 = Compressor::new(CompressorOptions {
        format: Format::Raw,
        ..Default::default()
    })
    .unwrap();
    let mut out = vec![0; 100];
    let p = c2
        .compress(b"hello hello hello", &mut out, Flush::Sync)
        .unwrap();
    assert_eq!(&out[..p.written_size], &whole[..]);
}

#[test]
fn gzip_members_and_garbage() {
    let gz = |data: &[u8]| {
        let mut c = Compressor::new(CompressorOptions {
            format: Format::Gzip,
            ..Default::default()
        })
        .unwrap();
        let mut o = vec![0; c.bound(data.len())];
        let p = c.compress(data, &mut o, Flush::Finish).unwrap();
        o.truncate(p.written_size);
        o
    };
    let mut body = gz(b"one ");
    body.extend(gz(b"two"));
    let mut d = Decompressor::new(DecompressorOptions {
        format: Format::Gzip,
        ..Default::default()
    })
    .unwrap();
    let mut out = [0u8; 64];
    let p = d.decompress(&body, &mut out).unwrap();
    assert!(p.finished);
    let q = d
        .decompress(&body[p.read_size..], &mut out[p.written_size..])
        .unwrap();
    assert!(q.finished);
    assert_eq!(&out[..p.written_size + q.written_size], b"one two");
    assert_eq!(d.total_read_size(), body.len() as u64);
    assert!(matches!(
        d.decompress(b"x", &mut out),
        Err(DecompressError::InvalidData { .. })
    ));
}

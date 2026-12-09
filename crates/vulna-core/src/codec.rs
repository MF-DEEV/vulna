//! `content-encoding` support, for showing and changing bodies that travel
//! compressed.

use std::io::{self, Read};

use flate2::read::{DeflateDecoder, MultiGzDecoder, ZlibDecoder};

/// A single `content-encoding` coding that Vulna can undo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coding {
    Gzip,
    /// `deflate`: zlib-wrapped as RFC 9110 says, or raw DEFLATE as some servers send.
    Deflate,
    Brotli,
}

/// The codings listed in a `content-encoding` value, in the order they were
/// applied. `None` when one of them is unknown (`zstd`, `compress`, ...).
#[must_use]
pub fn codings(header: &str) -> Option<Vec<Coding>> {
    let mut out = Vec::new();
    for token in header.split(',') {
        match token.trim().to_ascii_lowercase().as_str() {
            "" | "identity" => {}
            "gzip" | "x-gzip" => out.push(Coding::Gzip),
            "deflate" => out.push(Coding::Deflate),
            "br" => out.push(Coding::Brotli),
            _ => return None,
        }
    }
    Some(out)
}

/// How decoding ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeEnd {
    /// The whole input decoded cleanly.
    Complete,
    /// Output reached the limit; there may be more.
    Limit,
    /// The input ended early or is corrupt; the output is what came before.
    Broken,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoded {
    pub bytes: Vec<u8>,
    pub end: DecodeEnd,
}

/// Undoes `codings` (as returned by [`codings`]) on `input`, producing at most
/// `limit` bytes. The input may be the first part of a longer body: whatever
/// decodes before the cut is returned, with [`DecodeEnd::Broken`].
#[must_use]
pub fn decode(codings: &[Coding], input: &[u8], limit: usize) -> Decoded {
    let mut current = Decoded {
        bytes: input.to_vec(),
        end: DecodeEnd::Complete,
    };
    for coding in codings.iter().rev() {
        // Every layer is capped, so an intermediate one cannot expand without bound.
        let next = decode_one(*coding, &current.bytes, limit);
        current = Decoded {
            end: match (current.end, next.end) {
                (DecodeEnd::Complete, end) => end,
                (earlier, _) => earlier,
            },
            bytes: next.bytes,
        };
    }
    if current.bytes.len() > limit {
        current.bytes.truncate(limit);
        current.end = DecodeEnd::Limit;
    }
    current
}

fn decode_one(coding: Coding, input: &[u8], limit: usize) -> Decoded {
    match coding {
        Coding::Gzip => read_up_to(MultiGzDecoder::new(input), limit),
        Coding::Deflate => {
            let zlib = read_up_to(ZlibDecoder::new(input), limit);
            if zlib.end == DecodeEnd::Broken && zlib.bytes.is_empty() {
                read_up_to(DeflateDecoder::new(input), limit)
            } else {
                zlib
            }
        }
        Coding::Brotli => read_up_to(brotli_decompressor::Decompressor::new(input, 8192), limit),
    }
}

fn read_up_to(mut reader: impl Read, limit: usize) -> Decoded {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        if bytes.len() >= limit {
            // One more byte tells a body that is exactly `limit` long from a longer one.
            let end = match reader.read(&mut chunk[..1]) {
                Ok(0) => DecodeEnd::Complete,
                Ok(_) => DecodeEnd::Limit,
                Err(_) => DecodeEnd::Broken,
            };
            return Decoded { bytes, end };
        }
        let room = (limit - bytes.len()).min(chunk.len());
        match reader.read(&mut chunk[..room]) {
            Ok(0) => {
                return Decoded {
                    bytes,
                    end: DecodeEnd::Complete,
                };
            }
            Ok(n) => bytes.extend_from_slice(&chunk[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => {
                return Decoded {
                    bytes,
                    end: DecodeEnd::Broken,
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::{
        Compression,
        write::{DeflateEncoder, GzEncoder, ZlibEncoder},
    };

    use super::*;

    const TEXT: &[u8] =
        br#"{"items":[1,2,3],"name":"vulna","note":"compressed bodies decode for the drawer"}"#;

    fn gzip(input: &[u8]) -> Vec<u8> {
        let mut e = GzEncoder::new(Vec::new(), Compression::default());
        e.write_all(input).unwrap();
        e.finish().unwrap()
    }

    fn brotli(input: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut w = brotli::CompressorWriter::new(&mut out, 4096, 5, 22);
            w.write_all(input).unwrap();
        }
        out
    }

    #[test]
    fn parses_header_values() {
        assert_eq!(codings("gzip"), Some(vec![Coding::Gzip]));
        assert_eq!(
            codings("deflate, BR"),
            Some(vec![Coding::Deflate, Coding::Brotli])
        );
        assert_eq!(codings("identity"), Some(vec![]));
        assert_eq!(codings("zstd"), None);
        assert_eq!(codings("gzip, zstd"), None);
    }

    #[test]
    fn decodes_every_supported_coding() {
        let zlib = {
            let mut e = ZlibEncoder::new(Vec::new(), Compression::default());
            e.write_all(TEXT).unwrap();
            e.finish().unwrap()
        };
        let raw_deflate = {
            let mut e = DeflateEncoder::new(Vec::new(), Compression::default());
            e.write_all(TEXT).unwrap();
            e.finish().unwrap()
        };
        for (coding, input) in [
            (Coding::Gzip, gzip(TEXT)),
            (Coding::Deflate, zlib),
            (Coding::Deflate, raw_deflate),
            (Coding::Brotli, brotli(TEXT)),
        ] {
            let out = decode(&[coding], &input, 1 << 20);
            assert_eq!(out.end, DecodeEnd::Complete, "{coding:?}");
            assert_eq!(out.bytes, TEXT, "{coding:?}");
        }
    }

    #[test]
    fn stacked_codings_are_undone_in_reverse() {
        let input = brotli(&gzip(TEXT));
        let out = decode(&[Coding::Gzip, Coding::Brotli], &input, 1 << 20);
        assert_eq!(out.bytes, TEXT);
        assert_eq!(out.end, DecodeEnd::Complete);
    }

    #[test]
    fn a_cut_body_decodes_up_to_the_cut() {
        let long: Vec<u8> = (0..20_000u32)
            .flat_map(|i| format!("line {i}\n").into_bytes())
            .collect();
        for (coding, encoded) in [(Coding::Gzip, gzip(&long)), (Coding::Brotli, brotli(&long))] {
            let cut = &encoded[..encoded.len() / 2];
            let out = decode(&[coding], cut, 1 << 22);
            assert_eq!(out.end, DecodeEnd::Broken, "{coding:?}");
            assert!(!out.bytes.is_empty(), "{coding:?}");
            assert!(long.starts_with(&out.bytes), "{coding:?}");
        }
    }

    #[test]
    fn output_is_capped() {
        let zeros = gzip(&vec![0u8; 10 << 20]);
        let out = decode(&[Coding::Gzip], &zeros, 4096);
        assert_eq!(out.bytes.len(), 4096);
        assert_eq!(out.end, DecodeEnd::Limit);

        let exact = decode(&[Coding::Gzip], &gzip(TEXT), TEXT.len());
        assert_eq!(exact.end, DecodeEnd::Complete);
    }

    #[test]
    fn garbage_is_reported_as_broken() {
        let out = decode(&[Coding::Gzip], b"not gzip at all", 1024);
        assert_eq!(out.end, DecodeEnd::Broken);
        assert_eq!(out.bytes, Vec::<u8>::new());
    }

    proptest::proptest! {
        #[test]
        fn never_panics_on_arbitrary_input(input in proptest::collection::vec(proptest::num::u8::ANY, 0..512)) {
            for coding in [Coding::Gzip, Coding::Deflate, Coding::Brotli] {
                let out = decode(&[coding], &input, 4096);
                proptest::prop_assert!(out.bytes.len() <= 4096);
            }
        }
    }
}

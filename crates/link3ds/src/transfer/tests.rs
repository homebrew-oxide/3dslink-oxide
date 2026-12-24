// SPDX-License-Identifier: GPL-3.0-only
use flate2::read::ZlibDecoder;

use super::*;

/// Collects what is sent and answers with prepared bytes.
struct Console {
    answers: io::Cursor<Vec<u8>>,
    received: Vec<u8>,
}

impl Console {
    fn new(answers: &[i32]) -> Self {
        let answers = answers.iter().flat_map(|code| code.to_le_bytes()).collect();
        Self {
            answers: io::Cursor::new(answers),
            received: Vec::new(),
        }
    }
}

impl Read for Console {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.answers.read(buffer)
    }
}

impl Write for Console {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.received.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn offers_a_file() {
    let mut console = Console::new(&[0]);
    offer(&mut console, b"a.3dsx", 0x1234).unwrap();
    assert_eq!(console.received, b"\x06\0\0\0a.3dsx\x34\x12\0\0");
}

#[test]
fn reports_refusals() {
    for code in [-3, -1, 1, 256] {
        let error = offer(&mut Console::new(&[code]), b"a", 1).unwrap_err();
        assert!(matches!(error, Error::Refused(c) if c == code));
    }
    assert!(matches!(
        offer(&mut Console::new(&[]), b"a", 1),
        Err(Error::Response(_))
    ));
}

/// Pseudo random bytes do not compress, so every buffer gets full.
fn noise(length: usize) -> Vec<u8> {
    let mut state = 1u32;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect()
}

#[test]
fn content_arrives_in_small_chunks() {
    for data in [
        Vec::new(),
        vec![7; 3 * CHUNK],
        noise(CHUNK),
        noise(5 * CHUNK + 3),
    ] {
        let mut console = Console::new(&[]);
        let sent = content(&mut console, &mut data.as_slice()).unwrap();
        let mut packed = Vec::new();
        let mut rest = console.received.as_slice();
        let mut chunks = 0;
        while let Some((length, after)) = rest.split_first_chunk() {
            let length = u32::from_le_bytes(*length) as usize;
            assert!((1..=CHUNK).contains(&length));
            packed.extend_from_slice(&after[..length]);
            rest = &after[length..];
            chunks += 1;
        }
        assert_eq!(
            sent,
            Sent {
                bytes: packed.len() as u64,
                chunks
            }
        );
        let mut unpacked = Vec::new();
        ZlibDecoder::new(packed.as_slice())
            .read_to_end(&mut unpacked)
            .unwrap();
        assert!(unpacked == data);
    }
}

#[test]
fn command_line() {
    let mut console = Console::new(&[0]);
    let line = CommandLine::new(b"sdmc:/3ds/a.3dsx", [&b"-x"[..], b""]).unwrap();
    finish(&mut console, &line).unwrap();
    assert_eq!(console.received, b"\x15\0\0\0sdmc:/3ds/a.3dsx\0-x\0\0");
}

#[test]
fn command_line_limits() {
    let long = vec![b'a'; 3000];
    let length = |rest: &[&[u8]]| {
        let line = CommandLine::new(&long, rest.iter().copied()).unwrap();
        line.0.len()
    };
    assert_eq!(length(&[&[b'b'; 63]]), 3065);
    // An argument that does not fit ends the list, also for shorter ones after it.
    assert_eq!(length(&[&[b'b'; 64], b""]), 3001);
    assert!(CommandLine::new(&[0; 3068], []).is_err());
}

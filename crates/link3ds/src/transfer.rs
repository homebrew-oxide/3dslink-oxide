// SPDX-License-Identifier: GPL-3.0-only
//! The upload: the name and size of the file, its content compressed with zlib in pieces, and
//! the command line. All numbers are little endian and have 32 bits.

use std::fmt;
use std::io::{self, Read, Write};

use flate2::{Compress, Compression, FlushCompress, Status};

/// The console reads each piece into a buffer of this size.
pub const CHUNK: usize = 16 * 1024;
/// Size of the buffer of the original tool for the command line and its length.
const COMMAND_LINE: usize = 3072;

#[derive(Debug)]
pub enum Error {
    /// The connection broke while this was sent.
    Send(&'static str, io::Error),
    /// The console did not answer.
    Response(io::Error),
    /// The console answered with a code that is not zero.
    Refused(i32),
    Read(io::Error),
    /// The first argument does not fit into the command line.
    ArgumentTooLong,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Send(what, error) => write!(f, "Failed sending {what}: {error}"),
            Self::Response(_) => f.write_str("Invalid response"),
            Self::Refused(-1) => f.write_str("Failed to create file"),
            Self::Refused(-2) => f.write_str("Insufficient space"),
            Self::Refused(-3) => f.write_str("Insufficient memory"),
            Self::Refused(code) => write!(f, "The 3DS refused the file with code {code}"),
            Self::Read(error) => write!(f, "Failed reading the file: {error}"),
            Self::ArgumentTooLong => f.write_str("The argv[0] is too long"),
        }
    }
}

impl std::error::Error for Error {}

/// The arguments of the program, each ended by a zero byte.
#[derive(Debug)]
pub struct CommandLine(Vec<u8>);

impl CommandLine {
    /// `first` is the path of the program. Of `rest`, the arguments that fit are taken.
    pub fn new<'a>(first: &[u8], rest: impl IntoIterator<Item = &'a [u8]>) -> Result<Self, Error> {
        if first.len() + 5 > COMMAND_LINE {
            return Err(Error::ArgumentTooLong);
        }
        let mut bytes = [first, b"\0"].concat();
        for argument in rest {
            if bytes.len() + argument.len() + 5 >= COMMAND_LINE - 2 {
                break;
            }
            bytes.extend_from_slice(argument);
            bytes.push(0);
        }
        Ok(Self(bytes))
    }
}

/// What was sent of the content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sent {
    /// Compressed bytes.
    pub bytes: u64,
    pub chunks: u64,
}

fn send(stream: &mut impl Write, data: &[u8], what: &'static str) -> Result<(), Error> {
    stream
        .write_all(data)
        .map_err(|error| Error::Send(what, error))
}

fn response(stream: &mut impl Read) -> Result<i32, Error> {
    let mut bytes = [0; 4];
    stream.read_exact(&mut bytes).map_err(Error::Response)?;
    Ok(i32::from_le_bytes(bytes))
}

/// Offers a file to the console. It answers before it wants the content.
pub fn offer(stream: &mut (impl Read + Write), name: &[u8], size: u32) -> Result<(), Error> {
    send(
        stream,
        &(name.len() as u32).to_le_bytes(),
        "filename length",
    )?;
    send(stream, name, "filename")?;
    send(stream, &size.to_le_bytes(), "file length")?;
    match response(stream)? {
        0 => Ok(()),
        code => Err(Error::Refused(code)),
    }
}

/// Reads until `buffer` is full or the input ends.
fn fill(input: &mut impl Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut length = 0;
    while length < buffer.len() {
        match input.read(&mut buffer[length..]) {
            Ok(0) => break,
            Ok(count) => length += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(length)
}

/// Sends the content of an offered file.
pub fn content(stream: &mut impl Write, input: &mut impl Read) -> Result<Sent, Error> {
    let mut compress = Compress::new(Compression::default(), true);
    let mut read = vec![0; CHUNK];
    let mut packed = vec![0; CHUNK];
    let mut sent = Sent {
        bytes: 0,
        chunks: 0,
    };
    loop {
        let length = fill(input, &mut read).map_err(Error::Read)?;
        let last = length < CHUNK;
        let flush = if last {
            FlushCompress::Finish
        } else {
            FlushCompress::None
        };
        let mut data = &read[..length];
        loop {
            let (before_in, before_out) = (compress.total_in(), compress.total_out());
            let status = compress
                .compress(data, &mut packed, flush)
                .map_err(|error| Error::Read(io::Error::other(error)))?;
            data = &data[(compress.total_in() - before_in) as usize..];
            let have = (compress.total_out() - before_out) as usize;
            if have > 0 {
                send(stream, &(have as u32).to_le_bytes(), "chunk size")?;
                send(stream, &packed[..have], "content")?;
                sent.bytes += have as u64;
                sent.chunks += 1;
            }
            let done = if last {
                status == Status::StreamEnd
            } else {
                data.is_empty() && have < CHUNK
            };
            if done {
                break;
            }
        }
        if last {
            return Ok(sent);
        }
    }
}

/// Ends the upload: waits for the console to have the content and sends the command line.
pub fn finish(stream: &mut (impl Read + Write), line: &CommandLine) -> Result<(), Error> {
    // The code only says that the console is ready, the original tool ignores it too.
    response(stream)?;
    send(stream, &(line.0.len() as u32).to_le_bytes(), "command line")?;
    send(stream, &line.0, "command line")
}

#[cfg(test)]
mod tests;

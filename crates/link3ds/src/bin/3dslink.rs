// SPDX-License-Identifier: GPL-3.0-only
use std::env;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read, Write};
use std::net::{
    Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream, ToSocketAddrs, UdpSocket,
};
use std::process::ExitCode;

use link3ds::transfer::{self, CommandLine};
use link3ds::{PORT, discovery};

/// The version of the original whose behavior this program has.
const VERSION: &str = "3dslink 0.6.3";
const HELP: &str = "\n
Usage: 3dslink [options] 3dsxfile

--help,     -h   Display this information
--address,  -a   Hostname or IPv4 address of 3DS
--retries,  -r   number of times to ping before giving up
--arg0,     -0   set argv[0]
--server  , -s   start server after completed upload
--version , -v   show version.

";

/// Long names, their short forms and whether they take a value.
const OPTIONS: [(&str, char, bool); 7] = [
    ("address", 'a', true),
    ("retries", 'r', true),
    ("arg0", '0', true),
    // The original accepts it and does nothing with it.
    ("args", '\u{1}', true),
    ("server", 's', false),
    ("version", 'v', false),
    ("help", 'h', false),
];

fn help() {
    println!("{VERSION}{HELP}");
}

#[derive(Default)]
struct Args {
    address: Option<OsString>,
    arg0: Option<OsString>,
    retries: Option<u32>,
    server: bool,
    files: Vec<OsString>,
}

/// Parses like `strtoul` with base 0, which the original uses: a prefix selects hexadecimal or
/// octal and whatever follows the number is ignored.
fn number(text: &str) -> Option<u32> {
    let text = text.trim_start();
    let (negative, text) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let hex = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .filter(|rest| rest.starts_with(|c: char| c.is_ascii_hexdigit()));
    let (radix, digits) = match hex {
        Some(rest) => (16, rest),
        None if text.starts_with('0') => (8, text),
        None => (10, text),
    };
    let end = digits
        .find(|c: char| !c.is_digit(radix))
        .unwrap_or(digits.len());
    let value = u64::from_str_radix(&digits[..end], radix).ok()?;
    let value = value as u32;
    Some(if negative {
        value.wrapping_neg()
    } else {
        value
    })
}

/// Parses the options the way `getopt_long` does: they may stand anywhere before `--`, long
/// names can be shortened and unknown options are reported and skipped. Returns the exit code
/// if the program is done.
fn parse(args: impl Iterator<Item = OsString>) -> Result<Args, ExitCode> {
    let mut parsed = Args::default();
    let mut args = args;
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy().into_owned();
        if text == "--" {
            parsed.files.extend(args.by_ref());
        } else if let Some(long) = text.strip_prefix("--") {
            let (name, value) = match long.split_once('=') {
                Some((name, value)) => (name, Some(OsString::from(value))),
                None => (long, None),
            };
            let mut matches = OPTIONS.iter().filter(|option| option.0.starts_with(name));
            let exact = OPTIONS.iter().find(|option| option.0 == name);
            let option = match (exact, matches.next(), matches.next()) {
                (Some(option), ..) | (None, Some(option), None) => option,
                (None, Some(_), Some(_)) => {
                    eprintln!("3dslink: ambiguous option -- {name}");
                    continue;
                }
                (None, None, _) => {
                    eprintln!("3dslink: unrecognized option `--{name}'");
                    continue;
                }
            };
            let value = match value {
                Some(_) if !option.2 => {
                    eprintln!("3dslink: option doesn't take an argument -- {}", option.0);
                    continue;
                }
                None if option.2 => match args.next() {
                    Some(value) => Some(value),
                    None => {
                        eprintln!("3dslink: option requires an argument -- {}", option.0);
                        continue;
                    }
                },
                value => value,
            };
            apply(&mut parsed, option.1, value)?;
        } else if text.len() > 1 && text.starts_with('-') {
            for (at, short) in text.char_indices().skip(1) {
                let Some(option) = OPTIONS.iter().find(|o| o.1 == short && short != '\u{1}') else {
                    eprintln!("3dslink: invalid option -- {short}");
                    continue;
                };
                if !option.2 {
                    apply(&mut parsed, short, None)?;
                    continue;
                }
                let rest = &text[at + short.len_utf8()..];
                let value = if rest.is_empty() {
                    args.next()
                } else {
                    Some(rest.into())
                };
                match value {
                    Some(value) => apply(&mut parsed, short, Some(value))?,
                    None => eprintln!("3dslink: option requires an argument -- {short}"),
                }
                break;
            }
        } else {
            parsed.files.push(arg);
        }
    }
    Ok(parsed)
}

fn apply(args: &mut Args, option: char, value: Option<OsString>) -> Result<(), ExitCode> {
    match option {
        'a' => args.address = value,
        '0' => args.arg0 = value,
        'r' => {
            let retries = value.and_then(|value| number(&value.to_string_lossy()));
            let Some(retries) = retries else {
                eprintln!("--retries: Invalid argument");
                return Err(ExitCode::FAILURE);
            };
            args.retries = Some(retries);
        }
        's' => args.server = true,
        'h' => {
            help();
            return Err(ExitCode::SUCCESS);
        }
        'v' => {
            println!("{VERSION}");
            return Err(ExitCode::SUCCESS);
        }
        _ => {}
    }
    Ok(())
}

fn resolve(address: &OsString) -> Option<Ipv4Addr> {
    (address.to_str()?, 0)
        .to_socket_addrs()
        .ok()?
        .find_map(|found| match found {
            SocketAddr::V4(v4) => Some(*v4.ip()),
            SocketAddr::V6(_) => None,
        })
        .filter(|ip| !ip.is_broadcast())
}

fn find(retries: u32) -> io::Result<Option<Ipv4Addr>> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, PORT))?;
    let broadcast = SocketAddr::from((Ipv4Addr::BROADCAST, PORT));
    Ok(match discovery::search(&socket, broadcast, retries)? {
        Some(SocketAddr::V4(found)) => Some(*found.ip()),
        _ => None,
    })
}

/// Returns the exit code of a failure, which is -1 for a broken connection in the original.
fn upload(
    address: Ipv4Addr,
    name: &[u8],
    file: &mut File,
    size: u32,
    line: &CommandLine,
) -> Result<(), u8> {
    let Ok(mut stream) = TcpStream::connect(SocketAddrV4::new(address, PORT)) else {
        eprintln!("Connection to {address} failed");
        return Err(255);
    };
    let report = |error: transfer::Error| {
        eprintln!("{error}");
        match error {
            transfer::Error::Send("filename length" | "filename" | "file length", _) => 255,
            transfer::Error::Send("chunk size", _) => 255,
            _ => 1,
        }
    };
    transfer::offer(&mut stream, name, size).map_err(report)?;
    println!("Sending {}, {size} bytes", String::from_utf8_lossy(name));
    let sent = transfer::content(&mut stream, file).map_err(report)?;
    println!(
        "{} sent ({:.2}%), {} blocks",
        sent.bytes,
        (sent.bytes as f64 * 100.0) as f32 / size as f32,
        sent.chunks
    );
    transfer::finish(&mut stream, line).map_err(report)?;
    // The console may have closed the connection already.
    let _ = stream.shutdown(Shutdown::Write);
    Ok(())
}

/// Prints what the program on the console sends until it closes the connection.
fn serve() -> io::Result<()> {
    println!("starting server");
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, PORT))
        .inspect_err(|error| eprintln!("bind listen socket: {error}"))?;
    println!("server active ...");
    let (mut stream, _) = listener.accept()?;
    drop(listener);
    let mut buffer = [0; 256];
    let mut out = io::stdout().lock();
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(length) => {
                out.write_all(&buffer[..length])?;
                out.flush()?;
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => {
                eprintln!("recv: {error}");
                break;
            }
        }
    }
    writeln!(out, "exiting ... ")
}

fn main() -> ExitCode {
    if env::args_os().len() < 2 {
        help();
        return ExitCode::FAILURE;
    }
    let args = match parse(env::args_os().skip(1)) {
        Ok(args) => args,
        Err(code) => return code,
    };
    let mut files = args.files.iter();
    let Some(path) = files.next() else {
        help();
        return ExitCode::FAILURE;
    };

    let shown = path.to_string_lossy();
    let opened = File::open(path).and_then(|file| {
        let metadata = file.metadata()?;
        let size = u32::try_from(metadata.len()).map_err(io::Error::other)?;
        metadata
            .is_file()
            .then_some((file, size))
            .ok_or_else(|| io::ErrorKind::InvalidInput.into())
    });
    let Ok((mut file, size)) = opened else {
        eprintln!("Failed to open {shown}");
        return ExitCode::from(255);
    };

    let bytes = path.as_encoded_bytes();
    let separator = bytes
        .iter()
        .rposition(|&byte| byte == b'/')
        .or_else(|| bytes.iter().rposition(|&byte| byte == b'\\'));
    let name = &bytes[separator.map_or(0, |at| at + 1)..];
    let first = match &args.arg0 {
        Some(arg0) => arg0.as_encoded_bytes().to_vec(),
        None => [&b"sdmc:/3ds/"[..], name].concat(),
    };
    let line = match CommandLine::new(&first, files.map(|arg| arg.as_encoded_bytes())) {
        Ok(line) => line,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };

    let address = match &args.address {
        Some(address) => resolve(address),
        None => match find(args.retries.unwrap_or(10)) {
            Ok(Some(found)) => Some(found),
            Ok(None) => {
                println!("No response from 3DS!");
                return ExitCode::FAILURE;
            }
            Err(error) => {
                eprintln!("Failed to search for the 3DS: {error}");
                return ExitCode::FAILURE;
            }
        },
    };
    let Some(address) = address else {
        eprintln!("Invalid address");
        return ExitCode::FAILURE;
    };

    let result = upload(address, name, &mut file, size, &line);
    if args.server && serve().is_err() {
        return ExitCode::FAILURE;
    }
    result.map_or_else(ExitCode::from, |()| ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Args {
        parse(list.iter().map(OsString::from)).ok().unwrap()
    }

    #[test]
    fn options_stand_anywhere() {
        let parsed = args(&["a.3dsx", "-sa", "host", "--ret=0x10", "x", "--", "-s"]);
        assert!(parsed.server);
        assert_eq!(parsed.address, Some("host".into()));
        assert_eq!(parsed.retries, Some(16));
        assert_eq!(parsed.files, ["a.3dsx", "x", "-s"]);
    }

    #[test]
    fn skips_unknown_options() {
        let parsed = args(&["-x", "--nothing", "--arg", "v", "--args", "v", "-0z", "f"]);
        // "--arg" is short for both "--arg0" and "--args".
        assert_eq!(parsed.files, ["v", "f"]);
        assert_eq!(parsed.arg0, Some("z".into()));
    }

    #[test]
    fn numbers() {
        for (text, value) in [
            ("10", Some(10)),
            (" 010", Some(8)),
            ("0x1f", Some(31)),
            ("0x", Some(0)),
            ("7up", Some(7)),
            ("-1", Some(u32::MAX)),
            ("up", None),
            ("", None),
        ] {
            assert_eq!(number(text), value, "{text}");
        }
    }
}

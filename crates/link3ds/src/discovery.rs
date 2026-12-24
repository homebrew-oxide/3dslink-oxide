// SPDX-License-Identifier: GPL-3.0-only
//! Finds a console that waits for a program.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

const QUESTION: &[u8] = b"3dsboot";
const ANSWER: &[u8] = b"boot3ds";
const INTERVAL: Duration = Duration::from_millis(150);

/// Asks `target` up to `tries` times and returns where the answer came from. `socket` receives
/// the answers, which the console sends to [`PORT`](crate::PORT).
pub fn search(
    socket: &UdpSocket,
    target: SocketAddr,
    mut tries: u32,
) -> io::Result<Option<SocketAddr>> {
    let sender = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0))?;
    sender.set_broadcast(true)?;
    let mut buffer = [0; 256];
    while tries > 0 {
        tries -= 1;
        // Without a network this fails every time. The original tool reports it and goes on.
        if let Err(error) = sender.send_to(QUESTION, target) {
            eprintln!("sendto: {error}");
        }
        let next = Instant::now() + INTERVAL;
        while let Some(wait) = next.checked_duration_since(Instant::now()) {
            if wait.is_zero() {
                break;
            }
            socket.set_read_timeout(Some(wait))?;
            if let Ok((length, from)) = socket.recv_from(&mut buffer)
                && buffer[..length].starts_with(ANSWER)
            {
                return Ok(Some(from));
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    fn socket() -> UdpSocket {
        UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap()
    }

    #[test]
    fn asks_until_the_answer_comes() {
        let (console, answers) = (socket(), socket());
        let target = console.local_addr().unwrap();
        let back = answers.local_addr().unwrap();
        let console = thread::spawn(move || {
            let mut buffer = [0; 16];
            for _ in 0..2 {
                assert_eq!(console.recv(&mut buffer).unwrap(), 7);
                assert_eq!(&buffer[..7], QUESTION);
            }
            console.send_to(b"nonsense", back).unwrap();
            console.send_to(ANSWER, back).unwrap();
        });
        let found = search(&answers, target, 10).unwrap();
        console.join().unwrap();
        assert!(found.is_some());
    }

    #[test]
    fn gives_up() {
        let (console, answers) = (socket(), socket());
        let target = console.local_addr().unwrap();
        assert_eq!(search(&answers, target, 1).unwrap(), None);
    }
}

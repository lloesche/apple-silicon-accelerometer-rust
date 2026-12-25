//! Sends the readings to the programs and web pages that connect (see
//! [`crate::wire`]).
//!
//! Nothing here waits, so that it can run between two reports. What clients
//! say is thrown away.

use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream};
use std::time::{Duration, Instant};

use tungstenite::handshake::server::{ErrorResponse, Request, Response, ServerHandshake};
use tungstenite::handshake::MidHandshake;
use tungstenite::http::header::ORIGIN;
use tungstenite::http::StatusCode;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{accept_hdr_with_config, Error, HandshakeError, Message as Frame, WebSocket};

use crate::sensor::{Report, Sensor};
use crate::wire::Message;

/// Clients at one time; more are turned away.
const MOST: usize = 32;

/// How long a client may take over the handshake.
const PATIENCE: Duration = Duration::from_secs(2);

/// What may wait on this side for a client to read it, in bytes: a few
/// seconds of readings. macOS would keep minutes of them.
const BACKLOG: usize = 64 * 1024;

/// The accelerometer sets the pace of the messages. After so long without it the
/// others do.
const PAUSE: Duration = Duration::from_millis(50);

/// How often to look after the clients.
const PACE: Duration = Duration::from_millis(20);

/// The clients, and where new ones come in.
#[derive(Debug)]
pub struct Server {
    door: TcpListener,
    tended: Option<Instant>,
    /// Those still at the handshake, and since when.
    arriving: Vec<(Handshake, Instant)>,
    guests: Vec<WebSocket<TcpStream>>,
    /// What the sensors said last.
    latest: Message,
    sent: Option<Instant>,
}

type Handshake = MidHandshake<ServerHandshake<TcpStream, Check>>;
type Check = fn(&Request, Response) -> Result<Response, ErrorResponse>;

impl Server {
    /// Listens on this port of this Mac, and on no network. 0 takes any free
    /// one.
    pub fn open(port: u16) -> io::Result<Self> {
        let door = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        door.set_nonblocking(true)?;
        Ok(Self {
            door,
            tended: None,
            arriving: Vec::new(),
            guests: Vec::new(),
            latest: Message::default(),
            sent: None,
        })
    }

    /// The port it listens on.
    pub fn port(&self) -> io::Result<u16> {
        Ok(self.door.local_addr()?.port())
    }

    /// Takes in a report. With each of the accelerometer's, every client is sent
    /// what all sensors said last. One that does not keep up, or is gone, is let
    /// go; it can connect again.
    pub fn post(&mut self, report: &Report) {
        if !self.latest.take(report) {
            return;
        }
        let due = report.sensor == Sensor::Accelerometer
            || self.sent.is_none_or(|then| then.elapsed() >= PAUSE);
        if !due {
            return;
        }
        self.sent = Some(Instant::now());
        if self.guests.is_empty() {
            return;
        }
        let frame = Frame::text(self.latest.to_string());
        self.guests
            .retain_mut(|guest| guest.send(frame.clone()).is_ok());
    }

    /// Lets new clients in, and those go that say goodbye. To be called
    /// often: it does something about every 20 ms.
    pub fn tend(&mut self) {
        if self.tended.is_some_and(|then| then.elapsed() < PACE) {
            return;
        }
        self.tended = Some(Instant::now());

        self.guests.retain_mut(|guest| match guest.read() {
            Ok(Frame::Close(_)) => {
                // The library has a goodbye ready.
                let _ = guest.flush();
                false
            }
            Ok(_) => true,
            Err(Error::Io(e)) => e.kind() == ErrorKind::WouldBlock,
            Err(_) => false,
        });

        for (handshake, since) in std::mem::take(&mut self.arriving) {
            self.greet(handshake.handshake(), since);
        }
        while let Ok((stream, _)) = self.door.accept() {
            if self.arriving.len() + self.guests.len() < MOST && prepare(&stream).is_ok() {
                let config = WebSocketConfig::default()
                    .read_buffer_size(4 * 1024)
                    .write_buffer_size(0)
                    .max_message_size(Some(4 * 1024));
                let check: Check = check;
                self.greet(
                    accept_hdr_with_config(stream, check, Some(config)),
                    Instant::now(),
                );
            }
        }
    }

    /// Goes on with a client, as far as its handshake is.
    fn greet(
        &mut self,
        handshake: Result<WebSocket<TcpStream>, HandshakeError<ServerHandshake<TcpStream, Check>>>,
        since: Instant,
    ) {
        match handshake {
            Ok(mut guest) => {
                // Without waiting for the next report, if there was one.
                let told =
                    self.sent.is_none() || guest.send(Frame::text(self.latest.to_string())).is_ok();
                if told {
                    self.guests.push(guest);
                }
            }
            Err(HandshakeError::Interrupted(handshake)) if since.elapsed() < PATIENCE => {
                self.arriving.push((handshake, since));
            }
            Err(_) => {}
        }
    }
}

/// Every web page can make a browser connect to this Mac, but the browser says
/// which site the page is from, and the page cannot change that. Only pages
/// from this Mac are let in. Programs do not say, and are let in.
#[allow(clippy::result_large_err)] // tungstenite's
fn check(request: &Request, response: Response) -> Result<Response, ErrorResponse> {
    let from_here = request
        .headers()
        .get_all(ORIGIN)
        .iter()
        .all(|origin| origin.to_str().is_ok_and(is_this_mac));
    if from_here {
        return Ok(response);
    }
    let mut refusal = ErrorResponse::new(Some("only for pages from localhost".to_owned()));
    *refusal.status_mut() = StatusCode::FORBIDDEN;
    Err(refusal)
}

/// Whether an origin, such as `http://localhost:8080`, is `localhost` or a
/// loopback address.
fn is_this_mac(origin: &str) -> bool {
    let Some(place) = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
    else {
        return false;
    };
    let host = match place.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => host,
        _ => place,
    };
    let bare = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host);
    host == "localhost" || bare.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn prepare(stream: &TcpStream) -> io::Result<()> {
    stream.set_nonblocking(true)?;
    stream.set_nodelay(true)?;
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        let size = BACKLOG as libc::c_int;
        // SAFETY: the socket is open, and the option is a C int.
        let set = unsafe {
            libc::setsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_SNDBUF,
                (&raw const size).cast(),
                size_of_val(&size) as libc::socklen_t,
            )
        };
        if set != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_from_this_mac_are_told_apart() {
        for origin in [
            "http://localhost",
            "http://localhost:8080",
            "https://localhost:3000",
            "http://127.0.0.1:5173",
            "http://[::1]:8000",
            "http://[::1]",
        ] {
            assert!(is_this_mac(origin), "{origin}");
        }
        for origin in [
            "https://example.com",
            "http://localhost.example.com",
            "http://127.0.0.1.example.com:80",
            "http://localhost@example.com",
            "http://example.com:localhost",
            "http://192.168.1.5",
            "file://",
            "null",
            "",
        ] {
            assert!(!is_this_mac(origin), "{origin}");
        }
    }
}

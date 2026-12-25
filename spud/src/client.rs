//! For programs that want the readings from `spud`, those in the App Sandbox
//! included. There, the app needs the "Outgoing Connections (Client)"
//! permission, `com.apple.security.network.client`.
//!
//! ```no_run
//! let mut spud = spud::client::Client::new();
//! loop {
//!     // Once a frame. It connects by itself, now or when spud is there.
//!     spud.poll();
//!     if let Some([x, y, _]) = spud.pull() {
//!         println!("downhill is {x:+.2} to the right, {y:+.2} to the screen");
//!     }
//!     std::thread::sleep(std::time::Duration::from_millis(16));
//! }
//! ```

use std::io::{self, ErrorKind};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use tungstenite::handshake::MidHandshake;
use tungstenite::{client, ClientHandshake, Error, HandshakeError, Message as Frame, WebSocket};

use crate::wire::{Message, PORT};

/// So long without a message, and it connects anew; it tries as often.
const PATIENCE: Duration = Duration::from_secs(1);

/// Connecting takes far less on the same Mac, or fails at once.
const CONNECTING: Duration = Duration::from_millis(50);

/// How it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Readings come in.
    Live,
    /// `spud` does not run, or sends nothing.
    Absent,
    /// macOS does not let this app connect: it is in the App Sandbox and
    /// lacks the permission for outgoing connections.
    NotAllowed,
}

/// A connection to `spud` that comes back by itself.
#[derive(Debug)]
pub struct Client {
    port: u16,
    link: Option<Link>,
    tried: Option<Instant>,
    state: State,
    latest: Option<Message>,
}

#[derive(Debug)]
struct Link {
    /// Nothing only while it is worked on.
    line: Option<Line>,
    heard: Instant,
}

#[derive(Debug)]
enum Line {
    /// Still at the handshake.
    Opening(MidHandshake<ClientHandshake<TcpStream>>),
    Open(Box<WebSocket<TcpStream>>),
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    /// For the `spud` of this Mac; it need not run yet.
    pub fn new() -> Self {
        Self::at(PORT)
    }

    /// The same at another port, for tests.
    pub fn at(port: u16) -> Self {
        Self {
            port,
            link: None,
            tried: None,
            state: State::Absent,
            latest: None,
        }
    }

    /// Every message since the last call, the oldest first. To be called
    /// often, such as once a frame; it does not wait for `spud`.
    pub fn poll(&mut self) -> Vec<Message> {
        if self.link.is_none() && self.tried.is_none_or(|then| then.elapsed() >= PATIENCE) {
            self.tried = Some(Instant::now());
            match Link::open(self.port) {
                Ok(link) => self.link = Some(link),
                Err(error) => {
                    self.state = match error.kind() {
                        ErrorKind::PermissionDenied => State::NotAllowed,
                        _ => State::Absent,
                    }
                }
            }
        }
        let Some(link) = &mut self.link else {
            return Vec::new();
        };
        let mut news = Vec::new();
        let up = link.read(&mut news);
        if let Some(message) = news.last() {
            self.latest = Some(*message);
            self.state = State::Live;
        }
        if !up {
            // What was true then may not be now.
            *self = Self {
                tried: self.tried,
                ..Self::at(self.port)
            };
        }
        news
    }

    /// How it goes, as of the last [`Self::poll`].
    pub fn state(&self) -> State {
        self.state
    }

    /// The latest message. Nothing while there is no `spud`; so with all of
    /// these.
    pub fn latest(&self) -> Option<Message> {
        self.latest
    }

    /// The latest [`Message::pull`]: to the right, to the screen, and up, in g.
    pub fn pull(&self) -> Option<[f32; 3]> {
        self.latest?.pull
    }

    /// The latest [`Message::turning`], in degrees a second.
    pub fn turning(&self) -> Option<[f32; 3]> {
        self.latest?.turning
    }

    /// The latest [`Message::light`], in lux.
    pub fn light(&self) -> Option<f32> {
        self.latest?.light
    }

    /// The latest [`Message::lid`], in degrees.
    pub fn lid(&self) -> Option<f32> {
        self.latest?.lid
    }
}

impl Link {
    fn open(port: u16) -> io::Result<Self> {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let stream = TcpStream::connect_timeout(&address, CONNECTING)?;
        stream.set_nonblocking(true)?;
        let line = match client(format!("ws://{address}/"), stream) {
            Ok((socket, _)) => Line::Open(Box::new(socket)),
            Err(HandshakeError::Interrupted(handshake)) => Line::Opening(handshake),
            Err(HandshakeError::Failure(error)) => return Err(io::Error::other(error)),
        };
        Ok(Self {
            line: Some(line),
            heard: Instant::now(),
        })
    }

    /// Adds what came in; whether the connection is still good.
    fn read(&mut self, news: &mut Vec<Message>) -> bool {
        let mut socket = match self.line.take() {
            Some(Line::Open(socket)) => socket,
            Some(Line::Opening(handshake)) => match handshake.handshake() {
                Ok((socket, _)) => Box::new(socket),
                Err(HandshakeError::Interrupted(handshake)) => {
                    self.line = Some(Line::Opening(handshake));
                    return self.heard.elapsed() < PATIENCE;
                }
                Err(HandshakeError::Failure(_)) => return false,
            },
            None => return false,
        };
        let up = loop {
            match socket.read() {
                Ok(frame) => {
                    self.heard = Instant::now();
                    if let Frame::Text(text) = frame {
                        news.extend(Message::parse(text.as_bytes()));
                    }
                }
                Err(Error::Io(e)) if e.kind() == ErrorKind::WouldBlock => {
                    break self.heard.elapsed() < PATIENCE;
                }
                Err(_) => break false,
            }
        };
        self.line = Some(Line::Open(socket));
        up
    }
}

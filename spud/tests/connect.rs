//! Programs that connect to `spud`, with made-up reports.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::thread::sleep;
use std::time::{Duration, Instant};

use spud::client::{Client, State};
use spud::sensor::{Report, Sensor};
use spud::server::Server;

/// How a WebSocket is opened.
const REQUEST: &[u8] = b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: Upgrade\r\n\
    Upgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
    Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n";

fn motion(sensor: Sensor, axes: [i32; 3], time: f64) -> Report {
    let mut bytes = vec![0; 22];
    for (i, axis) in axes.iter().enumerate() {
        bytes[6 + 4 * i..10 + 4 * i].copy_from_slice(&axis.to_le_bytes());
    }
    Report {
        sensor,
        time,
        bytes,
    }
}

fn lid(angle: u8) -> Report {
    Report {
        sensor: Sensor::Lid,
        time: 1.0,
        bytes: vec![1, angle, 0],
    }
}

/// Runs the server until `done`, 5 seconds at most.
fn until(server: &mut Server, mut done: impl FnMut(&mut Server) -> bool) {
    let started = Instant::now();
    while !done(server) {
        assert!(started.elapsed() < Duration::from_secs(5), "it never came");
        server.tend();
        sleep(Duration::from_millis(5));
    }
}

fn connect(server: &Server) -> TcpStream {
    let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, server.port().unwrap())).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_millis(1)))
        .unwrap();
    stream
}

#[test]
fn a_client_gets_every_reading() {
    let mut server = Server::open(0).unwrap();
    let mut client = Client::at(server.port().unwrap());
    server.post(&lid(110));
    // The lid has not moved since, but a new client is told.
    until(&mut server, |_| {
        client.poll();
        client.lid() == Some(110.0)
    });
    assert_eq!(client.state(), State::Live);
    assert_eq!(client.pull(), None);

    // One message with everything for each of the accelerometer's reports.
    for n in 0..100 {
        server.post(&motion(Sensor::Gyroscope, [0, n * 65536, 0], 0.0));
        server.post(&motion(
            Sensor::Accelerometer,
            [n * 65536, 0, -65536],
            f64::from(n),
        ));
    }
    let mut news = Vec::new();
    until(&mut server, |_| {
        news.extend(client.poll());
        news.len() >= 100
    });
    assert_eq!(news.len(), 100);
    for (n, message) in news.iter().enumerate() {
        assert_eq!(message.time, (n as f64).max(1.0));
        assert_eq!(message.pull, Some([n as f32, 0.0, -1.0]));
        assert_eq!(message.turning, Some([0.0, n as f32, 0.0]));
        assert_eq!(message.lid, Some(110.0));
        assert_eq!(message.light, None);
    }
    assert_eq!(client.latest(), news.last().copied());
}

#[test]
fn a_client_comes_back_after_a_restart() {
    let mut server = Server::open(0).unwrap();
    let port = server.port().unwrap();
    let mut client = Client::at(port);
    server.post(&lid(90));
    until(&mut server, |_| {
        client.poll();
        client.state() == State::Live
    });

    drop(server);
    let started = Instant::now();
    while client.state() == State::Live {
        assert!(started.elapsed() < Duration::from_secs(5));
        client.poll();
    }
    assert_eq!(client.lid(), None, "what was true then may not be now");

    let mut server = Server::open(port).unwrap();
    server.post(&lid(45));
    until(&mut server, |_| {
        client.poll();
        client.lid() == Some(45.0)
    });
}

#[test]
fn who_does_not_read_does_not_hold_up_the_others() {
    const MANY: i32 = 100_000;
    let mut server = Server::open(0).unwrap();
    let mut lazy = connect(&server);
    lazy.write_all(REQUEST).unwrap();
    let mut client = Client::at(server.port().unwrap());
    server.post(&lid(90));
    until(&mut server, |_| {
        client.poll();
        client.state() == State::Live
    });

    let mut seen = 0;
    for n in 0..MANY {
        server.post(&motion(Sensor::Accelerometer, [n, 0, 0], 0.0));
        if n % 100 == 0 {
            seen += client.poll().len();
        }
    }
    until(&mut server, |_| {
        seen += client.poll().len();
        seen >= MANY as usize
    });

    // The lazy one was let go: after what had fitted, it ends.
    lazy.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut rest = Vec::new();
    let end = lazy.read_to_end(&mut rest);
    assert!(rest.starts_with(b"HTTP/1.1 101 "));
    assert!(
        end.is_ok(),
        "it is still connected, with {} bytes",
        rest.len()
    );
}

/// What comes back for a browser's request, sent in two parts, until `done`.
fn browse(server: &mut Server, origin: &str, done: impl Fn(&str) -> bool) -> String {
    let mut page = TcpStream::connect((Ipv4Addr::LOCALHOST, server.port().unwrap())).unwrap();
    page.set_read_timeout(Some(Duration::from_millis(1)))
        .unwrap();
    let (first, second) = REQUEST.split_at(30);
    page.write_all(first).unwrap();
    server.tend();
    sleep(Duration::from_millis(30));
    server.tend();
    let rest = second.strip_suffix(b"\r\n").unwrap();
    page.write_all(rest).unwrap();
    page.write_all(format!("Origin: {origin}\r\n\r\n").as_bytes())
        .unwrap();
    let mut got: Vec<u8> = Vec::new();
    until(server, |server| {
        let mut buffer = [0; 1024];
        if let Ok(n) = page.read(&mut buffer) {
            got.extend(&buffer[..n]);
        }
        server.post(&lid(91));
        done(&String::from_utf8_lossy(&got))
    });
    String::from_utf8_lossy(&got).into_owned()
}

#[test]
fn a_page_from_this_mac_gets_the_readings() {
    let mut server = Server::open(0).unwrap();
    let got = browse(&mut server, "http://localhost:8080", |got| {
        got.contains(r#""lid":91}"#)
    });
    assert!(got.starts_with("HTTP/1.1 101 "));
}

#[test]
fn a_page_from_elsewhere_gets_nothing() {
    let mut server = Server::open(0).unwrap();
    server.post(&lid(90));
    let got = browse(&mut server, "https://example.com", |got| {
        got.contains("\r\n\r\n")
    });
    assert!(got.starts_with("HTTP/1.1 403 "));
    assert!(!got.contains("lid"));
}

#[test]
fn who_says_nothing_is_sent_away() {
    let mut server = Server::open(0).unwrap();
    let mut silent = connect(&server);
    until(&mut server, |_| {
        !matches!(silent.read(&mut [0; 64]), Err(e) if matches!(
            e.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        ))
    });
}

#[test]
fn a_goodbye_is_answered() {
    let mut server = Server::open(0).unwrap();
    let mut page = connect(&server);
    page.write_all(REQUEST).unwrap();
    // Closing, normally (1000), masked with zeros.
    let goodbye = [0x88, 0x82, 0, 0, 0, 0, 0x03, 0xE8];
    let mut got = Vec::new();
    let mut said = false;
    until(&mut server, |server| {
        let mut buffer = [0; 1024];
        match page.read(&mut buffer) {
            Ok(0) => return true,
            Ok(n) => got.extend(&buffer[..n]),
            Err(_) => {}
        }
        if !said && !got.is_empty() {
            said = true;
            page.write_all(&goodbye).unwrap();
        }
        server.post(&lid(91));
        false
    });
    assert!(got.ends_with(&[0x88, 0x02, 0x03, 0xE8]));
}

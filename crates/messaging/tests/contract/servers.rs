//! What the stand-ins for the servers of OpenCode and of VS Code share.

use serde_json::Value;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

/// In milliseconds since 1970.
pub fn now() -> i64 {
    UNIX_EPOCH.elapsed().unwrap().as_millis() as i64
}

/// As the transcripts have it.
pub fn time() -> String {
    let now = "SELECT strftime('%Y-%m-%dT%H:%M:%fZ')";
    rusqlite::Connection::open_in_memory().unwrap().query_row(now, [], |r| r.get(0)).unwrap()
}

pub fn note(file: &Path, row: &Value) {
    let mut file = File::options().append(true).create(true).open(file).unwrap();
    file.write_all(format!("{row}\n").as_bytes()).unwrap();
}

pub fn wait_for_file(file: &Path) {
    for _ in 0..500 {
        if file.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("the server does not start");
}

/// So that no server outlives the test, however that ends.
pub fn ends_with(root: &Path) {
    let root = root.to_path_buf();
    std::thread::spawn(move || {
        while root.exists() {
            std::thread::sleep(Duration::from_millis(200));
        }
        std::process::exit(0);
    });
}

pub struct Http {
    pub method: String,
    pub path: String,
    pub body: Value,
    pub stream: TcpStream,
}

impl Http {
    pub fn read(stream: TcpStream) -> Option<Self> {
        let mut reader = BufReader::new(stream);
        let (mut first, mut line, mut length) = (String::new(), String::new(), 0);
        reader.read_line(&mut first).ok()?;
        while line != "\r\n" {
            line.clear();
            if reader.read_line(&mut line).ok()? == 0 {
                return None;
            }
            if let Some(count) = line.strip_prefix("Content-Length: ") {
                length = count.trim().parse().unwrap();
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).ok()?;
        let mut words = first.split_whitespace().map(String::from);
        let body = serde_json::from_slice(&body).unwrap_or_default();
        Some(Self { method: words.next()?, path: words.next()?, body, stream: reader.into_inner() })
    }

    pub fn answer(&mut self, status: u16, answer: &Value) {
        let body = if answer.is_null() { String::new() } else { answer.to_string() };
        let head = format!("HTTP/1.1 {status} OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n", body.len());
        let _ = self.stream.write_all((head + &body).as_bytes()); // Whoever asked may have left.
    }
}

/// Removes the folder also from under a program that is about to end.
pub fn remove(root: &Path) {
    for _ in 0..50 {
        if fs::remove_dir_all(root).is_ok() || !root.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

//! A static file server for end-to-end runs against a feed made on this machine (`scripts/e2e-linux-local.sh`):
//! `serve_dir <folder> <port>` answers `GET /<name>` with the file of that name in the folder, on 127.0.0.1.
//! It reads no other path (no `/`, no `..`), keeps no state and ends when it is killed.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};

fn handle(mut stream: TcpStream, dir: &Path) {
    let mut line = String::new();
    if BufReader::new(&stream).read_line(&mut line).is_err() {
        return;
    }
    let target = line.split_whitespace().nth(1).unwrap_or("/");
    let name = target.trim_start_matches('/').split('?').next().unwrap_or_default();
    let safe = !name.is_empty() && !name.contains('/') && !name.contains('\\') && name != "..";
    match safe.then(|| std::fs::read(dir.join(name))).and_then(Result::ok) {
        Some(body) => {
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
        None => {
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(dir), Some(port)) = (args.next(), args.next()) else {
        eprintln!("usage: serve_dir <folder> <port>");
        std::process::exit(2);
    };
    let dir = PathBuf::from(dir);
    let listener = TcpListener::bind(format!("127.0.0.1:{port}")).expect("the port is free");
    for stream in listener.incoming().flatten() {
        let dir = dir.clone();
        std::thread::spawn(move || handle(stream, &dir));
    }
}

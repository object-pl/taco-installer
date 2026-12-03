//! Builders for tests: a test signing key, signed feeds, package archives and a small HTTP server with `Range`
//! support that can break a download on purpose. Everything here is fake data.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Cursor, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use ed25519_dalek::{Signer, SigningKey, VerifyingKey};
use serde_json::{Value, json};

use crate::archive::sha256_bytes;
use crate::feed::host_triple;
use crate::keys::hex_encode;

/// A key pair for tests, derived from one byte.
pub struct TestKey(SigningKey);

impl TestKey {
    pub fn new(seed: u8) -> TestKey {
        TestKey(SigningKey::from_bytes(&[seed; 32]))
    }

    pub fn verifying(&self) -> VerifyingKey {
        self.0.verifying_key()
    }

    pub fn public_hex(&self) -> String {
        hex_encode(self.verifying().as_bytes())
    }

    /// The 64 raw bytes of the signature.
    pub fn sign(&self, bytes: &[u8]) -> Vec<u8> {
        self.0.sign(bytes).to_bytes().to_vec()
    }
}

/// One file of a package archive: name, content, executable.
pub type FileSpec = (&'static str, Vec<u8>, bool);

pub fn make_zip(files: &[(&str, Vec<u8>, bool)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes, exec) in files {
        // Stored, not deflated: some tests pack a whole program, and compressing it only slows them down.
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .unix_permissions(if *exec { 0o755 } else { 0o644 });
        zip.start_file(*name, options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

pub fn make_tar_zst(files: &[(&str, Vec<u8>, bool)]) -> Vec<u8> {
    let mut tar = tar::Builder::new(Vec::new());
    for (name, bytes, exec) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(if *exec { 0o755 } else { 0o644 });
        header.set_entry_type(tar::EntryType::Regular);
        tar.append_data(&mut header, name, &bytes[..]).unwrap();
    }
    let raw = tar.into_inner().unwrap();
    ruzstd::encoding::compress_to_vec(&raw[..], ruzstd::encoding::CompressionLevel::Fastest)
}

/// A package of a test feed.
#[derive(Clone)]
pub struct PackageSpec {
    pub id: String,
    pub version: String,
    pub depends: Vec<String>,
    pub files: Vec<FileSpec>,
    /// The triple the archive is offered for; the host's by default.
    pub triple: String,
    /// Declared in the feed instead of the real checksum, to test refusal.
    pub wrong_sha256: bool,
    /// Entries declared in the feed (JSON); `None` leaves them out so that the installer's defaults apply.
    pub entries: Option<Value>,
    /// The release notes address of the package.
    pub notes: Option<String>,
    /// The archive is these bytes as they are (an APK), not a zip or tar.zst of `files`.
    pub raw: Option<Vec<u8>>,
}

impl PackageSpec {
    pub fn new(id: &str, version: &str) -> PackageSpec {
        PackageSpec {
            id: id.into(),
            version: version.into(),
            depends: vec![],
            files: vec![("readme.txt", format!("{id} {version}\n").into_bytes(), false)],
            triple: host_triple().into(),
            wrong_sha256: false,
            entries: None,
            notes: None,
            raw: None,
        }
    }

    /// `node-runtime`: a stand-in `node` (`node.exe`).
    pub fn node_runtime(version: &str) -> PackageSpec {
        let mut p = PackageSpec::new("node-runtime", version);
        p.files.push(program(if cfg!(windows) { "node.exe" } else { "node" }, "node", version));
        p
    }

    /// `agent-kilo`: the script the agent entry names, and the package it needs.
    pub fn agent(id: &str, version: &str) -> PackageSpec {
        let script = match id {
            "agent-kilo" => "node_modules/@kilocode/cli/bin/kilo",
            other => panic!("no agent package {other}"),
        };
        let mut p = PackageSpec::new(id, version).depends(&["node-runtime"]);
        p.files.push((script, format!("// {id} {version}\n").into_bytes(), false));
        p
    }

    /// `taco-agent`: a stand-in program of that name. It needs no other package.
    pub fn taco_agent(version: &str) -> PackageSpec {
        let mut p = PackageSpec::new("taco-agent", version);
        p.files.push(program(if cfg!(windows) { "taco-agent.exe" } else { "taco-agent" }, "taco-agent", version));
        p
    }

    /// `rust-analyzer`: a stand-in program of that name.
    pub fn rust_analyzer(version: &str) -> PackageSpec {
        let mut p = PackageSpec::new("rust-analyzer", version);
        let name = if cfg!(windows) { "rust-analyzer.exe" } else { "rust-analyzer" };
        p.files.push(program(name, "rust-analyzer", version));
        p
    }

    /// `taco-android`: an APK that is a text naming its signer, which the fake adb of the tests reads.
    pub fn android(version: &str, signer: &str) -> PackageSpec {
        let mut p = PackageSpec::new("taco-android", version).only_target("aarch64-linux-android");
        p.raw = Some(format!("fake-apk signer={signer} version={version}\n").into_bytes());
        p
    }

    /// The editor: `taco` or `taco.exe`. On Linux the program is a script that prints its version.
    pub fn editor(version: &str) -> PackageSpec {
        let mut p = PackageSpec::new("taco-editor", version);
        p.files.push(program(if cfg!(windows) { "taco.exe" } else { "taco" }, "taco", version));
        p
    }

    /// The node: `taco-tray.exe` on Windows, `taco-node` on Linux.
    pub fn node(version: &str) -> PackageSpec {
        let mut p = PackageSpec::new("taco-node", version);
        p.files.push(program(if cfg!(windows) { "taco-tray.exe" } else { "taco-node" }, "taco-node", version));
        p
    }

    pub fn depends(mut self, ids: &[&str]) -> PackageSpec {
        self.depends = ids.iter().map(|s| s.to_string()).collect();
        self
    }

    pub fn only_target(mut self, triple: &str) -> PackageSpec {
        self.triple = triple.into();
        self
    }

    /// Adds a file of `size` bytes that does not compress, so that the archive is about that big.
    pub fn padding(mut self, size: usize) -> PackageSpec {
        let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
        let bytes = (0..size)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 24) as u8
            })
            .collect();
        self.files.push(("data/padding.bin", bytes, false));
        self
    }

    pub fn with_notes(mut self, url: &str) -> PackageSpec {
        self.notes = Some(url.into());
        self
    }

    pub fn wrong_checksum(mut self) -> PackageSpec {
        self.wrong_sha256 = true;
        self
    }

    pub fn archive_name(&self) -> String {
        let ext = if self.raw.is_some() {
            "apk"
        } else if self.triple.contains("windows") {
            "zip"
        } else {
            "tar.zst"
        };
        format!("{}-{}-{}.{ext}", self.id, self.version, self.triple)
    }

    pub fn archive(&self) -> Vec<u8> {
        if let Some(raw) = &self.raw {
            raw.clone()
        } else if self.triple.contains("windows") {
            make_zip(&self.files)
        } else {
            make_tar_zst(&self.files)
        }
    }
}

fn program(name: &'static str, label: &str, version: &str) -> FileSpec {
    if cfg!(windows) {
        (name, format!("MZ fake {label} {version}").into_bytes(), true)
    } else {
        (name, format!("#!/bin/sh\necho {label} {version}\n").into_bytes(), true)
    }
}

/// The installer's own package of a test feed (the `installer` block).
#[derive(Clone)]
pub struct InstallerSpec {
    pub version: String,
    pub files: Vec<FileSpec>,
    pub triple: String,
}

impl InstallerSpec {
    pub fn new(version: &str, files: Vec<FileSpec>) -> InstallerSpec {
        InstallerSpec { version: version.into(), files, triple: host_triple().into() }
    }

    pub fn archive_name(&self) -> String {
        let ext = if self.triple.contains("windows") { "zip" } else { "tar.zst" };
        format!("taco-installer-{}-{}.{ext}", self.version, self.triple)
    }

    pub fn archive(&self) -> Vec<u8> {
        if self.triple.contains("windows") { make_zip(&self.files) } else { make_tar_zst(&self.files) }
    }
}

/// A feed of a test, before it is signed.
#[derive(Clone)]
pub struct FeedSpec {
    pub format: u32,
    pub channel: String,
    pub published: String,
    pub expires: String,
    pub packages: Vec<PackageSpec>,
    pub workloads: Vec<(String, Vec<String>)>,
    pub next_keys: Vec<String>,
    /// The `installer` block; absent in most feeds, as it is optional.
    pub installer: Option<InstallerSpec>,
    /// Where the archives are served; `publish` fills it in.
    pub base_url: String,
}

impl FeedSpec {
    pub fn new(channel: &str) -> FeedSpec {
        FeedSpec {
            format: 1,
            channel: channel.into(),
            published: "2026-12-02T12:00:00Z".into(),
            expires: "2099-01-01T00:00:00Z".into(),
            packages: vec![],
            workloads: vec![],
            next_keys: vec![],
            installer: None,
            base_url: "http://127.0.0.1:9".into(),
        }
    }

    /// The editor workload as the feed of DESIGN.md defines it: the editor and the node, at one version.
    pub fn with_editor_workload(channel: &str, version: &str) -> FeedSpec {
        let mut f = FeedSpec::new(channel);
        f.packages = vec![PackageSpec::editor(version), PackageSpec::node(version)];
        f.workloads = vec![("editor".into(), vec!["taco-editor".into(), "taco-node".into()])];
        f
    }

    pub fn to_json(&self) -> Vec<u8> {
        let packages: Vec<Value> = self
            .packages
            .iter()
            .map(|p| {
                let archive = p.archive();
                let sha = if p.wrong_sha256 { sha256_bytes(b"not the archive") } else { sha256_bytes(&archive) };
                let mut target = json!({
                    "url": format!("{}/{}", self.base_url, p.archive_name()),
                    "sha256": sha,
                    "size": archive.len(),
                });
                if let Some(e) = &p.entries {
                    target["entries"] = e.clone();
                }
                let mut package = json!({
                    "id": p.id,
                    "version": p.version,
                    "title": p.id,
                    "license": "MIT",
                    "depends": p.depends,
                    "targets": { p.triple.clone(): target },
                });
                if let Some(n) = &p.notes {
                    package["notes"] = json!(n);
                }
                package
            })
            .collect();
        let workloads: Vec<Value> =
            self.workloads.iter().map(|(id, pk)| json!({ "id": id, "title": id, "packages": pk })).collect();
        let mut feed = json!({
            "format": self.format,
            "channel": self.channel,
            "published": self.published,
            "expires": self.expires,
            "next_keys": self.next_keys,
            "packages": packages,
            "workloads": workloads,
        });
        if let Some(i) = &self.installer {
            let archive = i.archive();
            feed["installer"] = json!({
                "version": i.version,
                "packages": { i.triple.clone(): {
                    "url": format!("{}/{}", self.base_url, i.archive_name()),
                    "sha256": sha256_bytes(&archive),
                    "size": archive.len(),
                } },
            });
        }
        serde_json::to_vec_pretty(&feed).unwrap()
    }

    /// Puts the feed, its signature and the archives on the server. Replaces what the same paths held.
    pub fn publish(&mut self, server: &FeedServer, key: &TestKey) {
        self.base_url = server.base_url();
        let json = self.to_json();
        let sig = key.sign(&json);
        for p in &self.packages {
            server.put(&format!("/{}", p.archive_name()), p.archive());
        }
        if let Some(i) = &self.installer {
            server.put(&format!("/{}", i.archive_name()), i.archive());
        }
        server.put(&format!("/{}.json", self.channel), json);
        server.put(&format!("/{}.json.sig", self.channel), sig);
    }
}

/// One request the server saw.
#[derive(Debug, Clone)]
pub struct Request {
    pub path: String,
    pub range_start: Option<u64>,
    pub status: u16,
}

#[derive(Default)]
struct Shared {
    files: Mutex<HashMap<String, Vec<u8>>>,
    /// For a path: send only this many body bytes of the next full response, then close the connection.
    break_once: Mutex<HashMap<String, usize>>,
    log: Mutex<Vec<Request>>,
    /// Milliseconds to wait after each 16 KiB of a body; 0 is full speed.
    slow_ms: std::sync::atomic::AtomicU64,
}

/// An HTTP server on a loopback port, for the feed and the archives of a test.
pub struct FeedServer {
    addr: SocketAddr,
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl FeedServer {
    pub fn start() -> FeedServer {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let shared = Arc::new(Shared::default());
        let stop = Arc::new(AtomicBool::new(false));
        let (s, st) = (shared.clone(), stop.clone());
        let thread = std::thread::spawn(move || {
            while !st.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let s = s.clone();
                        std::thread::spawn(move || {
                            let _ = handle(stream, &s);
                        });
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        FeedServer { addr, shared, stop, thread: Some(thread) }
    }

    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn put(&self, path: &str, bytes: Vec<u8>) {
        self.shared.files.lock().unwrap().insert(path.to_string(), bytes);
    }

    pub fn remove(&self, path: &str) {
        self.shared.files.lock().unwrap().remove(path);
    }

    /// The next full response for `path` stops after `bytes` bytes of body and closes the connection.
    pub fn break_next_download(&self, path: &str, bytes: usize) {
        self.shared.break_once.lock().unwrap().insert(path.to_string(), bytes);
    }

    /// Makes every download wait `ms` milliseconds after each 16 KiB, so that a test can act while one runs.
    pub fn set_slow(&self, ms: u64) {
        self.shared.slow_ms.store(ms, Ordering::Relaxed);
    }

    pub fn requests(&self) -> Vec<Request> {
        self.shared.log.lock().unwrap().clone()
    }
}

impl Drop for FeedServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Writes a body, in pieces with a pause between them when the server is set to be slow.
fn write_body(out: &mut TcpStream, body: &[u8], shared: &Shared) -> std::io::Result<()> {
    let slow = shared.slow_ms.load(Ordering::Relaxed);
    if slow == 0 {
        return out.write_all(body);
    }
    for piece in body.chunks(16 * 1024) {
        out.write_all(piece)?;
        out.flush()?;
        std::thread::sleep(Duration::from_millis(slow));
    }
    Ok(())
}

fn handle(stream: TcpStream, shared: &Shared) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut out = stream;
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
    let mut range_start = None;
    loop {
        let mut h = String::new();
        reader.read_line(&mut h)?;
        if h.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = h.split_once(':')
            && name.eq_ignore_ascii_case("range")
        {
            range_start = value
                .trim()
                .strip_prefix("bytes=")
                .and_then(|r| r.split('-').next())
                .and_then(|n| n.parse::<u64>().ok());
        }
    }
    let body = shared.files.lock().unwrap().get(&path).cloned();
    let Some(body) = body else {
        shared.log.lock().unwrap().push(Request { path, range_start, status: 404 });
        out.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
        return Ok(());
    };
    let total = body.len() as u64;
    match range_start {
        Some(start) if start < total => {
            shared.log.lock().unwrap().push(Request { path, range_start, status: 206 });
            let part = &body[start as usize..];
            write!(
                out,
                "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{}/{total}\r\nConnection: close\r\n\r\n",
                part.len(),
                total - 1
            )?;
            write_body(&mut out, part, shared)?;
        }
        Some(_) => {
            shared.log.lock().unwrap().push(Request { path, range_start, status: 416 });
            write!(
                out,
                "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )?;
        }
        None => {
            shared.log.lock().unwrap().push(Request { path: path.clone(), range_start, status: 200 });
            write!(
                out,
                "HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n"
            )?;
            let cut = shared.break_once.lock().unwrap().remove(&path);
            match cut {
                Some(n) => {
                    out.write_all(&body[..n.min(body.len())])?;
                    out.flush()?;
                    // Closing with the promised length unmet: the client sees a broken download.
                    let _ = out.shutdown(std::net::Shutdown::Both);
                }
                None => write_body(&mut out, &body, shared)?,
            }
        }
    }
    out.flush()
}

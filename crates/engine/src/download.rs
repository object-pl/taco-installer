//! Downloads over HTTP(S): small documents into memory, archives into a `.part` file that resumes after an
//! interrupted connection (HTTP `Range`) and is checked against its sha256 before anyone uses it.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::error::{Error, IoContext, Result};
use crate::keys::hex_encode;

/// How often one download may start again after the connection broke.
const MAX_ATTEMPTS: u32 = 6;

pub struct Http {
    agent: ureq::Agent,
    /// Set by another thread to stop a download at the next chunk. The partial file stays for a later resume.
    cancel: Option<Arc<AtomicBool>>,
}

impl Default for Http {
    fn default() -> Self {
        Self::new()
    }
}

fn net(url: &str, e: impl std::fmt::Display) -> Error {
    Error::Network { url: url.to_string(), message: e.to_string() }
}

impl Http {
    pub fn new() -> Http {
        Self::configured(None, None).expect("a client without a proxy always builds")
    }

    /// A client with an explicit proxy (`http://host:port`; without one the usual `HTTPS_PROXY` and `HTTP_PROXY`
    /// variables apply) and a flag that cancels downloads.
    pub fn configured(proxy: Option<&str>, cancel: Option<Arc<AtomicBool>>) -> Result<Http> {
        let mut builder = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_recv_body(Some(Duration::from_secs(120)));
        if let Some(p) = proxy.map(str::trim).filter(|p| !p.is_empty()) {
            let proxy = ureq::Proxy::new(p).map_err(|e| Error::Other(format!("invalid proxy {p:?}: {e}")))?;
            builder = builder.proxy(Some(proxy));
        }
        Ok(Http { agent: builder.build().into(), cancel })
    }

    fn cancelled(&self) -> bool {
        self.cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed))
    }

    /// A small document, at most `limit` bytes.
    pub fn get_bytes(&self, url: &str, limit: u64) -> Result<Vec<u8>> {
        if self.cancelled() {
            return Err(Error::Cancelled);
        }
        let resp = self.agent.get(url).call().map_err(|e| net(url, e))?;
        let mut body = resp.into_body();
        body.with_config().limit(limit).read_to_vec().map_err(|e| net(url, e))
    }

    /// Downloads `url` into `part`, continuing a file that is already there, and checks size (when the feed
    /// names one) and sha256. On a mismatch the file is deleted and the error names both checksums.
    pub fn download(
        &self,
        url: &str,
        part: &Path,
        sha256: &str,
        size: u64,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<()> {
        if let Some(dir) = part.parent() {
            fs::create_dir_all(dir).ctx(|| format!("create {}", dir.display()))?;
        }
        let mut last_error: Option<Error> = None;
        let mut attempts = 0;
        loop {
            if self.cancelled() {
                return Err(Error::Cancelled);
            }
            let have = fs::metadata(part).map(|m| m.len()).unwrap_or(0);
            if size > 0 && have > size {
                let _ = fs::remove_file(part);
                continue;
            }
            if size > 0 && have == size {
                break;
            }
            if attempts >= MAX_ATTEMPTS {
                return Err(last_error.unwrap_or_else(|| net(url, "too many interrupted connections")));
            }
            attempts += 1;
            match self.fetch_into(url, part, have, size, progress) {
                Ok(true) => break,
                Ok(false) => {}
                Err(e @ Error::Network { .. }) => {
                    last_error = Some(e);
                    std::thread::sleep(Duration::from_millis(200));
                }
                Err(e) => return Err(e),
            }
        }
        verify_file(part, sha256, size, url)
    }

    /// One request. `Ok(true)` when the body ended; `Ok(false)` when the connection broke after some bytes were
    /// written and the caller should resume.
    fn fetch_into(
        &self,
        url: &str,
        part: &Path,
        have: u64,
        size: u64,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<bool> {
        let mut req = self.agent.get(url);
        if have > 0 {
            req = req.header("Range", format!("bytes={have}-"));
        }
        let resp = match req.call() {
            Ok(r) => r,
            Err(ureq::Error::StatusCode(416)) if have > 0 => {
                // The server has nothing past `have`: the file is complete or wrong; start over.
                let _ = fs::remove_file(part);
                return Ok(false);
            }
            Err(e) => return Err(net(url, e)),
        };
        let status = resp.status().as_u16();
        let resume = status == 206 && have > 0 && content_range_start(&resp) == Some(have);
        let mut file = if resume {
            OpenOptions::new().append(true).open(part).ctx(|| format!("open {}", part.display()))?
        } else {
            File::create(part).ctx(|| format!("create {}", part.display()))?
        };
        let mut done = if resume { have } else { 0 };
        let total = if size > 0 { size } else { 0 };
        let mut body = resp.into_body();
        let mut reader = body.as_reader();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            if self.cancelled() {
                let _ = file.flush();
                return Err(Error::Cancelled);
            }
            match reader.read(&mut buf) {
                Ok(0) => {
                    file.flush().ctx(|| format!("write {}", part.display()))?;
                    return Ok(size == 0 || done >= size);
                }
                Ok(n) => {
                    file.write_all(&buf[..n]).ctx(|| format!("write {}", part.display()))?;
                    done += n as u64;
                    progress(done, total);
                }
                Err(_) => {
                    let _ = file.flush();
                    return Ok(false);
                }
            }
        }
    }
}

fn content_range_start(resp: &ureq::http::Response<ureq::Body>) -> Option<u64> {
    let v = resp.headers().get("content-range")?.to_str().ok()?;
    // bytes 100-199/200
    let rest = v.strip_prefix("bytes ")?;
    rest.split(['-', '/']).next()?.trim().parse().ok()
}

/// Checks a finished file; deletes it when it is wrong.
pub fn verify_file(path: &Path, sha256: &str, size: u64, what: &str) -> Result<()> {
    let len = fs::metadata(path).ctx(|| format!("stat {}", path.display()))?.len();
    let mut f = File::open(path).ctx(|| format!("open {}", path.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).ctx(|| format!("read {}", path.display()))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    drop(f);
    let actual = hex_encode(&h.finalize());
    if (size > 0 && len != size) || !actual.eq_ignore_ascii_case(sha256) {
        let _ = fs::remove_file(path);
        return Err(Error::Checksum {
            what: what.to_string(),
            expected: sha256.to_string(),
            actual: if size > 0 && len != size { format!("{actual} ({len} bytes, expected {size})") } else { actual },
        });
    }
    Ok(())
}

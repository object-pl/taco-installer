//! Extraction of package archives (`zip` and `tar.zst`) and the per-file checksums the installer keeps.
//!
//! Entries are checked before anything is written: no absolute paths, no `..`, no links. Nothing in an
//! archive is executed.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::error::{Error, IoContext, Result};
use crate::keys::hex_encode;

/// A limit on what one archive may unpack to, against archive bombs.
const MAX_UNPACKED: u64 = 4 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Zip,
    TarZst,
}

impl Format {
    /// From the `archive` field of the feed, or from the end of the URL.
    pub fn detect(declared: Option<&str>, url: &str) -> Result<Format> {
        let name = declared.unwrap_or(url).to_ascii_lowercase();
        let name = name.split(['?', '#']).next().unwrap_or("");
        if name.ends_with("zip") {
            Ok(Format::Zip)
        } else if name.ends_with("tar.zst") || name.ends_with("tzst") {
            Ok(Format::TarZst)
        } else {
            Err(Error::Archive(format!("cannot tell the archive format of {url} (zip or tar.zst)")))
        }
    }
}

/// A relative path that stays inside the destination.
fn safe_relative(name: &str) -> Result<PathBuf> {
    let p = Path::new(name);
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::Normal(s) => out.push(s),
            Component::CurDir => {}
            _ => return Err(Error::UnsafeArchive(name.to_string())),
        }
    }
    if out.as_os_str().is_empty() {
        return Err(Error::UnsafeArchive(name.to_string()));
    }
    Ok(out)
}

/// Whether a folder entry names the destination itself (`./`, `.`), which `tar -C dir .` writes first. Nothing
/// is made for it.
fn is_root_entry(name: &str) -> bool {
    Path::new(name).components().all(|c| matches!(c, Component::CurDir))
}

pub fn extract(archive: &Path, format: Format, dest: &Path) -> Result<()> {
    fs::create_dir_all(dest).ctx(|| format!("create {}", dest.display()))?;
    match format {
        Format::Zip => extract_zip(archive, dest),
        Format::TarZst => extract_tar_zst(archive, dest),
    }
}

fn write_file(dest: &Path, rel: &Path, reader: &mut dyn Read, executable: bool, budget: &mut u64) -> Result<()> {
    let target = dest.join(rel);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).ctx(|| format!("create {}", parent.display()))?;
    }
    let mut out = File::create(&target).ctx(|| format!("create {}", target.display()))?;
    let mut limited = reader.take(budget.saturating_add(1));
    let n = io::copy(&mut limited, &mut out).ctx(|| format!("write {}", target.display()))?;
    if n > *budget {
        return Err(Error::Archive("the archive unpacks to more than 4 GiB".into()));
    }
    *budget -= n;
    out.flush().ctx(|| format!("write {}", target.display()))?;
    set_executable(&target, executable)?;
    Ok(())
}

#[cfg(unix)]
fn set_executable(path: &Path, executable: bool) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = if executable { 0o755 } else { 0o644 };
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).ctx(|| format!("chmod {}", path.display()))
}

#[cfg(not(unix))]
fn set_executable(_path: &Path, _executable: bool) -> Result<()> {
    Ok(())
}

fn extract_zip(archive: &Path, dest: &Path) -> Result<()> {
    let file = File::open(archive).ctx(|| format!("open {}", archive.display()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| Error::Archive(e.to_string()))?;
    let mut budget = MAX_UNPACKED;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| Error::Archive(e.to_string()))?;
        let name = entry.name().map_err(|e| Error::Archive(e.to_string()))?.into_owned();
        if entry.is_symlink() {
            return Err(Error::UnsafeArchive(format!("{name} (a link)")));
        }
        if entry.is_dir() && is_root_entry(&name) {
            continue;
        }
        let rel = safe_relative(&name)?;
        if entry.is_dir() {
            fs::create_dir_all(dest.join(&rel)).ctx(|| format!("create {name}"))?;
            continue;
        }
        let executable = entry.unix_mode().is_some_and(|m| m & 0o111 != 0);
        write_file(dest, &rel, &mut entry, executable, &mut budget)?;
    }
    Ok(())
}

fn extract_tar_zst(archive: &Path, dest: &Path) -> Result<()> {
    let file = File::open(archive).ctx(|| format!("open {}", archive.display()))?;
    let decoder = ruzstd::decoding::StreamingDecoder::new(io::BufReader::new(file))
        .map_err(|e| Error::Archive(format!("zstd: {e}")))?;
    let mut tar = tar::Archive::new(decoder);
    let mut budget = MAX_UNPACKED;
    for entry in tar.entries().map_err(|e| Error::Archive(e.to_string()))? {
        let mut entry = entry.map_err(|e| Error::Archive(e.to_string()))?;
        let name = entry.path().map_err(|e| Error::Archive(e.to_string()))?.to_string_lossy().into_owned();
        let kind = entry.header().entry_type();
        if kind.is_dir() && is_root_entry(&name) {
            continue;
        }
        if kind.is_dir() {
            let rel = safe_relative(&name)?;
            fs::create_dir_all(dest.join(&rel)).ctx(|| format!("create {name}"))?;
        } else if kind.is_file() {
            let rel = safe_relative(&name)?;
            let executable = entry.header().mode().is_ok_and(|m| m & 0o111 != 0);
            write_file(dest, &rel, &mut entry, executable, &mut budget)?;
        } else if kind.is_pax_global_extensions() || kind.is_pax_local_extensions() || kind.is_gnu_longname() {
            continue;
        } else {
            return Err(Error::UnsafeArchive(format!("{name} (not a plain file or folder)")));
        }
    }
    Ok(())
}

pub fn sha256_file(path: &Path) -> Result<String> {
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
    Ok(hex_encode(&h.finalize()))
}

pub fn sha256_bytes(bytes: &[u8]) -> String {
    hex_encode(&Sha256::digest(bytes))
}

/// The checksums of every file under `dir`, keyed by the path relative to it with `/` separators.
pub fn hash_tree(dir: &Path) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out)?;
    Ok(out)
}

fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, String>) -> Result<()> {
    for e in fs::read_dir(dir).ctx(|| format!("read {}", dir.display()))? {
        let e = e.ctx(|| format!("read {}", dir.display()))?;
        let path = e.path();
        let ft = e.file_type().ctx(|| format!("stat {}", path.display()))?;
        if ft.is_dir() {
            walk(base, &path, out)?;
        } else if ft.is_file() {
            let rel = path.strip_prefix(base).unwrap_or(&path);
            let key =
                rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
            out.insert(key, sha256_file(&path)?);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{make_tar_zst, make_zip};

    fn files() -> Vec<(&'static str, Vec<u8>, bool)> {
        vec![("taco", b"binary".to_vec(), true), ("share/readme.txt", b"hello".to_vec(), false)]
    }

    #[test]
    fn a_tar_made_with_tar_c_dir_dot_has_a_root_entry_that_is_skipped() {
        let mut tar = tar::Builder::new(Vec::new());
        let mut dir = tar::Header::new_gnu();
        dir.set_entry_type(tar::EntryType::Directory);
        dir.set_mode(0o755);
        dir.set_size(0);
        tar.append_data(&mut dir, "./", &b""[..]).unwrap();
        let mut file = tar::Header::new_gnu();
        file.set_entry_type(tar::EntryType::Regular);
        file.set_mode(0o755);
        file.set_size(6);
        tar.append_data(&mut file, "./taco", &b"binary"[..]).unwrap();
        let raw = tar.into_inner().unwrap();
        let bytes = ruzstd::encoding::compress_to_vec(&raw[..], ruzstd::encoding::CompressionLevel::Fastest);
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("a.tar.zst");
        fs::write(&archive, bytes).unwrap();
        let out = dir.path().join("out");
        extract(&archive, Format::TarZst, &out).unwrap();
        assert_eq!(fs::read(out.join("taco")).unwrap(), b"binary");
    }

    #[test]
    fn zip_and_tar_zst_unpack_the_same_tree() {
        let dir = tempfile::tempdir().unwrap();
        for (name, bytes, fmt) in
            [("a.zip", make_zip(&files()), Format::Zip), ("a.tar.zst", make_tar_zst(&files()), Format::TarZst)]
        {
            let archive = dir.path().join(name);
            fs::write(&archive, bytes).unwrap();
            let out = dir.path().join(format!("out-{name}"));
            extract(&archive, fmt, &out).unwrap();
            let tree = hash_tree(&out).unwrap();
            assert_eq!(tree.keys().cloned().collect::<Vec<_>>(), ["share/readme.txt", "taco"]);
            assert_eq!(tree["taco"], sha256_bytes(b"binary"));
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_ne!(fs::metadata(out.join("taco")).unwrap().permissions().mode() & 0o111, 0);
                assert_eq!(fs::metadata(out.join("share/readme.txt")).unwrap().permissions().mode() & 0o111, 0);
            }
        }
    }

    #[test]
    fn paths_that_leave_the_folder_are_refused() {
        for bad in ["../evil", "/abs", "a/../../b"] {
            assert!(safe_relative(bad).is_err(), "{bad}");
        }
        assert!(safe_relative("a/b.txt").is_ok());
        assert!(safe_relative("./a").is_ok());
    }

    #[test]
    fn an_archive_entry_with_dotdot_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("evil.zip");
        fs::write(&archive, make_zip(&[("../evil.txt", b"x".to_vec(), false)])).unwrap();
        let out = dir.path().join("out");
        assert!(matches!(extract(&archive, Format::Zip, &out), Err(Error::UnsafeArchive(_))));
        assert!(!dir.path().join("evil.txt").exists());
    }

    #[test]
    fn format_detection() {
        assert_eq!(Format::detect(None, "https://x/a.zip").unwrap(), Format::Zip);
        assert_eq!(Format::detect(None, "https://x/a.tar.zst?x=1").unwrap(), Format::TarZst);
        assert_eq!(Format::detect(Some("zip"), "https://x/download").unwrap(), Format::Zip);
        assert!(Format::detect(None, "https://x/a.rar").is_err());
    }
}

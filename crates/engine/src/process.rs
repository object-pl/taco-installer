//! Which programs run from a folder of the install. The editor is replaced only when it is closed, so the
//! engine asks before it switches, removes or repairs `taco-editor`.

use std::path::{Path, PathBuf};

/// One running program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    pub pid: u32,
    pub exe: PathBuf,
}

/// The programs whose executable file is inside `dir` (any depth). Programs that cannot be inspected (other
/// users', protected) are not listed.
pub fn running_in(dir: &Path) -> Vec<Running> {
    if !dir.exists() {
        return Vec::new();
    }
    platform::running_in(dir)
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;

    pub fn running_in(dir: &Path) -> Vec<Running> {
        let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        let mut out = Vec::new();
        let Ok(entries) = std::fs::read_dir("/proc") else { return out };
        for e in entries.flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
            let Ok(exe) = std::fs::read_link(e.path().join("exe")) else { continue };
            // A program whose file was replaced while it runs reads "<path> (deleted)".
            let text = exe.to_string_lossy();
            let exe = PathBuf::from(text.strip_suffix(" (deleted)").unwrap_or(&text).to_string());
            if exe.starts_with(&dir) {
                out.push(Running { pid, exe });
            }
        }
        out.sort_by_key(|r| r.pid);
        out
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod platform {
    use super::*;

    pub fn running_in(_dir: &Path) -> Vec<Running> {
        Vec::new()
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };

    /// Lower case, backslashes, no verbatim prefix: how two spellings of one path are compared.
    fn normal(p: &str) -> String {
        let p = p.strip_prefix("\\\\?\\").unwrap_or(p);
        p.replace('/', "\\").to_lowercase()
    }

    pub fn running_in(dir: &Path) -> Vec<Running> {
        let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        let mut prefix = normal(&dir.to_string_lossy());
        if !prefix.ends_with('\\') {
            prefix.push('\\');
        }
        let mut out = Vec::new();
        // SAFETY: plain Win32 calls with buffers of the sizes passed to them; every handle opened is closed.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return out;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut more = Process32FirstW(snapshot, &mut entry);
            while more != 0 {
                let pid = entry.th32ProcessID;
                let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                if !process.is_null() {
                    let mut buf = [0u16; 1024];
                    let mut len = buf.len() as u32;
                    if QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut len) != 0 {
                        let exe = String::from_utf16_lossy(&buf[..len as usize]);
                        // The path as the process was started with, and as the system spells it in full.
                        let full = std::fs::canonicalize(&exe).map(|p| p.to_string_lossy().into_owned());
                        if normal(&exe).starts_with(&prefix) || full.is_ok_and(|f| normal(&f).starts_with(&prefix)) {
                            out.push(Running { pid, exe: PathBuf::from(exe) });
                        }
                    }
                    CloseHandle(process);
                }
                more = Process32NextW(snapshot, &mut entry);
            }
            CloseHandle(snapshot);
        }
        out.sort_by_key(|r| r.pid);
        out
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    #[test]
    fn a_program_started_from_the_folder_is_found_until_it_ends() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("sub").join("taco");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        // A shell that waits in its builtin `read` on a pipe the test holds open, so it is one process for as
        // long as the test wants. Waiting for `sleep` instead made the shell fork, and for a moment the forked
        // child was a second process with the shell's file as its program (two found, one expected).
        let shell = ["/bin/sh", "/usr/bin/sh"].into_iter().find(|p| Path::new(p).exists()).unwrap();
        std::fs::copy(shell, &exe).unwrap();
        assert!(running_in(dir.path()).is_empty());
        // `spawn` returns after the exec, so the shell is already the program of the process.
        let mut child = Command::new(&exe).args(["-c", "read line"]).stdin(Stdio::piped()).spawn().unwrap();
        let found = running_in(dir.path());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].pid, child.id());
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(running_in(dir.path()).is_empty());
    }
}

// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading and safe writing of user files: always the whole old or whole new version on disk
use crate::most::{Failure, ReadOnlyReason, Fingerprint, Outcome};
use rustix::fs::{Access, Mode};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const MOST: u64 = 1 << 30;

impl Outcome {
    pub fn success() -> Self {
        Self::error(Failure::NoneX, "")
    }
    pub fn error(error: Failure, detail: impl Into<String>) -> Self {
        Self { error, detail: detail.into(), line: 0 }
    }
}
impl From<io::Error> for Outcome {
    fn from(e: io::Error) -> Self {
        use io::ErrorKind as K;
        let kind = match e.kind() {
            K::NotFound => Failure::Missing,
            K::PermissionDenied => Failure::Access,
            K::StorageFull | K::QuotaExceeded | K::FileTooLarge => Failure::DiskFull,
            K::ReadOnlyFilesystem => Failure::ReadOnlyDisk,
            K::IsADirectory => Failure::NotAFile,
            _ => Failure::OtherFailure,
        };
        Self::error(kind, e.to_string())
    }
}
impl From<rustix::io::Errno> for Outcome {
    fn from(e: rustix::io::Errno) -> Self {
        io::Error::from(e).into()
    }
}

fn from_metadata(m: &fs::Metadata) -> Fingerprint {
    Fingerprint { exists: true, inode: m.ino(), extent: m.size(), seconds: m.mtime(), nano: m.mtime_nsec() }
}
pub fn fingerprint(path: &str) -> Fingerprint {
    fs::metadata(path).map(|m| from_metadata(&m)).unwrap_or(Fingerprint { exists: false, inode: 0, extent: 0, seconds: 0, nano: 0 })
}

pub fn read(path: &Path, procedure: impl Fn(u64, u64) -> bool) -> Result<(Vec<u8>, Fingerprint), Outcome> {
    // A pipe or device would block reading forever
    if !fs::metadata(path)?.is_file() {
        return Err(Outcome::error(Failure::NotAFile, ""));
    }
    for attempt in 0.. {
        let mut f = File::open(path)?;
        let pred = from_metadata(&f.metadata()?);
        if pred.extent > MOST {
            return Err(Outcome::error(Failure::TooBig, ""));
        }
        let mut data = Vec::with_capacity(pred.extent as usize + 1);
        loop {
            let read_count = (&mut f).take(1 << 20).read_to_end(&mut data)?;
            if !procedure(data.len() as u64, pred.extent) {
                return Err(Outcome::error(Failure::Cancelled, ""));
            }
            if data.len() as u64 > MOST {
                return Err(Outcome::error(Failure::TooBig, ""));
            }
            if read_count == 0 {
                break;
            }
        }
        // Someone is writing to it: retry to avoid a half old, half new version
        let po = from_metadata(&f.metadata()?);
        if po == pred || attempt == 3 {
            return Ok((data, po));
        }
    }
    unreachable!()
}

pub fn read_only_reason(path: &Path) -> (ReadOnlyReason, String) {
    let Err(e) = rustix::fs::access(path, Access::WRITE_OK) else { return (ReadOnlyReason::Nil, String::new()) };
    if e == rustix::io::Errno::ROFS {
        return (ReadOnlyReason::ReadOnlyDisk, String::new());
    }
    match fs::metadata(path) {
        Ok(m) if m.uid() != rustix::process::geteuid().as_raw() => (ReadOnlyReason::ForeignFile, user_name(m.uid())),
        Ok(_) => (ReadOnlyReason::WriteDenied, String::new()),
        Err(_) => (ReadOnlyReason::Nil, String::new()),
    }
}
fn user_name(uid: u32) -> String {
    let t = fs::read_to_string("/etc/passwd").unwrap_or_default();
    let wanted = uid.to_string();
    t.lines().map(|r| r.split(':').collect::<Vec<_>>()).find(|p| p.get(2) == Some(&wanted.as_str())).map_or(wanted.clone(), |p| p[0].to_string())
}

/// Where a symlink really leads, even if the target does not exist
fn link_target(path: &Path) -> io::Result<PathBuf> {
    let mut c = path.to_path_buf();
    for _ in 0..40 {
        match fs::read_link(&c) {
            Ok(further) => c = c.parent().unwrap_or(Path::new("/")).join(further),
            Err(_) => return Ok(c),
        }
    }
    Err(io::Error::other("ELOOP"))
}

/// expected: version the user last saw; a different one on disk is not overwritten
pub fn save(data: &[u8], path: &Path, expected: Option<&Fingerprint>) -> Result<Fingerprint, Outcome> {
    save_via(data, path, expected, |f, d| f.write_all(d))
}

fn save_via(data: &[u8], path: &Path, expected: Option<&Fingerprint>, write_out: impl Fn(&mut File, &[u8]) -> io::Result<()>) -> Result<Fingerprint, Outcome> {
    let goal = link_target(path)?;
    let original = match fs::metadata(&goal) {
        Ok(m) => Some(m),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let matching = |m: &Option<fs::Metadata>| match (expected, m) {
        (Some(c), Some(m)) => *c == from_metadata(m),
        (Some(c), None) => !c.exists,
        (None, _) => true,
    };
    if !matching(&original) {
        return Err(Outcome::error(Failure::Changed, ""));
    }
    if let Some(m) = &original {
        if !m.is_file() {
            return Err(Outcome::error(Failure::NotAFile, ""));
        }
        // Rename would overwrite even a read-only file
        rustix::fs::access(&goal, Access::WRITE_OK)?;
        // Rename would leave other hard links on the old version
        if m.nlink() > 1 {
            return in_place(data, &goal, &write_out);
        }
    }
    let folder = goal.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    cleanup_after_crash(folder, &goal);
    let aside_path = aside_name(folder, &goal);
    let mut f = match OpenOptions::new().write(true).create_new(true).mode(if original.is_some() { 0o600 } else { 0o666 }).open(&aside_path) {
        Ok(f) => f,
        // The file is writable, the folder is not
        Err(e) if original.is_some() && e.kind() == io::ErrorKind::PermissionDenied => return in_place(data, &goal, &write_out),
        Err(e) => return Err(e.into()),
    };
    let erase = |e: Outcome| {
        let _ = fs::remove_file(&aside_path);
        e
    };
    if let Some(m) = &original {
        if !transfer_permissions(&f, &goal, m) {
            erase(Outcome::success());
            return in_place(data, &goal, &write_out);
        }
    }
    write_out(&mut f, data).and_then(|_| f.sync_all()).map_err(|e| erase(e.into()))?;
    if !matching(&fs::metadata(&goal).ok()) {
        return Err(erase(Outcome::error(Failure::Changed, "")));
    }
    if let Err(e) = fs::rename(&aside_path, &goal) {
        erase(Outcome::success());
        // A file that is its own mount point cannot be replaced by rename
        return if original.is_some() && e.kind() == io::ErrorKind::ResourceBusy { in_place(data, &goal, &write_out) } else { Err(e.into()) };
    }
    if let Ok(s) = File::open(folder) {
        let _ = s.sync_all();
    }
    Ok(from_metadata(&f.metadata()?))
}

/// Owner, permissions and extended attributes (ACL too); false = owner cannot be kept
fn transfer_permissions(f: &File, goal: &Path, m: &fs::Metadata) -> bool {
    let mine = f.metadata().map(|n| (n.uid(), n.gid())).unwrap_or_default();
    if mine != (m.uid(), m.gid()) && std::os::unix::fs::fchown(f, Some(m.uid()), Some(m.gid())).is_err() {
        return false;
    }
    let mut names = vec![0u8; 65536];
    if let Ok(n) = rustix::fs::listxattr(goal, &mut names) {
        for j in names[..n].split(|&b| b == 0).filter(|j| !j.is_empty()) {
            let mut h = vec![0u8; 65536];
            if let Ok(n) = rustix::fs::getxattr(goal, j, &mut h) {
                let _ = rustix::fs::fsetxattr(f, j, &h[..n], rustix::fs::XattrFlags::empty());
            }
        }
    }
    rustix::fs::fchmod(f, Mode::from_raw_mode(m.mode() & 0o7777)).is_ok()
}

/// Last resort in-place write; preallocates space so a full disk cannot leave half a file
fn in_place(data: &[u8], goal: &Path, write_out: &impl Fn(&mut File, &[u8]) -> io::Result<()>) -> Result<Fingerprint, Outcome> {
    let mut f = OpenOptions::new().write(true).open(goal)?;
    let former = f.metadata()?.size();
    if data.len() as u64 > former {
        if let Err(e) = rustix::fs::fallocate(&f, rustix::fs::FallocateFlags::empty(), 0, data.len() as u64) {
            if e != rustix::io::Errno::OPNOTSUPP {
                let _ = f.set_len(former);
                return Err(e.into());
            }
        }
    }
    write_out(&mut f, data)?;
    f.set_len(data.len() as u64)?;
    f.sync_all()?;
    Ok(from_metadata(&f.metadata()?))
}

const SUFFIX: &str = ".save_dialog~";
fn prefix(goal: &Path) -> String {
    let j: String = goal.file_name().unwrap_or_default().to_string_lossy().chars().take(48).collect();
    format!(".{j}.")
}
fn aside_name(folder: &Path, goal: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    folder.join(format!("{}{}-{}{SUFFIX}", prefix(goal), std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)))
}
fn cleanup_after_crash(folder: &Path, goal: &Path) {
    let beginning = prefix(goal);
    let Ok(list) = fs::read_dir(folder) else { return };
    for p in list.flatten() {
        let name: OsString = p.file_name();
        let Some(pid) = name.to_str().and_then(|j| j.strip_prefix(&beginning)?.strip_suffix(SUFFIX)?.split('-').next()?.parse::<u32>().ok()) else { continue };
        if pid != std::process::id() && !Path::new(&format!("/proc/{pid}")).exists() {
            let _ = fs::remove_file(p.path());
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    pub struct Folder(pub PathBuf);
    impl Folder {
        pub fn fresh_one() -> Self {
            static N: AtomicU64 = AtomicU64::new(0);
            let p = std::env::temp_dir().join(format!("editor-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        pub fn file(&self, j: &str, d: &[u8]) -> PathBuf {
            let p = self.0.join(j);
            fs::write(&p, d).unwrap();
            p
        }
        pub fn contents(&self) -> Vec<String> {
            let mut v: Vec<_> = fs::read_dir(&self.0).unwrap().map(|p| p.unwrap().file_name().to_string_lossy().into_owned()).collect();
            v.sort();
            v
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn keeps_permissions_and_link() {
        let s = Folder::fresh_one();
        let p = s.file("script.sh", b"prior");
        fs::set_permissions(&p, fs::Permissions::from_mode(0o751)).unwrap();
        symlink("script.sh", s.0.join("link")).unwrap();
        save(b"newer", &s.0.join("link"), Some(&fingerprint(p.to_str().unwrap()))).unwrap();
        assert!(fs::symlink_metadata(s.0.join("link")).unwrap().is_symlink());
        assert_eq!(fs::read(&p).unwrap(), b"newer");
        assert_eq!(fs::metadata(&p).unwrap().mode() & 0o7777, 0o751);
        assert_eq!(s.contents(), ["link", "script.sh"]);
    }

    #[test]
    fn dangling_link_creates_target() {
        let s = Folder::fresh_one();
        symlink("goal.txt", s.0.join("link")).unwrap();
        save(b"text", &s.0.join("link"), None).unwrap();
        assert_eq!(fs::read(s.0.join("goal.txt")).unwrap(), b"text");
        assert!(fs::symlink_metadata(s.0.join("link")).unwrap().is_symlink());
    }

    #[test]
    fn hard_link_stays_shared() {
        let s = Folder::fresh_one();
        let p = s.file("a", b"puvodni dlouhy text");
        fs::hard_link(&p, s.0.join("b")).unwrap();
        save(b"short_code", &p, None).unwrap();
        assert_eq!(fs::read(s.0.join("b")).unwrap(), b"short_code");
        save(&[b'x'; 9000], &p, None).unwrap();
        assert_eq!(fs::read(s.0.join("b")).unwrap(), [b'x'; 9000]);
    }

    #[test]
    fn keeps_foreign_change() {
        let s = Folder::fresh_one();
        let p = s.file("a", b"mine");
        let o = fingerprint(p.to_str().unwrap());
        fs::write(&p, b"nekdo jiny").unwrap();
        assert_eq!(save(b"newer", &p, Some(&o)).unwrap_err().error, Failure::Changed);
        assert_eq!(fs::read(&p).unwrap(), b"nekdo jiny");
        let o = fingerprint(p.to_str().unwrap());
        fs::remove_file(&p).unwrap();
        assert_eq!(save(b"newer", &p, Some(&o)).unwrap_err().error, Failure::Changed);
        assert!(s.contents().is_empty());
    }

    #[test]
    fn plny_disk_nechá_starou_podobu() {
        let s = Folder::fresh_one();
        let p = s.file("a", b"stara cela podoba");
        let e = save_via(b"nova podoba, ktera se nevejde", &p, None, |f, d| {
            f.write_all(&d[..10])?;
            Err(io::Error::from(io::ErrorKind::StorageFull))
        }).unwrap_err();
        assert_eq!(e.error, Failure::DiskFull);
        assert_eq!(fs::read(&p).unwrap(), b"stara cela podoba");
        assert_eq!(s.contents(), ["a"]);
    }

    #[test]
    fn system_disk_full() {
        if std::env::var_os("EDITOR_TEST_FULL").is_none() {
            let v = std::process::Command::new("bash").args(["-c", "trap '' XFSZ; ulimit -f 8; exec \"$0\" --exact zapis::testy::plny_disk_od_systemu --nocapture"]).arg(std::env::current_exe().unwrap()).env("EDITOR_TEST_FULL", "1").output().unwrap();
            assert!(v.status.success(), "{}", String::from_utf8_lossy(&v.stdout));
            return;
        }
        let s = Folder::fresh_one();
        let p = s.file("a", b"former");
        assert_eq!(save(&[b'x'; 100_000], &p, None).unwrap_err().error, Failure::DiskFull);
        assert_eq!(fs::read(&p).unwrap(), b"former");
        // The path without rename too: space is allocated up front
        fs::hard_link(&p, s.0.join("b")).unwrap();
        assert_eq!(save(&[b'x'; 100_000], &p, None).unwrap_err().error, Failure::DiskFull);
        assert_eq!(fs::read(&p).unwrap(), b"former");
        assert_eq!(s.contents(), ["a", "b"]);
    }

    #[test]
    fn read_only_explains_refusal() {
        let s = Folder::fresh_one();
        let p = s.file("a", b"nech me");
        fs::set_permissions(&p, fs::Permissions::from_mode(0o444)).unwrap();
        if rustix::process::geteuid().is_root() { return }
        assert_eq!(read_only_reason(&p).0, ReadOnlyReason::WriteDenied);
        assert_eq!(save(b"newer", &p, None).unwrap_err().error, Failure::Access);
        assert_eq!(fs::read(&p).unwrap(), b"nech me");
        assert_eq!(read_only_reason(Path::new("/etc/hostname")), (ReadOnlyReason::ForeignFile, "root".into()));
        assert_eq!(read(&s.0, |_, _| true).unwrap_err().error, Failure::NotAFile);
    }

    #[test]
    fn writable_file_locked_folder() {
        if rustix::process::geteuid().is_root() { return }
        let s = Folder::fresh_one();
        let p = s.file("a", b"stary text");
        fs::set_permissions(&s.0, fs::Permissions::from_mode(0o555)).unwrap();
        let v = save(b"fresh", &p, None);
        fs::set_permissions(&s.0, fs::Permissions::from_mode(0o755)).unwrap();
        v.unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"fresh");
    }

    /// Real kill -9 during save, many times; the file must always be whole
    #[test]
    fn crash_during_write() {
        let piece = |z: u8| vec![z; 3_000_000];
        if let Some(c) = std::env::var_os("EDITOR_TEST_CRASH") {
            for i in 0u32.. {
                save(&piece(b'a' + (i % 26) as u8), Path::new(&c), None).unwrap();
            }
        }
        let s = Folder::fresh_one();
        let p = s.file("a", &piece(b'a'));
        let mut drafts = 0;
        for i in 0..40u64 {
            let mut d = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", "write::tests::crash_during_write"]).env("EDITOR_TEST_CRASH", &p).stdout(std::process::Stdio::null()).spawn().unwrap();
            std::thread::sleep(std::time::Duration::from_micros(4000 + i * 700));
            d.kill().unwrap();
            d.wait().unwrap();
            let t = fs::read(&p).unwrap();
            assert!(t.len() == 3_000_000 && t.iter().all(|z| *z == t[0]), "corrupted file after crash {i}");
            drafts += (s.contents().len() > 1) as u32;
        }
        assert!(drafts > 0, "no crash hit the write, the test verified nothing");
        save(b"done", &p, None).unwrap();
        assert_eq!(s.contents(), ["a"], "leftovers after a crash get cleaned up");
    }
}

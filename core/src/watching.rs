// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Watches folders of open files, as programs replace files with new ones on save
use rustix::fd::{AsRawFd, OwnedFd};
use rustix::fs::inotify::{self, CreateFlags, WatchFlags};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub struct Tracker {
    fd: Option<OwnedFd>,
    folders: HashMap<PathBuf, i32>,
}

pub fn new_watcher() -> Box<Tracker> {
    Box::new(Tracker { fd: inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).ok(), folders: HashMap::new() })
}

impl Tracker {
    pub fn descriptor(&self) -> i32 {
        self.fd.as_ref().map_or(-1, |f| f.as_raw_fd())
    }

    pub fn track(&mut self, paths: &Vec<String>) {
        let Some(fd) = &self.fd else { return };
        let mut wanted = std::collections::HashSet::new();
        for c in paths {
            wanted.extend(Path::new(c).parent().map(Path::to_path_buf));
            // Symlink: its target is what changes
            wanted.extend(std::fs::canonicalize(c).ok().and_then(|c| c.parent().map(Path::to_path_buf)));
        }
        self.folders.retain(|s, wd| wanted.contains(s) || { let _ = inotify::remove_watch(fd, *wd); false });
        for s in wanted {
            if !self.folders.contains_key(&s) {
                if let Ok(wd) = inotify::add_watch(fd, &s, WatchFlags::CLOSE_WRITE | WatchFlags::MOVED_TO | WatchFlags::MOVED_FROM | WatchFlags::DELETE | WatchFlags::CREATE | WatchFlags::MODIFY | WatchFlags::ATTRIB) {
                    self.folders.insert(s, wd);
                }
            }
        }
    }

    /// Drains pending events; comparing fingerprints tells what really changed
    pub fn selection(&self) {
        let Some(fd) = &self.fd else { return };
        let mut b = [0u8; 8192];
        while matches!(rustix::io::read(fd, &mut b), Ok(n) if n > 0) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::write::{fingerprint, tests::Folder};

    fn waiting(s: &Tracker) -> bool {
        let mut b = [0u8; 4096];
        rustix::io::read(s.fd.as_ref().unwrap(), &mut b).is_ok()
    }

    #[test]
    fn detects_overwrite_and_replace() {
        let s = Folder::fresh_one();
        let p = s.file("a", b"1");
        let c = p.to_str().unwrap().to_string();
        let mut h = new_watcher();
        h.track(&vec![c.clone()]);
        assert!(!waiting(&h));
        let o = fingerprint(&c);
        std::fs::write(&p, b"22").unwrap();
        assert!(waiting(&h) && fingerprint(&c) != o);
        h.selection();
        let o = fingerprint(&c);
        std::fs::rename(s.file("b", b"33"), &p).unwrap();
        assert!(waiting(&h) && fingerprint(&c) != o);
        h.track(&vec![]);
        h.selection();
        std::fs::write(&p, b"4").unwrap();
        assert!(!waiting(&h));
    }
}

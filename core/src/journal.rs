// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Backup of an unsaved tab: a base with the whole text plus a journal of every edit
use crate::most::{Failure, TabMeta, TextEncoding, LineEndings, Fingerprint, Outcome};
use ropey::Rope;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;

const IMMEDIATE_LIMIT: usize = 256 * 1024;

#[derive(Default)]
struct Status {
    cancelled: Mutex<bool>,
    base_done: AtomicBool,
    error: AtomicBool,
    syncing: AtomicBool,
    base_on_disk: AtomicBool,
}

pub struct Journal {
    folder: PathBuf,
    id: String,
    order: u64,
    file: File,
    len: u64,
    base: u64,
    /// Previous journal, still written to until the new base is complete
    old: Option<File>,
    status: Arc<Status>,
}

pub struct Recovery {
    pub text: Rope,
    pub meta: Option<TabMeta>,
    order: u64,
    valid_length: u64,
    base: u64,
}

fn open_private(p: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(p)
}
pub fn prepare_folder(p: &Path) -> io::Result<()> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(p)
}
fn name(folder: &Path, id: &str, order: u64, co: &str) -> PathBuf {
    folder.join(format!("{id}-{order}.{co}"))
}
fn sum(d: &[u8]) -> u32 {
    d.iter().fold(0x811c_9dc5, |s, &b| (s ^ b as u32).wrapping_mul(0x0100_0193))
}
fn record(kind: u8, body: &[&[u8]]) -> Vec<u8> {
    let mut v = vec![kind];
    v.extend((body.iter().map(|t| t.len()).sum::<usize>() as u64).to_le_bytes());
    body.iter().for_each(|t| v.extend(*t));
    v.extend(sum(&v).to_le_bytes());
    v
}

impl Journal {
    pub fn fresh(folder: &Path, id: &str, text: &Rope, meta: &TabMeta, previous: Option<Journal>) -> io::Result<Journal> {
        prepare_folder(folder)?;
        let order = previous.as_ref().map_or_else(|| files(folder, id).last().map_or(1, |p| p + 1), |p| p.order + 1);
        let mut file = open_private(&name(folder, id, order, "journal"))?;
        let z = record(b'M', &[to_json(meta).to_string().as_bytes()]);
        file.write_all(&z)?;
        let status = Arc::new(Status::default());
        // Only a base that survives power loss may replace the old pair
        let replaces = previous.is_some();
        let d = Journal { folder: folder.into(), id: id.into(), order, file, len: z.len() as u64, base: text.len_bytes() as u64, old: previous.map(|p| p.file), status: status.clone() };
        let (s, i, t) = (d.folder.clone(), d.id.clone(), text.clone());
        let write_out = move |persistent: bool| -> io::Result<()> {
            let temporary = name(&s, &i, order, "base~");
            let mut f = open_private(&temporary)?;
            let v = t.chunks().try_for_each(|k| f.write_all(k.as_bytes())).and_then(|_| if persistent { f.sync_all() } else { Ok(()) });
            status.base_on_disk.store(persistent && v.is_ok(), SeqCst);
            let cancelled = status.cancelled.lock().unwrap();
            if v.is_err() || *cancelled {
                let _ = fs::remove_file(&temporary);
                return v;
            }
            fs::rename(&temporary, name(&s, &i, order, "base"))?;
            status.base_done.store(true, SeqCst);
            files(&s, &i).into_iter().filter(|p| *p < order).for_each(|p| erase_order(&s, &i, p));
            Ok(())
        };
        if text.len_bytes() <= IMMEDIATE_LIMIT {
            write_out(replaces)?;
        } else {
            let status = d.status.clone();
            std::thread::spawn(move || if write_out(true).is_err() { status.error.store(true, SeqCst) });
        }
        Ok(d)
    }

    pub fn resume(folder: &Path, id: &str, o: &Recovery) -> io::Result<Journal> {
        let mut file = OpenOptions::new().write(true).create(true).truncate(false).mode(0o600).open(name(folder, id, o.order, "journal"))?;
        // Drop the partial tail after a crash, or later records would be unreadable
        file.set_len(o.valid_length)?;
        file.seek(SeekFrom::End(0))?;
        let status = Status { base_done: true.into(), ..Default::default() };
        Ok(Journal { folder: folder.into(), id: id.into(), order: o.order, file, len: o.valid_length, base: o.base, old: None, status: Arc::new(status) })
    }

    /// Whole text replaced: later edits do not fit the old base and must not go to the old journal
    pub fn cut_off(&mut self) {
        self.old = None;
    }

    fn append_record(&mut self, z: &[u8]) -> io::Result<()> {
        if self.status.base_done.load(SeqCst) {
            self.old = None;
        }
        if let Some(s) = &mut self.old {
            let _ = s.write_all(z);
        }
        self.file.write_all(z)?;
        self.len += z.len() as u64;
        Ok(())
    }
    pub fn adjustment(&mut self, pos: usize, erase: usize, insert: &str) -> io::Result<()> {
        self.append_record(&record(b'U', &[&(pos as u64).to_le_bytes(), &(erase as u64).to_le_bytes(), insert.as_bytes()]))
    }
    pub fn meta(&mut self, m: &TabMeta) -> io::Result<()> {
        self.append_record(&record(b'M', &[to_json(m).to_string().as_bytes()]))
    }
    pub fn has_outgrown(&self) -> bool {
        self.status.base_done.load(SeqCst) && self.len > (1 << 20).max(self.base / 2)
    }
    pub fn is_broken(&self) -> bool {
        self.status.error.load(SeqCst)
    }
    /// Flushes to disk against power loss; a program crash is survived without it
    pub fn sync(&self) {
        if self.status.syncing.swap(true, SeqCst) {
            return;
        }
        let status = self.status.clone();
        let base = (status.base_done.load(SeqCst) && !status.base_on_disk.load(SeqCst)).then(|| name(&self.folder, &self.id, self.order, "base"));
        match self.file.try_clone() {
            Ok(f) => drop(std::thread::spawn(move || {
                let _ = f.sync_all();
                if base.is_some_and(|c| File::open(c).and_then(|z| z.sync_all()).is_ok()) {
                    status.base_on_disk.store(true, SeqCst);
                }
                status.syncing.store(false, SeqCst)
            })),
            Err(_) => status.syncing.store(false, SeqCst),
        }
    }
    pub fn discard(self) {
        *self.status.cancelled.lock().unwrap() = true;
        erase(&self.folder, &self.id);
    }
}

fn split(j: &str) -> Option<(&str, u64, &str)> {
    let (id, remainder) = j.split_once('-')?;
    let (order, co) = remainder.split_once('.')?;
    Some((id, order.parse().ok()?, co))
}
fn all_items(folder: &Path) -> Vec<(String, u64, String)> {
    let Ok(d) = fs::read_dir(folder) else { return Vec::new() };
    d.flatten().filter_map(|p| split(p.file_name().to_str()?).map(|(a, b, c)| (a.to_string(), b, c.to_string()))).collect()
}
fn files(folder: &Path, id: &str) -> BTreeSet<u64> {
    all_items(folder).into_iter().filter(|(i, ..)| i == id).map(|(_, p, _)| p).collect()
}
fn erase_order(folder: &Path, id: &str, p: u64) {
    ["base", "base~", "journal"].iter().for_each(|c| drop(fs::remove_file(name(folder, id, p, c))));
}
pub fn erase(folder: &Path, id: &str) {
    files(folder, id).into_iter().for_each(|p| erase_order(folder, id, p));
}
pub fn exists(folder: &Path, id: &str) -> bool {
    all_items(folder).iter().any(|(i, _, c)| i == id && c == "base")
}
pub fn orphans(folder: &Path, known: &[String]) -> Vec<String> {
    let v: BTreeSet<String> = all_items(folder).into_iter().filter(|(i, _, c)| c == "base" && !known.contains(i)).map(|(i, ..)| i).collect();
    v.into_iter().collect()
}

pub fn restore(folder: &Path, id: &str) -> Option<Recovery> {
    // A new base may replace the old one between listing and reading, so list again
    restore_once(folder, id).or_else(|| restore_once(folder, id))
}
fn restore_once(folder: &Path, id: &str) -> Option<Recovery> {
    for p in files(folder, id).into_iter().rev() {
        // Journal first: the old pair is deleted base first, so the whole journal matches the base
        let journal = fs::read(name(folder, id, p, "journal")).unwrap_or_default();
        let Some(base) = fs::read(name(folder, id, p, "base")).ok().and_then(|d| String::from_utf8(d).ok()) else { continue };
        let mut o = Recovery { text: Rope::from_str(&base), meta: None, order: p, valid_length: 0, base: base.len() as u64 };
        loop {
            let remainder = &journal[o.valid_length as usize..];
            let Some(len) = replay(&mut o, remainder) else { break };
            o.valid_length += len;
        }
        return Some(o);
    }
    None
}
fn replay(o: &mut Recovery, d: &[u8]) -> Option<u64> {
    let n = u64::from_le_bytes(d.get(1..9)?.try_into().ok()?) as usize;
    let end = n.checked_add(9)?;
    let checksum = d.get(end..end.checked_add(4)?)?;
    if sum(&d[..end]).to_le_bytes() != checksum {
        return None;
    }
    let body = &d[9..end];
    match d[0] {
        b'M' => o.meta = serde_json::from_slice(body).ok().map(|v| from_json(&v)),
        b'U' => {
            let c = |i: usize| body.get(i..i + 8).map(|b| u64::from_le_bytes(b.try_into().unwrap()) as usize);
            let (pos, how_many, text) = (c(0)?, c(8)?, std::str::from_utf8(&body[16..]).ok()?);
            if pos.checked_add(how_many)? > o.text.len_chars() {
                return None;
            }
            o.text.remove(pos..pos + how_many);
            o.text.insert(pos, text);
        }
        _ => return None,
    }
    Some(end as u64 + 4)
}

// --- List of open tabs

fn to_json(m: &TabMeta) -> Value {
    json!({ "id": m.id, "path": m.path, "encoding": m.encoding.repr, "line_endings": m.line_endings.repr, "cursor": m.cursor, "anchor": m.anchor, "top": m.top, "changed": m.changed, "closed": m.closed, "label": m.label,
        "fingerprint": [m.fingerprint.exists as i64, m.fingerprint.inode as i64, m.fingerprint.extent as i64, m.fingerprint.seconds, m.fingerprint.nano] })
}
fn from_json(v: &Value) -> TabMeta {
    let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    let n = |k: &str| v[k].as_u64().unwrap_or(0);
    let o = |i: usize| v["fingerprint"][i].as_i64().unwrap_or(0);
    TabMeta {
        id: s("id"), path: s("path"), label: s("label"), cursor: n("cursor") as usize, anchor: n("anchor") as usize, top: n("top") as usize,
        encoding: TextEncoding { repr: n("encoding").min(TextEncoding::Latin2.repr as u64) as u8 }, line_endings: LineEndings { repr: n("line_endings").min(LineEndings::Mixed.repr as u64) as u8 },
        changed: v["changed"].as_bool().unwrap_or(false), closed: v["closed"].as_i64().unwrap_or(0),
        fingerprint: Fingerprint { exists: o(0) != 0, inode: o(1) as u64, extent: o(2) as u64, seconds: o(3), nano: o(4) },
    }
}
pub fn load_session(folder: &Path) -> (Vec<TabMeta>, String) {
    let v: Value = fs::read(folder.join("tabs.json")).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
    // The id is also a file name, foreign characters are not allowed
    let tabs = v["tabs"].as_array().map(|a| a.iter().map(from_json).filter(|m| !m.id.is_empty() && m.id.bytes().all(|b| b.is_ascii_alphanumeric())).collect()).unwrap_or_default();
    (tabs, v["is_active"].as_str().unwrap_or_default().to_string())
}

pub struct Saver {
    input: Option<mpsc::Sender<Vec<u8>>>,
    thread: Option<JoinHandle<()>>,
}
impl Saver {
    pub fn fresh(folder: PathBuf) -> Self {
        let (input, queue) = mpsc::channel::<Vec<u8>>();
        let thread = std::thread::spawn(move || {
            while let Ok(mut d) = queue.recv() {
                while let Ok(n) = queue.try_recv() {
                    d = n;
                }
                let aside_path = folder.join("tabs.json~");
                let _ = prepare_folder(&folder).and_then(|_| open_private(&aside_path)).and_then(|mut f| f.write_all(&d).and_then(|_| f.sync_data())).and_then(|_| fs::rename(&aside_path, folder.join("tabs.json")));
            }
        });
        Self { input: Some(input), thread: Some(thread) }
    }
    pub fn save(&self, tabs: &[TabMeta], is_active: &str) {
        let d = json!({ "version": 1, "is_active": is_active, "tabs": tabs.iter().map(to_json).collect::<Vec<_>>() });
        let _ = self.input.as_ref().unwrap().send(serde_json::to_vec_pretty(&d).unwrap());
    }
}
impl Drop for Saver {
    fn drop(&mut self) {
        self.input = None;
        self.thread.take().map(JoinHandle::join);
    }
}

/// Only one running editor may own the backup folder
pub struct HeldLock(#[allow(dead_code)] Option<File>);
pub fn lock(folder: &Path) -> Result<HeldLock, Outcome> {
    prepare_folder(folder)?;
    let f = OpenOptions::new().write(true).create(true).truncate(false).mode(0o600).open(folder.join("lockscreen"))?;
    match rustix::fs::flock(&f, rustix::fs::FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(HeldLock(Some(f))),
        Err(rustix::io::Errno::WOULDBLOCK) => Err(Outcome::error(Failure::InUse, "")),
        // Some network drives do not support locks
        Err(_) => Ok(HeldLock(None)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::write::tests::Folder;

    pub fn meta() -> TabMeta {
        from_json(&json!({"id": "a1", "path": "/tmp/kůň.txt", "encoding": TextEncoding::Windows1250.repr, "line_endings": 1, "cursor": 7, "fingerprint": [1, 2, 3, 4, 5]}))
    }

    #[test]
    fn replays_edits_and_description() {
        let s = Folder::fresh_one();
        let mut d = Journal::fresh(&s.0, "a1", &Rope::from_str("Žluť kůň"), &meta(), None).unwrap();
        d.adjustment(4, 0, "oučký").unwrap();
        d.adjustment(0, 1, "ž").unwrap();
        let o = restore(&s.0, "a1").unwrap();
        assert_eq!(o.text.to_string(), "žluťoučký kůň");
        assert_eq!(o.meta, Some(meta()));
    }

    #[test]
    fn truncated_end_still_resumable() {
        let s = Folder::fresh_one();
        let mut d = Journal::fresh(&s.0, "a1", &Rope::from_str(""), &meta(), None).unwrap();
        for (i, z) in "příliš".chars().enumerate() {
            d.adjustment(i, 0, &z.to_string()).unwrap();
        }
        let p = name(&s.0, "a1", 1, "journal");
        let entire = fs::read(&p).unwrap();
        // Crash at any byte: always a prefix of the words, never garbage
        for n in 0..entire.len() {
            fs::write(&p, &entire[..n]).unwrap();
            assert!("příliš".starts_with(&restore(&s.0, "a1").unwrap().text.to_string()));
        }
        let mut corrupted = entire.clone();
        *corrupted.last_mut().unwrap() ^= 1;
        fs::write(&p, &corrupted).unwrap();
        let o = restore(&s.0, "a1").unwrap();
        assert_eq!(o.text.to_string(), "příli");
        Journal::resume(&s.0, "a1", &o).unwrap().adjustment(5, 0, "ž").unwrap();
        assert_eq!(restore(&s.0, "a1").unwrap().text.to_string(), "příliž");
    }

    #[test]
    fn background_base_keeps_edits() {
        let s = Folder::fresh_one();
        let big = Rope::from_str(&"dlouhý řádek textu\n".repeat(200_000));
        let mut d = Journal::fresh(&s.0, "a1", &big, &meta(), None).unwrap();
        while !d.status.base_done.load(SeqCst) {
            std::thread::yield_now();
        }
        d.adjustment(0, 0, "první ").unwrap();
        let mut ted = big.clone();
        ted.insert(0, "první ");
        let mut d = Journal::fresh(&s.0, "a1", &ted, &meta(), Some(d)).unwrap();
        d.adjustment(0, 0, "druhý ").unwrap();
        ted.insert(0, "druhý ");
        // Whether the new base is complete or not, recovery gives the same text
        assert_eq!(restore(&s.0, "a1").unwrap().text, ted);
        while !d.status.base_done.load(SeqCst) {
            std::thread::yield_now();
        }
        assert_eq!(restore(&s.0, "a1").unwrap().text, ted);
        d.discard();
        assert!(s.contents().is_empty(), "{:?}", s.contents());
    }

    #[test]
    fn old_journal_stays_separate() {
        let s = Folder::fresh_one();
        let mut old = Journal::fresh(&s.0, "a1", &Rope::from_str("puvodni text"), &meta(), None).unwrap();
        old.adjustment(0, 0, "x").unwrap();
        let journal = File::open(name(&s.0, "a1", 1, "journal")).unwrap();
        let len = journal.metadata().unwrap().len();
        let fresh = Rope::from_str(&"uplne jiny text ".repeat(100_000));
        let mut d = Journal::fresh(&s.0, "a1", &fresh, &meta(), Some(old)).unwrap();
        d.cut_off();
        d.adjustment(5, 3, "y").unwrap();
        // Crash before the new base is complete returns the old text, not a mix of both
        assert_eq!(journal.metadata().unwrap().len(), len);
        while !d.status.base_done.load(SeqCst) { std::thread::yield_now() }
        assert!(restore(&s.0, "a1").unwrap().text.to_string().starts_with("uplneyny text"));
    }

    #[test]
    fn mid_write_discard_cleans() {
        let s = Folder::fresh_one();
        Journal::fresh(&s.0, "a1", &Rope::from_str(&"x".repeat(20_000_000)), &meta(), None).unwrap().discard();
        for _ in 0..200 {
            if s.contents().is_empty() { break }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(s.contents().is_empty(), "{:?}", s.contents());
    }

    #[test]
    fn tab_list_and_orphans() {
        let s = Folder::fresh_one();
        let u = Saver::fresh(s.0.clone());
        u.save(&[meta()], "a1");
        drop(u);
        assert_eq!(load_session(&s.0), (vec![meta()], "a1".to_string()));
        Journal::fresh(&s.0, "b2", &Rope::from_str("ztracená"), &meta(), None).unwrap();
        assert_eq!(orphans(&s.0, &["a1".into()]), ["b2"]);
        fs::write(s.0.join("tabs.json"), b"{rozbite").unwrap();
        assert_eq!(load_session(&s.0).0, []);
    }

    #[test]
    fn two_editors_share_backups() {
        let s = Folder::fresh_one();
        let first = lock(&s.0).ok().unwrap();
        assert_eq!(lock(&s.0).err().unwrap().error, Failure::InUse);
        drop(first);
        assert!(lock(&s.0).is_ok());
    }
}

// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Text editor core without Qt; positions in characters, lines from zero
mod colors;
mod journal;
mod doc;
mod searching;
mod encoding;
mod watching;
mod write;

use journal::{Saver, HeldLock};
use doc::{Doc, Shot};
use searching::Searcher;
use most::*;
use watching::{new_watcher, Tracker};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

#[cxx::bridge(namespace = "core")]
mod most {
    #[derive(Debug, Default)]
    enum TextEncoding { #[default] Utf8, Utf8Bom, Utf16Le, Utf16Be, Utf16LeBom, Utf16BeBom, Windows1250, Latin2 }
    #[derive(Debug, Default)]
    enum LineEndings { #[default] Lf, Crlf, Cr, Mixed }
    #[derive(Debug)]
    enum Failure { NoneX, Missing, Access, ReadOnlyDisk, DiskFull, NotAFile, TooBig, Changed, CannotWrite, Cancelled, InUse, OtherFailure }
    #[derive(Debug)]
    enum ReadOnlyReason { Nil, ForeignFile, WriteDenied, ReadOnlyDisk, NotText, DamagedOnes }
    #[derive(Debug)]
    enum Syntax { NoneX, Markdown, Json, Ini, Shell, Html }
    #[derive(Debug)]
    enum Kind { Nil, Comment, Key, StringValue, Number, Word, Headline, Emphasis, Italic, Marker, LinkItem, Code }

    /// detail: system message, or the unwritable character (on `line`)
    #[derive(Debug, Clone)]
    struct Outcome { error: Failure, detail: String, line: usize }
    #[derive(Debug, Clone, Default, PartialEq)]
    struct Fingerprint { exists: bool, inode: u64, extent: u64, seconds: i64, nano: i64 }
    #[derive(Debug, Clone, Default, PartialEq)]
    struct TabMeta { id: String, path: String, label: String, encoding: TextEncoding, line_endings: LineEndings, fingerprint: Fingerprint, cursor: usize, anchor: usize, top: usize, changed: bool, closed: i64 }
    struct Session { tabs: Vec<TabMeta>, is_active: String }
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct FoundMatch { od: usize, end: usize }
    struct Segment { od: i32, len: i32, kind: Kind }
    struct Change { ok: bool, cursor: usize, anchor: usize, od: usize }

    extern "Rust" {
        fn version() -> String;

        type Procedure;
        fn new_progress() -> Box<Procedure>;
        fn per_mille(self: &Procedure) -> u32;
        fn cancel(self: &Procedure);

        type LoadingResult;
        /// Opens a tab from its backup if any, else from the file; forced: -1 = detect
        fn load(folder: &str, meta: &TabMeta, forced: i32, procedure: &Procedure) -> Box<LoadingResult>;
        fn result(self: &LoadingResult) -> Outcome;
        fn meta(self: &LoadingResult) -> TabMeta;
        fn reason(self: &LoadingResult) -> ReadOnlyReason;
        fn owner(self: &LoadingResult) -> String;
        fn from_backup(self: &LoadingResult) -> bool;
        /// The disk version differs from the one the backup is based on
        fn differs_on_disk(self: &LoadingResult) -> bool;
        fn same(self: &LoadingResult, s: &Shot) -> bool;
        fn shot(self: &LoadingResult) -> Box<Shot>;
        fn doc(self: &mut LoadingResult) -> Box<Doc>;

        type Shot;
        fn status(self: &Shot) -> u64;
        fn char_count(self: &Shot) -> usize;
        fn word_count(self: &Shot, od: usize, end: usize) -> usize;
        /// Returns the new value in `fingerprint`; always = overwrite even a foreign change
        fn save(self: &Shot, path: &str, encoding: TextEncoding, line_endings: LineEndings, fingerprint: &mut Fingerprint, always: bool) -> Outcome;

        type Doc;
        fn new_document(folder: &str, meta: &TabMeta) -> Box<Doc>;
        fn char_count(self: &Doc) -> usize;
        fn byte_count(self: &Doc) -> usize;
        fn line_count(self: &Doc) -> usize;
        fn status(self: &Doc) -> u64;
        fn changed(self: &Doc) -> bool;
        fn can_undo(self: &Doc) -> bool;
        fn can_redo(self: &Doc) -> bool;
        fn line_at(self: &Doc, pos: usize) -> usize;
        fn beginning(self: &Doc, line: usize) -> usize;
        fn end(self: &Doc, line: usize) -> usize;
        fn text(self: &Doc, od: usize, end: usize) -> String;
        /// For saving: also closes the undo step, so a return to the saved version is detected
        fn shot(self: &mut Doc) -> Box<Shot>;
        /// For counting and search, leaves the open undo step alone
        fn view(self: &Doc) -> Box<Shot>;
        fn seal(self: &mut Doc);
        /// kind: 0 separate step, 1 typing, 2 backspace, 3 forward delete
        fn modify(self: &mut Doc, pos: usize, erase: usize, insert: &str, kind: u8, cursor: usize, anchor: usize);
        fn swap_contents(self: &mut Doc, s: &Shot, cursor: usize, anchor: usize);
        fn undo(self: &mut Doc) -> Change;
        fn redo(self: &mut Doc) -> Change;
        fn check_backup(self: &mut Doc) -> bool;
        fn sync(self: &Doc);
        fn set_meta(self: &mut Doc, m: &TabMeta);
        fn mark_saved(self: &mut Doc, status: u64, m: &TabMeta);
        fn mark_unsaved(self: &mut Doc);
        fn discard_backup(self: &mut Doc);
        fn set_syntax(self: &mut Doc, s: Syntax);
        fn finish_coloring(self: &mut Doc, line: usize, most: usize) -> bool;
        fn segments(self: &mut Doc, line: usize) -> Vec<Segment>;
        fn set_matches(self: &mut Doc, n: Vec<FoundMatch>);
        fn match_count(self: &Doc) -> usize;
        fn found_match(self: &Doc, i: usize) -> FoundMatch;
        fn match_from(self: &Doc, pos: usize) -> usize;
        fn matches_in(self: &Doc, od: usize, end: usize) -> Vec<FoundMatch>;
        fn replacement(self: &Doc, h: &Searcher, n: FoundMatch, instead: &str, ven: &mut String) -> bool;

        type Searcher;
        fn new_searcher(query: &str, extent: bool, whole_word: bool, is_regex: bool) -> Result<Box<Searcher>>;
        fn find(h: &Searcher, s: &Shot) -> Vec<FoundMatch>;
        fn replace_all(h: &Searcher, s: &Shot, instead: &str, how_many: &mut usize) -> Box<Shot>;

        type Saver;
        fn new_saver(folder: &str) -> Box<Saver>;
        #[cxx_name = "save"]
        fn save_data(self: &Saver, tabs: &Vec<TabMeta>, is_active: &str);
        type HeldLock;
        fn lock(folder: &str) -> Result<Box<HeldLock>>;
        fn load_session(folder: &str) -> Session;
        fn erase_backup(folder: &str, id: &str);

        type Tracker;
        fn new_watcher() -> Box<Tracker>;
        fn descriptor(self: &Tracker) -> i32;
        fn track(self: &mut Tracker, paths: &Vec<String>);
        fn selection(self: &Tracker);

        fn fingerprint(path: &str) -> Fingerprint;
        fn recognize_syntax(label: &str, beginning: &str) -> Syntax;
    }
}
use write::fingerprint;

pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[derive(Default)]
pub struct Procedure(AtomicU32, AtomicBool);
fn new_progress() -> Box<Procedure> { Box::default() }
impl Procedure {
    fn per_mille(&self) -> u32 { self.0.load(Relaxed) }
    fn cancel(&self) { self.1.store(true, Relaxed) }
}

pub struct LoadingResult {
    result: Outcome,
    meta: TabMeta,
    folder: String,
    text: ropey::Rope,
    reason: ReadOnlyReason,
    owner: String,
    recovery: Option<journal::Recovery>,
    saved: bool,
    differs: bool,
}

fn load(folder: &str, meta: &TabMeta, forced: i32, procedure: &Procedure) -> Box<LoadingResult> {
    let mut n = LoadingResult { result: Outcome::success(), meta: meta.clone(), folder: folder.into(), text: ropey::Rope::new(), reason: ReadOnlyReason::Nil, owner: String::new(), recovery: None, saved: true, differs: false };
    let recovery = if forced < 0 { journal::restore(Path::new(folder), &meta.id) } else { None };
    if let Some(o) = &recovery {
        if let Some(m) = &o.meta {
            n.meta = TabMeta { cursor: meta.cursor, anchor: meta.anchor, top: meta.top, id: meta.id.clone(), label: meta.label.clone(), closed: meta.closed, ..m.clone() };
        }
        n.text = o.text.clone();
        n.saved = false;
    }
    if !n.meta.path.is_empty() {
        let path = Path::new(&n.meta.path).to_path_buf();
        let force = (forced >= 0).then_some(TextEncoding { repr: forced as u8 });
        let reading = write::read(&path, |ted, total| {
            procedure.0.store((ted * 900 / total.max(1)).min(900) as u32, Relaxed);
            !procedure.1.load(Relaxed)
        });
        (n.reason, n.owner) = write::read_only_reason(&path);
        match reading {
            Ok((data, o)) => {
                let r = encoding::decode(data, force);
                if r.is_binary && n.reason == ReadOnlyReason::Nil { n.reason = ReadOnlyReason::NotText }
                if r.damaged_ones && n.reason == ReadOnlyReason::Nil { n.reason = ReadOnlyReason::DamagedOnes }
                let on_disk = ropey::Rope::from_str(&r.text);
                if recovery.is_none() || (on_disk == n.text && r.encoding == n.meta.encoding && r.line_endings == n.meta.line_endings) {
                    (n.text, n.saved) = (on_disk, true);
                    (n.meta.encoding, n.meta.line_endings, n.meta.fingerprint) = (r.encoding, r.line_endings, o);
                } else {
                    n.differs = o != n.meta.fingerprint;
                }
            }
            Err(e) if recovery.is_none() => n.result = e,
            Err(_) => n.differs = n.meta.fingerprint.exists,
        }
    }
    n.recovery = recovery;
    procedure.0.store(1000, Relaxed);
    Box::new(n)
}
impl LoadingResult {
    fn result(&self) -> Outcome { self.result.clone() }
    fn meta(&self) -> TabMeta { self.meta.clone() }
    fn reason(&self) -> ReadOnlyReason { self.reason }
    fn owner(&self) -> String { self.owner.clone() }
    fn from_backup(&self) -> bool { self.recovery.is_some() && !self.saved }
    fn differs_on_disk(&self) -> bool { self.differs }
    fn same(&self, s: &Shot) -> bool { self.text == s.0 }
    fn shot(&self) -> Box<Shot> { Box::new(Shot(self.text.clone(), 0)) }
    fn doc(&mut self) -> Box<Doc> {
        let mut d = Doc::fresh(self.text.clone(), &self.folder, &self.meta, self.saved);
        if let Some(o) = &self.recovery {
            if self.saved { d.discard_backup() } else { d = d.with_journal(o) }
        }
        Box::new(d)
    }
}
fn new_document(folder: &str, meta: &TabMeta) -> Box<Doc> {
    Box::new(Doc::fresh(ropey::Rope::new(), folder, meta, true))
}

impl Shot {
    fn status(&self) -> u64 { self.1 }
    fn char_count(&self) -> usize { self.0.len_chars() }
    fn word_count(&self, od: usize, end: usize) -> usize { searching::word_count(&self.0, od, end.min(self.0.len_chars())) }
    fn save(&self, path: &str, k: TextEncoding, line_endings: LineEndings, fingerprint: &mut Fingerprint, always: bool) -> Outcome {
        let data = match encoding::encode(&self.0, k, line_endings) {
            Ok(d) => d,
            Err(encoding::CannotWrite(z, line)) => return Outcome { error: Failure::CannotWrite, detail: z.to_string(), line },
        };
        match write::save(&data, Path::new(path), (!always).then_some(&*fingerprint)) {
            Ok(o) => { *fingerprint = o; Outcome::success() }
            Err(e) => e,
        }
    }
}

fn new_searcher(query: &str, extent: bool, whole_word: bool, is_regex: bool) -> Result<Box<Searcher>, String> {
    Searcher::fresh(query, extent, whole_word, is_regex).map(Box::new)
}
fn find(h: &Searcher, s: &Shot) -> Vec<FoundMatch> { h.find(&s.0) }
fn replace_all(h: &Searcher, s: &Shot, instead: &str, how_many: &mut usize) -> Box<Shot> {
    let (r, n) = h.replace_all(&s.0, instead);
    *how_many = n;
    Box::new(Shot(r, 0))
}

fn new_saver(folder: &str) -> Box<Saver> { Box::new(Saver::fresh(folder.into())) }
impl Saver {
    #[allow(clippy::ptr_arg)]
    fn save_data(&self, tabs: &Vec<TabMeta>, is_active: &str) { self.save(tabs, is_active) }
}
fn lock(folder: &str) -> Result<Box<HeldLock>, String> {
    journal::lock(Path::new(folder)).map(Box::new).map_err(|e| e.detail)
}
fn load_session(folder: &str) -> Session {
    let s = Path::new(folder);
    let (mut tabs, is_active) = journal::load_session(s);
    let known: Vec<String> = tabs.iter().map(|k| k.id.clone()).collect();
    for id in journal::orphans(s, &known) {
        let m = journal::restore(s, &id).and_then(|o| o.meta).unwrap_or_default();
        tabs.push(TabMeta { id, changed: true, closed: 0, ..m });
    }
    for k in &mut tabs {
        k.changed = journal::exists(s, &k.id);
    }
    Session { tabs, is_active }
}
fn erase_backup(folder: &str, id: &str) { journal::erase(Path::new(folder), id) }
fn recognize_syntax(label: &str, beginning: &str) -> Syntax { colors::recognize(label, beginning) }

#[cfg(test)]
mod tests {
    use super::*;
    use write::tests::Folder;

    fn card(path: &Path) -> TabMeta {
        TabMeta { id: "a1".into(), path: path.to_str().unwrap().into(), ..Default::default() }
    }

    #[test]
    fn windows_1250_survives_crash() {
        let (s, z) = (Folder::fresh_one(), Folder::fresh_one());
        let backups = z.0.to_str().unwrap();
        let (original, _, _) = encoding_rs::WINDOWS_1250.encode("Žluťoučký kůň\r\npil „pivo“\r\n");
        let p = s.file("dopis.txt", &original);
        let mut n = load(backups, &card(&p), -1, &new_progress());
        assert_eq!((n.meta().encoding, n.meta().line_endings, n.reason()), (TextEncoding::Windows1250, LineEndings::Crlf, ReadOnlyReason::Nil));
        let mut d = n.doc();
        d.modify(0, 0, "Příliš ž", 1, 0, 0);
        d.modify(8, 1, "", 3, 8, 8);
        // Crash without saving: the document is not cleaned up
        std::mem::forget(d);
        let mut n = load(backups, &card(&p), -1, &new_progress());
        assert!(n.from_backup() && !n.differs_on_disk());
        let mut d = n.doc();
        assert_eq!(d.text(0, 20), "Příliš žluťoučký kůň");
        let (sn, m) = (d.shot(), n.meta());
        let mut o = m.fingerprint.clone();
        assert_eq!(sn.save(&m.path, m.encoding, m.line_endings, &mut o, false).error, Failure::NoneX);
        d.mark_saved(sn.status(), &TabMeta { fingerprint: o, ..m });
        assert_eq!(std::fs::read(&p).unwrap(), encoding_rs::WINDOWS_1250.encode("Příliš žluťoučký kůň\r\npil „pivo“\r\n").0.as_ref());
        assert!(z.contents().is_empty(), "{:?}", z.contents());
    }

    #[test]
    fn recovery_detects_disk_change() {
        let (s, z) = (Folder::fresh_one(), Folder::fresh_one());
        let backups = z.0.to_str().unwrap();
        let p = s.file("a.txt", b"jedna");
        let mut n = load(backups, &card(&p), -1, &new_progress());
        let mut d = n.doc();
        d.modify(5, 0, " dva", 1, 5, 5);
        std::mem::forget(d);
        // Crashed right after rename, before the backup was dropped
        std::fs::write(&p, b"jedna dva").unwrap();
        let mut n = load(backups, &card(&p), -1, &new_progress());
        assert!(!n.from_backup() && !n.doc().changed() && z.contents().is_empty());
        let mut d = n.doc();
        d.modify(0, 0, "x", 1, 0, 0);
        std::mem::forget(d);
        std::fs::write(&p, b"nekdo jiny").unwrap();
        let n = load(backups, &card(&p), -1, &new_progress());
        assert!(n.from_backup() && n.differs_on_disk());
        std::fs::remove_file(&p).unwrap();
        let n = load(backups, &card(&p), -1, &new_progress());
        assert!(n.from_backup() && n.differs_on_disk() && n.result().error == Failure::NoneX);
    }

    #[test]
    fn unlisted_tabs_are_found() {
        let z = Folder::fresh_one();
        let backups = z.0.to_str().unwrap();
        for id in ["a1", "b2"] {
            let mut d = new_document(backups, &TabMeta { id: id.into(), ..Default::default() });
            d.modify(0, 0, id, 1, 0, 0);
            std::mem::forget(d);
        }
        new_saver(backups).save(&[TabMeta { id: "b2".into(), ..Default::default() }], "b2");
        let r = load_session(backups);
        assert_eq!(r.tabs.iter().map(|k| (k.id.as_str(), k.changed)).collect::<Vec<_>>(), [("b2", true), ("a1", true)]);
        assert_eq!(load(backups, &r.tabs[1], -1, &new_progress()).doc().text(0, 9), "a1");
    }

    #[test]
    fn fifty_megabytes_in_time() {
        let (s, z) = (Folder::fresh_one(), Folder::fresh_one());
        let p = s.file("velky.log", "2026-12-23 INFO sluzba=web cas=12ms zprava=Žluťoučký kůň\n".repeat(900_000).as_bytes());
        let t = std::time::Instant::now();
        let mut n = load(z.0.to_str().unwrap(), &card(&p), -1, &new_progress());
        let mut d = n.doc();
        println!("load {:?}, {} MB", t.elapsed(), d.byte_count() >> 20);
        let t = std::time::Instant::now();
        d.modify(d.char_count() / 2, 0, "a", 1, 0, 0);
        println!("first letter {:?}", t.elapsed());
        let t = std::time::Instant::now();
        for i in 0..1000 { d.modify(d.char_count() / 2 + i, 0, "a", 1, 0, 0) }
        println!("letter {:?}", t.elapsed() / 1000);
        assert!(t.elapsed().as_millis() < 1000);
        let sn = d.shot();
        let t = std::time::Instant::now();
        println!("matches {} in {:?}", find(&new_searcher("kůň", false, false, false).unwrap(), &sn).len(), t.elapsed());
        let t = std::time::Instant::now();
        println!("words {} in {:?}", sn.word_count(0, usize::MAX), t.elapsed());
        let t = std::time::Instant::now();
        assert_eq!(sn.save(p.to_str().unwrap(), TextEncoding::Utf8, LineEndings::Lf, &mut Fingerprint::default(), true).error, Failure::NoneX);
        println!("save {:?}", t.elapsed());
    }
}

// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Text of one tab: edits, undo and redo, colors, matches; every change also goes to the backup
use crate::colors;
use crate::journal::{self, Journal};
use crate::searching::Searcher;
use crate::most::{Kind, TabMeta, FoundMatch, Syntax, Segment, Change};
use ropey::Rope;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub struct Shot(pub Rope, pub u64);

enum Adjustment {
    Text { pos: usize, prior: String, newer: String },
    Entire { prior: Rope, newer: Rope },
}
struct Step {
    adjustment: Adjustment,
    pred: u64,
    po: u64,
    cursor: (usize, usize),
    kind: u8,
    time: Instant,
}

const MAX_LENGTH: usize = 5000;
const MAX_HISTORY: usize = 200 << 20;

pub struct Doc {
    text: Rope,
    status: u64,
    following_status: u64,
    saved: Option<u64>,
    back: VecDeque<Step>,
    again: Vec<Step>,
    history: usize,
    sealed: bool,
    syntax: Syntax,
    /// Highlight state at the start of lines 0..n, computed only up to the line being read
    statuses: Vec<u32>,
    matches: Vec<FoundMatch>,
    folder: PathBuf,
    meta: TabMeta,
    journal: Option<Journal>,
    backup_failed: Option<Instant>,
}

impl Doc {
    pub fn fresh(text: Rope, folder: &str, meta: &TabMeta, saved: bool) -> Self {
        Self {
            text, status: 0, following_status: 1, saved: saved.then_some(0), back: VecDeque::new(), again: Vec::new(), history: 0, sealed: true, syntax: Syntax::NoneX,
            statuses: vec![0], matches: Vec::new(), folder: folder.into(), meta: meta.clone(), journal: None, backup_failed: None,
        }
    }
    pub fn with_journal(mut self, o: &journal::Recovery) -> Self {
        match Journal::resume(&self.folder, &self.meta.id, o) {
            Ok(d) => self.journal = Some(d),
            Err(_) => self.backup_failed = Some(Instant::now()),
        }
        self
    }

    pub fn char_count(&self) -> usize { self.text.len_chars() }
    pub fn byte_count(&self) -> usize { self.text.len_bytes() }
    pub fn line_count(&self) -> usize { self.text.len_lines() }
    pub fn status(&self) -> u64 { self.status }
    pub fn changed(&self) -> bool { self.saved != Some(self.status) }
    pub fn can_undo(&self) -> bool { !self.back.is_empty() }
    pub fn can_redo(&self) -> bool { !self.again.is_empty() }
    pub fn line_at(&self, pos: usize) -> usize { self.text.char_to_line(pos.min(self.char_count())) }
    pub fn beginning(&self, line: usize) -> usize { self.text.line_to_char(line.min(self.line_count())) }
    pub fn end(&self, line: usize) -> usize {
        if line + 1 >= self.line_count() { self.char_count() } else { self.text.line_to_char(line + 1) - 1 }
    }
    pub fn text(&self, od: usize, end: usize) -> String {
        let end = end.min(self.char_count());
        self.text.slice(od.min(end)..end).into()
    }
    pub fn shot(&mut self) -> Box<Shot> {
        self.sealed = true;
        Box::new(Shot(self.text.clone(), self.status))
    }
    pub fn view(&self) -> Box<Shot> {
        Box::new(Shot(self.text.clone(), self.status))
    }
    pub fn seal(&mut self) { self.sealed = true }

    // --- Edits

    pub fn modify(&mut self, pos: usize, erase: usize, insert: &str, kind: u8, cursor: usize, anchor: usize) {
        let pos = pos.min(self.char_count());
        let end = (pos + erase).min(self.char_count());
        if end == pos && insert.is_empty() {
            return;
        }
        let prior = String::from(self.text.slice(pos..end));
        let pred = self.status;
        self.status = self.following_status;
        self.following_status += 1;
        self.discard_redo();
        self.history += prior.len() + insert.len();
        if !self.add_to_latest(pos, &prior, insert, kind) {
            self.back.push_back(Step { adjustment: Adjustment::Text { pos, prior, newer: insert.into() }, pred, po: self.status, cursor: (cursor, anchor), kind, time: Instant::now() });
        }
        self.sealed = false;
        self.proved(pos, end - pos, insert);
        while self.history > MAX_HISTORY && self.back.len() > 1 {
            self.history -= self.back.pop_front().map_or(0, |k| k.extent());
        }
    }

    /// Continuous typing or deleting is one undo step, split by words
    fn add_to_latest(&mut self, pos: usize, prior: &str, insert: &str, kind: u8) -> bool {
        let Some(k) = self.back.back_mut().filter(|k| !self.sealed && kind != 0 && k.kind == kind && k.time.elapsed() < Duration::from_secs(3)) else { return false };
        let Adjustment::Text { pos: p, prior: s, newer: n } = &mut k.adjustment else { return false };
        match kind {
            1 if prior.is_empty() && pos == *p + n.chars().count() && !(n.ends_with(char::is_whitespace) && !insert.starts_with(char::is_whitespace)) => n.push_str(insert),
            2 if insert.is_empty() && n.is_empty() && pos + prior.chars().count() == *p => { s.insert_str(0, prior); *p = pos }
            3 if insert.is_empty() && n.is_empty() && pos == *p => s.push_str(prior),
            _ => return false,
        }
        k.po = self.status;
        k.time = Instant::now();
        true
    }

    pub fn swap_contents(&mut self, s: &Shot, cursor: usize, anchor: usize) {
        let pred = self.status;
        self.status = self.following_status;
        self.following_status += 1;
        self.discard_redo();
        self.back.push_back(Step { adjustment: Adjustment::Entire { prior: self.text.clone(), newer: s.0.clone() }, pred, po: self.status, cursor: (cursor, anchor), kind: 0, time: Instant::now() });
        self.sealed = true;
        self.apply_whole(s.0.clone());
    }

    pub fn undo(&mut self) -> Change {
        let Some(k) = self.back.pop_back() else { return Change { ok: false, cursor: 0, anchor: 0, od: 0 } };
        let od = match &k.adjustment {
            Adjustment::Text { pos, prior, newer } => {
                let (p, n, s) = (*pos, newer.chars().count(), prior.clone());
                self.status = k.pred;
                self.proved(p, n, &s);
                p
            }
            Adjustment::Entire { prior, .. } => {
                let s = prior.clone();
                self.status = k.pred;
                self.apply_whole(s);
                0
            }
        };
        self.sealed = true;
        let z = Change { ok: true, cursor: k.cursor.0.min(self.char_count()), anchor: k.cursor.1.min(self.char_count()), od };
        self.again.push(k);
        z
    }
    pub fn redo(&mut self) -> Change {
        let Some(k) = self.again.pop() else { return Change { ok: false, cursor: 0, anchor: 0, od: 0 } };
        self.status = k.po;
        let (od, cursor) = match &k.adjustment {
            Adjustment::Text { pos, prior, newer } => {
                let (p, n, s) = (*pos, prior.chars().count(), newer.clone());
                self.proved(p, n, &s);
                (p, p + s.chars().count())
            }
            Adjustment::Entire { newer, .. } => {
                let s = newer.clone();
                self.apply_whole(s);
                (0, k.cursor.0.min(self.char_count()))
            }
        };
        self.sealed = true;
        self.back.push_back(k);
        Change { ok: true, cursor, anchor: cursor, od }
    }
    fn discard_redo(&mut self) {
        self.history -= self.again.drain(..).map(|k| k.extent()).sum::<usize>();
    }

    fn proved(&mut self, pos: usize, erase: usize, insert: &str) {
        // Back up before changing text: the base is taken from the state before the edit
        self.back_up(|d| d.adjustment(pos, erase, insert));
        let line = self.text.char_to_line(pos);
        let lines_removed = self.text.char_to_line(pos + erase) - line;
        self.text.remove(pos..pos + erase);
        self.text.insert(pos, insert);
        let lines_added = insert.bytes().filter(|b| *b == b'\n').count();
        self.recolor(line, lines_removed, lines_added);
        let offset = insert.chars().count() as isize - erase as isize;
        let first = self.matches.partition_point(|n| n.end <= pos);
        let za = self.matches.partition_point(|n| n.od < pos + erase).max(first);
        self.matches.drain(first..za);
        for n in &mut self.matches[first..] {
            n.od = (n.od as isize + offset) as usize;
            n.end = (n.end as isize + offset) as usize;
        }
    }
    fn apply_whole(&mut self, fresh: Rope) {
        self.text = fresh;
        self.statuses = vec![0];
        self.matches.clear();
        self.create_journal();
        if let Some(d) = &mut self.journal { d.cut_off() }
    }

    // --- Backup

    fn back_up(&mut self, write: impl Fn(&mut Journal) -> std::io::Result<()>) {
        if self.journal.as_ref().is_none_or(|d| d.has_outgrown() || d.is_broken()) {
            if self.backup_failed.is_some_and(|c| c.elapsed() < Duration::from_secs(2)) {
                return;
            }
            self.create_journal();
        }
        if let Some(d) = &mut self.journal {
            if write(d).is_err() {
                self.journal = None;
                self.backup_failed = Some(Instant::now());
            }
        }
    }
    fn create_journal(&mut self) {
        let previous = self.journal.take().filter(|d| !d.is_broken());
        match Journal::fresh(&self.folder, &self.meta.id, &self.text, &self.meta, previous) {
            Ok(d) => { self.journal = Some(d); self.backup_failed = None }
            Err(_) => self.backup_failed = Some(Instant::now()),
        }
    }
    /// Retries a failed backup; returns whether everything is written
    pub fn check_backup(&mut self) -> bool {
        let is_missing = self.backup_failed.is_some() || self.journal.as_ref().is_some_and(Journal::is_broken);
        if is_missing && self.changed() {
            self.create_journal();
        }
        self.backup_failed.is_none()
    }
    pub fn sync(&self) {
        if let Some(d) = &self.journal { d.sync() }
    }
    pub fn set_meta(&mut self, m: &TabMeta) {
        self.meta = m.clone();
        if self.journal.is_some() {
            let m = m.clone();
            self.back_up(|d| d.meta(&m));
        }
    }
    /// Version `stav` is on disk; drops the backup only if nothing was typed since
    pub fn mark_saved(&mut self, status: u64, m: &TabMeta) {
        self.saved = Some(status);
        self.sealed = true;
        self.set_meta(m);
        if status == self.status {
            self.discard_backup();
        }
    }
    pub fn mark_unsaved(&mut self) {
        self.saved = None;
        if self.journal.is_none() { self.create_journal() }
    }
    pub fn discard_backup(&mut self) {
        match self.journal.take() {
            Some(d) => d.discard(),
            None => journal::erase(&self.folder, &self.meta.id),
        }
        self.backup_failed = None;
    }

    // --- Highlighting

    pub fn set_syntax(&mut self, s: Syntax) {
        self.syntax = s;
        self.statuses = vec![0];
    }
    fn status_after(&self, line: usize, status: u32, ven: &mut Vec<colors::Piece>) -> u32 {
        let (od, end) = (self.beginning(line), self.end(line));
        if end - od > MAX_LENGTH { return status }
        let piece = self.text.slice(od..end);
        match piece.as_str() {
            Some(t) => colors::line(self.syntax, status, t, ven),
            None => colors::line(self.syntax, status, &String::from(piece), ven),
        }
    }
    /// Computes states up to the line, at most `nejvic` lines; returns whether done
    pub fn finish_coloring(&mut self, line: usize, most: usize) -> bool {
        if self.syntax == Syntax::NoneX { return true }
        let goal = line.min(self.line_count() - 1);
        let mut pieces = Vec::new();
        for _ in 0..most {
            let latest = self.statuses.len() - 1;
            if latest >= goal { return true }
            pieces.clear();
            let s = self.status_after(latest, self.statuses[latest], &mut pieces);
            self.statuses.push(s);
        }
        self.statuses.len() > goal
    }
    fn recolor(&mut self, line: usize, lines_removed: usize, lines_added: usize) {
        if self.syntax == Syntax::NoneX || line >= self.statuses.len() { return }
        let od = (line + 1).min(self.statuses.len());
        let end = (od + lines_removed).min(self.statuses.len());
        self.statuses.splice(od..end, std::iter::repeat_n(u32::MAX, lines_added));
        let mut pieces = Vec::new();
        for r in line..line + lines_added + 2000 {
            if r + 1 >= self.statuses.len() { return }
            pieces.clear();
            let s = self.status_after(r, self.statuses[r], &mut pieces);
            if r >= line + lines_added && self.statuses[r + 1] == s { return }
            self.statuses[r + 1] = s;
        }
        // Change carries on (open comment), the rest is computed when needed
        self.statuses.truncate(line + lines_added + 2001);
    }
    /// Spans in UTF-16 units, as QTextLayout expects
    pub fn segments(&mut self, line: usize) -> Vec<Segment> {
        if self.syntax == Syntax::NoneX || self.end(line) - self.beginning(line) > MAX_LENGTH { return Vec::new() }
        let status = self.statuses.get(line).copied().unwrap_or(0);
        let mut pieces = Vec::new();
        self.status_after(line, status, &mut pieces);
        let t = self.text(self.beginning(line), self.end(line));
        let (mut byte_pos, mut j) = (0, 0);
        let mut na = |b: usize| { j += t[byte_pos..b].encode_utf16().count(); byte_pos = b; j as i32 };
        pieces.into_iter().map(|(a, b, kind)| { let od = na(a); Segment { od, len: na(b.min(t.len())) - od, kind } }).filter(|u| u.kind != Kind::Nil).collect()
    }

    // --- Matches

    pub fn set_matches(&mut self, n: Vec<FoundMatch>) { self.matches = n }
    pub fn match_count(&self) -> usize { self.matches.len() }
    pub fn found_match(&self, i: usize) -> FoundMatch { self.matches.get(i).copied().unwrap_or(FoundMatch { od: 0, end: 0 }) }
    /// Index of the first match starting at or after the position
    pub fn match_from(&self, pos: usize) -> usize { self.matches.partition_point(|n| n.od < pos) }
    pub fn matches_in(&self, od: usize, end: usize) -> Vec<FoundMatch> {
        let a = self.matches.partition_point(|n| n.end <= od);
        self.matches[a..].iter().take_while(|n| n.od < end).copied().collect()
    }
    pub fn replacement(&self, h: &Searcher, n: FoundMatch, instead: &str, ven: &mut String) -> bool {
        h.replacement(&self.text, n, instead).map(|t| *ven = t).is_some()
    }
}
impl Step {
    fn extent(&self) -> usize {
        match &self.adjustment { Adjustment::Text { prior, newer, .. } => prior.len() + newer.len(), _ => 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::{exists, restore};
    use crate::write::tests::Folder;

    fn meta() -> TabMeta { TabMeta { id: "a1".into(), ..Default::default() } }
    fn dock(s: &Folder, t: &str) -> Doc { Doc::fresh(Rope::from_str(t), s.0.to_str().unwrap(), &meta(), true) }
    fn entire(d: &Doc) -> String { d.text(0, usize::MAX) }

    #[test]
    fn typing_undoes_by_words() {
        let s = Folder::fresh_one();
        let mut d = dock(&s, "");
        for z in "dobrý den".chars() { let k = d.char_count(); d.modify(k, 0, &z.to_string(), 1, k, k) }
        assert!(d.changed());
        d.undo();
        assert_eq!(entire(&d), "dobrý ");
        let z = d.undo();
        assert_eq!((entire(&d).as_str(), z.cursor, d.changed(), d.undo().ok), ("", 0, false, false));
        d.redo();
        assert_eq!((d.redo().cursor, entire(&d).as_str()), (9, "dobrý den"));
        d.modify(8, 1, "", 2, 9, 9);
        d.modify(7, 1, "", 2, 8, 8);
        assert_eq!(entire(&d), "dobrý d");
        assert_eq!((d.undo().cursor, entire(&d).as_str()), (9, "dobrý den"));
        assert!(!d.redo().ok == false);
    }

    #[test]
    fn backup_keeps_pace() {
        let s = Folder::fresh_one();
        let mut d = dock(&s, "původní\ntext");
        assert!(!exists(&s.0, "a1"));
        let mut n = 7u64;
        for i in 0..3000 {
            n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let (a, b) = ((n >> 33) as usize, (n >> 48) as usize);
            match b % 12 {
                0 => drop(d.undo()),
                1 => drop(d.redo()),
                2 if i % 50 == 0 => { let t = Shot(Rope::from_str(&"řádek\n".repeat(a % 9000)), 0); d.swap_contents(&t, 0, 0) }
                _ => d.modify(a % (d.char_count() + 1), b % 5, ["ž", "\n", "slovo ", "😀", ""][a % 5], (b % 4) as u8, 0, 0),
            }
            if i % 100 == 0 && exists(&s.0, "a1") { assert_eq!(restore(&s.0, "a1").unwrap().text, d.text, "krok {i}") }
        }
        assert_eq!(restore(&s.0, "a1").unwrap().text, d.text);
        let o = restore(&s.0, "a1").unwrap();
        let mut e = Doc::fresh(o.text.clone(), s.0.to_str().unwrap(), &meta(), false).with_journal(&o);
        e.modify(0, 0, "po obnově ", 1, 0, 0);
        assert_eq!(restore(&s.0, "a1").unwrap().text, e.text);
    }

    #[test]
    fn full_save_discards_backup() {
        let s = Folder::fresh_one();
        let mut d = dock(&s, "a");
        d.modify(1, 0, "b", 1, 1, 1);
        let saving = d.shot().1;
        d.modify(2, 0, "c", 1, 2, 2);
        d.mark_saved(saving, &meta());
        assert!(d.changed() && exists(&s.0, "a1"));
        assert_eq!(restore(&s.0, "a1").unwrap().text.to_string(), "abc");
        d.undo();
        assert!(!d.changed(), "zpět na uložené");
        let ted = d.shot().1;
        d.mark_saved(ted, &meta());
        assert!(!exists(&s.0, "a1"));
    }

    #[test]
    fn missing_backup_catches_up() {
        let s = Folder::fresh_one();
        let obstacle = s.file("prekazka", b"");
        let mut d = Doc::fresh(Rope::new(), obstacle.join("x").to_str().unwrap(), &meta(), true);
        d.modify(0, 0, "text", 1, 0, 0);
        assert!(!d.check_backup());
        assert_eq!(entire(&d), "text");
        std::fs::remove_file(&obstacle).unwrap();
        assert!(d.check_backup());
        assert_eq!(restore(&obstacle.join("x"), "a1").unwrap().text.to_string(), "text");
    }

    #[test]
    fn colors_match_full_recolor() {
        let s = Folder::fresh_one();
        let mut d = dock(&s, &"<p>text</p>\n<!-- a -->\nx \"y\"\n".repeat(50));
        d.set_syntax(Syntax::Html);
        d.finish_coloring(usize::MAX, usize::MAX);
        let mut n = 3u64;
        for _ in 0..1500 {
            n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let a = (n >> 33) as usize;
            d.modify(a % (d.char_count() + 1), a % 7, ["<!--", "-->", "\n", "<a b=\"", "\">", "\n\n", ""][a % 7], 0, 0, 0);
            d.finish_coloring(usize::MAX, usize::MAX);
            let mine = d.statuses.clone();
            d.set_syntax(Syntax::Html);
            d.finish_coloring(usize::MAX, usize::MAX);
            assert_eq!(mine, d.statuses);
        }
    }

    #[test]
    fn matches_shift_with_text() {
        let s = Folder::fresh_one();
        let mut d = dock(&s, "kůň a kůň a kůň");
        d.set_matches(vec![FoundMatch { od: 0, end: 3 }, FoundMatch { od: 6, end: 9 }, FoundMatch { od: 12, end: 15 }]);
        d.modify(4, 0, "bílý ", 0, 0, 0);
        assert_eq!(d.found_match(1), FoundMatch { od: 11, end: 14 });
        d.modify(12, 1, "", 0, 0, 0);
        assert_eq!((d.match_count(), d.found_match(1)), (2, FoundMatch { od: 16, end: 19 }));
        assert_eq!((d.match_from(1), d.match_from(17), d.matches_in(0, 17).len()), (1, 2, 2));
    }
}

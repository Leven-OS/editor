// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Find and replace; positions are in characters
use crate::most::FoundMatch;
use regex::{Regex, RegexBuilder};
use ropey::Rope;

/// Stored match limit; replace all still replaces every match
pub const MOST: usize = 1_000_000;

pub struct Searcher {
    expression: Regex,
    is_regex: bool,
}

impl Searcher {
    pub fn fresh(query: &str, extent: bool, whole_word: bool, is_regex: bool) -> Result<Self, String> {
        let body = if is_regex { format!("(?:{query})") } else { regex::escape(query) };
        let is_wordy = |z: Option<char>| z.is_some_and(|z| z.is_alphanumeric() || z == '_');
        let kraj = |z| if whole_word && (is_regex || is_wordy(z)) { r"\b" } else { "" };
        let pattern = format!("{}{body}{}", kraj(query.chars().next()), kraj(query.chars().next_back()));
        let expression = RegexBuilder::new(&pattern).case_insensitive(!extent).multi_line(true).build().map_err(|e| e.to_string().lines().last().unwrap_or_default().trim_start_matches("error: ").to_string())?;
        Ok(Self { expression, is_regex })
    }

    pub fn find(&self, r: &Rope) -> Vec<FoundMatch> {
        let t = String::from(r);
        let (mut byte_pos, mut character) = (0, 0);
        self.expression.find_iter(&t).filter(|m| !m.is_empty()).take(MOST).map(|m| {
            character += t[byte_pos..m.start()].chars().count();
            let od = character;
            character += m.as_str().chars().count();
            byte_pos = m.end();
            FoundMatch { od, end: character }
        }).collect()
    }

    pub fn replace_all(&self, r: &Rope, instead: &str) -> (Rope, usize) {
        let t = String::from(r);
        let instead = self.pattern_text(instead);
        let mut ven = String::with_capacity(t.len());
        let (mut end, mut how_many) = (0, 0);
        for c in self.expression.captures_iter(&t).filter(|c| !c[0].is_empty()) {
            let m = c.get(0).unwrap();
            ven.push_str(&t[end..m.start()]);
            if self.is_regex { c.expand(&instead, &mut ven) } else { ven.push_str(&instead) }
            end = m.end();
            how_many += 1;
        }
        ven.push_str(&t[end..]);
        (Rope::from_str(&ven), how_many)
    }

    pub fn replacement(&self, r: &Rope, n: FoundMatch, instead: &str) -> Option<String> {
        if n.end > r.len_chars() || n.od > n.end {
            return None;
        }
        let od = r.line_to_char(r.char_to_line(n.od));
        let end = r.line_to_char((r.char_to_line(n.end) + 1).min(r.len_lines()));
        let t = String::from(r.slice(od..end));
        let byte_pos = |z: usize| t.char_indices().nth(z - od).map_or(t.len(), |(b, _)| b);
        let c = self.expression.captures_at(&t, byte_pos(n.od))?;
        let m = c.get(0)?;
        if (m.start(), m.end()) != (byte_pos(n.od), byte_pos(n.end)) {
            return None;
        }
        let instead = self.pattern_text(instead);
        if !self.is_regex {
            return Some(instead);
        }
        let mut v = String::new();
        c.expand(&instead, &mut v);
        Some(v)
    }

    /// In regex mode also \n, \t and \1 besides $1
    fn pattern_text(&self, instead: &str) -> String {
        if !self.is_regex {
            return instead.to_string();
        }
        let (mut v, mut z) = (String::new(), instead.chars().peekable());
        while let Some(c) = z.next() {
            match (c, z.peek().copied()) {
                ('\\', Some('n')) => { z.next(); v.push('\n') }
                ('\\', Some('t')) => { z.next(); v.push('\t') }
                ('\\', Some('\\')) => { z.next(); v.push('\\') }
                ('\\', Some(d)) if d.is_ascii_digit() => { z.next(); v.push_str(&format!("${{{d}}}")) }
                ('$', Some(d)) if d.is_ascii_digit() => {
                    let mut n = String::new();
                    while let Some(d) = z.next_if(char::is_ascii_digit) { n.push(d) }
                    v.push_str(&format!("${{{n}}}"))
                }
                _ => v.push(c),
            }
        }
        v
    }
}

pub fn word_count(r: &Rope, od: usize, end: usize) -> usize {
    let (mut n, mut inside) = (0, false);
    for piece in r.slice(od..end).chunks() {
        for z in piece.chars() {
            let word = !z.is_whitespace();
            n += (word && !inside) as usize;
            inside = word;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    fn h(d: &str, v: bool, c: bool, r: bool) -> Searcher {
        Searcher::fresh(d, v, c, r).ok().unwrap()
    }
    fn kde(h: &Searcher, t: &str) -> Vec<(usize, usize)> {
        h.find(&Rope::from_str(t)).iter().map(|n| (n.od, n.end)).collect()
    }

    #[test]
    fn search_options() {
        let t = "Kůň, kůň a KŮŇ. koník kůňův";
        assert_eq!(kde(&h("kůň", false, false, false), t).len(), 4);
        assert_eq!(kde(&h("kůň", true, false, false), t), [(5, 8), (22, 25)]);
        assert_eq!(kde(&h("kůň", false, true, false), t), [(0, 3), (5, 8), (11, 14)]);
        assert_eq!(kde(&h("k.ň", true, false, true), t), [(5, 8), (22, 25)]);
        assert_eq!(kde(&h("a.b", false, false, false), "a.b axb"), [(0, 3)]);
        assert_eq!(kde(&h("(x)", false, true, false), "f(x) (x)"), [(1, 4), (5, 8)]);
        assert_eq!(kde(&h("^b", false, false, true), "b\nb\nab"), [(0, 1), (2, 3)]);
        assert!(kde(&h("x*", false, false, true), "aaa").is_empty());
        assert!(Searcher::fresh("(", false, false, true).is_err());
    }

    #[test]
    fn replacing() {
        let r = Rope::from_str("jan novák\npetr kůň\n");
        let (n, k) = h(r"(\w+) (\w+)", false, false, true).replace_all(&r, r"$2, \1");
        assert_eq!((n.to_string().as_str(), k), ("novák, jan\nkůň, petr\n", 2));
        assert_eq!(h("n", false, false, false).replace_all(&r, "$1").0.to_string(), "ja$1 $1ovák\npetr kůň\n");
        let hl = h(r"\bk(\w+)", false, false, true);
        assert_eq!(hl.replacement(&r, FoundMatch { od: 15, end: 18 }, r"$1\n"), Some("ůň\n".into()));
        assert_eq!(hl.replacement(&r, FoundMatch { od: 14, end: 18 }, "x"), None);
        assert_eq!(h(",", false, false, true).replace_all(&Rope::from_str("a,b"), r"\n").0.to_string(), "a\nb");
    }

    #[test]
    fn count_words() {
        let r = Rope::from_str("  Příliš žluťoučký\n\nkůň – 5\u{a0}€ ");
        assert_eq!(word_count(&r, 0, r.len_chars()), 6);
        assert_eq!(word_count(&r, 0, 0), 0);
        assert_eq!(word_count(&Rope::from_str(&"slovo ".repeat(10_000)), 0, 60_000), 10_000);
    }
}

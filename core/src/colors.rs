// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Splits lines into color spans; each line needs only the state at the end of the previous one
use crate::most::{Kind, Syntax};

pub type Piece = (usize, usize, Kind);

pub fn recognize(label: &str, beginning: &str) -> Syntax {
    let j = label.to_lowercase();
    let suffix = j.rsplit_once('.').map_or("", |(_, p)| p);
    match suffix {
        "md" | "markdown" | "mkd" => return Syntax::Markdown,
        "json" | "jsonc" | "json5" | "webmanifest" | "geojson" => return Syntax::Json,
        "ini" | "conf" | "cfg" | "desktop" | "toml" | "yaml" | "yml" | "service" | "timer" | "socket" | "mount" | "network" | "properties" | "colors" | "rc" | "reg" | "env" | "theme" => return Syntax::Ini,
        "sh" | "bash" | "zsh" | "ksh" | "profile" | "bashrc" | "zshrc" | "bash_profile" | "bash_aliases" => return Syntax::Shell,
        "html" | "htm" | "xhtml" | "xml" | "svg" | "qrc" | "ui" | "ts" | "xsd" | "xsl" | "rss" | "plist" | "gpx" | "kml" => {
            // .ts is both a Qt translation file and TypeScript
            if suffix != "ts" || beginning.trim_start().starts_with('<') { return Syntax::Html }
        }
        _ => {}
    }
    let z = beginning.trim_start_matches('\u{feff}').trim_start();
    let first = z.lines().next().unwrap_or_default();
    if first.starts_with("#!") && ["sh", "bash", "zsh", "dash", "ksh"].iter().any(|s| first.ends_with(s) || first.contains(&format!("/{s} "))) {
        return Syntax::Shell;
    }
    if first.starts_with("<?xml") || first.to_lowercase().starts_with("<!doctype") {
        return Syntax::Html;
    }
    if suffix.is_empty() && (j.ends_with("rc") || matches!(j.as_str(), "fstab" | "config")) && !z.is_empty() {
        return Syntax::Ini;
    }
    Syntax::NoneX
}

/// Adds the spans of a line (without its ending) and returns the state for the next line
pub fn line(s: Syntax, status: u32, t: &str, ven: &mut Vec<Piece>) -> u32 {
    match s {
        Syntax::Json => json(status, t, ven),
        Syntax::Ini => ini(t, ven),
        Syntax::Shell => shell(status, t, ven),
        Syntax::Markdown => markdown(status, t, ven),
        Syntax::Html => html(status, t, ven),
        _ => 0,
    }
}

fn take_while(b: &[u8], od: usize, f: impl Fn(u8) -> bool) -> usize {
    b[od..].iter().position(|&z| !f(z)).map_or(b.len(), |p| od + p)
}
fn find(t: &str, od: usize, co: &str) -> Option<usize> {
    t.as_bytes()[od..].windows(co.len()).position(|o| o == co.as_bytes()).map(|p| od + p)
}
fn string_end(b: &[u8], mut i: usize, quote: u8, escapes: bool) -> Option<usize> {
    while i < b.len() {
        if escapes && b[i] == b'\\' { i += 2; continue }
        if b[i] == quote { return Some(i + 1) }
        i += 1;
    }
    None
}
fn after_escape(b: &[u8], i: usize) -> usize {
    if i + 2 >= b.len() { b.len() } else { take_while(b, i + 2, |z| (0x80..0xC0).contains(&z)) }
}
fn is_wordy(z: u8) -> bool {
    z.is_ascii_alphanumeric() || z == b'_' || z >= 0x80
}
fn number(b: &[u8], i: usize) -> usize {
    take_while(b, i + 1, |z| z.is_ascii_alphanumeric() || matches!(z, b'.' | b'+' | b'-' | b'_'))
}

fn json(status: u32, t: &str, ven: &mut Vec<Piece>) -> u32 {
    let b = t.as_bytes();
    let mut i = 0;
    if status == 1 {
        match find(t, 0, "*/") {
            Some(k) => { ven.push((0, k + 2, Kind::Comment)); i = k + 2 }
            None => { ven.push((0, b.len(), Kind::Comment)); return 1 }
        }
    }
    while i < b.len() {
        let od = i;
        match b[i] {
            b'"' => {
                i = string_end(b, i + 1, b'"', true).unwrap_or(b.len());
                let further = take_while(b, i, |z| z == b' ' || z == b'\t');
                ven.push((od, i, if b.get(further) == Some(&b':') { Kind::Key } else { Kind::StringValue }));
            }
            b'/' if b.get(i + 1) == Some(&b'/') => { ven.push((i, b.len(), Kind::Comment)); return 0 }
            b'/' if b.get(i + 1) == Some(&b'*') => match find(t, i + 2, "*/") {
                Some(k) => { ven.push((od, k + 2, Kind::Comment)); i = k + 2 }
                None => { ven.push((od, b.len(), Kind::Comment)); return 1 }
            },
            b'0'..=b'9' | b'-' => { i = number(b, i); ven.push((od, i, Kind::Number)) }
            z if is_wordy(z) => {
                i = take_while(b, i, is_wordy);
                if matches!(&t[od..i], "true" | "false" | "null") { ven.push((od, i, Kind::Word)) }
            }
            _ => i += 1,
        }
    }
    0
}

fn ini(t: &str, ven: &mut Vec<Piece>) -> u32 {
    let b = t.as_bytes();
    let od = take_while(b, 0, |z| z == b' ' || z == b'\t');
    match b.get(od) {
        None => return 0,
        Some(b'#' | b';') => { ven.push((od, b.len(), Kind::Comment)); return 0 }
        Some(b'[') if t.trim_end().ends_with(']') => { ven.push((od, t.trim_end().len(), Kind::Headline)); return 0 }
        _ => {}
    }
    // Comment after a value needs spaces on both sides, so #a0b1c2 stays a color
    let end = find(t, od, " # ").unwrap_or(b.len());
    let key = if t[od..].starts_with("- ") { od + 2 } else { od };
    let equals_sign = find(t, key, "=");
    let colon = find(t, key, ": ").or_else(|| t.trim_end().ends_with(':').then(|| t.trim_end().len() - 1));
    let mut i = key;
    if let Some(d) = equals_sign.into_iter().chain(colon).min().filter(|d| *d < end) {
        ven.push((key, key + t[key..d].trim_end().len(), Kind::Key));
        i = d + 1;
    }
    let h = t[i.min(end)..end].trim();
    if !h.is_empty() {
        let z = i + (t[i..].len() - t[i..].trim_start().len());
        let kind = match h.to_lowercase().as_str() {
            "true" | "false" | "yes" | "no" | "on" | "off" | "null" | "none" => Some(Kind::Word),
            _ if h.starts_with(['"', '\'']) => Some(Kind::StringValue),
            _ if h.as_bytes()[0].is_ascii_digit() && h.bytes().all(|z| z.is_ascii_hexdigit() || matches!(z, b'.' | b',' | b'x' | b'-' | b'_' | b':' | b'%')) => Some(Kind::Number),
            _ => None,
        };
        ven.extend(kind.map(|d| (z, z + h.len(), d)));
    }
    if end < b.len() {
        ven.push((end + 1, b.len(), Kind::Comment));
    }
    0
}

const SHELL: &[&str] = &["if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac", "in", "function", "select", "return", "exit", "break", "continue", "local", "export", "readonly", "declare", "set", "unset", "source", "alias", "trap", "shift", "eval", "exec"];
fn word_fingerprint(t: &str) -> u32 {
    t.bytes().fold(5381u32, |h, b| h.wrapping_mul(33) ^ b as u32) & 0xff_ffff
}
fn shell(status: u32, t: &str, ven: &mut Vec<Piece>) -> u32 {
    let b = t.as_bytes();
    let mut i = 0;
    match status & 0xff {
        3 => {
            if word_fingerprint(t.trim()) == status >> 8 { ven.push((0, b.len(), Kind::Word)); return 0 }
            ven.push((0, b.len(), Kind::StringValue));
            return status;
        }
        k @ (1 | 2) => match string_end(b, 0, if k == 1 { b'\'' } else { b'"' }, k == 2) {
            Some(n) => { ven.push((0, n, Kind::StringValue)); i = n }
            None => { ven.push((0, b.len(), Kind::StringValue)); return k }
        },
        _ => {}
    }
    let mut further = 0;
    while i < b.len() {
        let od = i;
        let word_begin = i == 0 || matches!(b[i - 1], b' ' | b'\t' | b';' | b'(' | b'|' | b'&' | b'`');
        match b[i] {
            b'\\' => i = after_escape(b, i),
            b'#' if word_begin => { ven.push((i, b.len(), Kind::Comment)); break }
            u @ (b'\'' | b'"') => match string_end(b, i + 1, u, u == b'"') {
                Some(n) => { ven.push((od, n, Kind::StringValue)); i = n }
                None => { ven.push((od, b.len(), Kind::StringValue)); return if u == b'\'' { 1 } else { 2 } }
            },
            b'$' => {
                i = match b.get(i + 1) {
                    Some(b'{') => find(t, i, "}").map_or(b.len(), |k| k + 1),
                    Some(z) if is_wordy(*z) => take_while(b, i + 1, is_wordy),
                    Some(b'?' | b'#' | b'@' | b'*' | b'!' | b'$') => i + 2,
                    _ => i + 1,
                };
                if i > od + 1 { ven.push((od, i, Kind::Key)) }
            }
            b'<' if b[i..].starts_with(b"<<<") => i += 3,
            b'<' if b[i..].starts_with(b"<<") => {
                let z = take_while(b, i + 2, |z| matches!(z, b'-' | b' ' | b'\'' | b'"' | b'\\'));
                i = take_while(b, z, is_wordy);
                if i > z { ven.push((z, i, Kind::Word)); further = 3 | word_fingerprint(&t[z..i]) << 8 }
                if matches!(b.get(i), Some(b'\'' | b'"')) { i += 1 }
            }
            z if is_wordy(z) => {
                i = take_while(b, i, |z| is_wordy(z) || z == b'-' || z == b'.');
                let s = &t[od..i];
                if word_begin && SHELL.contains(&s) { ven.push((od, i, Kind::Word)) }
                else if word_begin && b.get(i) == Some(&b'=') { ven.push((od, i, Kind::Key)) }
                else if s.bytes().all(|z| z.is_ascii_digit() || z == b'.') { ven.push((od, i, Kind::Number)) }
            }
            _ => i += 1,
        }
    }
    further
}

fn markdown(status: u32, t: &str, ven: &mut Vec<Piece>) -> u32 {
    let b = t.as_bytes();
    let od = take_while(b, 0, |z| z == b' ');
    let plot = |z: &str| t[od..].starts_with(z);
    if status == 1 || status == 2 {
        ven.push((0, b.len(), Kind::Code));
        return if plot(if status == 1 { "```" } else { "~~~" }) { 0 } else { status };
    }
    if status == 3 {
        ven.push((0, b.len(), Kind::Comment));
        return if find(t, 0, "-->").is_some() { 0 } else { 3 };
    }
    if plot("```") || plot("~~~") {
        ven.push((0, b.len(), Kind::Code));
        return if plot("```") { 1 } else { 2 };
    }
    let hashes = take_while(b, od, |z| z == b'#') - od;
    if (1..=6).contains(&hashes) && matches!(b.get(od + hashes), None | Some(b' ')) {
        ven.push((od, b.len(), Kind::Headline));
        return 0;
    }
    let mut i = od;
    if b.get(i) == Some(&b'>') {
        ven.push((od, b.len(), Kind::Comment));
        return 0;
    }
    let digit = take_while(b, i, |z| z.is_ascii_digit());
    if matches!(b.get(i), Some(b'-' | b'*' | b'+')) && b.get(i + 1) == Some(&b' ') {
        ven.push((i, i + 1, Kind::Word));
        i += 2;
    } else if digit > i && matches!(b.get(digit), Some(b'.' | b')')) && b.get(digit + 1) == Some(&b' ') {
        ven.push((i, digit + 1, Kind::Word));
        i = digit + 2;
    }
    while i < b.len() {
        let od = i;
        match b[i] {
            b'\\' => i = after_escape(b, i),
            b'`' => {
                let n = take_while(b, i, |z| z == b'`') - i;
                i = find(t, i + n, &"`".repeat(n)).map_or(i + n, |k| { ven.push((od, k + n, Kind::Code)); k + n });
            }
            z @ (b'*' | b'_') => {
                let n = (take_while(b, i, |x| x == z) - i).min(2);
                let before_word = i == 0 || !is_wordy(b[i - 1]);
                let marker = &t[i..i + n];
                let end = if before_word && b.get(i + n).is_some_and(|z| *z != b' ' && *z != b'*' && *z != b'_') { find(t, i + n, marker).filter(|k| b[k - 1] != b' ') } else { None };
                i = end.map_or(i + n, |k| { ven.push((od, k + n, if n == 2 { Kind::Emphasis } else { Kind::Italic })); k + n });
            }
            b'[' => {
                let k = find(t, i, "](").and_then(|k| find(t, k, ")"));
                i = k.map_or(i + 1, |k| { ven.push((od, k + 1, Kind::LinkItem)); k + 1 });
            }
            b'h' if t[i..].starts_with("http://") || t[i..].starts_with("https://") => {
                i = take_while(b, i, |z| !matches!(z, b' ' | b'\t' | b')' | b'>' | b'"'));
                ven.push((od, i, Kind::LinkItem));
            }
            b'<' if t[i..].starts_with("<!--") => match find(t, i, "-->") {
                Some(k) => { ven.push((od, k + 3, Kind::Comment)); i = k + 3 }
                None => { ven.push((od, b.len(), Kind::Comment)); return 3 }
            },
            _ => i += 1,
        }
    }
    0
}

fn html(mut status: u32, t: &str, ven: &mut Vec<Piece>) -> u32 {
    let b = t.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let od = i;
        match status {
            1 | 5 => {
                let (marker, kind) = if status == 1 { ("-->", Kind::Comment) } else { ("]]>", Kind::StringValue) };
                match find(t, i, marker) {
                    Some(k) => { i = k + 3; status = 0 }
                    None => i = b.len(),
                }
                ven.push((od, i, kind));
            }
            3 | 4 => {
                match string_end(b, i, if status == 3 { b'"' } else { b'\'' }, false) {
                    Some(k) => { i = k; status = 2 }
                    None => i = b.len(),
                }
                ven.push((od, i, Kind::StringValue));
            }
            2 => match b[i] {
                b'>' => { ven.push((i, i + 1, Kind::Marker)); i += 1; status = 0 }
                b'/' | b'?' if b.get(i + 1) == Some(&b'>') => { ven.push((i, i + 2, Kind::Marker)); i += 2; status = 0 }
                u @ (b'"' | b'\'') => {
                    i = string_end(b, i + 1, u, false).unwrap_or_else(|| { status = if u == b'"' { 3 } else { 4 }; b.len() });
                    ven.push((od, i, Kind::StringValue));
                }
                z if is_wordy(z) => { i = take_while(b, i, |z| is_wordy(z) || matches!(z, b'-' | b':' | b'.')); ven.push((od, i, Kind::Key)) }
                _ => i += 1,
            },
            _ => match b[i] {
                b'<' if t[i..].starts_with("<!--") => status = 1,
                b'<' if t[i..].starts_with("<![CDATA[") => status = 5,
                b'<' if b.get(i + 1).is_some_and(|z| is_wordy(*z) || matches!(z, b'/' | b'!' | b'?')) => {
                    i = take_while(b, i + 2, |z| is_wordy(z) || matches!(z, b'-' | b':' | b'.'));
                    ven.push((od, i, Kind::Marker));
                    status = 2;
                }
                b'&' => {
                    let k = take_while(b, i + 1, |z| z.is_ascii_alphanumeric() || z == b'#');
                    if k > i + 1 && b.get(k) == Some(&b';') { ven.push((od, k + 1, Kind::Number)); i = k + 1 } else { i += 1 }
                }
                _ => i += 1,
            },
        }
    }
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    fn everything(s: Syntax, t: &str) -> Vec<(String, Kind)> {
        let mut status = 0;
        let mut v = Vec::new();
        for r in t.split('\n') {
            let mut k = Vec::new();
            status = line(s, status, r, &mut k);
            v.extend(k.into_iter().map(|(a, b, d)| (r[a..b].to_string(), d)));
        }
        v
    }
    fn ma(s: Syntax, t: &str, co: &[(&str, Kind)]) {
        let v = everything(s, t);
        for (c, d) in co {
            assert!(v.contains(&(c.to_string(), *d)), "{c} {:?} v {:?}", d.repr, v.iter().map(|(a, b)| (a, b.repr)).collect::<Vec<_>>());
        }
    }

    #[test]
    fn formats() {
        ma(Syntax::Json, "{\"klíč\" : \"hod\\\"nota\", \"n\": -1.5e3, \"a\": true} // pozn\n/* a\nb */ 12", &[("\"klíč\"", Kind::Key), ("\"hod\\\"nota\"", Kind::StringValue), ("-1.5e3", Kind::Number), ("true", Kind::Word), ("// pozn", Kind::Comment), ("b */", Kind::Comment), ("12", Kind::Number)]);
        ma(Syntax::Ini, "[Oddíl]\n; pozn\nName[cs]=Editor\nšířka = 120\nzap: ano # proč\nbarva = #a0b1c2\nk = \"x\"\nx=true", &[("[Oddíl]", Kind::Headline), ("; pozn", Kind::Comment), ("Name[cs]", Kind::Key), ("šířka", Kind::Key), ("120", Kind::Number), ("# proč", Kind::Comment), ("\"x\"", Kind::StringValue), ("true", Kind::Word)]);
        assert!(!everything(Syntax::Ini, "barva = #a0b1c2").iter().any(|(_, d)| *d == Kind::Comment));
        ma(Syntax::Shell, "#!/bin/sh\nA=5 # pozn\nif [ \"$A\" = x ]; then echo $A ${B}; fi\ncat <<'KONEC'\nif text\nKONEC\necho 'dva\nradky' done", &[("#!/bin/sh", Kind::Comment), ("A", Kind::Key), ("if", Kind::Word), ("$A", Kind::Key), ("${B}", Kind::Key), ("if text", Kind::StringValue), ("KONEC", Kind::Word), ("radky'", Kind::StringValue), ("done", Kind::Word)]);
        ma(Syntax::Markdown, "# Nadpis\nto je **tučné** a *šikmé* `kód`\n- [odkaz](http://x.cz)\n```sh\n# není nadpis\n```\n> citace", &[("# Nadpis", Kind::Headline), ("**tučné**", Kind::Emphasis), ("*šikmé*", Kind::Italic), ("`kód`", Kind::Code), ("[odkaz](http://x.cz)", Kind::LinkItem), ("# není nadpis", Kind::Code), ("> citace", Kind::Comment)]);
        ma(Syntax::Html, "<p class=\"a\nb\">kůň &amp; <!-- x\ny --></p>", &[("<p", Kind::Marker), ("class", Kind::Key), ("b\"", Kind::StringValue), ("&amp;", Kind::Number), ("y -->", Kind::Comment), ("</p", Kind::Marker)]);
    }

    /// Garbage input must not panic or split a character, and spans are in order
    #[test]
    fn random_input_keeps_bounds() {
        let abeceda: Vec<char> = "\"'\\`*_[](){}<>!-#=:;$&/?ěš😀 a1\t.~|%".chars().collect();
        let mut n = 12345u64;
        for _ in 0..40_000 {
            let t: String = (0..24).map(|_| { n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); abeceda[(n >> 33) as usize % abeceda.len()] }).collect();
            for s in [Syntax::Json, Syntax::Ini, Syntax::Shell, Syntax::Markdown, Syntax::Html] {
                for status in 0..6 {
                    let mut v = Vec::new();
                    line(s, status, &t, &mut v);
                    let mut end = 0;
                    for (a, b, _) in v {
                        let b = b.min(t.len());
                        assert!(a >= end && a <= b && t.is_char_boundary(a) && t.is_char_boundary(b), "{t:?} {} {status} {a}..{b}", s.repr);
                        end = b;
                    }
                }
            }
        }
    }

    #[test]
    fn recognizes_format() {
        assert!(recognize("README.md", "") == Syntax::Markdown);
        assert!(recognize("a.ts", "<?xml version") == Syntax::Html && recognize("a.ts", "let x") == Syntax::NoneX);
        assert!(recognize("launch", "#!/usr/bin/env bash\n") == Syntax::Shell && recognize("launch", "#!/usr/bin/python3\n") == Syntax::NoneX);
        assert!(recognize(".bashrc", "") == Syntax::Shell && recognize("kwinrc", "[a]") == Syntax::Ini && recognize("dopis.txt", "[a]") == Syntax::NoneX);
    }
}

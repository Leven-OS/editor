// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! Detects encoding and line endings and converts both ways without loss
use crate::most::{TextEncoding, LineEndings};
use ropey::Rope;

pub struct Decoded {
    pub text: String,
    pub encoding: TextEncoding,
    pub line_endings: LineEndings,
    pub damaged_ones: bool,
    pub is_binary: bool,
}

pub fn decode(data: Vec<u8>, forced: Option<TextEncoding>) -> Decoded {
    let encoding = forced.unwrap_or_else(|| detect(&data));
    let utf16 = matches!(encoding, TextEncoding::Utf16Le | TextEncoding::Utf16Be);
    let is_binary = !utf16 && data.iter().take(1 << 20).any(|&b| b == 0);
    let (text, damaged_ones) = conversion(data, encoding);
    let (text, line_endings) = normalize(text);
    Decoded { text, encoding, line_endings, damaged_ones, is_binary }
}

fn detect(d: &[u8]) -> TextEncoding {
    if d.starts_with(b"\xEF\xBB\xBF") && std::str::from_utf8(&d[3..]).is_ok() {
        return TextEncoding::Utf8Bom;
    }
    if d.starts_with(b"\xFF\xFE") {
        return TextEncoding::Utf16LeBom;
    }
    if d.starts_with(b"\xFE\xFF") {
        return TextEncoding::Utf16BeBom;
    }
    // UTF-16 without BOM: in ordinary text every other byte is zero
    let sample = &d[..d.len().min(8192) & !1];
    if sample.len() >= 4 {
        let pairs = sample.len() / 2;
        let even_zeros = sample.iter().step_by(2).filter(|&&b| b == 0).count();
        let odd_zeros = sample.iter().skip(1).step_by(2).filter(|&&b| b == 0).count();
        if d.len() % 2 == 0 && odd_zeros * 10 >= pairs * 6 && even_zeros * 20 <= pairs {
            return TextEncoding::Utf16Le;
        }
        if d.len() % 2 == 0 && even_zeros * 10 >= pairs * 6 && odd_zeros * 20 <= pairs {
            return TextEncoding::Utf16Be;
        }
    }
    if std::str::from_utf8(d).is_ok() {
        return TextEncoding::Utf8;
    }
    // Windows-1250 and ISO-8859-2 differ in some letters; ISO text does not use bytes 80-9F
    let windows = d.iter().any(|b| (0x80..=0x9F).contains(b));
    let iso = d.iter().any(|b| matches!(b, 0xA9 | 0xAB | 0xAE | 0xB9 | 0xBB | 0xBE));
    if !windows && iso { TextEncoding::Latin2 } else { TextEncoding::Windows1250 }
}

fn conversion(d: Vec<u8>, k: TextEncoding) -> (String, bool) {
    match k {
        TextEncoding::Utf16Le | TextEncoding::Utf16Be | TextEncoding::Utf16LeBom | TextEncoding::Utf16BeBom => {
            let big = matches!(k, TextEncoding::Utf16Be | TextEncoding::Utf16BeBom);
            let bom: &[u8] = if big { b"\xFE\xFF" } else { b"\xFF\xFE" };
            let with_bom = matches!(k, TextEncoding::Utf16LeBom | TextEncoding::Utf16BeBom);
            let body = if with_bom { d.strip_prefix(bom).unwrap_or(&d) } else { &d };
            let units = body.chunks_exact(2).map(|p| if big { u16::from_be_bytes([p[0], p[1]]) } else { u16::from_le_bytes([p[0], p[1]]) });
            let mut is_bad = body.len() % 2 != 0;
            let mut text = String::with_capacity(body.len() / 2 + 16);
            for z in char::decode_utf16(units) {
                text.push(z.unwrap_or_else(|_| { is_bad = true; '\u{FFFD}' }));
            }
            (text, is_bad)
        }
        TextEncoding::Windows1250 => single_byte(encoding_rs::WINDOWS_1250, &d),
        TextEncoding::Latin2 => single_byte(encoding_rs::ISO_8859_2, &d),
        _ => {
            let body = if k == TextEncoding::Utf8Bom && d.starts_with(b"\xEF\xBB\xBF") { d[3..].to_vec() } else { d };
            match String::from_utf8(body) {
                Ok(t) => (t, false),
                Err(e) => (String::from_utf8_lossy(e.as_bytes()).into_owned(), true),
            }
        }
    }
}

fn single_byte(k: &'static encoding_rs::Encoding, d: &[u8]) -> (String, bool) {
    let (t, error) = k.decode_without_bom_handling(d);
    (t.into_owned(), error)
}

/// Lines are split only by \n inside; mixed endings stay so saving does not change the file
pub fn normalize(t: String) -> (String, LineEndings) {
    let b = t.as_bytes();
    let (mut crlf, mut lf, mut cr) = (0usize, 0usize, 0usize);
    for (i, &z) in b.iter().enumerate() {
        match z {
            b'\n' if i > 0 && b[i - 1] == b'\r' => crlf += 1,
            b'\n' => lf += 1,
            b'\r' if b.get(i + 1) != Some(&b'\n') => cr += 1,
            _ => {}
        }
    }
    match (crlf, lf, cr) {
        (0, _, 0) => (t, LineEndings::Lf),
        (_, 0, 0) => (t.replace("\r\n", "\n"), LineEndings::Crlf),
        (0, 0, _) => (t.replace('\r', "\n"), LineEndings::Cr),
        _ => (t, LineEndings::Mixed),
    }
}

/// Character the encoding cannot represent, and its line (from zero)
#[derive(Debug, PartialEq)]
pub struct CannotWrite(pub char, pub usize);

pub fn encode(r: &Rope, k: TextEncoding, line_endings: LineEndings) -> Result<Vec<u8>, CannotWrite> {
    let mut ven = Vec::with_capacity(r.len_bytes() + r.len_bytes() / 16 + 16);
    match k {
        TextEncoding::Utf8Bom => ven.extend(b"\xEF\xBB\xBF"),
        TextEncoding::Utf16LeBom => ven.extend(b"\xFF\xFE"),
        TextEncoding::Utf16BeBom => ven.extend(b"\xFE\xFF"),
        _ => {}
    }
    let end = match line_endings { LineEndings::Crlf => "\r\n", LineEndings::Cr => "\r", _ => "\n" };
    let mut pred = 0;
    for piece in r.chunks() {
        let mut char_count = pred;
        for (i, cast) in piece.split('\n').enumerate() {
            if i > 0 {
                append_record(&mut ven, end, k).map_err(|z| CannotWrite(z, 0))?;
                char_count += 1;
            }
            append_record(&mut ven, cast, k).map_err(|z| CannotWrite(z, r.char_to_line(char_count + cast.chars().position(|c| c == z).unwrap_or(0))))?;
            char_count += cast.chars().count();
        }
        pred = char_count;
    }
    Ok(ven)
}

fn append_record(ven: &mut Vec<u8>, t: &str, k: TextEncoding) -> Result<(), char> {
    match k {
        TextEncoding::Utf16Le | TextEncoding::Utf16LeBom => t.encode_utf16().for_each(|j| ven.extend(j.to_le_bytes())),
        TextEncoding::Utf16Be | TextEncoding::Utf16BeBom => t.encode_utf16().for_each(|j| ven.extend(j.to_be_bytes())),
        TextEncoding::Windows1250 | TextEncoding::Latin2 => {
            let mut e = if k == TextEncoding::Latin2 { encoding_rs::ISO_8859_2 } else { encoding_rs::WINDOWS_1250 }.new_encoder();
            let mut input = t;
            let mut piece = [0u8; 4096];
            loop {
                let (v, read_count, written) = e.encode_from_utf8_without_replacement(input, &mut piece, true);
                ven.extend(&piece[..written]);
                input = &input[read_count..];
                match v {
                    encoding_rs::EncoderResult::InputEmpty => break,
                    encoding_rs::EncoderResult::OutputFull => {}
                    encoding_rs::EncoderResult::Unmappable(z) => return Err(z),
                }
            }
        }
        _ => ven.extend(t.as_bytes()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const PANGRAM: &str = "Žluťoučký kůň úpěl ďábelské ódy. „Příliš“ – 5 €\n\tš ť ž Š Ť Ž\n";

    fn round_trip(data: &[u8], k: TextEncoding, line_endings: LineEndings) -> String {
        let r = decode(data.to_vec(), None);
        assert_eq!((r.encoding, r.line_endings, r.damaged_ones), (k, line_endings, false), "{data:?}");
        assert_eq!(encode(&Rope::from_str(&r.text), r.encoding, r.line_endings).unwrap(), data);
        r.text
    }
    fn u16(t: &str, big: bool) -> Vec<u8> {
        t.encode_utf16().flat_map(|j| if big { j.to_be_bytes() } else { j.to_le_bytes() }).collect()
    }

    #[test]
    fn all_encodings_round_trip() {
        assert_eq!(round_trip(PANGRAM.as_bytes(), TextEncoding::Utf8, LineEndings::Lf), PANGRAM);
        assert_eq!(round_trip(&[b"\xEF\xBB\xBF", PANGRAM.as_bytes()].concat(), TextEncoding::Utf8Bom, LineEndings::Lf), PANGRAM);
        let (w, _, _) = encoding_rs::WINDOWS_1250.encode(PANGRAM);
        assert_eq!(round_trip(&w, TextEncoding::Windows1250, LineEndings::Lf), PANGRAM);
        let iso = PANGRAM.replace(['„', '“', '–', '€'], "x");
        let (i, _, _) = encoding_rs::ISO_8859_2.encode(&iso);
        assert_eq!(round_trip(&i, TextEncoding::Latin2, LineEndings::Lf), iso);
        assert_eq!(round_trip(&[b"\xFF\xFE".to_vec(), u16("kůň 😀\n", false)].concat(), TextEncoding::Utf16LeBom, LineEndings::Lf), "kůň 😀\n");
        assert_eq!(round_trip(&[b"\xFE\xFF".to_vec(), u16("kůň 😀\n", true)].concat(), TextEncoding::Utf16BeBom, LineEndings::Lf), "kůň 😀\n");
        assert_eq!(round_trip(&u16("obyčejný text\n", false), TextEncoding::Utf16Le, LineEndings::Lf), "obyčejný text\n");
        assert_eq!(round_trip(&u16("obyčejný text\n", true), TextEncoding::Utf16Be, LineEndings::Lf), "obyčejný text\n");
        assert_eq!(round_trip(b"", TextEncoding::Utf8, LineEndings::Lf), "");
        assert_eq!(round_trip(b"\xEF\xBB\xBF", TextEncoding::Utf8Bom, LineEndings::Lf), "");
    }

    #[test]
    fn windows_1250_bytes_survive() {
        let data: Vec<u8> = (0x80..=0xFFu8).chain(b"text".iter().copied()).collect();
        let r = decode(data.clone(), Some(TextEncoding::Windows1250));
        assert!(!r.damaged_ones);
        assert_eq!(encode(&Rope::from_str(&r.text), r.encoding, r.line_endings).unwrap(), data);
    }

    #[test]
    fn line_endings_round_trip() {
        assert_eq!(round_trip(b"a\r\nb\r\n\r\nc", TextEncoding::Utf8, LineEndings::Crlf), "a\nb\n\nc");
        assert_eq!(round_trip(b"a\rb\r", TextEncoding::Utf8, LineEndings::Cr), "a\nb\n");
        assert_eq!(round_trip(b"a\r\nb\nc\r\n", TextEncoding::Utf8, LineEndings::Mixed), "a\r\nb\nc\r\n");
        assert_eq!(round_trip(b"a\rb\nc", TextEncoding::Utf8, LineEndings::Mixed), "a\rb\nc");
        let long_text = "řádek\r\n".repeat(20_000);
        round_trip(long_text.as_bytes(), TextEncoding::Utf8, LineEndings::Crlf);
        round_trip(&[b"\xFF\xFE".to_vec(), u16(&long_text, false)].concat(), TextEncoding::Utf16LeBom, LineEndings::Crlf);
    }

    #[test]
    fn unwritable_char_is_located() {
        let r = Rope::from_str(&format!("{}tady 😀", "řádek\n".repeat(3000)));
        assert_eq!(encode(&r, TextEncoding::Windows1250, LineEndings::Crlf), Err(CannotWrite('😀', 3000)));
    }

    #[test]
    fn damaged_and_binary_reported() {
        assert!(decode(b"abc\xFF\xFEdef".to_vec(), Some(TextEncoding::Utf8)).damaged_ones);
        assert!(decode(b"\xFF\xFEa\0b\0c".to_vec(), None).damaged_ones);
        assert!(decode(b"\x7fELF\x02\x01\0\0\0\xF0\x90".to_vec(), None).is_binary);
        assert!(!decode(PANGRAM.as_bytes().to_vec(), None).is_binary);
    }
}

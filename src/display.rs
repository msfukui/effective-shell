use crate::effects::Frame;
use std::fmt::Write;
use vt100::{Color, Screen};

fn restore(out: &mut String, row: u16, col: u16, cell: &vt100::Cell) {
    write!(out, "\x1b[{};{}H\x1b[0", row + 1, col + 1).unwrap();
    for (base, color) in [(30, cell.fgcolor()), (40, cell.bgcolor())] {
        match color {
            Color::Default => (),
            Color::Idx(i @ 0..=7) => write!(out, ";{}", base + i).unwrap(),
            Color::Idx(i @ 8..=15) => write!(out, ";{}", base + 60 + i - 8).unwrap(),
            Color::Idx(i) => write!(out, ";{};5;{i}", base + 8).unwrap(),
            Color::Rgb(r, g, b) => write!(out, ";{};2;{r};{g};{b}", base + 8).unwrap(),
        }
    }
    for (enabled, code) in [
        (cell.bold(), 1),
        (cell.dim(), 2),
        (cell.italic(), 3),
        (cell.underline(), 4),
        (cell.inverse(), 7),
    ] {
        if enabled {
            write!(out, ";{code}").unwrap();
        }
    }
    out.push('m');
    out.push_str(if cell.has_contents() {
        cell.contents()
    } else {
        "\x1b[X"
    });
}

fn glyph_start(screen: &Screen, row: u16, col: u16) -> u16 {
    col.saturating_sub(u16::from(
        screen.cell(row, col).unwrap().is_wide_continuation(),
    ))
}

pub fn paint(screen: &Screen, frame: Frame, protected_rows: u16) -> (String, String) {
    let mut show = String::new();
    let mut undo = String::new();
    let (rows, cols) = screen.size();
    if screen.alternate_screen()
        || screen.hide_cursor()
        || screen.cursor_position().1 >= cols.get() - 1
    {
        return (show, undo);
    }
    let (cursor_row, cursor_col) = screen.cursor_position();
    let cursor = glyph_start(screen, cursor_row, cursor_col);
    let mut restored = std::collections::BTreeSet::new();
    let mut labels = Vec::new();
    for ((row, col), (fg, text)) in frame {
        let row = row.saturating_add(protected_rows);
        let width = text.chars().count() as u16;
        let Some(end) = col.checked_add(width).filter(|&end| end <= cols.get()) else {
            continue;
        };
        let reach = if width > 1 { rows.get() } else { 0 };
        let Some(y) = (0..=reach)
            .flat_map(|d| [row.checked_sub(d), row.checked_add(d)])
            .flatten()
            .find(|y| {
                *y >= protected_rows
                    && *y < rows.get()
                    && !labels.contains(y)
                    && (*y != cursor_row
                        || (col..end).all(|x| glyph_start(screen, *y, x) != cursor))
            })
        else {
            continue;
        };
        if width > 1 {
            labels.push(y);
        }
        let palette = if matches!(fg, 22 | 28 | 34) {
            "38;5;"
        } else {
            ""
        };
        write!(show, "\x1b[{};{}H\x1b[{palette}{fg}m{text}", y + 1, col + 1).unwrap();
        for x in col..end {
            let start = glyph_start(screen, y, x);
            if restored.insert((y, start)) {
                restore(&mut undo, y, start, screen.cell(y, start).unwrap());
            }
        }
    }
    let wrap = |s: String| {
        if s.is_empty() {
            s
        } else {
            format!("\x1b7\x1b[0m{s}\x1b8{}", screen.attributes_formatted())
        }
    };
    (wrap(show), wrap(undo))
}

#[derive(Default, PartialEq)]
pub enum Stream {
    #[default]
    Ready,
    Escape,
    Csi,
    String,
    End,
    Charset,
    Utf8(u8),
}

impl Stream {
    pub fn feed(&mut self, data: &[u8]) {
        use Stream::*;
        for &b in data {
            *self = match (&*self, b) {
                (String, 7) | (End, b'\\') => Ready,
                (String, 27) => End,
                (String | End, _) => String,
                (_, 27) => Escape,
                (Escape, b'[') => Csi,
                (Escape, b']' | b'P' | b'_' | b'^') => String,
                (Escape, 0x20..=0x2f) => Charset,
                (Csi, 0x20..=0x3f) => Csi,
                (Utf8(n), 0x80..=0xbf) if *n > 1 => Utf8(n - 1),
                (_, 194..=223) => Utf8(1),
                (_, 224..=239) => Utf8(2),
                (_, 240..=244) => Utf8(3),
                _ => Ready,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restores_text_styles_and_cursor() {
        let mut parser = vt100::Parser::default();
        parser.process("\x1b[1;31mABC日本語\x1b[0m$ ".as_bytes());
        let before = parser.screen().clone();
        let (show, undo) = paint(
            &before,
            Frame::from([((0, 1), (96, "*".into())), ((0, 4), (91, "!".into()))]),
            0,
        );
        parser.process(show.as_bytes());
        assert_eq!(parser.screen().cell(0, 1).unwrap().contents(), "*");
        assert_eq!(parser.screen().cell(0, 4).unwrap().contents(), "!");
        parser.process(undo.as_bytes());
        assert_eq!(
            parser.screen().contents_formatted(),
            before.contents_formatted()
        );
    }
    #[test]
    fn colored_listing_survives_repeated_overlays() {
        let mut parser = vt100::Parser::default();
        parser.process(b"\x1b[31mexec\x1b[39;49m\x1b[0m  \x1b[1;34mdir\x1b[0m  \x1b[30;42m   \x1b[0m\r\n\x1b[38;5;208mindex\x1b[0m  \x1b[38;2;90;128;255mreadme\x1b[0m\r\n\x1b[35m$ ");
        let before = parser.screen().clone();
        for fg in [22, 28, 34, 97, 91, 92, 93, 94, 95, 96] {
            let frame = (0..3)
                .flat_map(|r| (0..20).map(move |c| ((r, c), (fg, "*".into()))))
                .collect();
            let (show, undo) = paint(&before, frame, 0);
            parser.process(show.as_bytes());
            for r in 0..3 {
                for c in 0..20 {
                    if (r, c) != before.cursor_position() {
                        assert_eq!(parser.screen().cell(r, c).unwrap().contents(), "*");
                    } else {
                        assert_eq!(parser.screen().cell(r, c), before.cell(r, c));
                    }
                }
            }
            parser.process(undo.as_bytes());
            assert_eq!(
                parser.screen().contents_formatted(),
                before.contents_formatted()
            );
            assert_eq!(
                parser.screen().attributes_formatted(),
                before.attributes_formatted()
            );
        }
    }

    #[test]
    fn cursor_protects_both_halves_of_a_wide_character() {
        for col in [1, 2] {
            let mut parser = vt100::Parser::default();
            parser.process(format!("日\x1b[1;{col}H").as_bytes());
            let frame = Frame::from([((0, 0), (97, "*".into())), ((0, 1), (22, "!".into()))]);
            let (show, undo) = paint(parser.screen(), frame, 0);
            assert!(show.is_empty());
            assert!(undo.is_empty());
        }
    }

    #[test]
    fn split_sequences() {
        let mut stream = Stream::Ready;
        for pieces in [
            ("\x1b[31".as_bytes(), b"m".as_slice()),
            (b"\x1b]0;abc", b"\x07"),
            (&[0xe3], &[0x81, 0x82]),
        ] {
            stream.feed(pieces.0);
            assert!(stream != Stream::Ready);
            stream.feed(pieces.1);
            assert!(stream == Stream::Ready);
        }
    }
}

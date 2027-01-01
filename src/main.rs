mod display;
mod effects;
mod matrix;
mod pty;

use display::Stream;
use effects::Effects;
use std::{
    env,
    io::{self, IsTerminal, Write},
    os::fd::AsRawFd,
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};
use vt100::Parser;

#[derive(Default)]
struct ProtectedRows(u16);

impl vt100::Callbacks for ProtectedRows {
    fn on_scroll(&mut self, _: vt100::capture::RowContents<'_>, alternate: bool) {
        if !alternate {
            self.0 = self.0.saturating_sub(1);
        }
    }
}

fn take_position(input: &mut Vec<u8>, size: (u16, u16)) -> Option<(u16, u16)> {
    let start = input.windows(2).rposition(|w| w == b"\x1b[")?;
    let end = start + 2 + input[start + 2..].iter().position(|&b| b == b'R')?;
    let (row, col) = std::str::from_utf8(&input[start + 2..end])
        .ok()?
        .split_once(';')?;
    let row = row.parse::<u16>().ok()?;
    let col = col.parse::<u16>().ok()?;
    if !(1..=size.0).contains(&row) || !(1..=size.1).contains(&col) {
        return None;
    }
    input.drain(start..=end);
    Some((row, col))
}

struct Session {
    parser: Parser<ProtectedRows>,
    stream: Stream,
    marker: Vec<u8>,
    pending: Vec<u8>,
    effects: Effects,
    active: bool,
    sync: bool,
    size: (u16, u16),
}

impl Session {
    fn new(rows: u16, cols: u16, token: &str) -> Self {
        Self {
            parser: Parser::new_with_callbacks(
                rows.try_into().unwrap(),
                cols.try_into().unwrap(),
                0,
                ProtectedRows::default(),
            ),
            stream: Stream::Ready,
            marker: format!("\x1b]777;effective;{token};").into_bytes(),
            pending: vec![],
            effects: Effects::default(),
            active: false,
            sync: true,
            size: (rows, cols),
        }
    }

    fn start_at(&mut self, row: u16, col: u16) {
        self.parser.process(format!("\x1b[{row};{col}H").as_bytes());
        self.parser.callbacks_mut().0 = if col == 1 { row - 1 } else { row };
        self.sync = false;
    }

    fn effect_size(&self) -> (u16, u16) {
        (
            self.size.0.saturating_sub(self.parser.callbacks().0),
            self.size.1,
        )
    }

    fn effect_cursor(&self) -> (u16, u16) {
        let (row, col) = self.parser.screen().cursor_position();
        (row.saturating_sub(self.parser.callbacks().0), col)
    }

    fn forward(&mut self, b: &[u8], out: &mut impl Write) -> io::Result<()> {
        out.write_all(b)?;
        self.stream.feed(b);
        self.parser.process(b);
        if self.active && self.parser.screen().alternate_screen() {
            self.active = false;
            self.effects.reset();
        }
        if !self.parser.screen().alternate_screen() && b.windows(4).any(|s| s == b"\x1b[2J") {
            self.parser.callbacks_mut().0 = 0;
            if !self.active {
                self.effects.cleared = true;
            }
        }
        if self.active && self.stream == Stream::Ready {
            self.effects.moved(self.effect_cursor());
        }
        Ok(())
    }

    fn output(&mut self, bytes: &[u8], out: &mut impl Write) -> io::Result<()> {
        let mut data = std::mem::take(&mut self.pending);
        data.extend_from_slice(bytes);
        let mut rest = data.as_slice();
        while !rest.is_empty() {
            let Some(i) = rest
                .windows(self.marker.len())
                .position(|s| s == self.marker)
            else {
                let end = rest
                    .iter()
                    .rposition(|b| *b == 27)
                    .filter(|&at| self.marker.starts_with(&rest[at..]))
                    .unwrap_or(rest.len());
                self.forward(&rest[..end], out)?;
                self.pending.extend_from_slice(&rest[end..]);
                break;
            };
            self.forward(&rest[..i], out)?;
            rest = &rest[i..];
            let status = &rest[self.marker.len()..];
            let n = status.iter().take_while(|c| c.is_ascii_digit()).count();
            if status.len() == n && n <= 3 {
                self.pending.extend_from_slice(rest);
                break;
            }
            if n == 0 || n > 3 || status[n] != 7 {
                self.forward(&rest[..1], out)?;
                rest = &rest[1..];
                continue;
            }
            if self.sync {
                // Start from a known grid without discarding the outer terminal's scrollback.
                let reset = format!("{}\x1b[0m\x1b[H", "\r\n".repeat(self.size.0.into()));
                self.forward(reset.as_bytes(), out)?;
                self.sync = false;
            }
            self.active = true;
            self.effects
                .prompt(&status[..n] == b"0", self.effect_size());
            rest = &status[n + 1..];
        }
        Ok(())
    }
}

fn run(mut command: Command, token: &str, matrix: bool) -> io::Result<i32> {
    let size = pty::size()?;
    let mut session = Session::new(size.ws_row, size.ws_col, token);
    session.effects = Effects::new(matrix);
    let (terminal, master, pid) = pty::Terminal::attach(&mut command, size)?;
    let mut out = io::BufWriter::new(io::stdout().lock());
    let mut undo = String::new();
    let mut buffer = [0; 32768];
    let mut input = Vec::new();
    out.write_all(b"\x1b[6n")?;
    out.flush()?;
    let until = Instant::now() + Duration::from_millis(250);
    while let Some(remaining) = until.checked_duration_since(Instant::now()) {
        if !pty::stdin_ready(remaining.as_millis() as i32)? {
            break;
        }
        let n = pty::read(0, &mut buffer)?;
        if n == 0 {
            break;
        }
        input.extend_from_slice(&buffer[..n]);
        if let Some((row, col)) = take_position(&mut input, session.size) {
            session.start_at(row, col);
            break;
        }
    }
    let mut deadline = Instant::now();
    loop {
        let interval = if (session.active && session.effects.running()) || !undo.is_empty() {
            deadline
                .saturating_duration_since(Instant::now())
                .as_millis() as i32
                + 1
        } else {
            150
        };
        let (child, stdin) = match pty::poll(&master, !input.is_empty(), interval) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            other => other?,
        };
        let new = pty::size()?;
        if (new.ws_row, new.ws_col) != session.size {
            undo.clear();
            session.size = (new.ws_row, new.ws_col);
            session.parser.screen_mut().set_size(
                new.ws_row.try_into().unwrap(),
                new.ws_col.try_into().unwrap(),
            );
            session.sync = true;
            session.active = false;
            session.effects.reset();
            pty::resize(&master, &new)?;
        }
        if !undo.is_empty() {
            out.write_all(undo.as_bytes())?;
            undo.clear();
        }
        if child {
            match pty::read(master.as_raw_fd(), &mut buffer) {
                Ok(0) => break,
                Ok(n) => session.output(&buffer[..n], &mut out)?,
                Err(e) if e.raw_os_error() == Some(libc::EIO) => break,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => (),
                Err(e) => return Err(e),
            }
        }
        if stdin {
            let n = pty::read(0, &mut buffer)?;
            if n == 0 {
                break;
            }
            if session.active {
                session.active = session.effects.input(
                    &buffer[..n],
                    session.effect_cursor(),
                    session.effect_size(),
                );
            }
            input.extend_from_slice(&buffer[..n]);
        }
        if !input.is_empty() {
            match pty::send(&master, &input) {
                Ok(n) => {
                    input.drain(..n);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => (),
                Err(e) => return Err(e),
            }
        }
        if session.active
            && session.effects.running()
            && session.stream == Stream::Ready
            && session.pending.is_empty()
        {
            let frame = session.effects.frame(session.effect_size());
            let (show, restore) =
                display::paint(session.parser.screen(), frame, session.parser.callbacks().0);
            out.write_all(show.as_bytes())?;
            undo = restore;
        }
        deadline = Instant::now() + Duration::from_millis(33);
        out.flush()?;
    }
    out.flush()?;
    drop(terminal);
    drop(master);
    pty::wait(pid)
}

fn main() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let mut matrix = true;
    let mut selected = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--help" | "-h") => {
                println!(
                    "Usage: effective-shell [--theme matrix|fireworks] [bash|zsh] (default: matrix)"
                );
                return Ok(());
            }
            Some("--theme") => {
                matrix = match args.next().as_deref().and_then(|v| v.to_str()) {
                    Some("matrix") => true,
                    Some("fireworks") => false,
                    _ => {
                        return Err(io::Error::other(
                            "Select --theme matrix or --theme fireworks",
                        ));
                    }
                }
            }
            _ if selected.is_none() => selected = Some(arg),
            _ => return Err(io::Error::other("Unexpected argument; see --help")),
        }
    }
    if !io::stdin().is_terminal()
        || !io::stdout().is_terminal()
        || env::var("TERM").as_deref() == Ok("dumb")
    {
        return Err(io::Error::other("An interactive terminal is required"));
    }
    if env::var_os("EFFECTIVE_SHELL_TOKEN").is_some() {
        return Err(io::Error::other("Already running effective-shell"));
    }
    let hooks = tempfile::Builder::new()
        .prefix("effective-shell-")
        .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
        .tempdir()?;
    let root = hooks.path();
    for (name, data) in [
        ("bashrc", include_str!("hooks/bashrc")),
        (".zshenv", include_str!("hooks/zshenv")),
        (".zshrc", include_str!("hooks/zshrc")),
    ] {
        std::fs::write(root.join(name), data)?;
    }
    let shell = PathBuf::from(
        selected
            .or_else(|| env::var_os("SHELL"))
            .unwrap_or_else(|| "bash".into()),
    );
    let mut command = Command::new(&shell);
    match shell.file_name().and_then(|s| s.to_str()) {
        Some("bash") => {
            command.arg("--rcfile").arg(root.join("bashrc"));
        }
        Some("zsh") => {
            command
                .env(
                    "EFFECTIVE_SHELL_ZDOTDIR",
                    env::var_os("ZDOTDIR").unwrap_or_default(),
                )
                .env("ZDOTDIR", root);
        }
        _ => return Err(io::Error::other("Select bash or zsh")),
    }
    let token = format!(
        "{:x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    command.env("EFFECTIVE_SHELL_TOKEN", &token).arg("-i");
    let status = run(command, &token, matrix)?;
    drop(hooks);
    std::process::exit(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn position_report_preserves_typeahead() {
        let mut input = b"ab\x1b[12;".to_vec();
        assert_eq!(take_position(&mut input, (24, 80)), None);
        input.extend_from_slice(b"3Rcd");
        assert_eq!(take_position(&mut input, (24, 80)), Some((12, 3)));
        assert_eq!(input, b"abcd");
    }

    #[test]
    fn startup_keeps_previous_rows_until_they_scroll_away() {
        let mut session = Session::new(4, 80, "test");
        session.start_at(3, 1);
        let mut output = Vec::new();
        session
            .output(b"\x1b]777;effective;test;0\x07$ ", &mut output)
            .unwrap();
        assert_eq!(output, b"$ ");
        assert_eq!(session.parser.screen().cursor_position(), (2, 2));
        let frame =
            effects::Frame::from([((0, 0), (97, "*".into())), ((0, 1), (92, "LABEL".into()))]);
        let (show, _) =
            display::paint(session.parser.screen(), frame, session.parser.callbacks().0);
        assert!(show.contains("\x1b[3;1H"));
        assert!(show.contains("\x1b[4;2H"));
        session.forward(b"\r\n\r\n", &mut output).unwrap();
        assert_eq!(session.parser.callbacks().0, 1);
        session.forward(b"\x1b[2J", &mut output).unwrap();
        assert_eq!(session.parser.callbacks().0, 0);
    }

    #[test]
    fn split_hooks_preserve_command_output_and_strip_the_marker() {
        let data = b"result\r\n\x1b]777;effective;test;12\x07shell$ ";
        for split in 0..=data.len() {
            let mut session = Session::new(24, 80, "test");
            session.sync = false;
            session.effects.submitted = true;
            let mut output = Vec::new();
            session.output(&data[..split], &mut output).unwrap();
            session.output(&data[split..], &mut output).unwrap();
            assert_eq!(output, b"result\r\nshell$ ");
            assert!(session.active);
            assert!(
                session
                    .effects
                    .frame(session.size)
                    .values()
                    .any(|(color, _)| *color == 91)
            );
        }
    }

    #[test]
    fn no_effects_while_in_an_alternate_screen() {
        let mut session = Session::new(24, 80, "test");
        session.active = true;
        session.effects.input(b"abcdef", (4, 8), session.size);
        session.output(b"\x1b[?1049h", &mut io::sink()).unwrap();
        assert!(!session.active && !session.effects.running());
    }
}

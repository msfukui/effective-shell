use crate::matrix::Rain;
use std::collections::BTreeMap;
use std::f32::consts::TAU;
use std::time::Instant;

type Point = (u16, u16);
pub type Frame = BTreeMap<Point, (u8, String)>;
const COLORS: [u8; 6] = [93, 91, 95, 94, 96, 92];

#[derive(Clone, Copy)]
enum Kind {
    Key,
    Delete,
    Wave,
    Trail,
    Result(bool),
    Jet,
}

struct Pulse {
    start: Instant,
    origin: Point,
    kind: Kind,
    phase: usize,
}

#[derive(Default)]
pub struct Effects {
    rain: Option<Rain>,
    pulses: Vec<Pulse>,
    hits: usize,
    last: Option<Instant>,
    movement: Option<Point>,
    pub submitted: bool,
    pub cleared: bool,
    typed: bool,
}

fn reflect(v: f32, limit: u16) -> u16 {
    let end = limit.max(1) as i32;
    (end - ((v.round() as i32 % (2 * end)).abs() - end).abs()) as u16
}

impl Effects {
    pub fn new(matrix: bool) -> Self {
        Self {
            rain: matrix.then(Rain::new),
            ..Self::default()
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new(self.rain.is_some());
    }

    pub fn running(&self) -> bool {
        if let Some(rain) = &self.rain {
            return rain.running();
        }
        !self.pulses.is_empty() || self.last.is_some() || self.movement.is_some()
    }

    fn add(&mut self, origin: Point, kind: Kind) {
        if self.pulses.len() >= 32 {
            self.pulses.remove(0);
        }
        self.pulses.push(Pulse {
            start: Instant::now(),
            origin,
            kind,
            phase: self.hits,
        });
    }

    pub fn prompt(&mut self, ok: bool, size: Point) {
        let (submitted, cleared) = (self.submitted, self.cleared);
        self.reset();
        if submitted {
            if let Some(rain) = &mut self.rain {
                rain.result(ok, cleared, size);
                return;
            }
            if cleared {
                self.jets(size);
            }
            self.add((size.0 / 2, size.1 / 2), Kind::Result(ok));
        }
    }

    fn jets(&mut self, size: Point) {
        for i in 0..6 {
            self.add(
                (size.0 - 1, ((2 * i + 1) * u32::from(size.1) / 12) as u16),
                Kind::Jet,
            );
            self.pulses.last_mut().unwrap().phase = [95, 96, 93][i as usize % 3];
        }
    }

    pub fn input(&mut self, bytes: &[u8], cursor: Point, size: Point) -> bool {
        if bytes.iter().any(|b| matches!(b, 3 | 4 | 10 | 12 | 13 | 26))
            || bytes.windows(6).any(|w| w == b"\x1b[200~")
        {
            let submit = bytes
                .iter()
                .position(|b| *b == 13)
                .is_some_and(|i| i > 0 || self.typed);
            self.reset();
            self.submitted = submit;
            return false;
        }
        if let Some(rain) = &mut self.rain {
            self.typed = bytes != [21];
            if matches!(bytes, [27, ..] | [1 | 2 | 5 | 6]) {
                self.movement = Some(cursor);
            } else {
                if self
                    .last
                    .is_none_or(|time| time.elapsed().as_millis() > 300)
                {
                    self.hits = 0;
                }
                let n = bytes
                    .iter()
                    .filter(|&&b| matches!(b,32..=126|194..=244))
                    .count();
                self.hits = (self.hits + n).min(15);
                if n > 0 {
                    self.last = Some(Instant::now());
                }
            }
            rain.input(bytes, cursor, size, self.hits);
            return true;
        }
        self.typed = true;
        match bytes {
            [27, ..] | [1 | 2 | 5 | 6] => self.movement = Some(cursor),
            [8 | 127 | 21] => {
                self.typed = bytes != [21];
                self.add(cursor, Kind::Delete);
            }
            [9] => self.add(cursor, Kind::Wave),
            _ => {
                let n = bytes
                    .iter()
                    .filter(|&&b| matches!(b,32..=126|194..=244))
                    .count();
                if n == 0 {
                    return true;
                }
                if self.last.is_none_or(|t| t.elapsed().as_secs_f32() >= 1.35) {
                    self.hits = 0;
                }
                let before = self.hits;
                self.hits += n;
                self.last = Some(Instant::now());
                if [25, 50, 100].iter().any(|&m| before < m && self.hits >= m) {
                    self.jets(size);
                }
                self.add(cursor, Kind::Key);
            }
        }
        true
    }

    pub fn moved(&mut self, cursor: Point) {
        if let Some(old) = self.movement.take() {
            let steps = old
                .0
                .abs_diff(cursor.0)
                .max(old.1.abs_diff(cursor.1))
                .clamp(1, 20);
            for i in 0..steps {
                let lerp = |a: u16, b: u16| {
                    (a as f32 + (b as f32 - a as f32) * i as f32 / steps as f32).round() as u16
                };
                let at = (lerp(old.0, cursor.0), lerp(old.1, cursor.1));
                if let Some(rain) = &mut self.rain {
                    rain.trail(at);
                    continue;
                }
                self.add(at, Kind::Trail);
                self.pulses.last_mut().unwrap().start -=
                    std::time::Duration::from_millis(180 * (steps - i) as u64 / steps as u64);
            }
        }
    }

    pub fn frame(&mut self, (rows, cols): Point) -> Frame {
        let mut out = Frame::new();
        if rows < 4 || cols < 10 {
            self.reset();
            return out;
        }
        if let Some(rain) = &mut self.rain {
            return rain.frame((rows, cols));
        }
        self.pulses.retain(|p| {
            let (duration, n) = match p.kind {
                Kind::Trail => (0.42, 1),
                Kind::Jet => (0.7, 9),
                Kind::Result(_) => (0.78, 48),
                Kind::Key if p.phase >= 8 => (0.48, 28),
                _ => (0.38, 16),
            };
            let t = p.start.elapsed().as_secs_f32() / duration;
            if t >= 1.0 {
                return false;
            }
            let radius = t * (2.0 - t);
            for i in 0..n {
                let (dy, dx) = (TAU * i as f32 / n as f32).sin_cos();
                let speed = 3.0 + (i * 7 % 5) as f32;
                let (x, y, color) = match p.kind {
                    Kind::Trail => (0.0, 0.0, if t < 0.65 { 96 } else { 36 }),
                    Kind::Jet => (
                        (i as f32 - 4.0) * t * 2.0,
                        -4.0 * t
                            * (1.0 - t)
                            * (rows as f32 * 0.4).min(12.0)
                            * (0.6 + 0.1 * (i % 5) as f32),
                        p.phase as u8,
                    ),
                    Kind::Key => (
                        dx * speed * radius * 2.0,
                        (dy - 0.65) * speed * radius + 4.0 * t * t,
                        if i % 5 == 0 && t < 0.3 {
                            97
                        } else {
                            COLORS[(p.phase + i) % 6]
                        },
                    ),
                    Kind::Wave => ((i as f32 - 8.0) * radius * 2.5, dy * radius * 2.0, 96),
                    Kind::Delete => (
                        dx * (1.0 - t) * 10.0,
                        dy * (1.0 - t) * 5.0,
                        if t < 0.6 { 95 } else { 91 },
                    ),
                    Kind::Result(ok) => {
                        let r = (rows as f32 * 0.41).min(cols as f32 * 0.23)
                            * radius
                            * (0.7 + 0.3 * (i % 2) as f32);
                        (dx * r * 2.0, dy * r + 3.0 * t * t, if ok { 92 } else { 91 })
                    }
                };
                let at = (
                    reflect(p.origin.0 as f32 + y, rows - 1),
                    reflect(p.origin.1 as f32 + x, cols - 2),
                );
                let glyph = if matches!(p.kind, Kind::Trail) {
                    "·"
                } else if t < 0.17 {
                    "*"
                } else if t < 0.55 {
                    "●"
                } else {
                    "·"
                };
                out.insert(at, (color, glyph.into()));
            }
            true
        });
        if let Some(last) = self.last {
            let age = last.elapsed().as_secs_f32();
            if age >= 3.85 {
                self.last = None;
            } else if self.hits >= 5 {
                let mut label = |row, col, color, text: String| {
                    if text.len() + (col as usize) < cols as usize {
                        out.insert((row, col), (color, text));
                    }
                };
                if age < 1.35 {
                    let text = format!("{} HITS", self.hits);
                    label(0, cols.saturating_sub(text.len() as u16 + 2), 95, text);
                    let rank = match self.hits {
                        100.. => "AWESOME!!",
                        50.. => "GREAT!!",
                        25.. => "NICE!",
                        _ => "",
                    };
                    if !rank.is_empty() {
                        label(rows / 3, (cols - rank.len() as u16) / 2, 93, rank.into());
                    }
                } else {
                    let color = if age < 2.1 {
                        96
                    } else if age < 3.0 {
                        36
                    } else {
                        90
                    };
                    for (i, text) in ["ALL CLEAR".to_owned(), format!("{} HITS", self.hits)]
                        .into_iter()
                        .enumerate()
                    {
                        label(
                            rows / 3 + i as u16,
                            cols.saturating_sub(text.len() as u16) / 2,
                            color,
                            text,
                        );
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movement_follows_the_cursor_without_explosions() {
        let mut fx = Effects::default();
        fx.input(b"\x1b[D", (5, 60), (24, 80));
        fx.moved((5, 14));
        let dots = fx.frame((24, 80));
        assert!(dots.len() > 10);
        assert!(
            dots.iter()
                .all(|(&(r, c), (_, g))| r == 5 && (15..=60).contains(&c) && g == "·")
        );
    }

    #[test]
    fn combo_ends_then_fades() {
        let mut fx = Effects::default();
        fx.input(&[b'a'; 100], (0, 0), (24, 80));
        assert!(fx.frame((24, 80)).values().any(|(_, s)| s == "AWESOME!!"));
        fx.last = Some(Instant::now() - std::time::Duration::from_secs(2));
        assert!(fx.frame((24, 80)).values().any(|(_, s)| s == "ALL CLEAR"));
        fx.last = Some(Instant::now() - std::time::Duration::from_secs(4));
        assert!(
            fx.frame((24, 80))
                .values()
                .all(|(_, s)| !s.contains("HITS"))
        );
    }
}

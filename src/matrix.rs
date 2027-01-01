use crate::effects::Frame;
use std::time::{Duration, Instant};

type Point = (u16, u16);
const GLYPHS: &[char] = &[
    '0', '1', 'ﾊ', 'ﾐ', 'ﾋ', 'ｰ', 'ｳ', 'ｼ', 'ﾅ', 'ﾓ', 'ﾆ', 'ｻ', 'ﾜ', 'ﾂ', 'ｵ', 'ﾘ', 'ﾈ', 'ﾗ', 'ﾎ',
    'ﾃ', 'ﾏ', 'ｹ', 'ﾒ', 'ｴ', 'ｶ', 'ｷ', 'ﾑ', 'ﾕ', 'ﾇ', 'ｺ', 'ﾁ', '7', '2', '3', '5', '8', '9', ':',
    '+', '=', '<', '>', '/', '|',
];
const GREEN: [u8; 6] = [97, 92, 34, 28, 22, 22];

struct Drop {
    born: Instant,
    origin: Point,
    speed: f32,
    length: i32,
    seed: u32,
    quiet: bool,
}

enum Flash {
    Scan,
    Erase,
    Trail,
    Glitch,
}

struct Event {
    born: Instant,
    origin: Point,
    kind: Flash,
}

pub struct Rain {
    drops: Vec<Drop>,
    flashes: Vec<Event>,
    next_idle: Instant,
    seed: u32,
}

fn mix(mut n: u32) -> u32 {
    n ^= n >> 16;
    n = n.wrapping_mul(0x7feb352d);
    n ^ (n >> 15)
}

fn glyph(seed: u32) -> String {
    GLYPHS[mix(seed) as usize % GLYPHS.len()].to_string()
}

impl Rain {
    pub fn new() -> Self {
        Self {
            drops: Vec::new(),
            flashes: Vec::new(),
            next_idle: Instant::now() + Duration::from_secs(3),
            seed: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .subsec_nanos(),
        }
    }

    pub fn running(&self) -> bool {
        !self.drops.is_empty() || !self.flashes.is_empty() || Instant::now() >= self.next_idle
    }

    fn random(&mut self) -> u32 {
        self.seed = mix(self.seed.wrapping_add(1));
        self.seed
    }

    fn drop_at(&mut self, origin: Point, speed: f32, delay: u64, quiet: bool) {
        if self.drops.len() >= 80 {
            self.drops.remove(0);
        }
        let seed = self.random();
        self.drops.push(Drop {
            born: Instant::now() + Duration::from_millis(delay),
            origin,
            speed,
            length: if quiet { 5 } else { 6 + (seed % 8) as i32 },
            seed,
            quiet,
        });
    }

    fn flash(&mut self, origin: Point, kind: Flash) {
        if self.flashes.len() >= 48 {
            self.flashes.remove(0);
        }
        self.flashes.push(Event {
            born: Instant::now(),
            origin,
            kind,
        });
    }

    pub fn trail(&mut self, at: Point) {
        self.flash(at, Flash::Trail);
    }

    pub fn input(&mut self, bytes: &[u8], (row, col): Point, (rows, cols): Point, heat: usize) {
        self.next_idle = Instant::now() + Duration::from_secs(3);
        if cols < 10 || rows < 4 {
            return;
        }
        let col = col.min(cols - 2);
        match bytes {
            [8 | 127] => self.drop_at((row, col.saturating_sub(1)), -32.0, 0, false),
            [21] => self.flash((row, col), Flash::Erase),
            [9] => self.flash((row, col), Flash::Scan),
            [27, ..] | [1 | 2 | 5 | 6] => (),
            _ => {
                let n = 1 + heat.min(15) / 3;
                for i in 0..n {
                    let x = if i == 0 {
                        col
                    } else {
                        (i32::from(col) + (self.random() % 19) as i32 - 9)
                            .rem_euclid(i32::from(cols - 1)) as u16
                    };
                    let speed = 16.0 + (self.random() % 21) as f32;
                    self.drop_at((row, x), speed, 0, false);
                }
            }
        }
    }

    pub fn result(&mut self, ok: bool, clear: bool, (rows, cols): Point) {
        if cols < 10 || rows < 4 {
            return;
        }
        self.drops.clear();
        self.flashes.clear();
        self.next_idle = Instant::now() + Duration::from_secs(3);
        let speed_scale = (rows as f32 / 24.0).max(1.0) * if ok || clear { 0.75 } else { 1.0 };
        let streams = if clear {
            (u32::from(cols) * 3 / 4).min(80)
        } else if ok {
            let base = u32::from(cols / 2).min(60);
            base + self.random() % (base / 5 + 1)
        } else {
            u32::from((cols / 5).clamp(3, 64))
        };
        let stagger = if clear {
            420
        } else if ok {
            650
        } else {
            240
        };
        let mut columns: Vec<_> = (0..cols - 1).collect();
        for i in 0..streams {
            let index = self.random() as usize % columns.len();
            let x = columns.swap_remove(index);
            let delay = if i == 0 { 0 } else { self.random() % stagger };
            let speed = speed_scale * (20 + self.random() % 20) as f32;
            self.drop_at((0, x), speed, delay.into(), false);
        }
        if !ok {
            self.flash((rows / 2, cols / 2), Flash::Glitch);
        }
    }

    pub fn frame(&mut self, (rows, cols): Point) -> Frame {
        let now = Instant::now();
        let mut out = Frame::new();
        if now >= self.next_idle {
            let col = (self.random() % u32::from(cols - 1)) as u16;
            self.drop_at((0, col), 10.0, 0, true);
            self.next_idle = now + Duration::from_millis(1900);
        }
        self.drops.retain(|d| {
            let Some(age) = now.checked_duration_since(d.born) else {
                return true;
            };
            let step = (age.as_secs_f32() * d.speed.abs()) as i32;
            let sign = if d.speed < 0.0 { -1 } else { 1 };
            let head = i32::from(d.origin.0) + sign * step;
            let height = i32::from(rows);
            let available = if sign > 0 {
                height - i32::from(d.origin.0)
            } else {
                i32::from(d.origin.0) + 1
            };
            let travel = available.max(height.min(14));
            if step >= travel + d.length {
                return false;
            }
            for j in (step + 1 - travel).max(0)..d.length.min(step + 1).min(height) {
                let y = (head - sign * j).rem_euclid(height);
                let shade = if d.quiet {
                    if j == 0 { 28 } else { 22 }
                } else {
                    GREEN[((j * 6 / d.length) as usize).max(usize::from(j > 0))]
                };
                let seed = d.seed ^ (y as u32 * 241) ^ (age.as_millis() / 160) as u32;
                out.insert((y as u16, d.origin.1), (shade, glyph(seed)));
            }
            true
        });
        self.flashes.retain(|event| {
            let t = now.duration_since(event.born).as_secs_f32();
            let (r, c) = event.origin;
            let mut put = |y: i32, x: i32, fg: u8| {
                if (0..i32::from(rows)).contains(&y) && (0..i32::from(cols - 1)).contains(&x) {
                    out.insert(
                        (y as u16, x as u16),
                        (
                            fg,
                            glyph((t * 22.0) as u32 ^ (x as u32 * 131 + y as u32 * 31)),
                        ),
                    );
                }
            };
            match event.kind {
                Flash::Trail => {
                    put(r.into(), c.into(), GREEN[(t * 16.0) as usize % 6]);
                    t < 0.34
                }
                Flash::Scan => {
                    let x = i32::from(c) + (t * cols as f32 * 2.5) as i32;
                    for j in 0..12 {
                        put(
                            r.into(),
                            (x - j).rem_euclid(i32::from(cols - 1)),
                            GREEN[j as usize / 2],
                        );
                    }
                    t < 0.4
                }
                Flash::Erase => {
                    for x in 0..c.min(240) {
                        if mix(x as u32 + 53) % 100 > (t * 210.0) as u32 {
                            put(r.into(), x.into(), if t < 0.14 { 92 } else { 28 });
                        }
                    }
                    t < 0.48
                }
                Flash::Glitch => {
                    let tick = (t * 20.0) as u32;
                    for i in 0..6 {
                        let seed = mix(tick * 23 + i + 1);
                        for j in 0..12 {
                            put(
                                (seed % u32::from(rows)) as i32,
                                ((seed >> 12) % u32::from(cols)) as i32 + j - 6,
                                if t < 0.32 { 91 } else { 31 },
                            );
                        }
                    }
                    t < 0.48
                }
            }
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rain_has_a_white_tip_and_a_green_tail() {
        let mut rain = Rain::new();
        rain.drop_at((0, 3), 20.0, 0, false);
        rain.drops[0].born -= Duration::from_millis(700);
        let frame = rain.frame((24, 80));
        assert_eq!(frame.last_key_value().unwrap().1.0, 97);
        assert_eq!(frame.first_key_value().unwrap().1.0, 22);
        assert!(frame.values().all(|(_, ch)| ch.chars().count() == 1));
    }

    #[test]
    fn bottom_row_continues_from_top() {
        let mut rain = Rain::new();
        rain.drop_at((23, 12), 20.0, 0, false);
        rain.drops[0].born -= Duration::from_millis(170);
        let frame = rain.frame((24, 80));
        assert!(frame.contains_key(&(23, 12)));
        assert!(frame.contains_key(&(0, 12)));
    }

    #[test]
    fn success_scatters_more_rain_without_reusing_columns() {
        let mut rain = Rain::new();
        rain.seed = 42;
        let mut previous = Vec::new();
        for _ in 0..8 {
            rain.result(true, false, (24, 80));
            assert!(rain.flashes.is_empty());
            let mut columns: Vec<_> = rain.drops.iter().map(|d| d.origin.1).collect();
            assert!((40..=48).contains(&columns.len()));
            assert!(columns.iter().all(|&x| x < 79));
            columns.sort_unstable();
            columns.dedup();
            assert_eq!(columns.len(), rain.drops.len());
            assert_ne!(columns, previous);
            previous = columns;
        }
    }

    #[test]
    fn success_and_clear_slow_the_rain_but_errors_keep_their_speed() {
        for (ok, clear, factor) in [(true, false, 0.75), (true, true, 0.75), (false, false, 1.0)] {
            for rows in [24, 48] {
                let mut rain = Rain::new();
                rain.seed = 42;
                rain.result(ok, clear, (rows, 80));
                let scale = factor * rows as f32 / 24.0;
                assert!(
                    rain.drops
                        .iter()
                        .all(|d| (20.0 * scale..=39.0 * scale).contains(&d.speed))
                );
            }
        }
    }

    #[test]
    fn fast_typing_and_clear_increase_density() {
        let mut rain = Rain::new();
        rain.input(b"a", (2, 40), (24, 80), 1);
        assert_eq!(rain.drops.len(), 1);
        rain.input(b"b", (2, 40), (24, 80), 14);
        assert!(rain.drops.len() > 2);
        rain.result(true, false, (24, 80));
        let normal = rain.drops.len();
        rain.result(true, true, (24, 80));
        assert!(rain.drops.len() > normal);
    }

    #[test]
    fn idle_rain_is_sparse_and_backspace_rises() {
        let mut rain = Rain::new();
        rain.next_idle = Instant::now();
        assert!(rain.running());
        rain.frame((24, 80));
        assert!(rain.drops[0].quiet);
        rain.input(&[127], (16, 20), (24, 80), 0);
        rain.drops[1].born -= Duration::from_millis(120);
        assert!(rain.frame((24, 80)).keys().any(|&(y, x)| x == 19 && y < 16));
    }
}

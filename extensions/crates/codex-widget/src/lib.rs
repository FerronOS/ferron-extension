//! Local Codex rate-limit snapshots. No token store, network or persistent cache.

use chrono::{DateTime, Local, Utc};
use ferron_themes::ThemeKind;
use ferron_ui::{
    font::Fonts,
    gfx::{Canvas, Color, Rect, SvgCache},
    white_blur,
};
use serde::Deserialize;
use std::{
    env, fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant, SystemTime},
};

pub const WIDTH: i32 = 212;
pub const POPUP_SIZE: (i32, i32) = (362, 172);
pub const LOGO: &[u8] = include_bytes!("codex.svg");
pub const GREEN: Color = Color(0xff30d158);
const BLUE: Color = Color(0xff459df9);

pub fn ring(
    cv: &mut Canvas<'_>,
    center: (i32, i32),
    radius: i32,
    stroke: i32,
    percent: u8,
    color: Color,
    track: Color,
) {
    let end = std::f32::consts::TAU * percent as f32 / 100.;
    let half = stroke as f32 / 2.;
    for y in -radius..radius {
        for x in -radius..radius {
            let (dx, dy) = (x as f32 + 0.5, y as f32 + 0.5);
            let coverage = (half + 0.5 - (dx.hypot(dy) - radius as f32 + half).abs()).clamp(0., 1.);
            if coverage == 0. {
                continue;
            }
            let ink = if dx.atan2(-dy).rem_euclid(std::f32::consts::TAU) < end {
                color
            } else {
                track
            };
            cv.blend_premul(
                center.0 + x,
                center.1 + y,
                ink.alpha(((ink.0 >> 24) as f32 * coverage).round() as u8)
                    .premul(),
            );
        }
    }
}
const TAIL: u64 = 512 * 1024;
const WEEK: i64 = 7 * 24 * 60;

#[derive(Deserialize)]
struct Event<'a> {
    timestamp: &'a str,
    #[serde(rename = "type")]
    kind: &'a str,
    #[serde(borrow)]
    payload: Payload<'a>,
}
#[derive(Deserialize)]
struct Payload<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    #[serde(borrow)]
    rate_limits: Limits<'a>,
}
#[derive(Deserialize)]
struct Limits<'a> {
    #[serde(borrow)]
    limit_id: Option<&'a str>,
    primary: Option<Window>,
    secondary: Option<Window>,
}
#[derive(Deserialize)]
struct Window {
    window_minutes: i64,
    used_percent: f64,
    resets_at: i64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Quota {
    remaining: u8,
    reset: i64,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Sample {
    timestamp: i64,
    windows: [Option<Quota>; 2],
}

fn parse(line: &[u8]) -> Option<Sample> {
    if line.len() > 32768 || !line.windows(11).any(|w| w == b"token_count") {
        return None;
    }
    let event: Event<'_> = serde_json::from_slice(line).ok()?;
    if event.kind != "event_msg" || event.payload.kind != "token_count" {
        return None;
    }
    let limits = event.payload.rate_limits;
    if limits.limit_id.is_some_and(|id| id != "codex") {
        return None;
    }
    let timestamp = DateTime::parse_from_rfc3339(event.timestamp)
        .ok()?
        .timestamp_millis();
    let mut windows = [None; 2];
    for window in [limits.primary, limits.secondary].into_iter().flatten() {
        let i = match window.window_minutes {
            300 => 0,
            WEEK => 1,
            _ => continue,
        };
        if !(0.0..=100.).contains(&window.used_percent)
            || DateTime::<Utc>::from_timestamp(window.resets_at, 0).is_none()
        {
            continue;
        }
        windows[i] = Some(Quota {
            remaining: (100. - window.used_percent).round() as u8,
            reset: window.resets_at,
        });
    }
    windows
        .iter()
        .any(Option::is_some)
        .then_some(Sample { timestamp, windows })
}

// Limit reads to recent logs and keep no session text. A long-running session
// can still be active under an older date directory.
fn collect(dir: &Path, depth: u8, files: &mut Vec<(SystemTime, PathBuf)>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if depth > 0 {
            if kind.is_dir() && name.bytes().all(|b| b.is_ascii_digit()) {
                collect(&entry.path(), depth - 1, files);
            }
        } else if kind.is_file() && name.starts_with("rollout-") && name.ends_with(".jsonl") {
            if let Ok(time) = entry.metadata().and_then(|m| m.modified()) {
                files.push((time, entry.path()));
            }
        }
    }
}

fn read_latest() -> Option<Sample> {
    let root = env::var_os("CODEX_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".codex")))?;
    let mut files = vec![];
    collect(&root.join("sessions"), 3, &mut files);
    files.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    let mut best: Option<Sample> = None;
    let mut buf = Vec::new();
    for (modified, path) in files.into_iter().take(12) {
        if let Some(sample) = best {
            if modified
                .duration_since(SystemTime::UNIX_EPOCH)
                .is_ok_and(|t| (t.as_secs() as i64) < sample.timestamp / 1000 - 1)
            {
                break;
            }
        }
        let Ok(mut file) = fs::File::open(path) else {
            continue;
        };
        let Ok(len) = file.metadata().map(|m| m.len()) else {
            continue;
        };
        if file
            .seek(SeekFrom::Start(len.saturating_sub(TAIL)))
            .is_err()
        {
            continue;
        }
        buf.clear();
        if file.take(TAIL).read_to_end(&mut buf).is_err() {
            continue;
        }
        if let Some(sample) = buf.rsplit(|b| *b == b'\n').find_map(parse) {
            if best.is_none_or(|p| sample.timestamp > p.timestamp) {
                best = Some(sample);
            }
        }
    }
    best
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Card {
    sample: Option<Sample>,
    minutes: [i64; 2],
}

#[derive(Default)]
pub struct Tracker {
    pub card: Card,
    pub revision: u64,
    pending: Option<thread::JoinHandle<Option<Sample>>>,
    next: Option<Instant>,
}

impl Tracker {
    pub fn update(&mut self, enabled: bool) -> bool {
        if !enabled {
            if self.next.is_some() {
                *self = Self::default();
            }
            return false;
        }
        let before = self.card;
        if self.pending.as_ref().is_some_and(|job| job.is_finished()) {
            if let Some(result) = self.pending.take().and_then(|job| job.join().ok()) {
                self.card.sample = result;
            }
        }
        if self.pending.is_none() && self.next.is_none_or(|t| Instant::now() >= t) {
            self.pending = thread::Builder::new()
                .name("codex-usage".into())
                .spawn(read_latest)
                .ok();
            self.next = Some(Instant::now() + Duration::from_secs(60));
        }
        self.card.tick(Utc::now().timestamp());
        if self.card != before {
            self.revision = self.revision.wrapping_add(1);
            true
        } else {
            false
        }
    }
}

fn countdown(minutes: i64) -> String {
    match minutes {
        0..=59 => format!("{minutes}m"),
        60..=1439 => format!("{}h {:02}m", minutes / 60, minutes % 60),
        _ => format!("{}d {}h", minutes / 1440, (minutes / 60) % 24),
    }
}

fn local(time: i64) -> String {
    DateTime::<Utc>::from_timestamp(time, 0)
        .map(|t| t.with_timezone(&Local).format("%a %H:%M").to_string())
        .unwrap_or_default()
}

impl Card {
    fn tick(&mut self, now: i64) {
        self.minutes = self
            .sample
            .unwrap_or_default()
            .windows
            .map(|slot| slot.map_or(0, |q| (q.reset - now).max(0).saturating_add(59) / 60));
    }

    pub fn remaining(&self) -> Option<u8> {
        self.window(0).map(|(q, _)| q.remaining)
    }
    fn window(&self, i: usize) -> Option<(Quota, i64)> {
        let quota = self.sample?.windows[i]?;
        let minutes = self.minutes[i];
        (minutes > 0).then_some((quota, minutes))
    }

    pub fn draw(
        &self,
        cv: &mut Canvas<'_>,
        fonts: &mut Fonts,
        theme: ThemeKind,
        x: i32,
        y: i32,
        height: i32,
    ) {
        self.render(cv, fonts, theme, Rect::new(x, y, WIDTH, height), false);
    }

    pub fn draw_popup(
        &self,
        cv: &mut Canvas<'_>,
        fonts: &mut Fonts,
        theme: ThemeKind,
        x: i32,
        y: i32,
        width: i32,
    ) {
        self.render(
            cv,
            fonts,
            theme,
            Rect::new(x, y, width, POPUP_SIZE.1 - 10),
            true,
        );
    }

    fn render(
        &self,
        cv: &mut Canvas<'_>,
        fonts: &mut Fonts,
        theme: ThemeKind,
        bounds: Rect,
        popup: bool,
    ) {
        let (x, y, width, height) = (bounds.x, bounds.y, bounds.w, bounds.h);
        let s = cv.scale;
        let px = |v: i32| (v as f32 * s).round() as i32;
        let dark = theme == ThemeKind::Black;
        let (fg, muted, panel) = if dark {
            (
                Color::WHITE,
                Color::rgb(184, 190, 203),
                Color::rgba(21, 24, 32, 236),
            )
        } else {
            (
                Color::rgb(23, 30, 42),
                Color::rgb(84, 94, 108),
                Color::rgba(250, 252, 255, 238),
            )
        };
        let rect = Rect::new(px(x), px(y), px(width), px(height));
        if popup {
            match theme {
                ThemeKind::Black => {
                    let mut style = ferron_ui::GlassStyle::dark();
                    style.shadow_blur = 4.;
                    style.shadow_offset_y = 1.;
                    ferron_ui::draw_glass(cv, rect, 15. * s, &style);
                }
                ThemeKind::White => white_blur(cv, rect, 15. * s),
            }
        } else {
            cv.add_blur_rounded_rect(rect, 20. * s);
            cv.fill_rounded_rect(rect, 20. * s, panel);
        }
        let size = px(18);
        cv.fill_rounded_rect(
            Rect::new(px(x + 14), px(y + 10), px(24), px(24)),
            7. * s,
            Color::rgb(32, 119, 228),
        );
        thread_local! {
            static ICONS: std::cell::RefCell<SvgCache> = Default::default();
        }
        ICONS.with_borrow_mut(|cache| {
            if let Some(icon) = cache.get_or_render("codex", LOGO, size as u32, size as u32) {
                cv.blit_premul(px(x + 17), px(y + 13), size, size, icon);
            }
        });
        fonts.draw_styled(cv, px(x + 46), px(y + 28), true, px(17) as u16, fg, "Codex");
        if !popup {
            let caption = "Remaining";
            let font = px(11) as u16;
            let length = fonts.measure_styled(false, font, caption).0;
            fonts.draw_styled(
                cv,
                px(x + width - 14) - length,
                px(y + 26),
                false,
                font,
                muted,
                caption,
            );
            let radius = ((height - 86) / 2).min(42);
            let cy = y + (height - 8) / 2;
            for (i, title) in ["5-hour", "Weekly"].into_iter().enumerate() {
                let cx = x + 56 + i as i32 * 100;
                let current = self.window(i);
                let (percent, value, time) = current.map_or_else(
                    || (0, "—".into(), "No data".into()),
                    |(q, m)| {
                        (
                            q.remaining,
                            format!("{}%", q.remaining),
                            format!("In {}", countdown(m)),
                        )
                    },
                );
                ring(
                    cv,
                    (px(cx), px(cy)),
                    px(radius),
                    px(6),
                    percent,
                    if i == 0 { GREEN } else { BLUE },
                    fg.alpha(32),
                );
                for (text, baseline, size, bold, color) in [
                    (value.as_str(), cy + 6, 18, true, fg),
                    (title, cy + radius + 18, 13, true, fg),
                    (time.as_str(), cy + radius + 34, 11, false, muted),
                ] {
                    let size = px(size) as u16;
                    let length = fonts.measure_styled(bold, size, text).0;
                    fonts.draw_styled(
                        cv,
                        px(cx) - length / 2,
                        px(baseline),
                        bold,
                        size,
                        color,
                        text,
                    );
                }
            }
            return;
        }
        let mut label = |cv: &mut Canvas<'_>,
                         text: &str,
                         right: bool,
                         baseline: i32,
                         size: i32,
                         bold: bool,
                         color: Color| {
            let font = px(size) as u16;
            let w = fonts.measure_styled(bold, font, text).0;
            if w > px(width - 32) {
                return;
            }
            let left = if right {
                px(x + width - 18) - w
            } else {
                px(x + 18)
            };
            fonts.draw_styled(cv, left, px(y + baseline), bold, font, color, text);
        };

        if let Some(sample) = self.sample {
            if self.minutes == [0, 0] {
                label(cv, "Waiting for new usage", false, 77, 14, true, fg);
                label(
                    cv,
                    "Use Codex to refresh limits",
                    false,
                    101,
                    12,
                    false,
                    muted,
                );
                return;
            }
            if width >= 270 {
                label(
                    cv,
                    &format!("Updated {}", local(sample.timestamp / 1000)),
                    true,
                    27,
                    11,
                    false,
                    muted,
                );
            }
        } else {
            label(cv, "No local usage data", false, 77, 14, true, fg);
            label(cv, "Start a Codex session", false, 101, 12, false, muted);
            return;
        }
        for (i, title) in ["5-hour", "Weekly"].into_iter().enumerate() {
            let row = 56 + i as i32 * 54;
            let current = self.window(i);
            let value =
                current.map_or_else(|| "—".into(), |(q, _)| format!("{}% left", q.remaining));
            let time = match current {
                Some((q, m)) if width >= 346 => format!("{}  ·  {}", countdown(m), local(q.reset)),
                Some((_, m)) => countdown(m),
                None if self.sample.is_some_and(|p| p.windows[i].is_some()) => "Reset".into(),
                None => "—".into(),
            };
            label(cv, &format!("{title}   {value}"), false, row, 13, true, fg);
            label(cv, &time, true, row, 11, false, muted);
            let bar = Rect::new(px(x + 18), px(y + row + 12), px(width - 36), px(7));
            cv.fill_rounded_rect(bar, 4. * s, fg.alpha(29));
            if let Some((q, _)) = current.filter(|(q, _)| q.remaining > 0) {
                let color = if q.remaining <= 10 {
                    Color::rgb(240, 106, 78)
                } else if i == 0 {
                    GREEN
                } else {
                    BLUE
                };
                cv.fill_rounded_rect(
                    Rect::new(
                        bar.x,
                        bar.y,
                        (bar.w * q.remaining as i32 / 100).max(1),
                        bar.h,
                    ),
                    4. * s,
                    color,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVENT: &str = r#"{"timestamp":"2026-01-01T00:00:00.000Z","type":"event_msg","payload":{"type":"token_count","rate_limits":{"limit_id":"codex","primary":{"window_minutes":10080,"used_percent":17,"resets_at":1767830400},"secondary":{"window_minutes":300,"used_percent":65.0,"resets_at":1767243600}}}}"#;

    #[test]
    fn identifies_windows_by_length_and_expires_them_independently() {
        let sample = parse(EVENT.as_bytes()).unwrap();
        let mut card = Card {
            sample: Some(sample),
            ..Default::default()
        };
        let start = sample.timestamp / 1000;
        card.tick(start);
        assert_eq!(card.window(0).unwrap().0.remaining, 35);
        assert_eq!(card.window(1).unwrap().0.remaining, 83);
        assert_eq!(countdown(card.window(0).unwrap().1), "5h 00m");
        assert_eq!(countdown(card.window(1).unwrap().1), "7d 0h");
        card.tick(start + 18000 - 1);
        assert_eq!(card.window(0).unwrap().1, 1);
        card.tick(start + 18000);
        assert_eq!(card.window(0), None);
        assert!(card.window(1).is_some());
        card.tick(start + 604800);
        assert_eq!(card.window(1), None);
    }

    #[test]
    fn ignores_non_codex_limits_and_partial_writes() {
        assert!(parse(EVENT.replace("codex", "other").as_bytes()).is_none());
        assert!(parse(&EVENT.as_bytes()[..EVENT.len() - 1]).is_none());
        let partial = parse(EVENT.replace("10080", "60").as_bytes()).unwrap();
        assert!(partial.windows[0].is_some() && partial.windows[1].is_none());
    }

    #[test]
    fn ring_counts_clockwise_from_twelve() {
        for (percent, right, left) in [(0, false, false), (50, true, false), (100, true, true)] {
            let mut pixels = [0; 24 * 24];
            let mut cv = Canvas::new(&mut pixels, 24, 24);
            ring(&mut cv, (12, 12), 12, 3, percent, GREEN, Color::TRANSPARENT);
            assert_eq!(pixels[12 * 24 + 22] != 0, right);
            assert_eq!(pixels[12 * 24 + 1] != 0, left);
            assert_eq!(pixels[12 * 24 + 12], 0);
        }
    }

    #[test]
    fn inactive_tracker_stays_idle() {
        let mut tracker = Tracker::default();
        assert!(!tracker.update(false));
        assert!(tracker.pending.is_none() && tracker.next.is_none());
    }
}

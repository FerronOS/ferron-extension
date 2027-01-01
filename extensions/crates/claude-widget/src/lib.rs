//! Local Claude Code status-line snapshots. Never read session text or credentials.
mod connect;
use chrono::{DateTime, Local, Utc};
pub use connect::action;
pub use ferron_codex_widget::ring;
use ferron_themes::ThemeKind;
use ferron_ui::{
    GlassStyle,
    font::Fonts,
    gfx::{Canvas, Color, Rect, SvgCache},
};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::PathBuf,
    time::{Duration, Instant},
};

pub const WIDTH: i32 = 212;
pub const POPUP_SIZE: (i32, i32) = (362, 172);
/// Claude mark from https://github.com/simple-icons/simple-icons/blob/develop/icons/claude.svg
pub const LOGO: &[u8] = include_bytes!("claude.svg");
pub const ORANGE: Color = Color(0xffd97757);
const PEACH: Color = Color(0xffefa66d);

#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
struct Limit {
    left: u8,
    reset: i64,
}

#[derive(Deserialize, Serialize, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Card {
    updated: i64,
    limits: [Option<Limit>; 2],
    #[serde(skip)]
    minutes: [i64; 2],
}

fn path() -> io::Result<PathBuf> {
    env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .map(|dir| dir.join("ferron/claude-usage.json"))
        .ok_or_else(|| io::Error::other("Missing cache directory"))
}

fn parse(input: &serde_json::Value, now: i64) -> Card {
    let limits = ["five_hour", "seven_day"].map(|key| {
        let v = &input["rate_limits"][key];
        let pct = v["used_percentage"].as_f64()?;
        let reset = v["resets_at"].as_i64()?;
        if !(0.0..=100.0).contains(&pct)
            || reset <= now
            || DateTime::from_timestamp(reset, 0).is_none()
        {
            return None;
        }
        Some(Limit {
            left: (100. - pct).round() as u8,
            reset,
        })
    });
    Card {
        updated: now,
        limits,
        ..Default::default()
    }
}

/// Status line command. Persist only the two derived limits and snapshot time.
fn status_line() -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let input: serde_json::Value = serde_json::from_reader(io::stdin().lock().take(1024 * 1024))?;
    let card = parse(&input, Utc::now().timestamp());
    let file = path()?;
    fs::create_dir_all(file.parent().unwrap())?;
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    let mut out = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    let result = out
        .write_all(&serde_json::to_vec(&card)?)
        .and_then(|_| fs::rename(&tmp, &file));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    let display = card
        .limits
        .map(|l| l.map_or("—".to_owned(), |l| format!("{}%", l.left)));
    println!(
        "Claude Code  ·  5h {} left  ·  Weekly {} left",
        display[0], display[1]
    );
    result
}

/// Commands the shell forwards to this extension.
pub fn command(name: &str) -> Option<io::Result<()>> {
    (name == "status").then(status_line)
}

#[derive(Default)]
pub struct Tracker {
    pub card: Card,
    next: Option<Instant>,
    pending: Option<std::thread::JoinHandle<Card>>,
}

impl Tracker {
    /// Returns immediately. A worker thread reads the files.
    pub fn update(&mut self) {
        if self.pending.as_ref().is_some_and(|p| p.is_finished()) {
            self.card = self.pending.take().unwrap().join().unwrap_or_default();
        }
        if self.pending.is_none() && self.next.is_none_or(|t| Instant::now() >= t) {
            self.next = Some(Instant::now() + Duration::from_secs(15));
            self.pending = std::thread::Builder::new()
                .name("claude-usage".into())
                .spawn(|| {
                    path()
                        .ok()
                        .and_then(|p| fs::File::open(p).ok())
                        .and_then(|f| serde_json::from_reader(f.take(4096)).ok())
                        .unwrap_or_default()
                })
                .ok();
        }
        self.card.tick(Utc::now().timestamp());
    }
}

impl Card {
    fn tick(&mut self, now: i64) {
        for (i, slot) in self.limits.iter_mut().enumerate() {
            *slot = slot.filter(|l| l.reset > now && l.left <= 100);
            self.minutes[i] = slot.map_or(0, |l| (l.reset - now).saturating_add(59) / 60);
        }
    }
    /// Example limits for the Settings preview.
    pub fn sample() -> Self {
        Self {
            updated: 0,
            limits: [(78, 1), (42, 2)].map(|(left, reset)| Some(Limit { left, reset })),
            minutes: [134, 4800],
        }
    }
    pub fn remaining(&self) -> Option<u8> {
        self.limits[0].map(|l| l.left)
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
        b: Rect,
        popup: bool,
    ) {
        let s = cv.scale;
        let px = |v: i32| (v as f32 * s).round() as i32;
        let rect = |x, y, w, h| Rect::new(px(b.x + x), px(b.y + y), px(w), px(h));
        let dark = theme == ThemeKind::Black;
        let (fg, muted, mut style) = if dark {
            (Color(0xfffaf7f2), Color(0xffd9c6b9), GlassStyle::dark())
        } else {
            (Color(0xff373734), Color(0xff69584e), GlassStyle::light())
        };
        if !popup {
            style.fill_top = if dark {
                Color(0xdf362a25)
            } else {
                Color(0xe5fff8ed)
            };
            style.fill_bottom = if dark {
                Color(0xdf26221e)
            } else {
                Color(0xe5f4f3ee)
            };
        }
        cv.draw_glass(
            rect(0, 0, b.w, b.h),
            if popup { 15. * s } else { 20. * s },
            &style.without_shadow(),
        );
        cv.fill_rounded_rect(rect(14, 10, 24, 24), 7. * s, ORANGE);
        thread_local! {static CACHE:std::cell::RefCell<SvgCache>=Default::default();}
        CACHE.with_borrow_mut(|cache| {
            let n = px(18);
            if let Some(p) = cache.get_or_render("claude", LOGO, n as u32, n as u32) {
                cv.blit_premul(px(b.x + 17), px(b.y + 13), n, n, p);
            }
        });
        let mut text = |cv: &mut Canvas<'_>,
                        value: &str,
                        x: i32,
                        y: i32,
                        size: i32,
                        bold: bool,
                        color: Color,
                        center: bool| {
            let font = px(size) as u16;
            let start = px(b.x + x)
                - if center {
                    fonts.measure_styled(bold, font, value).0 / 2
                } else {
                    0
                };
            fonts.draw_styled(cv, start, px(b.y + y), bold, font, color, value);
        };
        text(cv, "Claude Code", 46, 28, 16, true, fg, false);
        if self.limits == [None, None] {
            text(
                cv,
                "Waiting for limits",
                b.w / 2,
                b.h / 2,
                14,
                true,
                fg,
                true,
            );
            text(
                cv,
                "Connect in Ferron Settings",
                b.w / 2,
                b.h / 2 + 22,
                11,
                false,
                muted,
                true,
            );
            return;
        }
        if popup && let Some(date) = DateTime::from_timestamp(self.updated, 0) {
            text(
                cv,
                &format!("Updated {}", date.with_timezone(&Local).format("%H:%M")),
                b.w - 66,
                27,
                11,
                false,
                muted,
                true,
            );
        }
        for (i, label) in ["5-hour", "Weekly"].into_iter().enumerate() {
            let left = self.limits[i].map(|l| l.left);
            let val = left.map_or("—".into(), |v| format!("{v}%"));
            let m = self.minutes[i];
            let time = if m == 0 {
                "No data".into()
            } else if m >= 1440 {
                format!("In {}d {}h", m / 1440, m / 60 % 24)
            } else {
                format!("In {}h {}m", m / 60, m % 60)
            };
            let color = [ORANGE, PEACH][i];
            let pct = left.unwrap_or(0);
            if popup {
                let y = 59 + i as i32 * 53;
                text(
                    cv,
                    &format!("{label}   {val} left"),
                    18,
                    y,
                    13,
                    true,
                    fg,
                    false,
                );
                text(cv, &time, b.w - 60, y, 12, false, muted, true);
                cv.fill_rounded_rect(rect(18, y + 12, b.w - 36, 7), 4. * s, fg.alpha(35));
                if pct > 0 {
                    cv.fill_rounded_rect(
                        rect(18, y + 12, ((b.w - 36) * pct as i32 / 100).max(1), 7),
                        4. * s,
                        color,
                    );
                }
            } else {
                let x = 56 + i as i32 * 100;
                let r = ((b.h - 86) / 2).min(42);
                let cy = (b.h - 8) / 2;
                ring(
                    cv,
                    (px(b.x + x), px(b.y + cy)),
                    px(r),
                    px(6),
                    pct,
                    color,
                    fg.alpha(32),
                );
                text(cv, &val, x, cy + 6, 18, true, fg, true);
                text(
                    cv,
                    &format!("{label} left"),
                    x,
                    cy + r + 17,
                    12,
                    true,
                    fg,
                    true,
                );
                text(cv, &time, x, cy + r + 33, 11, false, muted, true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_themes_render_the_widget_and_popup_with_live_limits() {
        let mut card = parse(
            &serde_json::json!({"rate_limits":{
                "five_hour":{"used_percentage":22,"resets_at":7600},
                "seven_day":{"used_percentage":58,"resets_at":294000}
            }}),
            100,
        );
        card.tick(100);
        let mut fonts = Fonts::new();
        for theme in [ThemeKind::Black, ThemeKind::White] {
            for (width, height) in [(WIDTH, 180), POPUP_SIZE] {
                let mut pixels = vec![0; (width * height) as usize];
                let mut cv = Canvas::new(&mut pixels, width, height);
                if width == WIDTH {
                    card.draw(&mut cv, &mut fonts, theme, 0, 0, height);
                } else {
                    card.draw_popup(&mut cv, &mut fonts, theme, 5, 5, width - 10);
                }
                assert!(!cv.blur_rects.is_empty());
                assert!(pixels.contains(&ORANGE.0));
                assert!(pixels.contains(&PEACH.0));
            }
        }
    }

    #[test]
    fn handles_partial_expired_and_invalid_limits() {
        let mut card = parse(
            &serde_json::json!({"rate_limits":{"five_hour":{"used_percentage":21.6,"resets_at":110},"seven_day":{"used_percentage":101,"resets_at":500}},"transcript_path":"private"}),
            10,
        );
        card.tick(10);
        assert_eq!(card.remaining(), Some(78));
        assert_eq!(card.minutes, [2, 0]);
        assert!(!serde_json::to_string(&card).unwrap().contains("private"));
        card.tick(110);
        assert_eq!(card.remaining(), None);
    }
}

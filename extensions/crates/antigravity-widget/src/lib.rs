//! Antigravity quota snapshots via the official `agy usage --json` CLI.
//! Never reads credentials directly; enforces bounded I/O and hard subprocess timeouts.

use chrono::{DateTime, Local, Utc};
pub use ferron_codex_widget::ring;
use ferron_themes::ThemeKind;
use ferron_ui::{
    GlassStyle,
    font::Fonts,
    gfx::{Canvas, Color, Rect, SvgCache},
    white_blur,
};
use serde::Deserialize;
use std::{
    env,
    io::{self, Read},
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub const WIDTH: i32 = 212;
pub const POPUP_SIZE: (i32, i32) = (362, 248);
pub const LOGO: &[u8] = include_bytes!("antigravity.svg");
pub const INDIGO: Color = Color(0xff4f86f7);
const VIOLET: Color = Color(0xff8b5cf6);
const CYAN: Color = Color(0xff38bdf8);
const CORAL: Color = Color(0xfff06a4e);

const MAX_OUTPUT: u64 = 256 * 1024;
const CMD_TIMEOUT: Duration = Duration::from_secs(25);
const POLL_OK: Duration = Duration::from_secs(60);
const POLL_TRANSIENT: Duration = Duration::from_secs(60);
const POLL_MAX_BACKOFF: Duration = Duration::from_secs(300);
const POLL_UNCONFIGURED: Duration = Duration::from_secs(180);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bucket {
    pub remaining: u8,
    /// Unix timestamp of the next reset, or `None` when full / no active timer.
    pub reset: Option<i64>,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct GroupQuota {
    pub five_hour: Option<Bucket>,
    pub weekly: Option<Bucket>,
}

impl GroupQuota {
    fn is_empty(&self) -> bool {
        self.five_hour.is_none() && self.weekly.is_none()
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub updated: i64,
    pub gemini: GroupQuota,
    pub third_party: GroupQuota,
}

impl Snapshot {
    fn is_empty(&self) -> bool {
        self.gemini.is_empty() && self.third_party.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchError {
    NotInstalled,
    NotLoggedIn,
    Offline,
    Timeout,
    UnsupportedPlan,
    Unavailable,
}

impl FetchError {
    fn keeps_stale_data(self) -> bool {
        matches!(self, Self::Offline | Self::Timeout | Self::Unavailable)
    }

    fn badge(self) -> &'static str {
        match self {
            Self::Offline => "Offline",
            Self::Timeout => "Timed out",
            Self::Unavailable => "Stale",
            Self::NotLoggedIn => "Signed out",
            Self::NotInstalled => "No CLI",
            Self::UnsupportedPlan => "Plan",
        }
    }

    fn message(self) -> (&'static str, &'static str) {
        match self {
            Self::NotInstalled => ("Antigravity CLI not found", "Install agy to view limits"),
            Self::NotLoggedIn => ("Not signed in", "Run agy login in a terminal"),
            Self::Offline => ("Offline", "Connect to refresh limits"),
            Self::Timeout => ("Request timed out", "Retrying automatically"),
            Self::UnsupportedPlan => (
                "No 5-hour/weekly limits",
                "Run agy usage for plan details",
            ),
            Self::Unavailable => ("Limits unavailable", "Run agy usage to check"),
        }
    }
}

#[derive(Deserialize)]
struct CliOutput {
    #[serde(default)]
    status: String,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    response: Option<String>,
    command: Option<CliCommand>,
}

#[derive(Deserialize)]
struct CliCommand {
    data: Option<UsageData>,
}

#[derive(Deserialize)]
struct UsageData {
    #[serde(default)]
    groups: Vec<UsageGroup>,
}

#[derive(Deserialize)]
struct UsageGroup {
    #[serde(default)]
    name: String,
    #[serde(default)]
    buckets: Vec<UsageBucket>,
}

#[derive(Deserialize)]
struct UsageBucket {
    #[serde(default)]
    id: String,
    #[serde(default)]
    window: String,
    remaining_fraction: Option<f64>,
    #[serde(default)]
    reset_time: Option<String>,
}

fn classify_error_text(text: &str) -> FetchError {
    let lower = text.to_ascii_lowercase();
    if [
        "not logged in",
        "not signed in",
        "signed out",
        "agy login",
        "unauthenticated",
        "unauthorized",
        "authentication",
        "credentials",
        "login required",
        "sign in",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        return FetchError::NotLoggedIn;
    }
    if [
        "no such host",
        "network is unreachable",
        "connection refused",
        "connection reset",
        "dial tcp",
        "dns",
        "offline",
        "timed out",
        "timeout",
        "deadline exceeded",
        "temporary failure in name resolution",
        "tls",
        "eof",
        "unavailable",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        return FetchError::Offline;
    }
    FetchError::Unavailable
}

fn parse_bucket(b: &UsageBucket) -> Option<Bucket> {
    let frac = b.remaining_fraction?;
    if !frac.is_finite() || !(0.0..=1.0).contains(&frac) {
        return None;
    }
    let reset = match b.reset_time.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(ts) => {
            let parsed = DateTime::parse_from_rfc3339(ts).ok()?.timestamp();
            DateTime::<Utc>::from_timestamp(parsed, 0)?;
            Some(parsed)
        }
    };
    Some(Bucket {
        remaining: (frac * 100.0).round().clamp(0.0, 100.0) as u8,
        reset,
    })
}

pub fn parse_json(bytes: &[u8], now: i64) -> Result<Snapshot, FetchError> {
    let out: CliOutput = serde_json::from_slice(bytes).map_err(|_| FetchError::Unavailable)?;
    if !out.status.is_empty() && !out.status.eq_ignore_ascii_case("SUCCESS") {
        let detail = out
            .error
            .as_deref()
            .or(out.response.as_deref())
            .unwrap_or(&out.status);
        return Err(classify_error_text(detail));
    }
    let Some(groups) = out.command.and_then(|c| c.data).map(|d| d.groups) else {
        return Err(FetchError::UnsupportedPlan);
    };
    let mut snap = Snapshot {
        updated: now,
        ..Default::default()
    };
    for group in &groups {
        let gname = group.name.to_ascii_lowercase();
        let is_gemini = gname.contains("gemini")
            || group
                .buckets
                .iter()
                .any(|b| b.id.to_ascii_lowercase().starts_with("gemini"));
        let is_third_party = gname.contains("claude")
            || gname.contains("gpt")
            || gname.contains("third")
            || group
                .buckets
                .iter()
                .any(|b| b.id.to_ascii_lowercase().starts_with("3p"));
        let target = if is_gemini {
            &mut snap.gemini
        } else if is_third_party {
            &mut snap.third_party
        } else {
            continue;
        };
        for raw in &group.buckets {
            let Some(bucket) = parse_bucket(raw) else {
                continue;
            };
            let win = raw.window.to_ascii_lowercase();
            let id = raw.id.to_ascii_lowercase();
            if win == "5h" || win == "five_hour" || id.contains("5h") {
                target.five_hour = Some(bucket);
            } else if win == "weekly" || win == "7d" || id.contains("weekly") {
                target.weekly = Some(bucket);
            }
        }
    }
    if snap.is_empty() {
        return Err(FetchError::UnsupportedPlan);
    }
    Ok(snap)
}

fn find_agy() -> Option<PathBuf> {
    if let Some(paths) = env::var_os("PATH") {
        for dir in env::split_paths(&paths) {
            let candidate = dir.join("agy");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let fallbacks = [
        env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/bin/agy")),
        Some(PathBuf::from("/usr/local/bin/agy")),
        Some(PathBuf::from("/usr/bin/agy")),
    ];
    fallbacks.into_iter().flatten().find(|p| p.is_file())
}

fn read_bounded(mut reader: impl Read) -> Vec<u8> {
    let mut buf = Vec::new();
    let _ = reader.by_ref().take(MAX_OUTPUT).read_to_end(&mut buf);
    buf
}

fn fetch_live() -> Result<Snapshot, FetchError> {
    let program = find_agy().ok_or(FetchError::NotInstalled)?;
    let mut child = Command::new(program)
        .args(["usage", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                FetchError::NotInstalled
            } else {
                FetchError::Unavailable
            }
        })?;

    let stdout_handle = child.stdout.take().map(|r| {
        thread::Builder::new()
            .name("agy-stdout".into())
            .spawn(move || read_bounded(r))
            .ok()
    });
    let stderr_handle = child.stderr.take().map(|r| {
        thread::Builder::new()
            .name("agy-stderr".into())
            .spawn(move || read_bounded(r))
            .ok()
    });

    let deadline = Instant::now() + CMD_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                thread::sleep(Duration::from_millis(50));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };

    let stdout = stdout_handle
        .flatten()
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let stderr = stderr_handle
        .flatten()
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    let Some(status) = status else {
        return Err(FetchError::Timeout);
    };

    let now = Utc::now().timestamp();
    if !stdout.is_empty() {
        match parse_json(&stdout, now) {
            Ok(snap) => return Ok(snap),
            Err(err) if !status.success() => {
                // Prefer stderr classification if stdout wasn't a recognized error.
                if err == FetchError::Unavailable && !stderr.is_empty() {
                    return Err(classify_error_text(&String::from_utf8_lossy(&stderr)));
                }
                return Err(err);
            }
            Err(err) => return Err(err),
        }
    }

    if !stderr.is_empty() {
        return Err(classify_error_text(&String::from_utf8_lossy(&stderr)));
    }
    Err(FetchError::Unavailable)
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Card {
    snapshot: Option<Snapshot>,
    error: Option<FetchError>,
    /// Countdown minutes for [gemini 5h, gemini weekly, 3p 5h, 3p weekly].
    minutes: [Option<i64>; 4],
}

#[derive(Default)]
pub struct Tracker {
    pub card: Card,
    pending: Option<thread::JoinHandle<Result<Snapshot, FetchError>>>,
    next: Option<Instant>,
    failures: u32,
}

impl Tracker {
    /// Returns immediately. A worker thread invokes `agy usage --json`.
    pub fn update(&mut self) {
        if self.pending.as_ref().is_some_and(|job| job.is_finished()) {
            let result = self
                .pending
                .take()
                .and_then(|job| job.join().ok())
                .unwrap_or(Err(FetchError::Unavailable));
            match result {
                Ok(snapshot) => {
                    self.card.snapshot = Some(snapshot);
                    self.card.error = None;
                    self.failures = 0;
                    self.next = Some(Instant::now() + POLL_OK);
                }
                Err(err) => {
                    self.failures = self.failures.saturating_add(1);
                    if !err.keeps_stale_data() {
                        self.card.snapshot = None;
                    }
                    self.card.error = Some(err);
                    let delay = match err {
                        FetchError::NotInstalled | FetchError::NotLoggedIn => POLL_UNCONFIGURED,
                        _ => {
                            let shift = self.failures.saturating_sub(1).min(3);
                            (POLL_TRANSIENT * (1u32 << shift)).min(POLL_MAX_BACKOFF)
                        }
                    };
                    self.next = Some(Instant::now() + delay);
                }
            }
        }
        if self.pending.is_none() && self.next.is_none_or(|t| Instant::now() >= t) {
            self.pending = thread::Builder::new()
                .name("antigravity-usage".into())
                .spawn(fetch_live)
                .ok();
            // Fallback schedule in case thread spawn failed.
            self.next = Some(Instant::now() + POLL_TRANSIENT);
        }
        self.card.tick(Utc::now().timestamp());
    }
}

fn countdown(minutes: i64) -> String {
    match minutes {
        0..=59 => format!("{minutes}m"),
        60..=1439 => format!("{}h {:02}m", minutes / 60, minutes % 60),
        _ => format!("{}d {}h", minutes / 1440, (minutes / 60) % 24),
    }
}

fn local_time(time: i64) -> String {
    DateTime::<Utc>::from_timestamp(time, 0)
        .map(|t| t.with_timezone(&Local).format("%H:%M").to_string())
        .unwrap_or_default()
}

fn local_day_time(time: i64) -> String {
    DateTime::<Utc>::from_timestamp(time, 0)
        .map(|t| t.with_timezone(&Local).format("%a %H:%M").to_string())
        .unwrap_or_default()
}

impl Card {
    fn all_buckets(&self) -> [Option<Bucket>; 4] {
        let Some(s) = self.snapshot else {
            return [None; 4];
        };
        [
            s.gemini.five_hour,
            s.gemini.weekly,
            s.third_party.five_hour,
            s.third_party.weekly,
        ]
    }

    fn tick(&mut self, now: i64) {
        let buckets = self.all_buckets();
        for (i, bucket) in buckets.into_iter().enumerate() {
            self.minutes[i] = bucket.and_then(|b| {
                b.reset
                    .map(|ts| (ts - now).max(0).saturating_add(59) / 60)
            });
        }
    }

    /// Active bucket at index 0..4 (returns `None` if missing or if its reset timer has elapsed).
    fn active(&self, i: usize) -> Option<(Bucket, Option<i64>)> {
        let bucket = self.all_buckets()[i]?;
        match (bucket.reset, self.minutes[i]) {
            (Some(_), Some(0)) => None,
            (Some(_), Some(m)) => Some((bucket, Some(m))),
            (None, _) => Some((bucket, None)),
            _ => None,
        }
    }

    /// Example limits for the Settings preview. Never queries user data.
    pub fn sample() -> Self {
        let mut card = Self {
            snapshot: Some(Snapshot {
                updated: 0,
                gemini: GroupQuota {
                    five_hour: Some(Bucket {
                        remaining: 68,
                        reset: Some(1),
                    }),
                    weekly: Some(Bucket {
                        remaining: 91,
                        reset: Some(2),
                    }),
                },
                third_party: GroupQuota {
                    five_hour: Some(Bucket {
                        remaining: 100,
                        reset: None,
                    }),
                    weekly: Some(Bucket {
                        remaining: 84,
                        reset: Some(3),
                    }),
                },
            }),
            error: None,
            minutes: [Some(124), Some(6240), None, Some(5400)],
        };
        // Keep preview timers fixed (don't overwrite with tick).
        card.minutes = [Some(124), Some(6240), None, Some(5400)];
        card
    }

    /// Primary percentage for the top-bar ring (Gemini 5-hour, falling back to Gemini weekly).
    pub fn remaining(&self) -> Option<u8> {
        self.active(0)
            .or_else(|| self.active(1))
            .map(|(b, _)| b.remaining)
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
        let (fg, muted, panel) = if dark {
            (
                Color::WHITE,
                Color::rgb(184, 194, 214),
                Color::rgba(20, 24, 36, 236),
            )
        } else {
            (
                Color::rgb(22, 30, 46),
                Color::rgb(82, 94, 114),
                Color::rgba(248, 251, 255, 238),
            )
        };

        let frame = rect(0, 0, b.w, b.h);
        if popup {
            match theme {
                ThemeKind::Black => {
                    let mut style = GlassStyle::dark();
                    style.shadow_blur = 4.;
                    style.shadow_offset_y = 1.;
                    ferron_ui::draw_glass(cv, frame, 15. * s, &style);
                }
                ThemeKind::White => white_blur(cv, frame, 15. * s),
            }
        } else {
            cv.add_blur_rounded_rect(frame, 20. * s);
            cv.fill_rounded_rect(frame, 20. * s, panel);
        }

        // Brand badge + icon
        cv.fill_rounded_rect(rect(14, 10, 24, 24), 7. * s, INDIGO);
        thread_local! {
            static ICONS: std::cell::RefCell<SvgCache> = Default::default();
        }
        ICONS.with_borrow_mut(|cache| {
            let n = px(16);
            if let Some(icon) = cache.get_or_render("antigravity", LOGO, n as u32, n as u32) {
                cv.blit_premul(px(b.x + 18), px(b.y + 14), n, n, icon);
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

        text(cv, "Antigravity", 46, 28, 16, true, fg, false);

        if !popup {
            self.render_card(cv, fonts, b, fg, muted);
            return;
        }
        self.render_popup(cv, fonts, b, fg, muted);
    }

    fn render_card(
        &self,
        cv: &mut Canvas<'_>,
        fonts: &mut Fonts,
        b: Rect,
        fg: Color,
        muted: Color,
    ) {
        let s = cv.scale;
        let px = |v: i32| (v as f32 * s).round() as i32;
        let mut center_text = |cv: &mut Canvas<'_>,
                               value: &str,
                               cx: i32,
                               y: i32,
                               size: i32,
                               bold: bool,
                               color: Color| {
            let font = px(size) as u16;
            let w = fonts.measure_styled(bold, font, value).0;
            fonts.draw_styled(cv, px(b.x + cx) - w / 2, px(b.y + y), bold, font, color, value);
        };

        if self.snapshot.is_none() {
            let (title, sub) = self
                .error
                .map_or(("Checking limits…", "Querying Antigravity CLI"), FetchError::message);
            center_text(cv, title, b.w / 2, b.h / 2 - 2, 13, true, fg);
            center_text(cv, sub, b.w / 2, b.h / 2 + 18, 10, false, muted);
            return;
        }

        // Two primary rings for Gemini Models (5-hour & Weekly)
        let r = ((b.h - 114) / 2).clamp(24, 34);
        let cy = 46 + r;
        for (i, title) in ["5-hour", "Weekly"].into_iter().enumerate() {
            let cx = 56 + i as i32 * 100;
            let current = self.active(i);
            let (pct, val, time) = match current {
                Some((bucket, Some(m))) => (
                    bucket.remaining,
                    format!("{}%", bucket.remaining),
                    format!("In {}", countdown(m)),
                ),
                Some((bucket, None)) => (
                    bucket.remaining,
                    format!("{}%", bucket.remaining),
                    "Full".into(),
                ),
                None => (0, "—".into(), "Reset".into()),
            };
            let color = if current.is_some_and(|(q, _)| q.remaining <= 10) {
                CORAL
            } else if i == 0 {
                INDIGO
            } else {
                VIOLET
            };
            ring(
                cv,
                (px(b.x + cx), px(b.y + cy)),
                px(r),
                px(5),
                pct,
                color,
                fg.alpha(32),
            );
            center_text(cv, &val, cx, cy + 5, 16, true, fg);
            center_text(cv, title, cx, cy + r + 15, 12, true, fg);
            center_text(cv, &time, cx, cy + r + 29, 10, false, muted);
        }

        // Compact footer strip for Claude & GPT (3P) limits or stale/offline badge
        let footer = if let Some(err) = self.error {
            format!("{} · cached limits", err.badge())
        } else {
            let p5 = self
                .active(2)
                .map_or("—".into(), |(q, _)| format!("{}%", q.remaining));
            let pw = self
                .active(3)
                .map_or("—".into(), |(q, _)| format!("{}%", q.remaining));
            format!("Claude/GPT  5h {p5} · 7d {pw}")
        };
        let div_y = b.h - 24;
        cv.fill_rounded_rect(
            Rect::new(px(b.x + 14), px(b.y + div_y), px(b.w - 28), px(1).max(1)),
            0.,
            fg.alpha(24),
        );
        center_text(cv, &footer, b.w / 2, b.h - 8, 10, false, muted);
    }

    fn render_popup(
        &self,
        cv: &mut Canvas<'_>,
        fonts: &mut Fonts,
        b: Rect,
        fg: Color,
        muted: Color,
    ) {
        let s = cv.scale;
        let px = |v: i32| (v as f32 * s).round() as i32;
        let mut label = |cv: &mut Canvas<'_>,
                         text: &str,
                         right: bool,
                         baseline: i32,
                         size: i32,
                         bold: bool,
                         color: Color| {
            let font = px(size) as u16;
            let w = fonts.measure_styled(bold, font, text).0;
            if w > px(b.w - 32) {
                return;
            }
            let left = if right {
                px(b.x + b.w - 18) - w
            } else {
                px(b.x + 18)
            };
            fonts.draw_styled(cv, left, px(b.y + baseline), bold, font, color, text);
        };

        let Some(snap) = self.snapshot else {
            let (title, sub) = self
                .error
                .map_or(("Checking limits…", "Querying Antigravity CLI"), FetchError::message);
            label(cv, title, false, 92, 14, true, fg);
            label(cv, sub, false, 116, 12, false, muted);
            return;
        };

        if b.w >= 260 {
            let stamp = if let Some(err) = self.error {
                if snap.updated > 0 {
                    format!("{} · {}", err.badge(), local_time(snap.updated))
                } else {
                    err.badge().into()
                }
            } else if snap.updated > 0 {
                format!("Updated {}", local_time(snap.updated))
            } else {
                "Sample".into()
            };
            label(cv, &stamp, true, 27, 11, false, muted);
        }

        let sections = [
            ("Gemini Models", 0usize, 1usize, INDIGO, VIOLET, 50),
            ("Claude & GPT", 2usize, 3usize, CYAN, VIOLET, 146),
        ];

        for (heading, i5, iw, c5, cw, top_y) in sections {
            label(cv, heading, false, top_y, 11, true, muted);
            for (row_idx, (idx, title, color)) in
                [(i5, "5-hour", c5), (iw, "Weekly", cw)].into_iter().enumerate()
            {
                let row = top_y + 18 + row_idx as i32 * 36;
                let current = self.active(idx);
                let val = current.map_or_else(|| "—".into(), |(q, _)| format!("{}% left", q.remaining));
                let time = match current {
                    Some((q, Some(m))) if b.w >= 340 && q.reset.is_some() => {
                        format!("{}  ·  {}", countdown(m), local_day_time(q.reset.unwrap()))
                    }
                    Some((_, Some(m))) => countdown(m),
                    Some((_, None)) => "Full".into(),
                    None if self.all_buckets()[idx].is_some() => "Reset".into(),
                    None => "—".into(),
                };
                label(cv, &format!("{title}   {val}"), false, row, 12, true, fg);
                label(cv, &time, true, row, 11, false, muted);
                let bar = Rect::new(px(b.x + 18), px(b.y + row + 8), px(b.w - 36), px(6));
                cv.fill_rounded_rect(bar, 3. * s, fg.alpha(29));
                if let Some((q, _)) = current.filter(|(q, _)| q.remaining > 0) {
                    let fill_color = if q.remaining <= 10 { CORAL } else { color };
                    cv.fill_rounded_rect(
                        Rect::new(
                            bar.x,
                            bar.y,
                            (bar.w * q.remaining as i32 / 100).max(1),
                            bar.h,
                        ),
                        3. * s,
                        fill_color,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_JSON: &str = r#"{
        "status": "SUCCESS",
        "command": {
            "name": "usage",
            "data": {
                "groups": [
                    {
                        "name": "Gemini Models",
                        "buckets": [
                            {
                                "id": "gemini-weekly",
                                "window": "weekly",
                                "remaining_fraction": 0.9077,
                                "reset_time": "2027-01-07T18:43:44Z"
                            },
                            {
                                "id": "gemini-5h",
                                "window": "5h",
                                "remaining_fraction": 0.6308,
                                "reset_time": "2027-01-01T14:26:06Z"
                            }
                        ]
                    },
                    {
                        "name": "Claude and GPT models",
                        "buckets": [
                            {
                                "id": "3p-weekly",
                                "window": "weekly",
                                "remaining_fraction": 1
                            },
                            {
                                "id": "3p-5h",
                                "window": "5h",
                                "remaining_fraction": 1
                            }
                        ]
                    }
                ]
            }
        }
    }"#;

    #[test]
    fn parses_real_agy_usage_json_and_handles_missing_reset_times() {
        let now = DateTime::parse_from_rfc3339("2027-01-01T14:10:00Z")
            .unwrap()
            .timestamp();
        let snap = parse_json(SAMPLE_JSON.as_bytes(), now).unwrap();
        assert_eq!(snap.gemini.five_hour.unwrap().remaining, 63);
        assert_eq!(snap.gemini.weekly.unwrap().remaining, 91);
        assert_eq!(snap.third_party.five_hour.unwrap().remaining, 100);
        assert_eq!(snap.third_party.five_hour.unwrap().reset, None);

        let mut card = Card {
            snapshot: Some(snap),
            ..Default::default()
        };
        card.tick(now);
        assert_eq!(card.remaining(), Some(63));
        // 3p bucket without reset_time remains active (Full), not expired.
        assert!(card.active(2).is_some());
        assert_eq!(card.active(2).unwrap().1, None);
        // Once Gemini 5h reset passes, 5h expires and topbar falls back to weekly.
        let after_5h = DateTime::parse_from_rfc3339("2027-01-01T14:27:00Z")
            .unwrap()
            .timestamp();
        card.tick(after_5h);
        assert!(card.active(0).is_none());
        assert_eq!(card.remaining(), Some(91));
    }

    #[test]
    fn classifies_auth_offline_and_unsupported_plan_errors() {
        assert_eq!(
            classify_error_text("Error: not signed in, please run agy login"),
            FetchError::NotLoggedIn
        );
        assert_eq!(
            classify_error_text("Post https://api: dial tcp: lookup host: no such host"),
            FetchError::Offline
        );
        assert_eq!(
            parse_json(br#"{"status":"ERROR","error":"unauthenticated"}"#, 0),
            Err(FetchError::NotLoggedIn)
        );
        assert_eq!(
            parse_json(
                br#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[]}}}"#,
                0
            ),
            Err(FetchError::UnsupportedPlan)
        );
        assert_eq!(parse_json(b"not json", 0), Err(FetchError::Unavailable));
    }

    #[test]
    fn renders_widget_and_popup_in_both_themes_and_error_states() {
        let mut fonts = Fonts::new();
        let cards = [
            Card::sample(),
            Card {
                snapshot: None,
                error: Some(FetchError::NotLoggedIn),
                minutes: [None; 4],
            },
            Card {
                snapshot: Card::sample().snapshot,
                error: Some(FetchError::Offline),
                minutes: Card::sample().minutes,
            },
        ];
        for card in cards {
            for theme in [ThemeKind::Black, ThemeKind::White] {
                for (width, height) in [(WIDTH, 182), POPUP_SIZE] {
                    let mut pixels = vec![0; (width * height) as usize];
                    let mut cv = Canvas::new(&mut pixels, width, height);
                    if width == WIDTH {
                        card.draw(&mut cv, &mut fonts, theme, 0, 0, height);
                    } else {
                        card.draw_popup(&mut cv, &mut fonts, theme, 5, 5, width - 10);
                    }
                    assert!(!cv.blur_rects.is_empty());
                    assert!(pixels.contains(&INDIGO.0));
                }
            }
        }
    }
}

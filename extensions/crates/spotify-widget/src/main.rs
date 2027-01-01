mod player;

use ferron_extension_sdk::{Extension, Request, Surface};
use ferron_ui::{
    font::Fonts,
    gfx::{Canvas, Color, Rect},
};
use player::{Status, Track, Worker};
use std::time::{Duration, Instant};

struct Spotify {
    status: Status,
    worker: Option<Worker>,
    last: Option<Instant>,
}

fn clock(seconds: u64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn fit(fonts: &mut Fonts, px: u16, bold: bool, value: &str, max: i32) -> String {
    if fonts.measure_styled(bold, px, value).0 <= max {
        return value.into();
    }
    let mut out = String::new();
    let limit = max - fonts.measure_styled(bold, px, "…").0;
    for c in value.chars() {
        out.push(c);
        if fonts.measure_styled(bold, px, &out).0 > limit {
            out.pop();
            break;
        }
    }
    out.push('…');
    out
}

impl Extension for Spotify {
    fn new() -> Self {
        Self {
            status: Status::Loading,
            worker: Some(Worker::start()),
            last: None,
        }
    }
    fn sample() -> Self {
        Self {
            status: Status::Song(Track {
                title: "Coastal Lights".into(),
                artist: "Harbor Avenue".into(),
                playing: true,
                position: Some(83),
                duration: 222,
                updated: Instant::now(),
            }),
            worker: None,
            last: None,
        }
    }
    fn update(&mut self, request: &Request) {
        if request.surface != Surface::Card
            || self
                .last
                .is_some_and(|t| t.elapsed() < Duration::from_secs(1))
        {
            return;
        }
        self.last = Some(Instant::now());
        if let Some(status) = self.worker.as_ref().and_then(Worker::poll) {
            self.status = status;
        }
    }
    fn size(&self, request: &Request) -> Option<(i32, i32)> {
        (request.surface == Surface::Card && request.width >= 180)
            .then_some((request.width.min(436), 168))
    }
    fn action(id: &str) -> Result<String, String> {
        player::action(id)
    }

    fn draw(&mut self, r: &Request, cv: &mut Canvas<'_>, fonts: &mut Fonts) {
        let s = cv.scale;
        let px = |n: i32| (n as f32 * s).round() as i32;
        let rect = |x, y, w, h| Rect::new(px(x), px(y), px(w), px(h));
        let width = r.width.min(436);
        let (bg, fg, muted, accent) = if r.dark {
            (
                Color::rgba(13, 27, 22, 246),
                Color::WHITE,
                Color::rgb(174, 199, 186),
                Color::rgb(30, 215, 96),
            )
        } else {
            (
                Color::rgba(235, 250, 240, 248),
                Color::rgb(16, 35, 25),
                Color::rgb(60, 88, 72),
                Color::rgb(0, 127, 56),
            )
        };
        let bounds = rect(0, 0, width, 168);
        cv.add_blur_rounded_rect(bounds, 20. * s);
        cv.fill_rounded_rect(bounds, 20. * s, bg);
        let (title, artist, state) = match &self.status {
            Status::Loading => ("Connecting…", "Looking for Spotify Desktop", ""),
            Status::Offline => ("Spotify is closed", "Open Spotify Desktop to listen", ""),
            Status::Unavailable => ("Player unavailable", "Waiting for the desktop session", ""),
            Status::Idle => ("Nothing playing", "Choose a track in Spotify", ""),
            Status::Song(t) => (
                t.title.as_str(),
                t.artist.as_str(),
                if t.playing { "Playing" } else { "Paused" },
            ),
        };
        let left = if width >= 350 {
            // Grooves, label and spindle. Never access local files or remote artwork URLs.
            cv.fill_rounded_rect(rect(16, 29, 110, 110), 16. * s, Color::rgb(30, 215, 96));
            for (radius, color) in [
                (48, 0x101a15),
                (41, 0x293831),
                (40, 0x121c18),
                (34, 0x293831),
                (33, 0x121c18),
                (27, 0x293831),
                (26, 0x121c18),
                (18, 0x1ed760),
                (5, 0x101a15),
            ] {
                let color: u32 = color;
                cv.fill_rounded_rect(
                    rect(71 - radius, 84 - radius, 2 * radius, 2 * radius),
                    radius as f32 * s,
                    Color::rgb((color >> 16) as u8, (color >> 8) as u8, color as u8),
                );
            }
            144
        } else {
            16
        };
        let right = width - 16;
        for (i, h) in [6, 14, 10, 16, 7].into_iter().enumerate() {
            cv.fill_rounded_rect(rect(left + i as i32 * 4, 27 - h / 2, 3, h), 1.5 * s, accent);
        }
        fonts.draw_styled(
            cv,
            px(left + 26),
            px(32),
            true,
            px(14) as u16,
            accent,
            "Spotify",
        );
        if right - left >= 175 {
            let size = px(12) as u16;
            let w = fonts.measure(size, state).0;
            fonts.draw_styled(cv, px(right) - w, px(32), false, size, muted, state);
        }
        let text_width = px(right - left);
        for (value, y, size, bold, color) in
            [(title, 71, 21, true, fg), (artist, 95, 14, false, muted)]
        {
            let size = px(size) as u16;
            let label = fit(fonts, size, bold, value, text_width);
            fonts.draw_styled(cv, px(left), px(y), bold, size, color, &label);
        }
        if let Status::Song(track) = &self.status {
            if track.duration > 0 {
                let elapsed = track.elapsed();
                let progress = elapsed.unwrap_or(0) as f64 / track.duration as f64;
                cv.fill_rounded_rect(
                    rect(left, 117, right - left, 5),
                    2.5 * s,
                    Color::rgba(128, 153, 142, 95),
                );
                let filled = (text_width as f64 * progress).round() as i32;
                if filled > 0 {
                    cv.fill_rounded_rect(
                        Rect::new(px(left), px(117), filled, px(5)),
                        2.5 * s,
                        accent,
                    );
                }
                let size = px(12) as u16;
                let end = clock(track.duration);
                let w = fonts.measure(size, &end).0;
                if let Some(t) = elapsed {
                    fonts.draw_styled(cv, px(left), px(145), false, size, muted, &clock(t));
                }
                fonts.draw_styled(cv, px(right) - w, px(145), false, size, muted, &end);
            }
        }
    }
}

fn main() {
    ferron_extension_sdk::run::<Spotify>();
}

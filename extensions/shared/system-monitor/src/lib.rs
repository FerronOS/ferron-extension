//! Sampling, meter and dropdown shared by the CPU and RAM extensions.
mod cpu;
mod monitor;
mod ram;

use ferron_extension_sdk::{Request, Surface};
use ferron_ui::{
    font::Fonts,
    gfx::{Canvas, Color, Rect},
};
use monitor::{MountUsage, SystemSnapshot};
use std::time::{Duration, Instant};

const WIDTH: i32 = 61;
/// Several outputs may ask for frames in one shell tick. Sample once.
const INTERVAL: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, PartialEq)]
pub enum Metric {
    Cpu,
    Ram,
}

pub struct Monitor {
    metric: Metric,
    history: [Option<u8>; 12],
    sampler: cpu::Cpu,
    cpu: Option<u8>,
    snapshot: SystemSnapshot,
    sampled: Option<Instant>,
}

impl Monitor {
    pub fn new(metric: Metric) -> Self {
        Self {
            metric,
            history: [None; 12],
            sampler: Default::default(),
            cpu: None,
            snapshot: Default::default(),
            sampled: None,
        }
    }

    pub fn sample(metric: Metric) -> Self {
        Self {
            history: [18, 24, 22, 35, 41, 30, 28, 46, 52, 44, 38, 42].map(Some),
            snapshot: SystemSnapshot {
                storage: vec![MountUsage::default()],
                ..Default::default()
            },
            ..Self::new(metric)
        }
    }

    pub fn update(&mut self, request: &Request) {
        if self.sampled.is_none_or(|t| t.elapsed() >= INTERVAL) {
            self.sampled = Some(Instant::now());
            self.cpu = self.sampler.sample();
            let value = match self.metric {
                Metric::Cpu => self.cpu,
                Metric::Ram => ram::details().map(|(_, _, percent)| percent),
            };
            self.history.rotate_left(1);
            self.history[11] = value;
        }
        if request.surface == Surface::Popup {
            self.snapshot = SystemSnapshot::read(self.cpu);
        }
    }

    pub fn size(&self, request: &Request) -> Option<(i32, i32)> {
        match request.surface {
            Surface::Bar => Some((WIDTH, request.height)),
            Surface::Popup => Some(monitor::popup_size(&self.snapshot)),
            Surface::Card => None,
        }
    }

    pub fn draw(&self, request: &Request, cv: &mut Canvas<'_>, fonts: &mut Fonts) {
        if request.surface == Surface::Popup {
            let scale = cv.scale;
            monitor::draw_popup(cv, fonts, &self.snapshot, scale, request.theme());
        } else {
            self.draw_meter(cv, fonts);
        }
    }

    fn draw_meter(&self, cv: &mut Canvas<'_>, fonts: &mut Fonts) {
        let s = cv.scale;
        let px = |n: i32| (n as f32 * s).round() as i32;
        let label = match self.metric {
            Metric::Cpu => "CPU",
            Metric::Ram => "RAM",
        };
        let value = self.history[11].map_or_else(|| "—".into(), |n| format!("{n}%"));
        for (text, y, size) in [(label, 10, 9), (value.as_str(), 22, 11)] {
            let font = px(size) as u16;
            let w = fonts.measure_styled(true, font, text).0;
            fonts.draw_styled(cv, (px(34) - w) / 2, px(y), true, font, Color::WHITE, text);
        }
        for (i, v) in self.history.iter().enumerate() {
            let offset = 2 * i as i32;
            let h = v
                .map_or(0, |n| (px(17) * i32::from(n) + 50) / 100)
                .max(px(1));
            let color = Color::WHITE.alpha(if v.is_some() { 255 } else { 80 });
            cv.fill_rect(
                Rect::new(
                    px(37) + px(offset),
                    px(23) - h,
                    px(offset + 2) - px(offset),
                    h,
                ),
                color,
            );
        }
    }
}

/// Defines the extension type for one metric.
#[macro_export]
macro_rules! extension {
    ($metric:expr) => {
        struct Meter($crate::Monitor);
        impl ferron_extension_sdk::Extension for Meter {
            const TINT: bool = true;
            fn new() -> Self {
                Self($crate::Monitor::new($metric))
            }
            fn sample() -> Self {
                Self($crate::Monitor::sample($metric))
            }
            fn update(&mut self, request: &ferron_extension_sdk::Request) {
                self.0.update(request);
            }
            fn size(&self, request: &ferron_extension_sdk::Request) -> Option<(i32, i32)> {
                self.0.size(request)
            }
            fn draw(
                &mut self,
                request: &ferron_extension_sdk::Request,
                cv: &mut ferron_ui::gfx::Canvas<'_>,
                fonts: &mut ferron_ui::font::Fonts,
            ) {
                self.0.draw(request, cv, fonts);
            }
        }
        fn main() {
            ferron_extension_sdk::run::<Meter>();
        }
    };
}

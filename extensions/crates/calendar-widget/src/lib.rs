use chrono::{Datelike, Local};
use ferron_themes::ThemeKind;
use ferron_ui::{
    font::Fonts,
    gfx::{Canvas, Color, Rect},
};
mod month;
pub use month::Month;
pub const WIDTH: i32 = 212;
pub struct Calendar(pub Month);

impl Calendar {
    pub fn current() -> Self {
        let today = Local::now().date_naive();
        Self(Month::new(
            today.year(),
            today.month(),
            today.day(),
            today.weekday().num_days_from_monday(),
        ))
    }

    pub fn height(&self) -> i32 {
        62 + self.0.rows() * 24
    }

    pub fn draw(
        &self,
        cv: &mut Canvas<'_>,
        fonts: &mut Fonts,
        theme: ThemeKind,
        left: i32,
        top: i32,
    ) {
        let height = self.height();
        let panel_width = WIDTH;
        let s = cv.scale;
        let px = |n: i32| (n as f32 * s).round() as i32;
        let dark = theme == ThemeKind::Black;
        let fg = if dark {
            Color::WHITE
        } else {
            Color::rgb(24, 26, 34)
        };
        let rect = Rect::new(px(left), px(top), px(panel_width), px(height));
        cv.add_blur_rounded_rect(rect, 20. * s);
        cv.fill_rounded_rect(
            rect,
            20. * s,
            if dark {
                Color::rgba(34, 34, 36, 228)
            } else {
                Color::rgba(255, 255, 255, 224)
            },
        );
        let red = Color::rgb(246, 55, 65);
        let muted = if dark {
            Color::rgb(174, 174, 182)
        } else {
            Color::rgb(96, 96, 106)
        };

        fonts.draw_styled(
            cv,
            px(left + 16),
            px(top + 23),
            true,
            px(12) as u16,
            red,
            self.0.title,
        );
        let center = |col: i32| left + 10 + (panel_width - 20) * (2 * col + 1) / 14;
        self.0.cells(|col, row, text, active| {
            let y = top + 42 + row * 24;
            let cx = px(center(col));
            if active {
                cv.fill_rounded_rect(
                    Rect::new(cx - px(11), px(y - 11), px(22), px(22)),
                    11. * s,
                    red,
                );
            }
            let color = if active {
                Color::WHITE
            } else if col >= 5 {
                muted
            } else {
                fg
            };
            let size = px(13) as u16;
            let tw = fonts.measure_styled(true, size, text).0;
            fonts.draw_styled(cv, cx - tw / 2, px(y + 4), true, size, color, text);
        });
    }
}

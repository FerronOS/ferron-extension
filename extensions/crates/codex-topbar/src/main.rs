use ferron_codex_widget::{Card, GREEN, LOGO, POPUP_SIZE, Tracker, ring};
use ferron_extension_sdk::{Extension, Request, Surface};
use ferron_ui::font::Fonts;
use ferron_ui::gfx::{Canvas, Color, Rect, SvgCache};
fn draw_bar(card: &Card, cv: &mut Canvas<'_>, svgs: &mut SvgCache, slot: Rect) {
    let center = (slot.x + slot.w / 2, slot.y + slot.h / 2);
    let scale = cv.scale;
    let px = |v: f32| (v * scale).round() as i32;
    let size = px(15.);
    let quota = card.remaining();
    ring(
        cv,
        center,
        px(12.),
        px(2.),
        quota.unwrap_or(0),
        GREEN,
        Color::WHITE.alpha(85),
    );
    if let Some(icon) = svgs.get_or_render("codex", LOGO, size as u32, size as u32) {
        cv.blit_premul(center.0 - size / 2, center.1 - size / 2, size, size, icon);
    }
}

struct Limits {
    tracker: Tracker,
    icons: SvgCache,
}

impl Extension for Limits {
    // The shell recolors the ring and mark for contrast with the wallpaper.
    const TINT: bool = true;
    fn new() -> Self {
        Self {
            tracker: Tracker::default(),
            icons: SvgCache::icon_masks(),
        }
    }
    fn sample() -> Self {
        let mut ext = Self::new();
        ext.tracker.card = Card::sample();
        ext
    }
    fn update(&mut self, _: &Request) {
        self.tracker.update();
    }
    fn size(&self, request: &Request) -> Option<(i32, i32)> {
        match request.surface {
            Surface::Bar => Some((24, request.height)),
            Surface::Popup => Some(POPUP_SIZE),
            Surface::Card => None,
        }
    }
    fn draw(&mut self, request: &Request, cv: &mut Canvas<'_>, fonts: &mut Fonts) {
        let card = &self.tracker.card;
        if request.surface == Surface::Popup {
            card.draw_popup(cv, fonts, request.theme(), 5, 5, POPUP_SIZE.0 - 10);
        } else {
            let slot = Rect::new(0, 0, cv.w, cv.h);
            draw_bar(card, cv, &mut self.icons, slot);
        }
    }
}

fn main() {
    ferron_extension_sdk::run::<Limits>();
}

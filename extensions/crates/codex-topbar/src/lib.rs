use ferron_codex_widget::{Card, GREEN, LOGO, ring};
use ferron_ui::gfx::{Canvas, Color, Rect, SvgCache};
pub fn draw_bar(card: &Card, cv: &mut Canvas<'_>, svgs: &mut SvgCache, slot: Rect) {
    if slot.w == 0 {
        return;
    }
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

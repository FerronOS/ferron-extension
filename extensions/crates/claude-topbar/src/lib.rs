use ferron_claude_widget::{Card, LOGO, ORANGE, ring};
use ferron_ui::gfx::{Canvas, Rect, SvgCache};
pub fn draw_bar(card: &Card, cv: &mut Canvas<'_>, svgs: &mut SvgCache, slot: Rect) {
    if slot.w == 0 {
        return;
    }
    let center = (slot.x + slot.w / 2, slot.y + slot.h / 2);
    let scale = cv.scale;
    let px = |v: f32| (v * scale).round() as i32;
    let size = px(14.);
    let quota = card.remaining();
    ring(
        cv,
        center,
        px(12.),
        px(2.),
        quota.unwrap_or(0),
        ORANGE,
        ORANGE.alpha(96),
    );
    // Use an orange badge so the white mark is legible on light wallpaper.
    let badge = px(18.);
    cv.fill_rounded_rect(
        Rect::new(center.0 - badge / 2, center.1 - badge / 2, badge, badge),
        badge as f32 / 2.,
        ORANGE,
    );
    if let Some(icon) = svgs.get_or_render("claude", LOGO, size as u32, size as u32) {
        cv.blit_premul(center.0 - size / 2, center.1 - size / 2, size, size, icon);
    }
}

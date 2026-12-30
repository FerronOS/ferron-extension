use cpui::{Color, CursorIcon, Font, Key, Rect, Ui};
pub fn preview(ui: &mut Ui) -> bool {
    let height = super::preview_height();
    let r = ui
        .canvas(368, height)
        .focusable()
        .keys(&[Key::Enter, Key::Space])
        .aria_label("Choose where to show Weather")
        .paint(|p| {
            let white = Color::hex(0xffffff);
            p.rounded(
                Rect::new(0., 0., 368., height as f32),
                18.,
                Color::hex(0x265783),
            );
            p.rounded(Rect::new(274., 21., 49., 49.), 25., Color::hex(0xffd474));
            p.rounded(Rect::new(245., 49., 62., 25.), 13., white);
            p.rounded(Rect::new(258., 35., 37., 36.), 18., white);
            p.text(Font::ui(14.), (17., 13.), "Weather preview", white);
            p.text(Font::ui(36.), (16., 36.), "24°C", white);
            p.text(
                Font::ui(13.),
                (17., height as f32 - 44.),
                "Partly cloudy",
                white,
            );
            p.text(
                Font::ui(12.),
                (17., height as f32 - 24.),
                "High 27°   Low 18°",
                white,
            );
            p.text(
                Font::ui(12.),
                (242., height as f32 - 24.),
                "Humidity  62%",
                white,
            );
        });
    if r.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    r.clicked() || ui.key_pressed_on(&r, Key::Enter) || ui.key_pressed_on(&r, Key::Space)
}

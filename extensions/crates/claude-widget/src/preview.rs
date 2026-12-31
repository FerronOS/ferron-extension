use cpui::{Color, CursorIcon, Font, Key, Rect, Ui};
// CPUI canvases accept primitives. Cache the small SVG alpha mask once.
fn claude_mask() -> &'static [u8] {
    use resvg::{
        tiny_skia::{Pixmap, Transform},
        usvg,
    };
    static MASK: std::sync::OnceLock<Option<Vec<u8>>> = std::sync::OnceLock::new();
    MASK.get_or_init(|| {
        let tree = usvg::Tree::from_data(include_bytes!("claude.svg"), &Default::default()).ok()?;
        let mut pixels = Pixmap::new(15, 15)?;
        resvg::render(
            &tree,
            Transform::from_scale(15. / 24., 15. / 24.),
            &mut pixels.as_mut(),
        );
        Some(pixels.data().chunks_exact(4).map(|c| c[3]).collect())
    })
    .as_deref()
    .unwrap_or_default()
}

pub fn preview(ui: &mut Ui) -> bool {
    let fg = ui.theme().foreground;
    let muted = ui.theme().muted_foreground;
    let dark = ui.theme().is_dark();
    let height = 52 + super::calendar::current_month().map_or(5, |month| month.rows()) * 20;
    let r = ui
        .canvas(176, height)
        .focusable()
        .keys(&[Key::Enter, Key::Space])
        .aria_label("Choose where to show Claude Code usage")
        .paint(|p| {
            p.rounded(
                Rect::new(0., 0., 176., height as f32),
                18.,
                Color::hex(if dark { 0x29221f } else { 0xf4f3ee }),
            );
            p.rounded(Rect::new(12., 9., 21., 21.), 6., Color::hex(0xd97757));
            for (i, &a) in claude_mask().iter().enumerate().filter(|(_, a)| **a > 0) {
                p.rect(
                    Rect::new(15. + (i % 15) as f32, 12. + (i / 15) as f32, 1., 1.),
                    Color::hex(0xffffff).alpha(a as f32 / 255.),
                );
            }
            p.text(Font::ui(13.), (39., 10.), "Claude Code", fg);
            p.text(Font::ui(10.), (125., 13.), "Preview", muted);
            let cy = height as f32 / 2. - 3.;
            let radius = (cy - 36.).min(32.);
            for (cx, title, value, time, percent, color) in [
                (46., "5-hour", "78%", "In 2h 14m", 78, 0xd97757),
                (130., "Weekly", "42%", "In 3d 8h", 42, 0xf0a56e),
            ] {
                p.circle((cx, cy), radius, 5., fg.alpha(0.12));
                let point = |n: i32| {
                    let angle = std::f32::consts::TAU * n as f32 / 100.;
                    (cx + radius * angle.sin(), cy - radius * angle.cos())
                };
                for n in 0..percent {
                    p.line(point(n), point(n + 1), 5., Color::hex(color));
                }
                for (label, y, size, ink) in [
                    (value, cy - 9., 15., fg),
                    (title, cy + radius + 5., 12., fg),
                    (time, cy + radius + 20., 10., muted),
                ] {
                    let font = Font::ui(size);
                    let x = cx - p.measure(font, label) / 2.;
                    p.text(font, (x, y), label, ink);
                }
            }
        });
    if r.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    r.clicked() || ui.key_pressed_on(&r, Key::Enter) || ui.key_pressed_on(&r, Key::Space)
}

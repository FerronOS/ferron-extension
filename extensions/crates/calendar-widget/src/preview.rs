use cpui::{Color, CursorIcon, Font, Key, Rect, Ui};
#[path = "month.rs"]
mod preferences;
pub fn current_month() -> Option<preferences::Month> {
    // The preview uses the local calendar without a second time library or helper process.
    let mut date = std::mem::MaybeUninit::<libc::tm>::uninit();
    // SAFETY: localtime_r initializes the caller-owned tm on success.
    let date = unsafe {
        let now = libc::time(std::ptr::null_mut());
        if libc::localtime_r(&now, date.as_mut_ptr()).is_null() {
            return None;
        }
        date.assume_init()
    };
    Some(preferences::Month::new(
        date.tm_year + 1900,
        date.tm_mon as u32 + 1,
        date.tm_mday as u32,
        (date.tm_wday as u32 + 6) % 7,
    ))
}

pub fn preview(ui: &mut Ui) -> bool {
    let Some(month) = current_month() else {
        return false;
    };
    let dark = ui.theme().is_dark();
    let fg = ui.theme().foreground;
    let muted = ui.theme().muted_foreground;
    let accent = Color::hex(0xf63741);
    let height = 52 + month.rows() * 20;
    let response = ui
        .canvas(176, height)
        .focusable()
        .keys(&[Key::Enter, Key::Space])
        .aria_label("Choose where to show Calendar")
        .paint(|p| {
            p.rounded(
                Rect::new(0., 0., 176., height as f32),
                18.,
                Color::hex(if dark { 0x29292c } else { 0xf1f2f6 }),
            );
            p.text(Font::ui(11.), (15., 9.), month.title, accent);
            month.cells(|col, row, text, active| {
                let x = 22. + 22. * col as f32;
                let y = 35. + 20. * row as f32;
                if active {
                    p.rounded(Rect::new(x - 9., y - 9., 18., 18.), 9., accent);
                }
                let color = if active {
                    Color::hex(0xffffff)
                } else if col >= 5 {
                    muted
                } else {
                    fg
                };
                let w = p.measure(Font::ui(11.), text);
                p.text(Font::ui(11.), (x - w * 0.5, y - 6.5), text, color);
            });
        });
    if response.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    response.clicked()
        || ui.key_pressed_on(&response, Key::Enter)
        || ui.key_pressed_on(&response, Key::Space)
}

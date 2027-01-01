use ferron_calendar_widget::{Calendar, Month, WIDTH};
use ferron_extension_sdk::{Extension, Request, Surface};
use ferron_ui::{font::Fonts, gfx::Canvas};

struct Widget(Calendar);

impl Extension for Widget {
    fn new() -> Self {
        Self(Calendar::current())
    }
    fn sample() -> Self {
        Self(Calendar(Month::new(2026, 9, 16, 2)))
    }
    fn update(&mut self, _: &Request) {
        self.0 = Calendar::current();
    }
    fn size(&self, request: &Request) -> Option<(i32, i32)> {
        (request.surface == Surface::Card).then(|| (WIDTH, self.0.height()))
    }
    fn draw(&mut self, request: &Request, cv: &mut Canvas<'_>, fonts: &mut Fonts) {
        self.0.draw(cv, fonts, request.theme(), 0, 0);
    }
}

fn main() {
    ferron_extension_sdk::run::<Widget>();
}

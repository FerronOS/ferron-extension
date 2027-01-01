use ferron_claude_widget::{Card, Tracker, WIDTH};
use ferron_extension_sdk::{Extension, Request, Surface};
use ferron_ui::{font::Fonts, gfx::Canvas};

struct Usage(Tracker);

impl Extension for Usage {
    fn new() -> Self {
        Self(Tracker::default())
    }
    fn sample() -> Self {
        let mut tracker = Tracker::default();
        tracker.card = Card::sample();
        Self(tracker)
    }
    fn update(&mut self, _: &Request) {
        self.0.update();
    }
    fn size(&self, request: &Request) -> Option<(i32, i32)> {
        (request.surface == Surface::Card).then_some((WIDTH, request.height))
    }
    fn draw(&mut self, request: &Request, cv: &mut Canvas<'_>, fonts: &mut Fonts) {
        self.0
            .card
            .draw(cv, fonts, request.theme(), 0, 0, request.height);
    }
    fn action(id: &str) -> Result<String, String> {
        ferron_claude_widget::action(id)
    }
    fn command(name: &str) -> Option<std::io::Result<()>> {
        ferron_claude_widget::command(name)
    }
}

fn main() {
    ferron_extension_sdk::run::<Usage>();
}

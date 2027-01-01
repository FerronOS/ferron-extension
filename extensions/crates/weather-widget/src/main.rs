use ferron_extension_sdk::{Extension, Request, Surface};
use ferron_ui::{font::Fonts, gfx::Canvas};
use ferron_weather_widget::{Card, HEIGHT, WIDTH, Weather};
use std::sync::Arc;

struct Widget(Weather);

impl Extension for Widget {
    fn new() -> Self {
        Self(Weather::default())
    }
    fn sample() -> Self {
        let mut weather = Weather::default();
        weather.card = Some(Arc::new(Card::sample()));
        Self(weather)
    }
    fn update(&mut self, request: &Request) {
        self.0.update(request.setting("city"));
    }
    fn size(&self, request: &Request) -> Option<(i32, i32)> {
        // Hidden until a city is set.
        (request.surface == Surface::Card && self.0.card.is_some())
            .then(|| (WIDTH.min(request.width), HEIGHT))
    }
    fn draw(&mut self, request: &Request, cv: &mut Canvas<'_>, fonts: &mut Fonts) {
        if let Some(card) = &self.0.card {
            card.draw(cv, fonts, 0, 0, WIDTH.min(request.width));
        }
    }
}

fn main() {
    ferron_extension_sdk::run::<Widget>();
}

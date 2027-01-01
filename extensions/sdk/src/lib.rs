//! Runs a Ferron extension as a standalone program.
//!
//! The shell starts `<extension> serve` and writes one JSON request per line.
//! Each answer is one JSON header line, followed by premultiplied ARGB8888
//! pixels (native endian) when the header describes a new frame.
//! Stdout belongs to the protocol, so extensions log to stderr.
pub use ferron_themes::ThemeKind;
pub use ferron_ui;
use ferron_ui::{
    GlassBackdrop,
    font::Fonts,
    gfx::{Canvas, Color},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    io::{self, BufRead, Write},
    path::Path,
};

/// Logical height of a small card in a five-week month.
const CARD_HEIGHT: i32 = 182;
const BAR_HEIGHT: i32 = 28;
const MAX_SIDE: i32 = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Surface {
    /// A slot in the top bar. The height is fixed, the extension picks the width.
    Bar,
    /// A desktop or Notification Center card.
    Card,
    /// The dropdown opened from the top bar slot.
    Popup,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Request {
    pub surface: Surface,
    /// Physical pixels per logical pixel.
    pub scale: f32,
    pub dark: bool,
    /// True when an application window is behind the surface.
    #[serde(default)]
    pub window: bool,
    /// Logical space available. Small cards should use this height to line up.
    pub width: i32,
    pub height: i32,
    /// Values of the settings declared in manifest.toml.
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
}

impl Request {
    pub fn theme(&self) -> ThemeKind {
        if self.dark {
            ThemeKind::Black
        } else {
            ThemeKind::White
        }
    }
    pub fn setting(&self, key: &str) -> &str {
        self.settings.get(key).map_or("", |v| v.trim())
    }
}

pub trait Extension: Sized {
    /// True when the bar slot is a monochrome mask that the shell tints for contrast.
    const TINT: bool = false;
    fn new() -> Self;
    /// Fixed example data for the Settings preview. Never read user data here.
    fn sample() -> Self;
    /// Called before every frame, about every two seconds. Must not block.
    fn update(&mut self, _request: &Request) {}
    /// Logical size of a surface. None hides it.
    fn size(&self, request: &Request) -> Option<(i32, i32)>;
    fn draw(&mut self, request: &Request, cv: &mut Canvas<'_>, fonts: &mut Fonts);
    /// Runs a button declared as an action in manifest.toml.
    fn action(_id: &str) -> Result<String, String> {
        Err("Unknown action".into())
    }
    /// Handles other command lines. Returns None for an unknown command.
    fn command(_name: &str) -> Option<io::Result<()>> {
        None
    }
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Header {
    /// The previous frame for this surface and scale is still current.
    Same,
    Hidden,
    Frame {
        width: i32,
        height: i32,
        pixel_width: i32,
        pixel_height: i32,
        tint: bool,
        /// Logical regions to blur behind the frame.
        blur: Vec<[i32; 4]>,
    },
}

struct Frame {
    header: Header,
    pixels: Vec<u32>,
}

fn render<E: Extension>(ext: &mut E, request: &Request, fonts: &mut Fonts) -> Option<Frame> {
    let scale = request.scale.clamp(1., 8.);
    let (width, height) = ext.size(request)?;
    let px = |n: i32| (n as f32 * scale).round() as i32;
    let (pixel_width, pixel_height) = (px(width), px(height));
    if !(1..=MAX_SIDE).contains(&pixel_width) || !(1..=MAX_SIDE).contains(&pixel_height) {
        return None;
    }
    let mut pixels = vec![0; (pixel_width * pixel_height) as usize];
    let mut cv = Canvas::with_scale(&mut pixels, pixel_width, pixel_height, scale);
    cv.set_glass_backdrop(if request.window {
        GlassBackdrop::Window
    } else {
        GlassBackdrop::Desktop
    });
    cv.clear(Color::TRANSPARENT);
    ext.draw(request, &mut cv, fonts);
    let blur = cv.blur_rects.iter().map(|r| [r.x, r.y, r.w, r.h]).collect();
    Some(Frame {
        header: Header::Frame {
            width,
            height,
            pixel_width,
            pixel_height,
            tint: request.surface == Surface::Bar && E::TINT,
            blur,
        },
        pixels,
    })
}

fn serve<E: Extension>(input: impl BufRead, mut out: impl Write) -> io::Result<()> {
    let mut ext = E::new();
    let mut fonts = Fonts::new();
    // Hash of the last frame sent per surface and scale.
    let mut sent: HashMap<(Surface, u32), u64> = HashMap::new();
    for line in input.lines() {
        let request: Request = serde_json::from_str(&line?)?;
        ext.update(&request);
        let key = (request.surface, request.scale.to_bits());
        let mut pixels = vec![];
        let header = match render(&mut ext, &request, &mut fonts) {
            None => {
                sent.remove(&key);
                Header::Hidden
            }
            Some(frame) => {
                let mut hash = DefaultHasher::new();
                serde_json::to_vec(&frame.header)?.hash(&mut hash);
                frame.pixels.hash(&mut hash);
                if sent.insert(key, hash.finish()) == Some(hash.finish()) {
                    Header::Same
                } else {
                    pixels = frame.pixels;
                    frame.header
                }
            }
        };
        let mut message = serde_json::to_vec(&header)?;
        message.push(b'\n');
        message.extend(pixels.iter().flat_map(|p| p.to_ne_bytes()));
        out.write_all(&message)?;
        out.flush()?;
    }
    Ok(())
}

/// Writes dark.png and light.png for the catalog.
fn preview<E: Extension>(dir: &Path) -> io::Result<()> {
    let mut fonts = Fonts::new();
    for (name, dark) in [("dark", true), ("light", false)] {
        let mut ext = E::sample();
        let mut request = Request {
            surface: Surface::Card,
            scale: 2.,
            dark,
            window: false,
            width: 436,
            height: CARD_HEIGHT,
            settings: BTreeMap::new(),
        };
        let mut frame = render(&mut ext, &request, &mut fonts);
        if frame.is_none() {
            request.surface = Surface::Bar;
            request.height = BAR_HEIGHT;
            frame = render(&mut ext, &request, &mut fonts);
        }
        let Some(Frame {
            header:
                Header::Frame {
                    pixel_width,
                    pixel_height,
                    tint,
                    ..
                },
            pixels,
        }) = frame
        else {
            return Err(io::Error::other("The extension draws no card or bar slot"));
        };
        let mut rgba = Vec::with_capacity(pixels.len() * 4);
        for p in pixels {
            let a = p >> 24;
            let straight = |shift: u32| {
                if tint {
                    return if dark { 255 } else { 0 };
                }
                let channel = (p >> shift) & 255;
                (channel * 255 + a / 2).checked_div(a).unwrap_or(0).min(255) as u8
            };
            rgba.extend([straight(16), straight(8), straight(0), a as u8]);
        }
        let file = std::fs::File::create(dir.join(format!("{name}.png")))?;
        let mut encoder = png::Encoder::new(file, pixel_width as u32, pixel_height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header()?.write_image_data(&rgba)?;
    }
    Ok(())
}

pub fn run<E: Extension>() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["serve"] => serve::<E>(io::stdin().lock(), io::stdout().lock()),
        ["preview", dir] => preview::<E>(Path::new(dir)),
        ["action", id] => E::action(id)
            .map(|message| println!("{message}"))
            .map_err(io::Error::other),
        [name] => E::command(name).unwrap_or_else(|| Err(io::Error::other("Unknown command"))),
        _ => Err(io::Error::other(
            "This Ferron extension is started by the shell",
        )),
    };
    if let Err(error) = result {
        // The shell closes the pipe to stop an extension.
        if error.kind() != io::ErrorKind::BrokenPipe {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferron_ui::gfx::Rect;

    struct Dot(u8);
    impl Extension for Dot {
        const TINT: bool = true;
        fn new() -> Self {
            Self(0)
        }
        fn sample() -> Self {
            Self(0)
        }
        fn update(&mut self, request: &Request) {
            self.0 = request.setting("level").parse().unwrap_or(0);
        }
        fn size(&self, request: &Request) -> Option<(i32, i32)> {
            (request.surface == Surface::Bar).then_some((3, 2))
        }
        fn draw(&mut self, _: &Request, cv: &mut Canvas<'_>, _: &mut Fonts) {
            cv.fill_rect(Rect::new(0, 0, 1, 1), Color::rgb(self.0, 0, 0));
        }
    }

    #[test]
    fn sends_pixels_only_when_the_frame_changes() {
        let request = |surface: &str, level: u8| {
            format!(
                r#"{{"surface":"{surface}","scale":2.0,"dark":true,"width":0,"height":28,"settings":{{"level":"{level}"}}}}"#
            ) + "\n"
        };
        let input = [("bar", 1), ("bar", 1), ("bar", 2), ("card", 2), ("bar", 2)]
            .map(|(s, l)| request(s, l))
            .concat();
        let mut out = vec![];
        serve::<Dot>(input.as_bytes(), &mut out).unwrap();
        let mut rest = &out[..];
        for expected in [Some(1), None, Some(2), None, None] {
            let mut line = vec![];
            rest.read_until(b'\n', &mut line).unwrap();
            let header: serde_json::Value = serde_json::from_slice(&line).unwrap();
            if let Some(level) = expected {
                assert_eq!(header["frame"]["pixel_width"], 6);
                assert_eq!(header["frame"]["tint"], true);
                let (frame, tail) = rest.split_at(6 * 4 * 4);
                assert_eq!(frame[..4], (0xff000000u32 | level << 16).to_ne_bytes());
                rest = tail;
            }
        }
        assert!(rest.is_empty());
    }
}

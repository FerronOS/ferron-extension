use std::{
    collections::HashMap,
    sync::mpsc,
    time::{Duration, Instant},
};
use zbus::{
    blocking::{Connection, connection::Builder, fdo::DBusProxy},
    zvariant::OwnedValue,
};

type Properties = HashMap<String, OwnedValue>;
const PLAYER: &str = "org.mpris.MediaPlayer2.spotify";
const PATH: &str = "/org/mpris/MediaPlayer2";
const INTERFACE: &str = "org.mpris.MediaPlayer2.Player";

pub struct Track {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub position: Option<u64>,
    pub duration: u64,
    pub updated: Instant,
}

impl Track {
    pub fn elapsed(&self) -> Option<u64> {
        let offset = if self.playing {
            self.updated.elapsed().as_secs()
        } else {
            0
        };
        Some(self.position?.saturating_add(offset).min(self.duration))
    }
}

pub enum Status {
    Loading,
    Offline,
    Idle,
    Unavailable,
    Song(Track),
}

fn connect() -> zbus::Result<Connection> {
    Builder::session()?
        .method_timeout(Duration::from_millis(1200))
        .build()
}

fn spotify(name: &str) -> bool {
    name == PLAYER
        || name
            .strip_prefix(PLAYER)
            .is_some_and(|suffix| suffix.starts_with('.'))
}

// Browsers may export a blob URL or omit the page URL entirely.
// The optional Spotify Web helper adds this suffix to Media Session titles.
const WEB_SUFFIX: &str = " · Spotify Web";

fn web_source(page: &str, art: &str, title: &str) -> bool {
    let host_matches = |raw: &str, hosts: &[&str]| {
        url::Url::parse(raw).is_ok_and(|url| {
            url.scheme() == "https" && url.host_str().is_some_and(|h| hosts.contains(&h))
        })
    };
    let page = page.trim();
    let spotify_page = |raw| host_matches(raw, &["open.spotify.com", "play.spotify.com"]);
    if let Some(origin) = page.strip_prefix("blob:") {
        return spotify_page(origin);
    }
    if !page.is_empty() && page != "about:blank" {
        return spotify_page(page)
            || page.starts_with("spotify:track:")
            || page.starts_with("spotify:episode:");
    }
    title.ends_with(WEB_SUFFIX)
        || (art.starts_with("https://")
            && host_matches(
                art,
                &[
                    "i.scdn.co",
                    "i.scdn.com",
                    "image-cdn-ak.spotifycdn.com",
                    "image-cdn-fa.spotifycdn.com",
                ],
            ))
}

fn priority(status: &Status, desktop: bool) -> (u8, bool) {
    let rank = match status {
        Status::Song(track) if track.playing => 2,
        Status::Song(_) => 1,
        _ => 0,
    };
    (rank, desktop)
}

// Both display and controls use a fresh selection. Unique bus names avoid
// activating applications or sending a command to a replacement process.
fn select(bus: &Connection) -> zbus::Result<Option<(String, Status)>> {
    let dbus = DBusProxy::new(bus)?;
    let mut names = dbus.list_names()?;
    names.retain(|n| n.as_str().starts_with("org.mpris.MediaPlayer2."));
    names.sort_by(|a, b| {
        spotify(b.as_str())
            .cmp(&spotify(a.as_str()))
            .then_with(|| a.as_str().cmp(b.as_str()))
    });
    let mut best = None;
    let mut rank = None;
    for name in names {
        let desktop = spotify(name.as_str());
        let Ok(unique) = dbus.get_name_owner(name.as_str().try_into()?) else {
            continue;
        };
        let Ok(reply) = bus.call_method(
            Some(unique.as_str()),
            PATH,
            Some("org.freedesktop.DBus.Properties"),
            "GetAll",
            &(INTERFACE,),
        ) else {
            continue;
        };
        let Ok(props) = reply.body().deserialize::<Properties>() else {
            continue;
        };
        let Some(status) = decode(props, desktop) else {
            continue;
        };
        let score = priority(&status, desktop);
        if rank.is_none_or(|previous| score > previous) {
            best = Some((unique.to_string(), status));
            rank = Some(score);
            if score.0 == 2 {
                break;
            }
        }
    }
    Ok(best)
}

fn clean(text: String) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(128)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn decode(mut props: Properties, desktop: bool) -> Option<Status> {
    let state = props
        .remove("PlaybackStatus")
        .and_then(|v| String::try_from(v).ok());
    if !matches!(state.as_deref(), Some("Playing" | "Paused")) {
        return desktop.then_some(Status::Idle);
    }
    let Some(mut meta) = props
        .remove("Metadata")
        .and_then(|v| Properties::try_from(v).ok())
    else {
        return desktop.then_some(Status::Idle);
    };
    let title = meta
        .remove("xesam:title")
        .and_then(|v| String::try_from(v).ok())
        .unwrap_or_default();
    let title = if desktop {
        clean(title)
    } else {
        let field = |key: &str| {
            meta.get(key)
                .and_then(|v| <&str>::try_from(v).ok())
                .unwrap_or_default()
        };
        if !web_source(field("xesam:url"), field("mpris:artUrl"), &title) {
            return None;
        }
        clean(title.strip_suffix(WEB_SUFFIX).unwrap_or(&title).to_owned())
    };
    if title.is_empty() {
        return desktop.then_some(Status::Idle);
    }
    let artist = meta
        .remove("xesam:artist")
        .and_then(|v| {
            // Some browser bridges report one string instead of an artist array.
            if let Ok(single) = <&str>::try_from(&v) {
                return Some(single.to_owned());
            }
            Vec::<String>::try_from(v)
                .ok()
                .map(|names| names.join(", "))
        })
        .unwrap_or_default();
    let artist = if artist.trim().is_empty() {
        meta.remove("xesam:album")
            .and_then(|v| String::try_from(v).ok())
            .unwrap_or_default()
    } else {
        artist
    };
    let seconds = |v: OwnedValue| i64::try_from(v).ok().map(|us| us.max(0) as u64 / 1_000_000);
    Some(Status::Song(Track {
        title,
        artist: clean(artist),
        playing: state.as_deref() == Some("Playing"),
        position: props.remove("Position").and_then(seconds),
        duration: meta.remove("mpris:length").and_then(seconds).unwrap_or(0),
        updated: Instant::now(),
    }))
}

fn read(bus: &Connection) -> zbus::Result<Status> {
    Ok(select(bus)?.map_or(Status::Offline, |(_, status)| status))
}

pub fn action(id: &str) -> Result<String, String> {
    let method = match id {
        "previous" => "Previous",
        "play-pause" => "PlayPause",
        "next" => "Next",
        _ => return Err("Unknown action".into()),
    };
    let bus = connect().map_err(|_| "Session bus unavailable")?;
    let (player, _) = select(&bus)
        .map_err(|_| "Cannot reach Spotify")?
        .ok_or("Play Spotify on desktop or web first")?;
    bus.call_method(Some(player.as_str()), PATH, Some(INTERFACE), method, &())
        .map_err(|_| "Spotify could not perform this action")?;
    Ok("Sent to Spotify".into())
}

// One worker per active widget process. No timer or polling when the shell is idle.
pub struct Worker {
    request: mpsc::SyncSender<()>,
    response: mpsc::Receiver<Status>,
}

impl Worker {
    pub fn start() -> Self {
        let (request, rx) = mpsc::sync_channel(1);
        let (tx, response) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let mut connection = None;
            while rx.recv().is_ok() {
                if connection.is_none() {
                    connection = connect().ok();
                }
                let status = connection
                    .as_ref()
                    .and_then(|bus| read(bus).ok())
                    .unwrap_or_else(|| {
                        connection = None;
                        Status::Unavailable
                    });
                if tx.send(status).is_err() {
                    break;
                }
            }
        });
        Self { request, response }
    }

    pub fn poll(&self) -> Option<Status> {
        let status = self.response.try_recv().ok();
        let _ = self.request.try_send(());
        status
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn targets_only_spotify() {
        assert!(spotify(PLAYER));
        assert!(spotify("org.mpris.MediaPlayer2.spotify.instance1"));
        assert!(!spotify("org.mpris.MediaPlayer2.spotifyclone"));
        assert!(!spotify("org.mpris.MediaPlayer2.firefox"));
    }
    #[test]
    fn identifies_spotify_web_without_matching_unrelated_tabs() {
        assert!(web_source("https://open.spotify.com/track/1", "", "Song"));
        assert!(web_source("blob:https://open.spotify.com/123", "", "Song"));
        assert!(web_source("about:blank", "", "Song · Spotify Web"));
        assert!(!web_source("about:blank", "", "Other tab"));
        assert!(!web_source(
            "blob:https://other.example/123",
            "",
            "Song · Spotify Web"
        ));
        assert!(!web_source(
            "https://other.example/",
            "",
            "Song · Spotify Web"
        ));
        assert!(web_source("", "https://i.scdn.co/image/abc", "Song"));
        assert!(web_source(
            "",
            "data:image/png;base64,",
            "Song · Spotify Web"
        ));
        assert!(!web_source(
            "https://open.spotify.com.example.org",
            "",
            "Song"
        ));
        assert!(!web_source(
            "https://youtube.com",
            "https://i.scdn.co/image/abc",
            "Song"
        ));
        assert!(!web_source(
            "",
            "data:image/png;base64,",
            "Spotify playlist"
        ));
    }
    #[test]
    fn playing_web_beats_paused_desktop_and_strips_the_marker() {
        use zbus::zvariant::Str;
        let session = |title: &'static str, playing: bool| {
            Properties::from([
                (
                    "PlaybackStatus".into(),
                    OwnedValue::from(Str::from(if playing { "Playing" } else { "Paused" })),
                ),
                (
                    "Metadata".into(),
                    OwnedValue::from(Properties::from([(
                        "xesam:title".into(),
                        OwnedValue::from(Str::from(title)),
                    )])),
                ),
            ])
        };
        assert!(decode(session("Other tab", true), false).is_none());
        let web = decode(session("Night · Spotify Web", true), false).unwrap();
        let desktop = decode(session("Day", false), true).unwrap();
        assert!(priority(&web, false) > priority(&desktop, true));
        assert!(priority(&web, true) > priority(&web, false));
        assert!(matches!(web,Status::Song(t) if t.title=="Night"));
    }

    #[test]
    fn reads_mpris_metadata_and_microseconds() {
        use zbus::zvariant::{Str, Value};
        let metadata = Properties::from([
            (
                "xesam:title".into(),
                OwnedValue::from(Str::from("Coastal Lights")),
            ),
            (
                "xesam:artist".into(),
                OwnedValue::try_from(Value::from(vec!["Harbor Avenue"])).unwrap(),
            ),
            ("mpris:length".into(), OwnedValue::from(222_000_000_i64)),
        ]);
        let props = Properties::from([
            ("Metadata".into(), OwnedValue::from(metadata)),
            (
                "PlaybackStatus".into(),
                OwnedValue::from(Str::from("Paused")),
            ),
            ("Position".into(), OwnedValue::from(83_500_000_i64)),
        ]);
        let Some(Status::Song(song)) = decode(props, true) else {
            panic!("expected a track")
        };
        assert_eq!(song.title, "Coastal Lights");
        assert_eq!(song.artist, "Harbor Avenue");
        assert_eq!(song.elapsed(), Some(83));
        assert_eq!(song.duration, 222);
        assert!(!song.playing);
        assert!(matches!(
            decode(Properties::new(), true),
            Some(Status::Idle)
        ));
    }

    #[test]
    fn paused_position_is_clamped() {
        let track = Track {
            title: String::new(),
            artist: String::new(),
            playing: false,
            position: Some(200),
            duration: 150,
            updated: Instant::now(),
        };
        assert_eq!(track.elapsed(), Some(150));
        assert_eq!(
            Track {
                position: None,
                ..track
            }
            .elapsed(),
            None
        );
    }
}

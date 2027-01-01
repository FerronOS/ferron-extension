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

// Resolve a running player to its unique owner. Polling never launches an app.
fn owner(bus: &Connection) -> zbus::Result<Option<String>> {
    let dbus = DBusProxy::new(bus)?;
    let names = dbus.list_names()?;
    let Some(name) = names
        .iter()
        .filter(|n| spotify(n.as_str()))
        .min_by_key(|n| n.len())
    else {
        return Ok(None);
    };
    let unique = dbus.get_name_owner(name.as_str().try_into()?)?;
    Ok(Some(unique.to_string()))
}

fn clean(text: String) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(128)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn decode(mut props: Properties) -> Status {
    let state = props
        .remove("PlaybackStatus")
        .and_then(|v| String::try_from(v).ok());
    if !matches!(state.as_deref(), Some("Playing" | "Paused")) {
        return Status::Idle;
    }
    let Some(mut meta) = props
        .remove("Metadata")
        .and_then(|v| Properties::try_from(v).ok())
    else {
        return Status::Idle;
    };
    let title = clean(
        meta.remove("xesam:title")
            .and_then(|v| String::try_from(v).ok())
            .unwrap_or_default(),
    );
    if title.is_empty() {
        return Status::Idle;
    }
    let artist = meta
        .remove("xesam:artist")
        .and_then(|v| Vec::<String>::try_from(v).ok())
        .unwrap_or_default()
        .join(", ");
    let artist = if artist.trim().is_empty() {
        meta.remove("xesam:album")
            .and_then(|v| String::try_from(v).ok())
            .unwrap_or_default()
    } else {
        artist
    };
    let seconds = |v: OwnedValue| i64::try_from(v).ok().map(|us| us.max(0) as u64 / 1_000_000);
    Status::Song(Track {
        title,
        artist: clean(artist),
        playing: state.as_deref() == Some("Playing"),
        position: props.remove("Position").and_then(seconds),
        duration: meta.remove("mpris:length").and_then(seconds).unwrap_or(0),
        updated: Instant::now(),
    })
}

fn read(bus: &Connection) -> zbus::Result<Status> {
    let Some(player) = owner(bus)? else {
        return Ok(Status::Offline);
    };
    let reply = bus.call_method(
        Some(player.as_str()),
        PATH,
        Some("org.freedesktop.DBus.Properties"),
        "GetAll",
        &(INTERFACE,),
    )?;
    Ok(decode(reply.body().deserialize()?))
}

pub fn action(id: &str) -> Result<String, String> {
    let method = match id {
        "previous" => "Previous",
        "play-pause" => "PlayPause",
        "next" => "Next",
        _ => return Err("Unknown action".into()),
    };
    let bus = connect().map_err(|_| "Session bus unavailable")?;
    let player = owner(&bus)
        .map_err(|_| "Cannot reach Spotify")?
        .ok_or("Open Spotify Desktop first")?;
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
        let Status::Song(song) = decode(props) else {
            panic!("expected a track")
        };
        assert_eq!(song.title, "Coastal Lights");
        assert_eq!(song.artist, "Harbor Avenue");
        assert_eq!(song.elapsed(), Some(83));
        assert_eq!(song.duration, 222);
        assert!(!song.playing);
        assert!(matches!(decode(Properties::new()), Status::Idle));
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

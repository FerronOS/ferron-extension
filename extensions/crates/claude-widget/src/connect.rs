//! Reversible Claude Code status line integration.
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

fn settings_path() -> io::Result<PathBuf> {
    let dir = env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".claude")))
        .ok_or_else(|| io::Error::other("Missing Claude configuration directory"))?;
    Ok(dir.join("settings.json"))
}

fn update(path: &Path, connect: bool) -> io::Result<()> {
    if path.is_symlink() {
        return Err(io::Error::other(
            "Edit the linked Claude settings file manually.",
        ));
    }
    let mut config: Value = match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => json!({}),
        Err(e) => return Err(e),
    };
    let obj = config
        .as_object_mut()
        .ok_or_else(|| io::Error::other("Invalid Claude settings"))?;
    let ours = json!({"type":"command","command":"ferron-shell --claude-status"});
    match obj.get("statusLine") {
        Some(other) if *other != ours => {
            return Err(io::Error::other(
                "Custom status line preserved. Pipe its input to ferron-shell --claude-status to share limits.",
            ));
        }
        Some(_) if connect => return Ok(()),
        None if !connect => return Ok(()),
        _ => {}
    }
    if connect {
        obj.insert("statusLine".into(), ours);
    } else {
        obj.remove("statusLine");
    }
    let dir = path.parent().unwrap();
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(&mut tmp, &config)?;
    writeln!(tmp)?;
    tmp.persist(path)?;
    Ok(())
}

/// Runs a button from manifest.toml.
pub fn action(id: &str) -> Result<String, String> {
    let (connect, done) = match id {
        "connect" => (true, "Claude Code connected"),
        "disconnect" => (false, "Claude Code disconnected"),
        _ => return Err("Unknown action".into()),
    };
    settings_path()
        .and_then(|path| update(&path, connect))
        .map(|()| format!("{done}. Restart Claude Code to refresh its status line."))
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn connection_is_reversible_and_never_replaces_custom_commands() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, br#"{"model":"test"}"#).unwrap();
        update(&path, true).unwrap();
        let read = || serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            read()["statusLine"]["command"],
            "ferron-shell --claude-status"
        );
        update(&path, false).unwrap();
        assert_eq!(read(), json!({"model":"test"}));
        let custom = br#"{"statusLine":{"command":"custom"}}"#;
        fs::write(&path, custom).unwrap();
        for connect in [true, false] {
            assert!(update(&path, connect).is_err());
        }
        assert_eq!(fs::read(path).unwrap(), custom);
    }
}

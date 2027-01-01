# Ferron extensions

Each extension is a small program. GitHub Actions builds it, Ferron Settings downloads it, and the shell runs it and shows the pictures it draws. A new extension or version does not need a Ferron release.

```
push to main → Actions: validate, test, build, checksum, preview → GitHub Pages
Settings: catalog.json → Install → verify SHA-256 → ~/.local/share/ferron/extensions/<id>/
Shell: starts <id>/extension serve → requests a frame about every 2 seconds
```

## Publisher setup

1. Push to `FerronOS/ferron-extension` on branch `main`.
2. In repository Settings → Pages → Build and deployment choose GitHub Actions.
3. Verify https://ferronos.github.io/ferron-extension/v2/catalog.json after the workflow finishes.
4. Require review on main and restrict the github-pages environment to main.

**Review is the security boundary.** An installed extension is a native program with the same access as the user. The checksum detects damaged or mismatched downloads. It does not protect against a malicious change that was merged, or against a compromised repository. Review code, dependencies, the workflow and `catalog.py` before merging.

Binaries are built for x86_64 Linux on Ubuntu 24.04, like Ferron releases. `v2/catalog.json` is the current catalog. `catalog.json` is a list of names for older Ferron releases with built-in extensions.

## Write an extension

Copy a crate under `crates/`. The folder name is the id and ends with `-widget` or `-topbar`. The Cargo package is named `ferron-<id>`. Implement `Extension` from `sdk/`: `size` and `draw` for the surfaces `Bar`, `Card` and `Popup`, `update` to refresh data without blocking, and `sample` with made-up data for the preview. Code used by several extensions goes under `shared/`.

`manifest.toml`:

```toml
schema = 2
id = "weather-widget"
name = "Weather"
kind = "widget"            # or topbar
version = "0.2.0"          # same as Cargo.toml, raise it for every release
description = "Shown in Settings."
keywords = ["forecast"]    # optional, for search

[[settings]]               # optional, a text field passed in every request
key = "city"
label = "City"
required = true

[[actions]]                # optional, a button that runs `<program> action connect`
id = "connect"
label = "Connect"
```

Settings offers an update when the published version is higher than the installed one.

## Build and try locally

Keep this checkout beside the Ferron source directory named `aether`, which provides ferron-ui and ferron-themes. Actions uses the Ferron commit pinned in `.github/workflows/catalog.yml`. Raise it to pick up UI changes.

```sh
cargo test --workspace
cargo build --release --workspace
python3 -I catalog.py package
FERRON_CATALOG_DIR="$PWD/public/v2" ferron-settings --widgets
```

## Claude Code

Install Claude Code usage in Widgets or Claude Code limits in Top Bar, choose **Configure**, then **Connect Claude Code**, and restart Claude Code. This adds the command `ferron-shell --claude-status` to Claude Code's status line. The shell passes it on to the installed extension and must be on PATH. Disconnect removes just the Ferron status line. Custom status lines are preserved. For a custom script, send a copy of its original JSON input to this command and discard its stdout.

Only remaining percentages, reset timestamps and the update time are cached, in `$XDG_CACHE_HOME/ferron/claude-usage.json` (default `~/.cache/ferron`). Limits depend on the data Claude Code supplies. An em dash indicates missing or expired data. The orange mark uses the [Claude SVG from Simple Icons](https://github.com/simple-icons/simple-icons/blob/develop/icons/claude.svg).

## Spotify

Install **Spotify** under **Settings → Widgets** and choose the desktop or Notification Center. Start Spotify Desktop or play a track at [Spotify Web](https://open.spotify.com) in the same Linux session. The widget reads track details, playback state and timing over the local MPRIS session bus. It draws its own record illustration and never requests account credentials or fetches album art.

Use **Configure** for Previous, Play / Pause and Next. The current card protocol displays frames without forwarding clicks. The widget prefers playing sessions to paused ones. Desktop wins ties. Web detection uses the Spotify page URL or, when that is missing, Spotify artwork hostnames or the optional helper marker. Only the active media session exposed by the browser can be detected.

### Spotify Web on Linux

Try playback first. Ferron checks every MPRIS player without a browser allowlist. Automatic detection works when the player provides a Spotify page, blob or track URL, or recognizable Spotify artwork when the page URL is unavailable.

If your browser hides those details, enable its system media controls and choose **one** helper option. This requires a browser that supports Media Session and exports track titles to Linux MPRIS.

| Browser | Helper setup |
| --- | --- |
| Chrome, Chromium, Brave, Edge, Vivaldi and compatible browsers | In the extensions manager enable developer mode, select **Load unpacked**, and choose [web-helper](crates/spotify-widget/web-helper). |
| Firefox and compatible browsers | For a session test, use `about:debugging#/runtime/this-firefox` → **Load Temporary Add-on** → [manifest.json](crates/spotify-widget/web-helper/manifest.json). For persistent use, install the userscript below. |
| Other browsers with userscript support | Import [identify.user.js](crates/spotify-widget/web-helper/identify.user.js) into a userscript manager that runs in the page context. |

Reload Spotify Web and play a track. The helper runs only on open.spotify.com and adds “ · Spotify Web” to Media Session titles. Ferron removes this suffix in the widget. Other system media controls may show it. The helper makes no network requests. Browsers that expose no MPRIS session or suppress track titles cannot be read this way.

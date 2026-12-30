# Ferron extensions

Keep this checkout beside the Ferron source directory named `aether`. The native renderers use its ferron-ui and ferron-themes crates. Cargo uses the local checkouts. Settings compiles the CPUI preview modules separately. The catalog builder only needs Python 3.11+.

## Publisher setup

1. Push this workspace to `jeganxthan/ferron-extension` on branch `main`.
2. In repository Settings → Pages → Build and deployment choose GitHub Actions.
3. Under Actions → Extension catalog run the workflow on main if the first push preceded Pages setup. Verify https://jeganxthan.github.io/ferron-extension/catalog.json.
4. Require review on main, including changes to workflows, the generator and any native code. Restrict the github-pages environment to main.

Every pull request validates manifests. Merges and pushes to main publish a fresh catalog. A local git pull alone does not dispatch Actions. From the extensions directory run `python3 -I catalog.py` after pulling for local testing. To preview unpublished data, launch Settings with `FERRON_CATALOG_FILE="$PWD/public/catalog.json" ferron-settings`.

## Submissions

Copy one crate under crates/. Match its folder name to the manifest id and Cargo package name (prefix the latter with ferron-). Use schema 1, a short name, kind widget or topbar, and a matching numeric x.y.z version. The id ends with the kind. Bump the version for each release. Open a pull request. Run catalog.py to check it locally.

Settings downloads metadata only. Install saves a validated component descriptor and enables placement or top-bar selection. Calendar uses local time. Weather sends a configured city to Open-Meteo. Codex reads local session usage. CPU and RAM sample procfs. Native implementations are trusted at build time. A new renderer requires a reviewed Ferron integration and release before it can run. Catalog updates cannot supply code, shell commands or download URLs.

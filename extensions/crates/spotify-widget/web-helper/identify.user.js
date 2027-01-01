// ==UserScript==
// @name         Ferron Spotify Web
// @namespace    https://github.com/FerronOS/ferron-extension
// @version      0.2.1
// @description  Identify Spotify Web in local media controls for Ferron.
// @match        https://open.spotify.com/*
// @run-at       document-idle
// @noframes
// @grant        none
// ==/UserScript==

// Shared by the WebExtension and userscript. Never change playback or read page content.
(() => {
  if (location.origin !== "https://open.spotify.com" || window.top !== window) return;
  const session = navigator.mediaSession;
  if (!session) return;
  const suffix = " · Spotify Web";
  function identify() {
    const metadata = session.metadata;
    if (metadata?.title && !metadata.title.endsWith(suffix)) {
      metadata.title += suffix;
    }
  }
  identify();
  window.setInterval(identify, 2000);
})();

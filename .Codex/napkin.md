# Napkin

## Corrections
| Date | Source | What went wrong | What to do instead |
|------|--------|-----------------|--------------------|
| 2026-11-10 | self | rust-analyzer exited with code 0 on first references request | Use grep fallback when LSP is unavailable; do not assume reference lookup succeeded. |
| 2026-11-10 | self | Bounded error history was compared by length, so the GUI stopped refreshing at capacity | Compare contents or a revision counter, not deque length. |
| 2026-11-10 | self | An Apply handler cleared the pending microphone selection before runtime acceptance | Keep the draft selection until the accepted config acknowledges it; reject unreadable disk config instead of overwriting from a stale snapshot. |
| 2026-11-26 | self | `cargo test --features gui --lib gui::` failed: this crate is binary-only | Drop `--lib`; run `cargo test --locked --features gui gui::`. |
| 2026-11-26 | self | Test called `tray.watcher_online()` and failed to compile: `ksni::Tray` is not imported in `src/gui.rs` | Call trait hooks fully qualified: `ksni::Tray::watcher_online(&tray)`. |
| 2026-11-26 | self | `busctl --user tree` on one of the daemon's bus names blocked 50 s (not GTK's connection, never answers introspection) | Wrap bus probes in `timeout 5`. |

## Domain Notes
- Historical notes are in `.claude/napkin.md`; Parakeet is vendored to retain `GraphOptimizationLevel::All` for ONNX Runtime 1.20.1 / ROCm compatibility.
- GTK4 is installed; GTK3 development files are not. Native desktop is GNOME/Wayland with XWayland available.
- `src/audio/capture.rs` had an existing user modification at session start. Preserve it.
- CPAL 0.18 streams are Send/Sync; use concrete `cpal::Stream`, not an unsafe wrapper around a trait object.
- CPAL's first maximum capture rate was 384 kHz on PipeWire. `default_input_config` uses the native 48 kHz format; both real capture paths were exercised.
- Native GUI smoke: Xvfb + session-bus tray activation + Orca AT-SPI and ImageMagick screenshots. On a private D-Bus session, desktop portals may delay GTK startup ~25 seconds.
- Verified live Whisper-to-Parakeet switch and real speech transcription with both backends; preserve the vendored ORT compatibility settings.
- GNOME disables every extension while the screen is locked, so AppIndicator's `org.kde.StatusNotifierWatcher` vanishes on each lock and ksni fires `watcher_offline`/`watcher_online`. Treat that as transient: surfacing the window from `watcher_offline` reopened it after every unlock and never re-hid it.
- The user service starts about 20 s before GNOME Shell at login (16:08:49 vs 16:09:11 on 2026-11-19). A plain ksni `spawn()` then fails for good: spawn with `assume_sni_available(true)` and wait for `watcher_online` (`TRAY_WAIT` in `src/gui.rs`).
- Live GUI inspection without a second instance: python `gi.repository.Atspi` `get_desktop(0)` -> app `whisper-talk` -> window state `SHOWING`; text via `Atspi.Text.get_text(node.get_text_iface(), 0, -1)` (pyatspi lacks `state`/`queryState`). `busctl --user list | grep StatusNotifierItem` confirms tray registration.
- The systemd user unit override runs `target/release/whisper-talk daemon` with `Restart=always`; that binary is built with `--features gui` only (see `target/release/.fingerprint/whisper-talk-*/bin-whisper-talk.json`). Rebuild with `cargo build --release --locked --features gui`.

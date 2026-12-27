# Napkin

## Corrections
| Date | Source | What went wrong | What to do instead |
|------|--------|-----------------|--------------------|
| 2026-11-10 | self | rust-analyzer exited with code 0 on first references request | Use grep fallback when LSP is unavailable; do not assume reference lookup succeeded. |
| 2026-11-10 | self | Bounded error history was compared by length, so the GUI stopped refreshing at capacity | Compare contents or a revision counter, not deque length. |
| 2026-11-10 | self | An Apply handler cleared the pending microphone selection before runtime acceptance | Keep the draft selection until the accepted config acknowledges it; reject unreadable disk config instead of overwriting from a stale snapshot. |
| 2026-11-26 | self | `cargo test --features gui --lib gui::` failed: this crate is binary-only | Drop `--lib`; run `cargo test --locked --features gui gui::`. |
| 2026-11-26 | self | Test called `tray.watcher_online()` and failed to compile: `ksni::Tray` is not imported in `src/gui.rs` | Call trait hooks fully qualified: `ksni::Tray::watcher_online(&tray)`. |
| 2026-12-27 | self | Deployed `cargo build --release` without `--features gui` and ran `cargo test` without it (65 tests instead of 70), despite the note below | Always pass `--locked --features gui` to build and test. |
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

## Flakiness investigation 2026-12-26 (diagnosis only, no code changed)
- Journal for the unit is ~2.5M lines (old `Event fetch error` / `alsa::poll` loops). Dump once with `journalctl --user -u whisper-talk -o short-iso-precise > file`, filter, then analyse; repeated journalctl calls cost ~30 s each.
- Empty transcriptions ("No transcribed text") = the buffer held no speech. Model is fine: silence/noise WAVs return empty, clean speech at the same sample counts and at -60 dB transcribes. Test the model without touching the desktop by POSTing a WAV to `127.0.0.1:11440/v1/audio/transcriptions`.
- Mic cold start: a suspended PipeWire node loses the first ~220 ms (1280 vs 1514-1525 ms of 1500, measured after `systemctl --user restart wireplumber`). Fixed by `~/.config/wireplumber/wireplumber.conf.d/51-atr2100x-no-suspend.conf` (outside the repo) plus the startup warm-up thread in `initialize_subsystems`. At boot the daemon starts before wireplumber (10:50:47.06 vs .39 on 2026-12-06), hence the retry loop. Simulate login: stop wireplumber, restart the daemon, start wireplumber, look for `Microphone warmed up`.
- Capture path is fine: 32 start/stop cycles through `AudioCapture` and 22 `arecord -D default` runs, no zeros, always linked to the ATR mic. ~250 ms of audio is lost per recording at the stream boundaries. Probe via a temporary `#[ignore]` test: `cargo test --locked --features gui <filter> -- --ignored --nocapture` (~3 min with build).
- `ydotool key N:0` for a key the ydotoold device never pressed emits no event (kernel drops it), so `clear_modifiers` cannot release physically held SUPER/ALT; it only costs ~13 ms per spawn.
- `wl-copy` (2.2.1) exits its parent once the selection is set (fork in `did_set_selection_callback`): `child.wait()` is safe and is the sync point. GNOME 49 has no data-control protocol, so wl-copy takes focus with a popup surface; 61-120 ms measured.
- `DeviceMonitor` drops every udev event within 2 s of the previous one, so a receiver re-enumeration rebinds the hotkey once mid-removal and misses the re-add: 4 of 7 keyboard hotplugs left the hotkey on the MX Master mouse or on no device until a restart.

## Flakiness fixes 2026-12-26
- Correction to the note above: the ~230 ms capture loss is at the START and only when the mic was idle >5 s (PipeWire suspends the source; first samples arrive ~220 ms after `play()`). Warm starts lose nothing. Tail loss was only ~10-40 ms. Do not blame stream boundaries again without splitting cold/warm runs.
- The hotkey listener thread in `src/input/global_shortcuts.rs` owns the keyboard binding (bind, ENODEV rebind, udev-settled rescan). `RecoveryEvent::KeyboardHotplug` / `recover_shortcuts` are gone; the udev "input" monitor only calls `rescan_soon()`.
- NEVER call `get_key_state()` (EVIOCGKEY) on the fd the listener reads: the kernel drops queued EV_KEY events on that fd (verified with a uinput device: 3 events read instead of 4). Use the separate `key_state` handle.
- A removed evdev node makes `poll` return at once with POLLERR|POLLHUP and `fetch_events` fail with ENODEV (verified with uinput). `/dev/uinput` is usable from tests here (user is in `input`), but virtual devices are skipped by the keyboard scan.
- `grab_keys` uses ioctl 0x80044590, which is not EVIOCGRAB (0x40044590), so the option most likely does nothing (inferred from the request number, not run). Left alone on purpose: a real grab would swallow the whole keyboard because nothing re-injects keys.
- After a rebuild, restart with `systemctl --user restart whisper-talk` only when `~/.local/state/gwhspr/recording_status` says `idle`; the new listener holds two fds on the keyboard node (`ls -l /proc/<pid>/fd | grep input/event`).
- A full `/dev/input` scan takes ~0.5 s on this machine.
- User rule honoured this way: add the test plus a behaviour-preserving seam, run it red, then fix. Timing/hardware glue with no seam gets a throwaway `#[ignore]` probe instead.

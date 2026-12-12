# Instant Replay (Clips)

SMOZ Launcher can keep a rolling game buffer and save it with a global hotkey
(default **F8**). Settings → **Clips** provides a segmented **Save last**
selector for 1, 2, 3, or 5 minutes (default 2), plus the estimated ring-buffer
space at the selected bitrate. Changing this length does not restart the
encoder. The tray menu has the same length choices. An optional second hotkey
always saves five minutes; **Shift+F8** bookmarks the current buffer position
for inclusion in the next saved replay.

## Capture and output

The buffer stores short H.264 hardware-encoded MP4 segments on disk. A save
joins the selected segments without re-encoding, then muxes AAC audio and
faststart metadata. Saved video is normalized to **1920×1080 at 60 fps CFR**,
with a one-second keyframe interval, independent of the captured client-area
size. Frame mode can be **Fit** (blurred/dimmed or black bars), **Crop**, or
**Stretch**. Audio is AAC; when audio capture is disabled or unavailable, a
silent AAC track is muxed so the output still has the required audio stream.

The game capture uses Desktop Duplication (`ddagrab`) and the window's client
rectangle when the buffer starts. The ring is limited to the configured replay
duration (including post-roll) and approximately 120% of bitrate × duration.
The separate **Max storage** setting limits saved clips and removes the oldest
non-favorites when the clips folder exceeds that limit.

## Audio

| Mode | What it captures | Notes |
| --- | --- | --- |
| Off | Silent AAC track | Video output remains AAC-compatible |
| System | Default output device | WASAPI loopback |
| Game only | Game process audio | Uses Windows process loopback |

Game-only capture falls back to system audio if process-loopback activation is
unavailable. The microphone, when enabled, is muxed as a separate AAC track.

## Clips library and editor

The Clips page separates saved buffer recordings from derived clips. Search,
game/date filters, favorites, sorting, storage usage, and cleanup are available
from the library. Edits are stored as an edit decision list; trimming, splitting,
reordering, and exporting do not overwrite the source. Selecting multiple items
and creating a highlight reel joins them in library order. Lossless export uses
stream copy when cuts align with the one-second keyframe interval. Fractional
cuts, fades, or muted exports use a precise H.264/AAC re-encode.

Automatic highlight analysis, waveform/activity visualization, export progress
and cancellation, and crossfade transitions are not implemented yet. Export
operations currently run to completion with a timeout, without a UI cancel
control. The custom viewer supports seeking, frame stepping, playback speed,
volume, fullscreen, and J/K/L keyboard controls.

## Settings

- **Save last** — 1, 2, 3, or 5 minutes; default 2 minutes.
- **Save selected length hotkey** — default F8; includes configured post-roll.
- **Save 5 min hotkey** — optional and unset by default.
- **Bookmark hotkey** — default Shift+F8; markers appear in the HUD toast and
  are stored with the next saved recording.
- **Include HUD overlay in saved clips** — enabled by default; the HUD remains
  visible over the game and is baked into the saved video. Existing version-1
  clip settings are upgraded to enabled.
- **Bitrate** — 8–20 Mbps.
- **Hardware H.264 encoder** — Auto, NVENC, Quick Sync, or AMF. A supported
  hardware encoder is required.
- **Frame mode** — Fit (default), Crop, or Stretch; Fit can use a blurred,
  dimmed background or black bars.
- **Post-roll** — 0–10 seconds after the save request.
- **Clips folder** — defaults to `Videos\SMOZ Launcher\Clips`.
- **Max storage** — cap for saved clips; favorites are not auto-deleted.
- **Audio / microphone**, **Include overlay**, and **Save sound** — optional.

## Known limitations and verification status

- The game client area and monitor are resolved when capture starts. Moving,
  resizing, minimizing, or changing the display DPI while recording is not yet
  tracked dynamically; a capture restart may be needed to follow the new
  geometry. Do not treat this as verified for mid-recording window changes.
- The current filter graph downloads frames from D3D11 and scales them with
  FFmpeg's software filters. GPU scaling and CPU/GPU cost measurements have not
  been completed.
- The tray and Settings/Captures pages have length selectors. An interactive
  length selector inside the click-through in-game HUD is not implemented.
- Synthetic FFmpeg/ffprobe checks cover 1280×720, 1600×900, 1280×1024, and
  1920×1080 sources. They verify the normalized stream shape but are not live
  game, hardware-encoder, playback-smoothness, or FPS-impact tests.
- Desktop Duplication may not capture exclusive fullscreen games. Use
  borderless or windowed mode if capture is black.
- Anti-cheat software may block third-party capture. Protected content can
  appear black, and HDR colors may differ from the game.

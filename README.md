# Pepper Tube VR desktop

One native Rust and egui application serves macOS, Windows and Linux. The local node handles networking, identity, capture and credit limits. The Watch tab plays live video inside the app. The command bridge runs on a worker thread. The window never handles raw camera frames or wallet secret keys.

## Run

Build [ptvr-node](https://github.com/LoFenk/ptvr-node) first. The packaged app places the CLI next to the desktop binary. During development you can set `PTVR_BIN` to the absolute path of a trusted release CLI and `PTVR_HOME` to a separate profile directory.

~~~sh
cargo build --release --locked
PTVR_BIN="$PWD/../ptvr-node/target/release/ptvr" ./target/release/ptvr-desktop
~~~

Build with a C compiler and stable Rust. Use an OpenGL 3.2 or OpenGL ES 3 display, with X11 or Wayland on Linux. Install FFmpeg on PATH for viewing and broadcasting. The Mac build also checks Homebrew’s default binary directories. Broadcasting needs libx264.

Click a thumbnail or title on **Watch** to play a stream in this window. Select **Unmute** for audio when a track is available. Drag panoramic video to look around, scroll to zoom and select **Recenter** to reset the view. Stereo 180° shows the left eye. Double-click or use **Fullscreen**, then press Escape to return. **Stop watching** returns to the list and closes the viewing session. A broadcast on the same laptop keeps running.

FFmpeg runs without a window and receives fragments on a pipe. The app uploads the latest YUV frame to OpenGL and plays decoded PCM with [miniaudio](vendor/miniaudio/NOTICE.txt). The session URL stays in the app and node. The command line used to start FFmpeg contains no playback token.

## Quick laptop test

Open the current app on every laptop on a trusted network. The app starts discovery automatically. On the broadcaster, open **Broadcast** and select a camera, leave the optional microphone empty, confirm public visibility and choose **Go live**. The camera preset targets 720p30 at 3 Mbps. On another laptop, choose the stream on **Watch**. Check **Network** on each laptop. With three laptops fully connected, each should see two other devices. If discovery fails, open **Connect manually** on both computers. Copy an address on one, paste it on the other and click **Connect**.

- **Watch** shows your credit and a searchable grid. A publisher signs one recent frame per stream about once a minute. Previews expire after five minutes. The desktop sends the timestamps it has cached so unchanged JPEGs stay out of later search responses. Search by title, description, tag or nickname. Clicking a stream starts viewing and authorizes spending available credit on internet video.
- **Broadcast** publishes a test pattern, camera or looped MP4. Confirm public visibility for each start. For a camera, choose the device and click **Go live**. The app detects the format and shows it when live. Common laptop webcams use 2D. For other sources it checks the camera name, dimensions and available metadata using FFprobe. Unrecognized video defaults to 2D. VR cameras must supply a pre-stitched panorama. Test patterns and MP4 files retain manual format controls. On macOS, the app preselects a recognized built-in camera when the match is unambiguous. Use the menu to choose another camera. **Refresh cameras** keeps your Mac camera selection if still available and clears the broadcast confirmation. If no cameras appear, check FFmpeg and camera permissions, then refresh.
- The **bottom bar** shows upload and download rates and forwarded bytes. Toggle **Relay** to serve other peers. Use **Details** for traffic totals, cache size, upload rate and the monthly internet allowance. Idle time earns no bytes. A relay needs a route to the publisher and demand from viewers.
- **Network** shows whether you are connected, looking for devices or disconnected. **Run speed test** estimates download, upload and response time to one compatible device, preferring a local one. This works before anyone starts broadcasting. An internet test counts 500 KB toward the monthly allowance. Tests neither spend nor earn video credit. The result clears on disconnect or after five minutes.
- **Network → More options** lets you set the public nickname for your next broadcast or disconnect. The desktop transfer experiment is disabled by default. Its original form remains behind the optional `device-transfers` build feature.

The desktop starts a node on all IPv4 interfaces with mDNS enabled. For an internet connection, use **Network → Connect manually** with a reachable address. The node remembers manually entered non-loopback addresses. Each profile starts with 1 GB across publishers. Earned credit is publisher-specific. All-LAN viewing is unlimited and generates no credit. A LAN selection requires a free route at the moment playback starts. If it disappears, select the stream again to authorize internet spending. A feed arriving from the internet via a nearby relay still uses credit.

Closing the window normally stops its own capture and playback. A node the window started stays up if relay is enabled or another session still needs it. The app respects an existing independently launched node. Use **Stop broadcast** before leaving a camera unattended and **Network → More options → Disconnect** to stop all activity on this computer. Select **Reconnect** to start again.

## Regression checks

From this repository, with the release CLI already built and loopback sockets available, run the lifecycle and playback tests. They use a silent flat video and synthetic panoramas with audio. They also check that closing a player stops the session on an existing node.

~~~sh
PTVR_BIN="$PWD/../ptvr-node/target/release/ptvr" cargo test --release --locked -- --ignored quit_stops_capture embedded_playback
~~~

On a Mac with a built-in camera, replace the two test filters with `detects_mac_camera` to test discovery and automatic selection using the real device list. This test does not capture video or audio.

The optional `ui-test` feature captures only the application's own frames. Use it on a disposable profile with a graphical session.

~~~sh
d=$(mktemp -d)
PTVR_HOME="$d/profile" PTVR_TEST_OUTPUT="$d" cargo run --release --locked --features ui-test
~~~

The test requires a new profile path. It starts three temporary publishers and a viewer, plays a pattern for at least 45 frames, visits the three tabs, expands relay details, checks speed at minimum window size, disconnects and reconnects. Check for `desktop-0.png` through `desktop-8.png`. The video appears in `desktop-2.png`. Rebuild without this feature for distribution.

# PeerTubeVR desktop

One native Rust and egui application serves macOS, Windows and Linux. It delegates networking, identity, capture and playback to the same local CLI as the headless build. The command bridge runs on a worker thread. The window never handles raw camera frames or wallet secret keys.

## Run

Build [ptvr-node](https://github.com/LoFenk/ptvr-node) first. The packaged app places the CLI next to the desktop binary. During development you can set `PTVR_BIN` to the absolute path of a trusted release CLI and `PTVR_HOME` to a separate profile directory.

~~~sh
cargo build --release --locked
PTVR_BIN="$PWD/../ptvr-node/target/release/ptvr" ./target/release/ptvr-desktop
~~~

Use an OpenGL-capable display on Linux with X11 or Wayland. Use an external FFmpeg with capture support for broadcasting and libx264 for the synthetic demo. The Mac build also checks Homebrew's default binary directories. The default browser plays flat 2D streams directly and uses WebGL 2 for panoramic video. VLC and FFplay are optional.

## Quick laptop test

On each laptop, choose **Set up LAN webcam** on the start screen. This enables network mode and the per-viewer trial grant. Select a local camera, leave the optional microphone empty, confirm the broadcast is public and choose **Go live**. The preset targets 720p30 at 3 Mbps and names the feed using the last six characters of your wallet ID. Open **Watch** to play a different laptop’s stream at the same time. If your network blocks discovery, copy the reachable address from **Network** into the other desktop’s **Peer address** field and click **Connect**.

- **Watch** starts the disposable demo, searches peer announcements and launches playback with a maximum session spend. The demo's temporary publisher disappears when stopped.
- **Broadcast** publishes a test pattern, camera or looped MP4. Confirm public visibility for each start. Select **2D flat** for a conventional source. Panoramic modes need pre-stitched video. **Refresh cameras** updates the list and clears the selection. If no cameras appear, check FFmpeg and device permissions. Use `ptvr devices` to check camera and optional microphone IDs.
- **Relay** enables background service and sets the upload rate and monthly payload allowance. Idle time earns no bytes. A relay needs a route to the publisher and demand from viewers.
- **Network** shows addresses and the local ID, sets a nickname, connects peers and allocates earnings to another device at one publisher. Match both IDs. A receiving headset displays its full ID in its menu.

Local mode listens on loopback. Network mode listens on all IPv4 interfaces and turns on mDNS. Use a trusted network. The opt-in trial option grants 1 GB to each new identity at this publisher. Leave it off to enforce a zero initial balance for new identities.

Closing the window normally stops its own capture, playback and demo. A node the window started stays up if relay is enabled. The app respects an existing independently launched node. Use **Stop broadcast** before leaving a camera unattended and **Network → Stop node** to shut the node down.

## Regression checks

From this repository, with the release CLI already built and loopback sockets available, run the background-relay lifecycle test.

~~~sh
PTVR_BIN="$PWD/../ptvr-node/target/release/ptvr" cargo test --release --locked -- --ignored
~~~

The optional `ui-test` feature captures only the application's own frames. Use it on a disposable profile with a graphical session.

~~~sh
d=$(mktemp -d)
PTVR_HOME="$d/profile" PTVR_TEST_OUTPUT="$d" cargo run --release --locked --features ui-test
~~~

It starts two local peers, waits for the pattern, visits the four tabs and closes. Check for `desktop-0.png` through `desktop-4.png`. Rebuild without this feature for distribution.

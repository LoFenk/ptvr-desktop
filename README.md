# PeerTubeVR desktop

One native Rust and egui application serves macOS, Windows and Linux. It delegates networking, identity, capture and playback to the same local CLI as the headless build. The command bridge runs on a worker thread. The window never handles raw camera frames or wallet secret keys.

## Run

Build [ptvr-node](../ptvr-node/README.md) first. The packaged app places the CLI next to the desktop binary. During development you can set `PTVR_BIN` to the absolute path of a trusted release CLI and `PTVR_HOME` to a separate profile directory.

~~~sh
cargo build --release --locked
PTVR_BIN="$PWD/../ptvr-node/target/release/ptvr" ./target/release/ptvr-desktop
~~~

Use an OpenGL-capable display on Linux with X11 or Wayland. FFmpeg with libx264 is required for the synthetic demo. The Mac build also checks Homebrew's default binary directories. The Panorama player opens in the default browser. VLC and FFplay are optional.

- **Watch** starts the disposable demo, searches peer announcements and launches playback with a maximum session spend. The demo's temporary publisher disappears when stopped.
- **Broadcast** publishes a test pattern, camera or looped MP4. Confirm public visibility for each start. Choose a pre-stitched source. The input field accepts a local file path or camera ID from **List devices**.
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

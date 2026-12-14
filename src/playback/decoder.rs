use super::{Frame, Shared, audio};
use reqwest::blocking::Client;
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    process::Stdio,
    sync::{Arc, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, &'static str>;
const READ: &str = "Stream unavailable. Check your connection and try again.";
const LAN_LOST: &str = "The free LAN route ended. Select the stream again to reconnect.";
const CREDIT: &str = "Insufficient credit for this publisher. LAN streams are still free.";
const DECODE: &str = "Unable to decode this stream. Check FFmpeg and try again.";

fn base_url(playlist: &str) -> Result<&str> {
    let base = playlist.strip_suffix("/live.m3u8").ok_or(READ)?;
    let (port, key) = base
        .strip_prefix("http://127.0.0.1:")
        .ok_or(READ)?
        .split_once("/v/")
        .ok_or(READ)?;
    if port.parse::<u16>().is_ok_and(|p| p > 0)
        && key.len() == 48
        && key.bytes().all(|b| b.is_ascii_hexdigit())
    {
        Ok(base)
    } else {
        Err(READ)
    }
}

fn get(client: &Client, url: &str, max: u64) -> Result<Vec<u8>> {
    let response = client.get(url).send().map_err(|_| READ)?;
    if !response.status().is_success() {
        // Never display arbitrary messages originating from a peer.
        return Err(
            match response
                .headers()
                .get("x-ptvr-reason")
                .and_then(|h| h.to_str().ok())
            {
                Some("lan-lost") => LAN_LOST,
                Some("credit") => CREDIT,
                Some("limit") => "The viewing session reached its spending limit.",
                _ => READ,
            },
        );
    }
    let mut data = Vec::new();
    response
        .take(max + 1)
        .read_to_end(&mut data)
        .map_err(|_| READ)?;
    if data.is_empty() || data.len() as u64 > max {
        return Err(READ);
    }
    Ok(data)
}

// Only sequence numbers are read from the local playlist. Never allow a
// playlist or remote media to choose network addresses or local file paths.
fn window(bytes: &[u8]) -> Result<(u64, u64)> {
    let mut seqs = std::str::from_utf8(bytes)
        .map_err(|_| READ)?
        .lines()
        .filter_map(|s| s.strip_suffix(".m4s"))
        .map(|s| s.parse::<u64>().map_err(|_| READ));
    let first = seqs.next().ok_or(READ)??;
    let mut last = first;
    for next in seqs {
        if last.checked_add(1) != Some(next?) {
            return Err(READ);
        }
        last += 1;
    }
    if first == 0 || last >= u64::MAX / 2 || last - first > 32 {
        return Err(READ);
    }
    Ok((first, last))
}

fn has_audio(init: &[u8]) -> bool {
    // ISO BMFF handler type follows the hdlr box type, version/flags and pre_defined.
    init.windows(16)
        .any(|h| &h[..4] == b"hdlr" && &h[12..] == b"soun")
}

fn line(r: &mut impl BufRead) -> Result<String> {
    let mut text = String::new();
    r.take(512).read_line(&mut text).map_err(|_| DECODE)?;
    if !text.ends_with('\n') {
        return Err(DECODE);
    }
    Ok(text)
}

fn dimensions(header: &str) -> Result<[usize; 2]> {
    if !header.starts_with("YUV4MPEG2 ")
        || !header
            .split_ascii_whitespace()
            .any(|t| matches!(t, "C420" | "C420jpeg" | "C420mpeg2" | "C420paldv"))
    {
        return Err(DECODE);
    }
    let value = |key| {
        header
            .split_ascii_whitespace()
            .find_map(|s| s.strip_prefix(key))?
            .parse::<usize>()
            .ok()
    };
    let w = value('W').ok_or(DECODE)?;
    let h = value('H').ok_or(DECODE)?;
    if !(2..=3840).contains(&w) || !(2..=2160).contains(&h) || w % 2 != 0 || h % 2 != 0 {
        return Err(DECODE);
    }
    Ok([w, h])
}

fn frames(reader: impl Read, shared: &Shared) -> Result<()> {
    let mut r = BufReader::new(reader);
    let size @ [w, h] = dimensions(&line(&mut r)?)?;
    let mut due = Instant::now();
    let mut n = 0;
    while !shared.stop.load(Ordering::Acquire) {
        if line(&mut r)?.split_ascii_whitespace().next() != Some("FRAME") {
            return Err(DECODE);
        }
        let mut bytes = vec![0; w * h * 3 / 2];
        r.read_exact(&mut bytes).map_err(|_| DECODE)?;
        // Pace the two-second HLS bursts. Keep only the newest frame for the
        // UI and never try to replay a backlog after a network stall.
        let now = Instant::now();
        if n == 0 || now.saturating_duration_since(due) > Duration::from_millis(120) {
            due = now + Duration::from_millis(65);
        }
        thread::sleep(due.saturating_duration_since(now));
        due += Duration::from_nanos(1_000_000_000 / 30);
        shared.pcm.lock().unwrap().video_frame(n);
        *shared.frame.lock().unwrap() = Some(Arc::new(Frame {
            size,
            bytes,
            #[cfg(any(test, feature = "ui-test"))]
            number: n,
            at: Instant::now(),
        }));
        shared.ctx.request_repaint();
        n += 1;
    }
    Ok(())
}

pub(super) fn run(playlist: &str, shared: &Arc<Shared>) -> Result<()> {
    let base = base_url(playlist)?;
    let client = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(18))
        .build()
        .map_err(|_| READ)?;
    let init = get(&client, &format!("{base}/init.mp4"), 256 * 1024)?;
    let sound = has_audio(&init);
    shared.sound.store(sound, Ordering::Release);
    let mut cmd = crate::bridge::command("ffmpeg");
    // FFmpeg never sees the playback token. Input is one fragment stream on
    // stdin, stdout is planar YUV, and fd 2 carries optional PCM, not logs.
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .args([
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "quiet",
            "-nostats",
            "-protocol_whitelist",
            "pipe",
            "-max_pixels",
            "8294400",
            "-probesize",
            "262144",
            "-analyzeduration",
            "250000",
            "-threads",
            "4",
            "-f",
            "mov",
            "-i",
            "pipe:0",
            "-map",
            "0:v:0",
            "-an",
            "-vf",
            "fps=30",
            "-pix_fmt",
            "yuv420p",
            "-f",
            "yuv4mpegpipe",
            "pipe:1",
        ]);
    if sound {
        cmd.args([
            "-map", "0:a:0", "-vn", "-ac", "2", "-ar", "48000", "-f", "s16le", "pipe:2",
        ]);
    }
    let (mut writer, video, audio) = {
        let mut slot = shared.child.lock().unwrap();
        if shared.stop.load(Ordering::Acquire) {
            return Ok(());
        }
        let mut child = cmd
            .spawn()
            .map_err(|_| "Install FFmpeg and restart Pepper Tube VR to watch video.")?;
        let pipes = (
            child.stdin.take().unwrap(),
            child.stdout.take().unwrap(),
            child.stderr.take().unwrap(),
        );
        *slot = Some(child);
        pipes
    };
    let pcm = shared.pcm.clone();
    thread::spawn(move || {
        if sound {
            audio::receive(audio, pcm)
        } else {
            let _ = io::copy(&mut BufReader::new(audio), &mut io::sink());
        }
    });
    let view = shared.clone();
    thread::spawn(move || {
        if let Err(reason) = frames(video, &view) {
            view.fail(reason);
        }
    });
    writer.write_all(&init).map_err(|_| DECODE)?;
    let mut cursor = None;
    let mut last = Instant::now();
    while !shared.stop.load(Ordering::Acquire) {
        let (first, newest) = window(&get(&client, playlist, 16 * 1024)?)?;
        let next = cursor.unwrap_or_else(|| newest.saturating_sub(1).max(first));
        if next < first {
            return Err("Playback fell behind the live stream. Reopen it to rejoin.");
        }
        if next > newest {
            if last.elapsed() > Duration::from_secs(12) {
                return Err(READ);
            }
            thread::sleep(Duration::from_millis(180));
            continue;
        }
        if shared.stop.load(Ordering::Acquire) {
            break;
        }
        let segment = get(&client, &format!("{base}/{next}.m4s"), 8 * 1024 * 1024)?;
        writer.write_all(&segment).map_err(|_| DECODE)?;
        cursor = Some(next + 1);
        last = Instant::now();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accept_only_local_sessions_and_bounded_video() {
        let token = "a".repeat(48);
        assert!(base_url(&format!("http://127.0.0.1:9222/v/{token}/live.m3u8")).is_ok());
        assert!(base_url(&format!("http://127.0.0.1:80@remote/v/{token}/live.m3u8")).is_err());
        assert!(base_url("file:///tmp/test").is_err());
        assert_eq!(window(b"#EXTM3U\n9.m4s\n10.m4s\n").unwrap(), (9, 10));
        assert!(window(b"1.m4s\n3.m4s\n").is_err());
        assert!(window(b"http://remote/4.m4s\n").is_err());
        assert_eq!(
            dimensions("YUV4MPEG2 W3840 H2160 F30:1 C420jpeg").unwrap(),
            [3840, 2160]
        );
        assert!(dimensions("YUV4MPEG2 W65535 H65535 C420jpeg").is_err());
        assert!(dimensions("YUV4MPEG2 W100 H100 C420p10").is_err());
    }
}

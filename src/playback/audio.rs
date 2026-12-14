use std::{
    collections::VecDeque,
    ffi::c_void,
    io::Read,
    ptr::NonNull,
    sync::{Arc, Mutex},
};

// Both tracks share the same FFmpeg input and start at the same fragment.
// Keep two seconds of stereo PCM. Output is driven by the sound device,
// with the displayed video frame used as the clock on unmute or drift.
const SECOND: u64 = 48_000 * 2 * 2;

#[derive(Default)]
pub(super) struct Pcm {
    samples: VecDeque<u8>,
    end: u64,
    cursor: u64,
    video: Option<u64>,
}

impl Pcm {
    pub fn video_frame(&mut self, n: u64) {
        self.video = Some(n * (SECOND / 30));
    }

    fn append(&mut self, packet: &[u8]) {
        self.samples.extend(packet);
        self.end += packet.len() as u64;
        let excess = self.samples.len().saturating_sub(2 * SECOND as usize);
        self.samples.drain(..excess);
    }

    pub(super) fn render(&mut self, out: &mut [u8]) {
        let Some(video) = self.video else { return };
        if self.cursor > video + SECOND / 12 {
            // The picture has stalled. Wait for it rather than looping audio.
            return;
        }
        if video.saturating_sub(self.cursor) > SECOND / 12 {
            self.cursor = video;
        }
        let start = self.end - self.samples.len() as u64;
        if self.cursor >= start && self.cursor < self.end {
            let offset = (self.cursor - start) as usize;
            let n = out.len().min(self.samples.len() - offset);
            for (dst, src) in out[..n]
                .iter_mut()
                .zip(self.samples.range(offset..offset + n))
            {
                *dst = *src;
            }
        }
        self.cursor += out.len() as u64;
    }
}

pub(super) fn receive(mut reader: impl Read, pcm: Arc<Mutex<Pcm>>) {
    let mut block = [0u8; 1920];
    while reader.read_exact(&mut block).is_ok() {
        pcm.lock().unwrap().append(&block);
    }
}

unsafe extern "C" {
    fn ptvr_audio_open(pcm: *const c_void) -> *mut c_void;
    fn ptvr_audio_close(device: *mut c_void);
}

// The device owns the callback until uninit joins its audio thread. Keep
// the backing allocation alive even when the decoder has already stopped.
pub(super) struct Device {
    handle: NonNull<c_void>,
    _pcm: Arc<Mutex<Pcm>>,
}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: exclusively owned, successfully initialized handle.
        unsafe { ptvr_audio_close(self.handle.as_ptr()) };
    }
}

pub(super) fn output(pcm: Arc<Mutex<Pcm>>) -> Option<Device> {
    // SAFETY: the Arc's address is stable for the entire callback lifetime.
    let handle = NonNull::new(unsafe { ptvr_audio_open(Arc::as_ptr(&pcm).cast()) })?;
    Some(Device { handle, _pcm: pcm })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ptvr_audio_render(pcm: *const c_void, dst: *mut u8, frames: u32) {
    // SAFETY: audio.c requests stereo signed 16-bit PCM (four bytes/frame)
    // and passes back the allocation held by Device. Never block the device.
    let out = unsafe { std::slice::from_raw_parts_mut(dst, frames as usize * 4) };
    out.fill(0);
    if let Ok(mut buf) = unsafe { &*pcm.cast::<Mutex<Pcm>>() }.try_lock() {
        buf.render(out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires a default audio output device"]
    fn open_silent_output_device() {
        // No samples or microphone. Check the callback and device lifecycle.
        let pcm = Arc::new(Mutex::new(Pcm::default()));
        let device = output(pcm).expect("cannot open audio output");
        std::thread::sleep(std::time::Duration::from_millis(120));
        drop(device);
    }

    #[test]
    fn stalled_video_does_not_repeat_audio() {
        let mut pcm = Pcm::default();
        pcm.append(&vec![42; SECOND as usize]);
        pcm.video_frame(0);
        for _ in 0..10 {
            pcm.render(&mut [0; 1920]);
        }
        let mut out = [0; 1920];
        pcm.render(&mut out);
        assert_eq!(out, [0; 1920]);
        pcm.video_frame(4);
        pcm.render(&mut out);
        assert_eq!(out, [42; 1920]);
    }

    #[test]
    fn unmute_tracks_current_video_after_long_silence() {
        let mut pcm = Pcm::default();
        pcm.append(&vec![15; SECOND as usize * 3]);
        pcm.append(&[2; 1920]);
        assert_eq!(pcm.samples.len(), 2 * SECOND as usize);
        pcm.video_frame(90);
        let mut out = [0; 1920];
        pcm.render(&mut out);
        assert_eq!(out, [2; 1920]);
    }
}

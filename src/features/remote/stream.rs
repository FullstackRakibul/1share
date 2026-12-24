// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! The picture stream on Assist's side: capture the screen about 10 times a second,
//! skip unchanged frames, scale to at most 1600 px wide and encode as JPEG.
//! (H.264 and changed-area updates come in phase 1d.)

use image::{codecs::jpeg::JpegEncoder, imageops::FilterType, DynamicImage, RgbaImage};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const MAX_WIDTH: u32 = 1600;
pub const JPEG_QUALITY: u8 = 60;
/// Up to 10 frames a second.
pub const FRAME_EVERY: Duration = Duration::from_millis(100);
/// Send the picture again after this long even if nothing changed.
pub const REFRESH_EVERY: Duration = Duration::from_secs(2);

/// The screen that is shared: the primary one (the monitor picker comes later).
pub fn primary_monitor() -> Option<xcap::Monitor> {
    let monitors = xcap::Monitor::all().ok()?;
    monitors.iter().find(|m| m.is_primary().unwrap_or(false)).or(monitors.first()).cloned()
}

/// Where the shared screen is, in the pixels the mouse uses.
#[derive(Debug, Clone)]
pub struct ScreenInfo {
    pub name: String,
    pub origin: (i32, i32),
    pub size: (u32, u32),
    pub scale: f32,
}

pub fn primary_screen() -> Option<ScreenInfo> {
    let m = primary_monitor()?;
    Some(ScreenInfo {
        name: m.name().unwrap_or_default(),
        origin: (m.x().unwrap_or(0), m.y().unwrap_or(0)),
        size: (m.width().ok()?, m.height().ok()?),
        scale: m.scale_factor().unwrap_or(1.0),
    })
}

/// Decides which captured frames to send. Compares whole frames (a memcmp, about
/// 1 ms for 1080p): a sampled hash missed small changes like one typed letter.
#[derive(Default)]
pub struct ChangeFilter {
    prev: Vec<u8>,
    last_sent: Option<Instant>,
}

impl ChangeFilter {
    /// True if this frame should be sent (and remembers it).
    pub fn should_send(&mut self, raw: &[u8], now: Instant) -> bool {
        let stale = self.last_sent.is_none_or(|t| now.duration_since(t) > REFRESH_EVERY);
        if raw != &self.prev[..] || stale {
            self.prev.clear();
            self.prev.extend_from_slice(raw);
            self.last_sent = Some(now);
            true
        } else {
            false
        }
    }
}

/// Scale to at most `MAX_WIDTH` wide and encode as JPEG.
pub fn encode_frame(img: RgbaImage) -> Option<Vec<u8>> {
    let mut img = DynamicImage::ImageRgba8(img);
    if img.width() > MAX_WIDTH {
        let nh = img.height() * MAX_WIDTH / img.width();
        img = img.resize_exact(MAX_WIDTH, nh, FilterType::Triangle);
    }
    let mut buf = Vec::with_capacity(200_000);
    JpegEncoder::new_with_quality(&mut buf, JPEG_QUALITY).encode_image(&img.to_rgb8()).ok()?;
    Some(buf)
}

/// Capture on a thread of its own until `running` turns false or the receiver is gone.
/// The thread finds the monitor itself: on Windows an xcap `Monitor` holds an
/// `HMONITOR` and can't be moved to another thread.
pub fn spawn_capture(running: Arc<AtomicBool>, frames: SyncSender<Vec<u8>>) {
    std::thread::spawn(move || {
        let Some(mon) = primary_monitor() else { return };
        let mut filter = ChangeFilter::default();
        while running.load(Ordering::Relaxed) {
            let t0 = Instant::now();
            if let Ok(img) = mon.capture_image() {
                if filter.should_send(img.as_raw(), Instant::now()) {
                    if let Some(jpeg) = encode_frame(img) {
                        if frames.send(jpeg).is_err() {
                            break;
                        }
                    }
                }
            }
            if let Some(rest) = FRAME_EVERY.checked_sub(t0.elapsed()) {
                std::thread::sleep(rest);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_frames_are_skipped_until_the_refresh() {
        let mut f = ChangeFilter::default();
        let t = Instant::now();
        let a = vec![1u8; 64];
        let mut b = a.clone();
        b[63] = 2; // one pixel differs
        assert!(f.should_send(&a, t));
        assert!(!f.should_send(&a, t + Duration::from_millis(100)));
        assert!(f.should_send(&b, t + Duration::from_millis(200)));
        assert!(!f.should_send(&b, t + Duration::from_millis(300)));
        assert!(f.should_send(&b, t + Duration::from_millis(200) + REFRESH_EVERY + Duration::from_millis(1)));
    }

    #[test]
    fn wide_frames_are_scaled_down() {
        let jpeg = encode_frame(RgbaImage::new(3200, 1800)).unwrap();
        let back = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg).unwrap();
        assert_eq!((back.width(), back.height()), (MAX_WIDTH, 900));
    }
}

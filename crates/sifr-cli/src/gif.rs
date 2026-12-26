//! GIF files, written here so that a first animation needs no ffmpeg.
//!
//! A GIF has 256 colours. One palette serves the whole animation, chosen
//! from pictures spread over it: a palette for each picture would make
//! still parts flicker. Each picture then stores only the box in which
//! something changed, with unchanged pixels in it left transparent.

use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicU16, Ordering};

use gif::{DisposalMethod, Encoder, Frame, Repeat};

/// The palette's last entry marks pixels that stay as they were.
const TRANSPARENT: u8 = 255;

/// The pictures of a GIF at `gif_fps`: each scene picture that shows at one
/// of its ticks, and for how many ticks. `shots` are (first frame, frames).
pub fn shots(shots: &[(u32, u32)], fps: u32, gif_fps: u32) -> Vec<(u32, u32)> {
    let Some(&(first, _)) = shots.first() else {
        return Vec::new();
    };
    let total: u32 = shots.iter().map(|s| s.1).sum();
    let (fps, gif_fps) = (u64::from(fps), u64::from(gif_fps));
    let ticks = ((u64::from(total) * gif_fps + fps / 2) / fps).max(1);
    let mut out: Vec<(u32, u32)> = Vec::new();
    let mut shot = 0;
    for tick in 0..ticks {
        let frame = first + ((tick * fps / gif_fps) as u32).min(total - 1);
        while frame >= shots[shot].0 + shots[shot].1 {
            shot += 1;
        }
        match out.last_mut() {
            Some(last) if last.0 == shots[shot].0 => last.1 += 1,
            _ => out.push((shots[shot].0, 1)),
        }
    }
    out
}

/// Counts the colours of sample pictures, then divides them into 255.
#[derive(Default)]
pub struct Colours {
    counts: HashMap<[u8; 3], u64>,
}

impl Colours {
    pub fn add(&mut self, rgba: &[u8]) {
        // Drawings are mostly runs of one colour.
        let mut run = ([0; 3], 0);
        for p in rgba.as_chunks::<4>().0 {
            let c = [p[0], p[1], p[2]];
            if c != run.0 {
                if run.1 > 0 {
                    *self.counts.entry(run.0).or_default() += run.1;
                }
                run = (c, 0);
            }
            run.1 += 1;
        }
        if run.1 > 0 {
            *self.counts.entry(run.0).or_default() += run.1;
        }
    }

    /// These and those of other pictures.
    pub fn with(mut self, other: Colours) -> Colours {
        for (colour, count) in other.counts {
            *self.counts.entry(colour).or_default() += count;
        }
        self
    }

    pub fn palette(self) -> Palette {
        let mut all: Vec<([u8; 3], u64)> = self.counts.into_iter().collect();
        // The map's order is random; the file must not be.
        all.sort_unstable();
        let mut boxes = vec![Group::new(all)];
        while boxes.len() < usize::from(TRANSPARENT) {
            // Split where one colour stands for its group worst.
            let worst = (0..boxes.len())
                .max_by(|&a, &b| boxes[a].error.total_cmp(&boxes[b].error))
                .expect("there is always a group");
            if boxes[worst].error <= 0.0 {
                break;
            }
            let (low, high) = boxes.swap_remove(worst).split();
            boxes.extend([low, high]);
        }
        Palette {
            colours: boxes.iter().map(Group::colour).collect(),
            nearest: (0..1 << 24).map(|_| AtomicU16::new(0)).collect(),
        }
    }
}

/// Colours that share one palette entry.
struct Group {
    colours: Vec<([u8; 3], u64)>,
    mean: [f64; 3],
    /// The channel with the largest squared error, and that error.
    channel: usize,
    error: f64,
}

impl Group {
    fn new(colours: Vec<([u8; 3], u64)>) -> Group {
        let weight = colours.iter().map(|c| c.1).sum::<u64>().max(1) as f64;
        let mean = std::array::from_fn(|i| {
            colours
                .iter()
                .map(|(c, n)| f64::from(c[i]) * *n as f64)
                .sum::<f64>()
                / weight
        });
        let errors: [f64; 3] = std::array::from_fn(|i| {
            if colours.len() < 2 {
                return 0.0;
            }
            colours
                .iter()
                .map(|(c, n)| (f64::from(c[i]) - mean[i]).powi(2) * *n as f64)
                .sum()
        });
        let channel = (0..3)
            .max_by(|&a, &b| errors[a].total_cmp(&errors[b]))
            .expect("three channels");
        Group {
            colours,
            mean,
            channel,
            error: errors[channel],
        }
    }

    /// At the mean of its widest channel. Both halves hold something: the
    /// error is above 0, so colours lie on both sides.
    fn split(self) -> (Group, Group) {
        let (channel, mean) = (self.channel, self.mean[self.channel]);
        let (low, high) = self
            .colours
            .into_iter()
            .partition(|(c, _)| f64::from(c[channel]) <= mean);
        (Group::new(low), Group::new(high))
    }

    /// The mean, or the one colour most of the group is: flat areas keep
    /// their exact colour.
    fn colour(&self) -> [u8; 3] {
        let weight: u64 = self.colours.iter().map(|c| c.1).sum();
        match self.colours.iter().max_by_key(|c| c.1) {
            Some((colour, n)) if n * 2 > weight => *colour,
            _ => self.mean.map(|v| v.round() as u8),
        }
    }
}

/// The animation's colours, shared by every render thread.
pub struct Palette {
    colours: Vec<[u8; 3]>,
    /// For each RGB colour met so far, its nearest entry plus one.
    nearest: Vec<AtomicU16>,
}

impl Palette {
    fn index(&self, c: [u8; 3]) -> u8 {
        let slot =
            &self.nearest[usize::from(c[0]) << 16 | usize::from(c[1]) << 8 | usize::from(c[2])];
        let known = slot.load(Ordering::Relaxed);
        if known > 0 {
            return (known - 1) as u8;
        }
        let distance = |p: &[u8; 3]| -> i32 {
            (0..3)
                .map(|i| (i32::from(p[i]) - i32::from(c[i])).pow(2))
                .sum()
        };
        let best = (0..self.colours.len())
            .min_by_key(|&i| distance(&self.colours[i]))
            .unwrap_or(0) as u16;
        slot.store(best + 1, Ordering::Relaxed);
        best as u8
    }

    /// A picture as palette entries.
    pub fn indexed(&self, rgba: &[u8]) -> Vec<u8> {
        let mut last = ([0; 3], self.index([0; 3]));
        rgba.as_chunks::<4>()
            .0
            .iter()
            .map(|p| {
                let c = [p[0], p[1], p[2]];
                if c != last.0 {
                    last = (c, self.index(c));
                }
                last.1
            })
            .collect()
    }
}

/// Writes indexed pictures in order.
pub struct Writer<W: Write> {
    encoder: Encoder<W>,
    width: u16,
    height: u16,
    gif_fps: u32,
    ticks: u32,
    shown: Vec<u8>,
    /// The latest picture, held until it is known how long it shows, and
    /// the tick it starts at.
    held: Option<(Frame<'static>, u32)>,
}

impl<W: Write> Writer<W> {
    pub fn new(
        out: W,
        (width, height): (u16, u16),
        gif_fps: u32,
        palette: &Palette,
    ) -> Result<Writer<W>, gif::EncodingError> {
        // All 256 entries, so the last one can be the transparent one.
        let mut colours = palette.colours.concat();
        colours.resize(256 * 3, 0);
        let mut encoder = Encoder::new(out, width, height, &colours)?;
        encoder.set_repeat(Repeat::Infinite)?;
        Ok(Writer {
            encoder,
            width,
            height,
            gif_fps,
            ticks: 0,
            shown: Vec::new(),
            held: None,
        })
    }

    /// Show a picture for `ticks`.
    pub fn picture(&mut self, indexed: &[u8], ticks: u32) -> Result<(), gif::EncodingError> {
        if let Some(frame) = self.changed(indexed) {
            self.flush()?;
            self.held = Some((frame, self.ticks));
            self.shown = indexed.to_vec();
        }
        self.ticks += ticks;
        Ok(())
    }

    pub fn finish(mut self) -> Result<(), gif::EncodingError> {
        self.flush()?;
        // Told apart from dropping it, which cannot say that a disk is full.
        Ok(self.encoder.into_inner()?.flush()?)
    }

    /// What differs from the picture shown now, or none when nothing does.
    fn changed(&self, new: &[u8]) -> Option<Frame<'static>> {
        let width = usize::from(self.width);
        let mut frame = Frame {
            dispose: DisposalMethod::Keep,
            width: self.width,
            height: self.height,
            ..Frame::default()
        };
        if self.shown.is_empty() {
            frame.buffer = new.to_vec().into();
            return Some(frame);
        }
        let rows = || new.chunks_exact(width).zip(self.shown.chunks_exact(width));
        let top = rows().position(|(a, b)| a != b)?;
        let bottom = usize::from(self.height) - rows().rev().position(|(a, b)| a != b)?;
        let (mut left, mut right) = (width, 0);
        for (a, b) in rows().take(bottom).skip(top) {
            if let Some(x) = a.iter().zip(b).position(|(a, b)| a != b) {
                left = left.min(x);
                right = right.max(width - a.iter().zip(b).rev().position(|(a, b)| a != b)?);
            }
        }
        let mut buffer = Vec::with_capacity((right - left) * (bottom - top));
        for (a, b) in rows().take(bottom).skip(top) {
            buffer.extend(
                a[left..right]
                    .iter()
                    .zip(&b[left..right])
                    .map(|(a, b)| if a == b { TRANSPARENT } else { *a }),
            );
        }
        frame.transparent = Some(TRANSPARENT);
        (frame.left, frame.top) = (left as u16, top as u16);
        (frame.width, frame.height) = ((right - left) as u16, (bottom - top) as u16);
        frame.buffer = buffer.into();
        Some(frame)
    }

    /// Write the held picture, shown until now.
    fn flush(&mut self) -> Result<(), gif::EncodingError> {
        let Some((mut frame, start)) = self.held.take() else {
            return Ok(());
        };
        // Delays are whole hundredths of a second: rounding where each
        // picture starts and ends keeps the length right.
        let at = |tick: u32| {
            (u64::from(tick) * 100 + u64::from(self.gif_fps) / 2) / u64::from(self.gif_fps)
        };
        let mut delay = at(self.ticks) - at(start);
        // A delay holds eleven minutes at most: repeat one pixel for more.
        let most = u64::from(u16::MAX);
        frame.delay = delay.min(most) as u16;
        self.encoder.write_frame(&frame)?;
        while delay > most {
            delay -= most;
            self.encoder.write_frame(&Frame {
                delay: delay.min(most) as u16,
                dispose: DisposalMethod::Keep,
                transparent: Some(TRANSPARENT),
                width: 1,
                height: 1,
                buffer: vec![TRANSPARENT].into(),
                ..Frame::default()
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_follow_the_scene_and_keep_its_length() {
        // 60 fps to 25: every tick, on the picture that shows then.
        let moving: Vec<_> = (0..60).map(|f| (f, 1)).collect();
        let out = shots(&moving, 60, 25);
        assert_eq!(out.len(), 25);
        assert_eq!(out[..3], [(0, 1), (2, 1), (4, 1)]);
        // A hold is one picture for all its ticks; one that falls between
        // two ticks is not drawn.
        assert_eq!(
            shots(&[(10, 31), (41, 1), (42, 28)], 60, 10),
            [(10, 6), (42, 4)]
        );
        // More ticks than frames repeat pictures.
        assert_eq!(shots(&[(0, 1), (1, 1)], 10, 20), [(0, 2), (1, 2)]);
        assert_eq!(shots(&[(0, 1)], 60, 10), [(0, 1)]);
    }

    #[test]
    fn what_is_written_reads_back_in_time_and_colour() {
        let (w, h) = (8usize, 4usize);
        let ink = [11, 12, 16, 255];
        let picture = |x: usize| {
            let mut rgba = ink.repeat(w * h);
            rgba[(w + x) * 4..(w + x) * 4 + 4].copy_from_slice(&[226, 174, 74, 255]);
            rgba
        };
        let mut colours = Colours::default();
        (0..3).for_each(|x| colours.add(&picture(x)));
        let palette = colours.palette();
        let mut file = Vec::new();
        let mut writer = Writer::new(&mut file, (w as u16, h as u16), 30, &palette).unwrap();
        // The third equals the second, so it only lasts longer.
        for (x, ticks) in [(0, 1), (1, 1), (1, 1), (2, 30 * 700)] {
            writer
                .picture(&palette.indexed(&picture(x)), ticks)
                .unwrap();
        }
        writer.finish().unwrap();

        let mut options = gif::DecodeOptions::new();
        options.set_color_output(gif::ColorOutput::RGBA);
        let mut decoder = options.read_info(&file[..]).unwrap();
        let mut screen = vec![0; w * h * 4];
        let mut seen = Vec::new();
        while let Some(frame) = decoder.read_next_frame().unwrap() {
            for (i, p) in frame.buffer.as_chunks::<4>().0.iter().enumerate() {
                if p[3] > 0 {
                    let x = usize::from(frame.left) + i % usize::from(frame.width);
                    let y = usize::from(frame.top) + i / usize::from(frame.width);
                    screen[(y * w + x) * 4..][..4].copy_from_slice(p);
                }
            }
            seen.push((u32::from(frame.delay), screen.clone()));
        }
        assert_eq!(
            seen.iter().map(|s| s.0).collect::<Vec<_>>(),
            [3, 7, 65535, 70000 - 65535]
        );
        for (shot, x) in seen.iter().zip([0, 1, 2, 2]) {
            assert_eq!(shot.1, picture(x));
        }
    }

    #[test]
    fn many_colours_share_a_palette_and_flat_ones_stay_exact() {
        let mut rgba = [11, 12, 16, 255].repeat(10_000);
        for i in 0..4096u32 {
            rgba.extend([(i % 256) as u8, (i / 16) as u8, (i * 7 % 256) as u8, 255]);
        }
        let mut colours = Colours::default();
        colours.add(&rgba);
        let palette = colours.palette();
        assert_eq!(palette.colours.len(), 255);
        let index = palette.index([11, 12, 16]);
        assert!(index < TRANSPARENT);
        assert_eq!(palette.colours[usize::from(index)], [11, 12, 16]);
    }
}

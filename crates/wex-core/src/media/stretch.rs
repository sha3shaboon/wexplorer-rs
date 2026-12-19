//! Playback speed without the chipmunk effect: a WSOLA time stretcher
//! (waveform-similarity overlap-add). Audio is cut into short segments
//! taken from the input faster or slower than they are written out; each
//! segment is nudged to where it best matches the end of the one before
//! and cross-faded in, so pitch stays the same.
//!
//! Samples are interleaved `f32`, any channel count.

/// Segment hop, overlap and search span, in milliseconds.
const HOP_MS: f64 = 20.0;
const OVERLAP_MS: f64 = 10.0;
const SEARCH_MS: f64 = 8.0;

#[derive(Debug, Clone)]
pub struct Stretch {
    ch: usize,
    speed: f64,
    hop: usize,
    overlap: usize,
    search: usize,
    /// Buffered input; `buf[0]` is input frame `base`.
    buf: Vec<f32>,
    base: usize,
    /// Every input frame pushed so far.
    pushed: usize,
    /// Where the next segment should start, before nudging (input frames).
    pos: f64,
    /// Where the last segment started (input frames).
    prev: Option<usize>,
}

impl Stretch {
    pub fn new(channels: usize, rate: u32) -> Stretch {
        let ms = |m: f64| ((rate as f64 * m / 1000.0) as usize).max(1);
        Stretch {
            ch: channels.max(1),
            speed: 1.0,
            hop: ms(HOP_MS),
            overlap: ms(OVERLAP_MS),
            search: ms(SEARCH_MS),
            buf: Vec::new(),
            base: 0,
            pushed: 0,
            pos: 0.0,
            prev: None,
        }
    }

    pub fn speed(&self) -> f64 {
        self.speed
    }

    /// Speeds from 0.25 to 4 (values outside are clamped).
    pub fn set_speed(&mut self, s: f64) {
        self.speed = if s.is_finite() { s.clamp(0.25, 4.0) } else { 1.0 };
    }

    /// Forgets everything buffered (after a seek); frame numbering restarts.
    pub fn clear(&mut self) {
        self.buf.clear();
        self.base = 0;
        self.pushed = 0;
        self.pos = 0.0;
        self.prev = None;
    }

    pub fn push(&mut self, input: &[f32]) {
        self.buf.extend_from_slice(input);
        self.pushed += input.len() / self.ch;
    }

    /// The input frame the output written so far has reached: what the
    /// player turns into a media time.
    pub fn consumed(&self) -> usize {
        match self.prev {
            Some(p) => p + self.hop,
            None => self.pos as usize,
        }
    }

    /// Writes every segment the buffered input allows to `out`.
    pub fn pull(&mut self, out: &mut Vec<f32>) {
        let (ch, hop, ov) = (self.ch, self.hop, self.overlap);
        let search = if (self.speed - 1.0).abs() < 1e-9 { 0 } else { self.search };
        loop {
            let nominal = self.pos as usize;
            let lo = nominal.saturating_sub(search).max(self.base);
            // The segment may start anywhere in lo..=nominal+search and
            // runs `hop` frames; the next one's natural continuation runs
            // `overlap` frames past that.
            if nominal + search + hop + ov > self.pushed {
                break;
            }
            let start = match self.prev {
                None => nominal,
                Some(p) => {
                    let nat = p + hop;
                    let best = if search == 0 { nominal } else { self.best(nat, lo, nominal + search) };
                    // Cross-fade from the natural continuation of the last
                    // segment into this one (nothing to fade when they are
                    // the same frames, as at normal speed).
                    let fade = if best == nat { 0 } else { ov };
                    for i in 0..fade {
                        let w = (i as f32 + 0.5) / ov as f32;
                        let a = (nat + i - self.base) * ch;
                        let b = (best + i - self.base) * ch;
                        for c in 0..ch {
                            out.push(self.buf[a + c] * (1.0 - w) + self.buf[b + c] * w);
                        }
                    }
                    best
                }
            };
            let faded = self.prev.is_some_and(|p| p + hop != start);
            let from = if faded { start + ov } else { start };
            let s = (from - self.base) * ch;
            let e = (start + hop - self.base) * ch;
            out.extend_from_slice(&self.buf[s..e]);
            self.prev = Some(start);
            self.pos += hop as f64 * self.speed;
            self.trim();
        }
    }

    /// The start in lo..=hi whose first `overlap` frames best match those
    /// at `nat` (normalised cross-correlation of the channel mix).
    fn best(&self, nat: usize, lo: usize, hi: usize) -> usize {
        let (ch, ov) = (self.ch, self.overlap);
        let mono = |at: usize, i: usize| -> f32 {
            let k = (at + i - self.base) * ch;
            self.buf[k..k + ch].iter().sum::<f32>()
        };
        // A coarse pass every few frames, then a fine pass around the best.
        let score = |cand: usize| -> f32 {
            let (mut num, mut den) = (0.0f32, 1e-9f32);
            let mut i = 0;
            while i < ov {
                let a = mono(nat, i);
                let b = mono(cand, i);
                num += a * b;
                den += b * b;
                i += 2;
            }
            num / den.sqrt()
        };
        let mut best = (f32::MIN, lo);
        let mut c = lo;
        while c <= hi {
            let s = score(c);
            if s > best.0 {
                best = (s, c);
            }
            c += 4;
        }
        let (f_lo, f_hi) = (best.1.saturating_sub(3).max(lo), (best.1 + 3).min(hi));
        for c in f_lo..=f_hi {
            let s = score(c);
            if s > best.0 {
                best = (s, c);
            }
        }
        best.1
    }

    /// Drops input no later segment can reach.
    fn trim(&mut self) {
        let keep_from = (self.pos as usize).saturating_sub(self.search).min(self.prev.map(|p| p + self.hop).unwrap_or(usize::MAX));
        if keep_from > self.base + 4096 {
            let n = keep_from - self.base;
            self.buf.drain(..n * self.ch);
            self.base = keep_from;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn sine(secs: f64, hz: f64, ch: usize) -> Vec<f32> {
        let n = (secs * RATE as f64) as usize;
        let mut v = Vec::with_capacity(n * ch);
        for i in 0..n {
            let s = (i as f64 * hz * std::f64::consts::TAU / RATE as f64).sin() as f32 * 0.5;
            for _ in 0..ch {
                v.push(s);
            }
        }
        v
    }

    /// Rising zero crossings a second, on channel 0.
    fn freq(v: &[f32], ch: usize) -> f64 {
        let frames = v.len() / ch;
        let mut n = 0;
        for i in 1..frames {
            if v[(i - 1) * ch] < 0.0 && v[i * ch] >= 0.0 {
                n += 1;
            }
        }
        n as f64 / (frames as f64 / RATE as f64)
    }

    fn run(speed: f64, input: &[f32], ch: usize) -> Vec<f32> {
        let mut s = Stretch::new(ch, RATE);
        s.set_speed(speed);
        let mut out = Vec::new();
        // In uneven chunks, as a decoder hands them over.
        for chunk in input.chunks(1234 * ch) {
            s.push(chunk);
            s.pull(&mut out);
        }
        out
    }

    #[test]
    fn normal_speed_is_untouched() {
        let input = sine(1.0, 440.0, 2);
        let out = run(1.0, &input, 2);
        assert!(out.len() > input.len() * 9 / 10);
        assert_eq!(&out[..], &input[..out.len()]);
    }

    #[test]
    fn faster_and_slower_keep_pitch() {
        let input = sine(4.0, 440.0, 2);
        for speed in [0.5, 0.75, 1.5, 2.0] {
            let out = run(speed, &input, 2);
            let secs = out.len() as f64 / 2.0 / RATE as f64;
            let want = 4.0 / speed;
            assert!((secs - want).abs() < 0.1 + want * 0.02, "speed {speed}: {secs}s, want {want}s");
            let f = freq(&out, 2);
            assert!((f - 440.0).abs() < 8.0, "speed {speed}: {f} Hz");
        }
    }

    #[test]
    fn consumed_tracks_input() {
        let input = sine(2.0, 300.0, 1);
        let mut s = Stretch::new(1, RATE);
        s.set_speed(2.0);
        let mut out = Vec::new();
        s.push(&input);
        s.pull(&mut out);
        let c = s.consumed();
        // Output time × speed ≈ input consumed.
        let expect = out.len() as f64 * 2.0;
        assert!((c as f64 - expect).abs() < RATE as f64 * 0.05, "{c} vs {expect}");
        s.clear();
        assert_eq!(s.consumed(), 0);
        s.set_speed(f64::NAN);
        assert_eq!(s.speed(), 1.0);
    }
}

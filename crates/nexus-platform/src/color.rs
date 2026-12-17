//! Colour extraction for dynamic RGB ("ambient" lighting).
//!
//! [`dominant_color`] picks the most prominent *vivid* colour of an RGBA image: pixels
//! are bucketed by hue, weighted by saturation × value, and the heaviest bucket's mean
//! colour wins. Grey, near-black and near-white pixels carry little weight so HUDs,
//! letterboxing and skies do not wash the result out. [`Smoother`] eases between
//! colours so the LEDs fade instead of flickering with every scene cut.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const XBOX_GREEN: Rgb = Rgb {
        r: 16,
        g: 124,
        b: 16,
    };
    pub const OFF: Rgb = Rgb { r: 0, g: 0, b: 0 };

    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// `(hue 0–360, saturation 0–1, value 0–1)`.
    pub fn to_hsv(self) -> (f32, f32, f32) {
        let r = f32::from(self.r) / 255.0;
        let g = f32::from(self.g) / 255.0;
        let b = f32::from(self.b) / 255.0;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let d = max - min;
        let h = if d == 0.0 {
            0.0
        } else if max == r {
            60.0 * ((g - b) / d).rem_euclid(6.0)
        } else if max == g {
            60.0 * ((b - r) / d + 2.0)
        } else {
            60.0 * ((r - g) / d + 4.0)
        };
        let s = if max == 0.0 { 0.0 } else { d / max };
        (h, s, max)
    }

    pub fn from_hsv(h: f32, s: f32, v: f32) -> Self {
        let h = h.rem_euclid(360.0);
        let s = s.clamp(0.0, 1.0);
        let v = v.clamp(0.0, 1.0);
        let c = v * s;
        let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
        let m = v - c;
        let (r, g, b) = match (h / 60.0) as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let to = |f: f32| ((f + m) * 255.0).round().clamp(0.0, 255.0) as u8;
        Self::new(to(r), to(g), to(b))
    }

    /// LEDs look pale at the saturation a screen shows; push saturation and value up.
    pub fn for_led(self, min_saturation: f32) -> Self {
        let (h, s, v) = self.to_hsv();
        if s < 0.08 {
            // Genuinely neutral: keep it neutral (soft white) rather than inventing a hue.
            return Self::from_hsv(0.0, 0.0, v.max(0.5));
        }
        Self::from_hsv(h, s.max(min_saturation), v.max(0.85))
    }
}

const HUE_BINS: usize = 24;

/// The dominant vivid colour of `rgba` (`width * height * 4` bytes), sampling every
/// `step`-th pixel in both directions. `None` when the image has no colourful content.
pub fn dominant_color(rgba: &[u8], width: usize, height: usize, step: usize) -> Option<Rgb> {
    let step = step.max(1);
    if width == 0 || height == 0 || rgba.len() < width * height * 4 {
        return None;
    }
    let mut weight = [0f32; HUE_BINS];
    let mut sum = [[0f32; 3]; HUE_BINS];
    let mut total_weight = 0f32;
    let mut samples = 0u32;
    for y in (0..height).step_by(step) {
        for x in (0..width).step_by(step) {
            let i = (y * width + x) * 4;
            let px = Rgb::new(rgba[i], rgba[i + 1], rgba[i + 2]);
            samples += 1;
            let (h, s, v) = px.to_hsv();
            if v < 0.12 || s < 0.15 {
                continue;
            }
            let w = s * s * v;
            let bin = ((h / 360.0) * HUE_BINS as f32) as usize % HUE_BINS;
            weight[bin] += w;
            sum[bin][0] += w * f32::from(px.r);
            sum[bin][1] += w * f32::from(px.g);
            sum[bin][2] += w * f32::from(px.b);
            total_weight += w;
        }
    }
    // Require a minimum of colourful content (2% of fully saturated samples).
    if samples == 0 || total_weight < samples as f32 * 0.02 {
        return None;
    }
    // Merge each bin with its neighbours so a hue on a bin boundary is not split.
    let (best, _) = (0..HUE_BINS)
        .map(|i| {
            let l = (i + HUE_BINS - 1) % HUE_BINS;
            let r = (i + 1) % HUE_BINS;
            (i, weight[l] * 0.5 + weight[i] + weight[r] * 0.5)
        })
        .fold(
            (0, f32::MIN),
            |acc, cur| if cur.1 > acc.1 { cur } else { acc },
        );
    let w = weight[best];
    if w <= 0.0 {
        return None;
    }
    Some(Rgb::new(
        (sum[best][0] / w).round() as u8,
        (sum[best][1] / w).round() as u8,
        (sum[best][2] / w).round() as u8,
    ))
}

/// Four background colours from cover art, for the dashboard's living background (the
/// same method as the iOS app): the three strongest hues, picked a little apart for
/// variety, plus the image's overall tone, each made rich but dark so white text stays
/// readable. `None` for an empty image.
pub fn art_palette(rgba: &[u8], width: usize, height: usize, step: usize) -> Option<[Rgb; 4]> {
    const BINS: usize = 12;
    let step = step.max(1);
    if width == 0 || height == 0 || rgba.len() < width * height * 4 {
        return None;
    }
    let mut weight = [0f32; BINS];
    let mut sum = [[0f32; 3]; BINS];
    let mut total = [0f32; 3];
    let mut count = 0f32;
    for y in (0..height).step_by(step) {
        for x in (0..width).step_by(step) {
            let i = (y * width + x) * 4;
            let px = Rgb::new(rgba[i], rgba[i + 1], rgba[i + 2]);
            let c = [f32::from(px.r), f32::from(px.g), f32::from(px.b)];
            for k in 0..3 {
                total[k] += c[k];
            }
            count += 1.0;
            let (h, s, v) = px.to_hsv();
            if v <= 0.12 {
                continue;
            }
            let w = s * s * v + 0.01;
            let bin = (((h / 360.0) * BINS as f32) as usize).min(BINS - 1);
            weight[bin] += w;
            for k in 0..3 {
                sum[bin][k] += c[k] * w;
            }
        }
    }
    if count == 0.0 {
        return None;
    }
    let mean = |c: [f32; 3], w: f32| {
        let q = |f: f32| (f / w).round().clamp(0.0, 255.0) as u8;
        Rgb::new(q(c[0]), q(c[1]), q(c[2]))
    };
    let average = mean(total, count);
    let mut ranked: Vec<usize> = (0..BINS).filter(|&b| weight[b] > 0.0).collect();
    ranked.sort_by(|a, b| weight[*b].total_cmp(&weight[*a]));
    let mut used: Vec<usize> = Vec::new();
    let mut picks: Vec<Rgb> = Vec::new();
    // Prefer hues that aren't next to one already picked.
    for &bin in &ranked {
        if picks.len() == 3 {
            break;
        }
        let near = used
            .iter()
            .any(|&u| u.abs_diff(bin) <= 1 || u.abs_diff(bin) >= BINS - 1);
        if near && ranked.len() > 3 {
            continue;
        }
        used.push(bin);
        picks.push(mean(sum[bin], weight[bin]));
    }
    for &bin in &ranked {
        if picks.len() == 3 {
            break;
        }
        if !used.contains(&bin) {
            used.push(bin);
            picks.push(mean(sum[bin], weight[bin]));
        }
    }
    while picks.len() < 3 {
        picks.push(picks.last().copied().unwrap_or(average));
    }
    picks.push(average);
    let tame = |c: Rgb| {
        let (h, s, v) = c.to_hsv();
        Rgb::from_hsv(h, (s * 1.15 + 0.06).min(0.85), (v * 0.72).clamp(0.20, 0.52))
    };
    Some([
        tame(picks[0]),
        tame(picks[1]),
        tame(picks[2]),
        tame(picks[3]),
    ])
}

/// Downsamples an NV12 frame to an `out_w × out_h` RGBA thumbnail (nearest sample,
/// BT.709 limited range — the Xbox stream's colourimetry). Used to sample the colour of
/// the live video for ambient RGB at a cost of a few hundred pixel reads per call.
#[allow(clippy::too_many_arguments)]
pub fn nv12_thumbnail(
    y: &[u8],
    uv: &[u8],
    y_stride: usize,
    uv_stride: usize,
    width: usize,
    height: usize,
    out_w: usize,
    out_h: usize,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(out_w * out_h * 4);
    if width == 0 || height == 0 || out_w == 0 || out_h == 0 {
        return out;
    }
    for oy in 0..out_h {
        let sy = (oy * height + height / (2 * out_h)) / out_h;
        for ox in 0..out_w {
            let sx = (ox * width + width / (2 * out_w)) / out_w;
            let luma = f32::from(*y.get(sy * y_stride + sx).unwrap_or(&16));
            let ci = (sy / 2) * uv_stride + (sx / 2) * 2;
            let cb = f32::from(*uv.get(ci).unwrap_or(&128)) - 128.0;
            let cr = f32::from(*uv.get(ci + 1).unwrap_or(&128)) - 128.0;
            let l = 1.164 * (luma - 16.0);
            let r = l + 1.793 * cr;
            let g = l - 0.213 * cb - 0.533 * cr;
            let b = l + 2.112 * cb;
            let q = |v: f32| v.round().clamp(0.0, 255.0) as u8;
            out.extend_from_slice(&[q(r), q(g), q(b), 255]);
        }
    }
    out
}

/// Exponential easing between colours in linear-ish RGB.
#[derive(Debug, Clone)]
pub struct Smoother {
    current: [f32; 3],
    /// Fraction of the remaining distance covered per second.
    rate: f32,
}

impl Smoother {
    pub fn new(start: Rgb, rate: f32) -> Self {
        Self {
            current: [f32::from(start.r), f32::from(start.g), f32::from(start.b)],
            rate: rate.clamp(0.01, 50.0),
        }
    }

    pub fn step(&mut self, target: Rgb, dt_secs: f32) -> Rgb {
        let k = 1.0 - (-self.rate * dt_secs.max(0.0)).exp();
        let t = [
            f32::from(target.r),
            f32::from(target.g),
            f32::from(target.b),
        ];
        for (c, t) in self.current.iter_mut().zip(t) {
            *c += (t - *c) * k;
        }
        self.value()
    }

    pub fn value(&self) -> Rgb {
        let q = |f: f32| f.round().clamp(0.0, 255.0) as u8;
        Rgb::new(q(self.current[0]), q(self.current[1]), q(self.current[2]))
    }
}

/// Squared RGB distance, for "has it changed enough to bother the hardware".
pub fn distance_sq(a: Rgb, b: Rgb) -> u32 {
    let d = |x: u8, y: u8| (i32::from(x) - i32::from(y)).unsigned_abs();
    d(a.r, b.r).pow(2) + d(a.g, b.g).pow(2) + d(a.b, b.b).pow(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(fill: impl Fn(usize, usize) -> [u8; 3], w: usize, h: usize) -> Vec<u8> {
        let mut v = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let [r, g, b] = fill(x, y);
                v.extend_from_slice(&[r, g, b, 255]);
            }
        }
        v
    }

    #[test]
    fn art_palette_keeps_hues_and_stays_dark() {
        // Left half red, right half blue.
        let img = image(
            |x, _| if x < 8 { [220, 30, 30] } else { [30, 40, 220] },
            16,
            8,
        );
        let p = art_palette(&img, 16, 8, 1).unwrap();
        let hues: Vec<f32> = p[..3].iter().map(|c| c.to_hsv().0).collect();
        assert!(
            hues.iter().any(|h| *h < 20.0 || *h > 340.0),
            "red kept: {hues:?}"
        );
        assert!(
            hues.iter().any(|h| (200.0..260.0).contains(h)),
            "blue kept: {hues:?}"
        );
        for c in p {
            assert!(c.to_hsv().2 <= 0.53, "dark enough for white text: {c:?}");
        }
        assert!(art_palette(&[], 0, 0, 1).is_none());
        // A grey image still gives four (neutral) colours.
        let grey = image(|_, _| [128, 128, 128], 4, 4);
        assert!(art_palette(&grey, 4, 4, 1).is_some());
    }

    #[test]
    fn hsv_round_trip() {
        for c in [
            Rgb::new(255, 0, 0),
            Rgb::new(16, 124, 16),
            Rgb::new(30, 60, 200),
            Rgb::new(200, 200, 200),
        ] {
            let (h, s, v) = c.to_hsv();
            let back = Rgb::from_hsv(h, s, v);
            assert!(distance_sq(c, back) <= 3, "{c:?} -> {back:?}");
        }
    }

    #[test]
    fn picks_vivid_colour_over_dark_background() {
        // 70% near-black, 30% vivid orange: orange wins.
        let img = image(
            |x, _| if x < 70 { [8, 8, 10] } else { [240, 120, 10] },
            100,
            20,
        );
        let c = dominant_color(&img, 100, 20, 2).unwrap();
        let (h, _, _) = c.to_hsv();
        assert!((20.0..40.0).contains(&h), "hue {h}");
    }

    #[test]
    fn larger_colour_area_wins() {
        let img = image(
            |x, _| if x < 60 { [20, 40, 220] } else { [220, 30, 30] },
            100,
            10,
        );
        let c = dominant_color(&img, 100, 10, 1).unwrap();
        assert!(c.b > c.r);
    }

    #[test]
    fn grey_image_has_no_dominant_colour() {
        let img = image(
            |x, y| {
                let g = ((x + y) % 255) as u8;
                [g, g, g]
            },
            64,
            64,
        );
        assert_eq!(dominant_color(&img, 64, 64, 1), None);
        assert_eq!(dominant_color(&[], 0, 0, 1), None);
    }

    #[test]
    fn led_boost_and_neutral() {
        let pale = Rgb::new(150, 120, 110).for_led(0.8);
        let (_, s, v) = pale.to_hsv();
        assert!(s >= 0.79 && v >= 0.84);
        let grey = Rgb::new(90, 90, 90).for_led(0.8);
        assert_eq!(grey.r, grey.g);
    }

    #[test]
    fn nv12_red_frame_reads_red() {
        // BT.709 limited-range pure red: Y=63, Cb=102, Cr=240.
        let (w, h) = (64, 36);
        let y = vec![63u8; w * h];
        let mut uv = Vec::new();
        for _ in 0..(w * h / 4) {
            uv.extend_from_slice(&[102, 240]);
        }
        let thumb = nv12_thumbnail(&y, &uv, w, w, w, h, 8, 4);
        assert_eq!(thumb.len(), 8 * 4 * 4);
        let c = dominant_color(&thumb, 8, 4, 1).unwrap();
        assert!(c.r > 200 && c.g < 40 && c.b < 40, "{c:?}");
    }

    #[test]
    fn smoother_converges() {
        let mut s = Smoother::new(Rgb::OFF, 4.0);
        let mut last = Rgb::OFF;
        for _ in 0..30 {
            last = s.step(Rgb::new(200, 100, 0), 0.1);
        }
        assert!(distance_sq(last, Rgb::new(200, 100, 0)) < 9);
        // A zero time step does not move.
        let before = s.value();
        assert_eq!(s.step(Rgb::OFF, 0.0), before);
    }
}

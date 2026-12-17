//! Home's living background: a slow, drifting colour field made from the art of what
//! you played last (or the tile you're on), as in the iOS app. A 3×3 grid of colours
//! whose inner points and edges slide on gentle sine waves, smoothly interpolated into a
//! fine mesh. It pauses (stays still) with Reduce motion, during a game, on battery saver
//! (through the artwork setting) and while the window isn't focused.

use egui::{Color32, Mesh, Pos2, Rect, Shape, Ui, pos2};
use nexus_platform::color::Rgb;

/// The iOS app's fallback palette (dark Xbox greens), used before any art is known.
pub const FALLBACK: [[f32; 3]; 4] = [
    [0.05, 0.36, 0.10],
    [0.04, 0.22, 0.20],
    [0.10, 0.30, 0.06],
    [0.05, 0.12, 0.09],
];

/// How long a palette change takes to blend in.
const BLEND_SECS: f64 = 1.2;
/// Mesh resolution (cells across × down).
const COLS: usize = 18;
const ROWS: usize = 11;

pub fn to_f(p: [Rgb; 4]) -> [[f32; 3]; 4] {
    p.map(|c| {
        [
            f32::from(c.r) / 255.0,
            f32::from(c.g) / 255.0,
            f32::from(c.b) / 255.0,
        ]
    })
}

/// Palette state with a cross-fade between the previous and the current colours.
#[derive(Debug, Clone)]
pub struct Living {
    from: [[f32; 3]; 4],
    to: [[f32; 3]; 4],
    since: f64,
}

impl Default for Living {
    fn default() -> Self {
        Self {
            from: FALLBACK,
            to: FALLBACK,
            since: f64::NEG_INFINITY,
        }
    }
}

impl Living {
    /// Sets the target palette; a change starts a blend from what is showing now.
    pub fn target(&mut self, palette: [[f32; 3]; 4], now: f64) {
        if palette != self.to {
            self.from = self.current(now);
            self.to = palette;
            self.since = now;
        }
    }

    /// The colours showing at `now`.
    pub fn current(&self, now: f64) -> [[f32; 3]; 4] {
        let t = smooth(((now - self.since) / BLEND_SECS).clamp(0.0, 1.0) as f32);
        let mut out = self.to;
        for (o, (a, b)) in out.iter_mut().zip(self.from.iter().zip(self.to.iter())) {
            for k in 0..3 {
                o[k] = a[k] + (b[k] - a[k]) * t;
            }
        }
        out
    }

    /// Still blending (wants frames even when the drift is paused).
    pub fn blending(&self, now: f64) -> bool {
        now - self.since < BLEND_SECS
    }
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

fn scale(c: [f32; 3], k: f32) -> [f32; 3] {
    [c[0] * k, c[1] * k, c[2] * k]
}

/// The 3×3 control colours (row-major), as the iOS mesh gradient arranges them.
pub fn control_colors(p: [[f32; 3]; 4]) -> [[f32; 3]; 9] {
    let [c0, c1, c2, c3] = p;
    [
        c0,
        c1,
        c2,
        scale(c2, 0.8),
        c3,
        scale(c0, 0.8),
        scale(c3, 0.35),
        scale(c1, 0.3),
        scale(c3, 0.35),
    ]
}

/// The 3×3 control points in unit space at time `t` (seconds). Corners stay put;
/// edge points slide along their edge and the centre wanders.
pub fn control_points(t: f32) -> [[f32; 2]; 9] {
    let w = |speed: f32, phase: f32, amount: f32| (t * speed + phase).sin() * amount;
    [
        [0.0, 0.0],
        [0.5 + w(0.13, 0.0, 0.22), 0.0],
        [1.0, 0.0],
        [0.0, 0.5 + w(0.19, 1.3, 0.16)],
        [0.5 + w(0.21, 2.1, 0.20), 0.5 + w(0.17, 0.4, 0.14)],
        [1.0, 0.5 + w(0.16, 3.0, 0.16)],
        [0.0, 1.0],
        [0.5 + w(0.11, 4.2, 0.22), 1.0],
        [1.0, 1.0],
    ]
}

/// Bilinear-with-smoothstep blend of a 3×3 grid at (u, v) in 0..1.
fn sample<T: Copy>(grid: &[T; 9], u: f32, v: f32, lerp: impl Fn(T, T, f32) -> T) -> T {
    let (cu, fu) = cell(u);
    let (cv, fv) = cell(v);
    let at = |x: usize, y: usize| grid[y * 3 + x];
    let top = lerp(at(cu, cv), at(cu + 1, cv), fu);
    let bottom = lerp(at(cu, cv + 1), at(cu + 1, cv + 1), fu);
    lerp(top, bottom, fv)
}

fn cell(x: f32) -> (usize, f32) {
    let x = x.clamp(0.0, 1.0) * 2.0;
    let i = (x.floor() as usize).min(1);
    (i, smooth(x - i as f32))
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn lerp2(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

fn color(c: [f32; 3], alpha: f32) -> Color32 {
    let byte = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(byte(c[0]), byte(c[1]), byte(c[2]), byte(alpha))
}

/// The mesh for `area`: positions follow the warped control points, colours follow the
/// control colours; the bottom fades into `bg`.
pub fn mesh(area: Rect, palette: [[f32; 3]; 4], t: f32, bg: Color32, opacity: f32) -> Mesh {
    let colors = control_colors(palette);
    let points = control_points(t);
    let bg = [
        f32::from(bg.r()) / 255.0,
        f32::from(bg.g()) / 255.0,
        f32::from(bg.b()) / 255.0,
    ];
    let mut mesh = Mesh::default();
    for row in 0..=ROWS {
        for col in 0..=COLS {
            let u = col as f32 / COLS as f32;
            let v = row as f32 / ROWS as f32;
            let p = sample(&points, u, v, lerp2);
            // Colours are sampled where the warped point lands, so the field drifts.
            let c = sample(&colors, p[0], p[1], lerp3);
            // Fade the lower part into the page background.
            let fade = smooth(((v - 0.55) / 0.45).clamp(0.0, 1.0));
            let c = lerp3(c, bg, fade);
            let pos: Pos2 = pos2(
                area.left() + u * area.width(),
                area.top() + v * area.height(),
            );
            mesh.colored_vertex(pos, color(c, opacity));
        }
    }
    let stride = (COLS + 1) as u32;
    for row in 0..ROWS as u32 {
        for col in 0..COLS as u32 {
            let i = row * stride + col;
            mesh.add_triangle(i, i + 1, i + stride + 1);
            mesh.add_triangle(i, i + stride + 1, i + stride);
        }
    }
    mesh
}

/// Paints the living background into `area`.
pub fn paint(ui: &Ui, area: Rect, palette: [[f32; 3]; 4], t: f32, bg: Color32, opacity: f32) {
    ui.painter()
        .add(Shape::mesh(mesh(area, palette, t, bg, opacity)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_stay_and_edges_stay_on_their_edge() {
        for t in [0.0, 3.7, 120.0, 9_999.0] {
            let p = control_points(t);
            assert_eq!(p[0], [0.0, 0.0]);
            assert_eq!(p[8], [1.0, 1.0]);
            assert_eq!(p[1][1], 0.0);
            assert_eq!(p[3][0], 0.0);
            assert_eq!(p[5][0], 1.0);
            assert_eq!(p[7][1], 1.0);
            assert!(p.iter().flatten().all(|x| (0.0..=1.0).contains(x)));
        }
    }

    #[test]
    fn mesh_covers_the_area_and_fades_to_background() {
        let area = Rect::from_min_max(pos2(0.0, 0.0), pos2(1280.0, 800.0));
        let m = mesh(area, FALLBACK, 10.0, Color32::from_rgb(10, 12, 11), 1.0);
        assert_eq!(m.vertices.len(), (COLS + 1) * (ROWS + 1));
        assert_eq!(m.indices.len(), COLS * ROWS * 6);
        let last = m.vertices.last().unwrap();
        assert_eq!(last.pos, pos2(1280.0, 800.0));
        assert_eq!(last.color, Color32::from_rgb(10, 12, 11));
        // The top-left corner is the first palette colour.
        assert_eq!(m.vertices[0].color, color(FALLBACK[0], 1.0));
    }

    #[test]
    fn palette_changes_blend() {
        let mut l = Living::default();
        let red = [[0.5, 0.0, 0.0]; 4];
        l.target(red, 10.0);
        assert!(l.blending(10.5));
        let mid = l.current(10.0 + BLEND_SECS / 2.0);
        assert!(mid[0][0] > FALLBACK[0][0] && mid[0][0] < 0.5);
        assert_eq!(l.current(10.0 + BLEND_SECS), red);
        assert!(!l.blending(20.0));
        // The same palette again doesn't restart the blend.
        l.target(red, 30.0);
        assert!(!l.blending(30.1));
    }
}

//! Growing a spruce around the lights (section 5.3 of `docs/webui-redesign-plan.md`).
//!
//! A port of the poster's generator (`docs/webui-redesign/reference/poster-tree.py`): whorls of
//! drooping branches with twigs and needles, sized to the lights' envelope, and with a branch or
//! a twig reaching every light. Pure Rust, without web types.
//!
//! The growth works in tree units: the axis is the vertical line `x = z = 0`, `y = 0` is the base
//! and `y = 1` the tip, and horizontal distances are in the same unit. The output is in world
//! units, the visualizer's coordinates: those of the points file with `z` negated.

use glam::Vec3;

/// Needles closer than this to a light, in tree units, are lit by it.
const LIGHT_REACH: f32 = 0.11;
/// Distance at which a light gives half its strength, in tree units.
const LIGHT_FALLOFF: f32 = 0.03;
/// Lights further than this from a branch's outer half get a branch of their own.
const MAX_TWIG: f32 = 0.12;

/// A small, fast, deterministic random number generator (mulberry32).
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: u32) -> Self {
        Self(seed)
    }

    /// A number in `0..1`.
    pub fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x6D2B_79F5);
        let mut t = self.0;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        ((t ^ (t >> 14)) >> 8) as f32 / (1u32 << 24) as f32
    }

    pub fn range(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.unit()
    }

    /// A standard normal number (Box-Muller).
    pub fn gauss(&mut self) -> f32 {
        let u = self.unit().max(1e-7);
        let v = self.unit();
        (-2.0 * u.ln()).sqrt() * (std::f32::consts::TAU * v).cos()
    }

    pub fn int(&mut self, low: u32, high_exclusive: u32) -> u32 {
        low + ((self.unit() * (high_exclusive - low) as f32) as u32).min(high_exclusive - low - 1)
    }
}

/// Where the tree stands in world units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TreeFrame {
    pub center_x: f32,
    pub center_z: f32,
    /// The height of the base (the ground).
    pub base: f32,
    pub height: f32,
}

impl TreeFrame {
    /// The frame around the lights: the axis through their mean `x` and `z`, the base a little
    /// below the lowest and the tip a little above the highest.
    pub fn around(lights: &[Vec3]) -> Self {
        if lights.is_empty() {
            return Self {
                center_x: 0.0,
                center_z: 0.0,
                base: -1.0,
                height: 2.0,
            };
        }
        let n = lights.len() as f32;
        let center_x = lights.iter().map(|p| p.x).sum::<f32>() / n;
        let center_z = lights.iter().map(|p| p.z).sum::<f32>() / n;
        let low = lights.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
        let high = lights.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max);
        let height = ((high - low) / 0.9).max(0.2);
        Self {
            center_x,
            center_z,
            base: low - 0.06 * height,
            height,
        }
    }

    pub fn to_tree(&self, p: Vec3) -> Vec3 {
        Vec3::new(
            (p.x - self.center_x) / self.height,
            (p.y - self.base) / self.height,
            (p.z - self.center_z) / self.height,
        )
    }

    pub fn to_world(&self, p: Vec3) -> Vec3 {
        Vec3::new(
            self.center_x + p.x * self.height,
            self.base + p.y * self.height,
            self.center_z + p.z * self.height,
        )
    }

    /// The middle of the axis, which the camera looks at.
    pub fn middle(&self) -> Vec3 {
        Vec3::new(self.center_x, self.base + self.height * 0.5, self.center_z)
    }
}

/// The poster's cone.
fn cone(y: f32) -> f32 {
    0.335 * ((1.0 - y) / 0.95).clamp(0.0, 1.0).powf(0.92)
}

/// The radius of the tree at each height, from the lights.
#[derive(Debug, Clone)]
pub struct Envelope {
    bands: Vec<f32>,
}

const BAND: f32 = 0.05;

impl Envelope {
    pub fn from_lights(lights: &[Vec3]) -> Self {
        let n = (1.0 / BAND).round() as usize;
        let mut bands: Vec<f32> = (0..n)
            .map(|i| {
                let (low, high) = (i as f32 * BAND, (i + 1) as f32 * BAND);
                let mut radii: Vec<f32> = lights
                    .iter()
                    .filter(|p| p.y >= low && p.y < high)
                    .map(|p| p.x.hypot(p.z))
                    .collect();
                if radii.len() < 4 {
                    return cone((low + high) / 2.0);
                }
                radii.sort_by(f32::total_cmp);
                let p90 = radii[((radii.len() - 1) as f32 * 0.9).round() as usize];
                (p90 + 0.025).min(0.7)
            })
            .collect();
        // Smooth, then make it non-increasing towards the tip.
        let raw = bands.clone();
        for i in 0..n {
            let (a, b) = (i.saturating_sub(1), (i + 1).min(n - 1));
            bands[i] = (raw[a] + 2.0 * raw[i] + raw[b]) / 4.0;
        }
        for i in (0..n - 1).rev() {
            bands[i] = bands[i].max(bands[i + 1]);
        }
        Self { bands }
    }

    pub fn radius(&self, y: f32) -> f32 {
        let f = (y / BAND - 0.5).clamp(0.0, (self.bands.len() - 1) as f32);
        let i = (f as usize).min(self.bands.len() - 2);
        let t = f - i as f32;
        let r = self.bands[i] * (1.0 - t) + self.bands[i + 1] * t;
        // The tip comes to a point.
        if y < 0.88 {
            r
        } else {
            r * ((1.0 - y) / 0.12).clamp(0.0, 1.0)
        }
    }
}

/// One needle, or a piece of a branch or of the trunk: a segment drawn as a thin quad.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Needle {
    /// Start, in world units.
    pub base: Vec3,
    /// From the start to the end, in world units.
    pub dir: Vec3,
    /// Width in world units.
    pub width: f32,
    /// Colour in sRGB-ish linear 0..1 before lighting.
    pub albedo: [f32; 3],
    /// Ambient occlusion: 0 deep inside, 1 on the outside.
    pub ao: f32,
    /// Snow lying on it.
    pub snow: bool,
    /// Up to three lights that light it, with their strength (0..1).
    pub lights: [(u16, f32); 3],
}

pub struct Tree {
    pub frame: TreeFrame,
    /// The width of the crown in world units (twice the radius that 98 % of the needles are
    /// within, so that a stray light does not count).
    pub width: f32,
    /// The lights in world units, in the order of the points file.
    pub lights: Vec<Vec3>,
    pub needles: Vec<Needle>,
    /// Branch, twig and trunk segments, drawn like needles.
    pub wood: Vec<Needle>,
}

/// A curve in tree units, with how far along a twig each point is (for the tips' colour).
struct Axis {
    points: Vec<Vec3>,
    tip: f32,
    snowy: bool,
    /// 0: a branch, 1: a twig.
    level: u8,
}

#[allow(clippy::too_many_arguments)]
fn polyline(
    rng: &mut Rng,
    start: Vec3,
    dir: Vec3,
    length: f32,
    n: usize,
    droop: f32,
    curl: f32,
    wobble: f32,
) -> Vec<Vec3> {
    let d = dir.normalize_or(Vec3::Y);
    let mut side = d.cross(Vec3::Y);
    if side.length() < 1e-5 {
        side = Vec3::X;
    }
    let side = side.normalize();
    let (ph0, ph1) = (
        rng.range(0.0, std::f32::consts::TAU),
        rng.range(0.0, std::f32::consts::TAU),
    );
    (0..n)
        .map(|i| {
            let s = i as f32 / (n - 1) as f32;
            start + d * s * length - Vec3::Y * droop * length * s * s
                + side * curl * length * s * s
                + side * wobble * length * (s * 7.0 + ph0).sin() * s
                + Vec3::Y * wobble * length * (s * 5.0 + ph1).sin() * s
        })
        .collect()
}

/// A spatial hash of the lights, to find those near a needle quickly.
struct LightGrid {
    cell: f32,
    cells: std::collections::HashMap<(i32, i32, i32), Vec<u16>>,
}

impl LightGrid {
    fn new(lights: &[Vec3], cell: f32) -> Self {
        let mut cells: std::collections::HashMap<_, Vec<u16>> = Default::default();
        for (i, p) in lights.iter().enumerate().take(u16::MAX as usize) {
            cells.entry(Self::key(*p, cell)).or_default().push(i as u16);
        }
        Self { cell, cells }
    }

    fn key(p: Vec3, cell: f32) -> (i32, i32, i32) {
        (
            (p.x / cell).floor() as i32,
            (p.y / cell).floor() as i32,
            (p.z / cell).floor() as i32,
        )
    }

    /// The three nearest lights within `LIGHT_REACH`, with their strength.
    fn nearest(&self, lights: &[Vec3], p: Vec3) -> [(u16, f32); 3] {
        let (kx, ky, kz) = Self::key(p, self.cell);
        let mut best = [(0u16, f32::INFINITY); 3];
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let Some(cell) = self.cells.get(&(kx + dx, ky + dy, kz + dz)) else {
                        continue;
                    };
                    for &i in cell {
                        let d2 = lights[i as usize].distance_squared(p);
                        if d2 < best[2].1 {
                            best[2] = (i, d2);
                            best.sort_by(|a, b| a.1.total_cmp(&b.1));
                        }
                    }
                }
            }
        }
        best.map(|(i, d2)| {
            if d2 > LIGHT_REACH * LIGHT_REACH {
                (0, 0.0)
            } else {
                let falloff = 1.0 / (1.0 + d2 / (LIGHT_FALLOFF * LIGHT_FALLOFF));
                let fade = 1.0 - d2.sqrt() / LIGHT_REACH;
                (i, falloff * fade)
            }
        })
    }
}

/// Grows the tree around the lights (world units). `density` scales the number of twigs and
/// needles: 1 on desktop, about 0.5 on phones. The same lights always give the same tree.
pub fn grow(lights: &[Vec3], density: f32) -> Tree {
    let frame = TreeFrame::around(lights);
    let local: Vec<Vec3> = lights.iter().map(|p| frame.to_tree(*p)).collect();
    let envelope = Envelope::from_lights(&local);
    let mut rng = Rng::new(20_261_222);
    let density = density.clamp(0.05, 2.0);

    let mut axes: Vec<Axis> = Vec::new();
    let mut wood: Vec<(Vec3, Vec3, f32)> = Vec::new();
    // Branches, as (points, length): the lights look for them.
    let mut branches: Vec<(Vec<Vec3>, f32, bool)> = Vec::new();

    // Whorls of branches.
    let mut y = 0.055;
    while y < 0.975 {
        let rel = (y - 0.05) / 0.93;
        let count = if rel > 0.8 {
            rng.int(3, 6)
        } else {
            rng.int(5, 9)
        };
        let th0 = rng.range(0.0, std::f32::consts::TAU);
        for k in 0..count {
            let th = th0 + std::f32::consts::TAU * k as f32 / count as f32 + rng.gauss() * 0.25;
            let length = envelope.radius(y) * rng.range(0.72, 1.15) + 0.012;
            let elevation = if rel < 0.5 {
                0.05 + rel * 0.4
            } else {
                0.25 + (rel - 0.5)
            } + rng.gauss() * 0.08;
            let horizontal = Vec3::new(th.sin(), 0.0, th.cos());
            let dir = horizontal * elevation.cos() + Vec3::Y * elevation.sin();
            let droop = (0.32 - 0.2 * rel) * rng.range(0.7, 1.3);
            let n = ((length * 70.0) as usize).max(8);
            let curl = rng.gauss() * 0.12;
            let mut points = polyline(
                &mut rng,
                Vec3::new(0.0, y, 0.0),
                dir,
                length,
                n,
                droop,
                curl,
                0.03,
            );
            // The lowest branches rest on the snow rather than going through it.
            for p in &mut points {
                p.y = p.y.max(0.015);
            }
            let snowy = rel < 0.75 && rng.unit() < 0.55;
            branches.push((points, length, snowy));
        }
        y += rng.range(0.017, 0.026) * (1.0 - 0.35 * y);
    }

    // Every light gets a twig from the nearest branch, or a branch of its own.
    for light in &local {
        let mut best: Option<(usize, usize, f32)> = None;
        for (b, (points, _, _)) in branches.iter().enumerate() {
            let n = points.len();
            for (i, p) in points.iter().enumerate().skip(n / 2) {
                let d = p.distance(*light);
                if best.is_none_or(|(_, _, bd)| d < bd) {
                    best = Some((b, i, d));
                }
            }
        }
        match best {
            Some((b, i, d)) if d <= MAX_TWIG => {
                let from = branches[b].0[i];
                if d > 0.004 {
                    let snowy = branches[b].2;
                    let points = polyline(&mut rng, from, *light - from, d, 4, 0.05, 0.0, 0.02);
                    // End exactly at the light.
                    let shift = *light - *points.last().unwrap();
                    let points: Vec<Vec3> = points
                        .iter()
                        .enumerate()
                        .map(|(k, p)| *p + shift * (k as f32 / 3.0))
                        .collect();
                    axes.push(Axis {
                        points,
                        tip: 1.0,
                        snowy,
                        level: 1,
                    });
                }
            }
            _ => {
                // A branch from the trunk reaching out to the light.
                let start = Vec3::new(0.0, (light.y - 0.03).max(0.04), 0.0);
                let length = start.distance(*light);
                let n = ((length * 70.0) as usize).max(6);
                let sag = 0.06 * length;
                let points: Vec<Vec3> = (0..n)
                    .map(|k| {
                        let s = k as f32 / (n - 1) as f32;
                        start.lerp(*light, s) - Vec3::Y * sag * s * (1.0 - s) * 4.0
                    })
                    .collect();
                let snowy = light.y < 0.7 && rng.unit() < 0.5;
                branches.push((points, length, snowy));
            }
        }
    }

    // Branches: wood, needles on the outer two thirds, twigs.
    for (points, length, snowy) in &branches {
        let n = points.len();
        for i in 0..n - 1 {
            let w = (0.012 - 0.009 * i as f32 / n as f32) * (0.4 + 0.6 * length / 0.33);
            wood.push((points[i], points[i + 1], w.max(0.002)));
        }
        axes.push(Axis {
            points: points[n / 3..].to_vec(),
            tip: 0.6,
            snowy: *snowy,
            level: 0,
        });
        let twigs = ((6.0 + 34.0 * length / 0.33) * density.sqrt() * 0.4) as usize;
        for j in 0..twigs {
            let s = rng.range(0.18, 0.97);
            let i = ((s * (n - 1) as f32) as usize).min(n - 2);
            let tangent = (points[i + 1] - points[i]).normalize_or(Vec3::X);
            let mut side = tangent.cross(Vec3::Y).normalize_or(Vec3::X);
            let rot = rng.gauss() * 0.45;
            side = side * rot.cos() + tangent.cross(side) * rot.sin();
            let sign = if j % 2 == 1 { 1.0 } else { -1.0 };
            let angle = rng.range(40.0, 62.0).to_radians();
            let dir = tangent * angle.cos()
                + side * sign * angle.sin()
                + Vec3::Y * rng.range(-0.05, 0.25);
            let twig_length =
                (0.42 * length * (1.0 - s).powf(0.6) * rng.range(0.6, 1.2) + 0.018).min(0.11);
            let twig_droop = rng.range(0.15, 0.4);
            let twig = polyline(
                &mut rng,
                points[i],
                dir,
                twig_length,
                5,
                twig_droop,
                0.0,
                0.05,
            );
            if twig_length > 0.05 && density > 0.4 {
                // Second-order twigs.
                for q in 0..(twig_length / 0.03) as usize {
                    let u = rng.range(0.25, 0.85);
                    let ii = ((u * 4.0) as usize).min(3);
                    let t2 = (twig[ii + 1] - twig[ii]).normalize_or(Vec3::X);
                    let sd = t2.cross(Vec3::Y).normalize_or(Vec3::X);
                    let d2 = t2 * 0.6 + sd * if q % 2 == 1 { 0.8 } else { -0.8 } + Vec3::Y * 0.1;
                    let l2 = twig_length * (1.0 - u) * rng.range(0.4, 0.75) + 0.01;
                    let points = polyline(&mut rng, twig[ii], d2, l2, 3, 0.2, 0.0, 0.0);
                    axes.push(Axis {
                        points,
                        tip: 1.0,
                        snowy: *snowy && s > 0.45,
                        level: 1,
                    });
                }
            }
            axes.push(Axis {
                points: twig,
                tip: 1.0,
                snowy: *snowy && s > 0.45,
                level: 1,
            });
        }
    }

    // The leader on top, and the trunk.
    let leader = polyline(
        &mut rng,
        Vec3::new(0.0, 0.93, 0.0),
        Vec3::new(0.01, 1.0, 0.02),
        0.085,
        6,
        0.0,
        0.0,
        0.02,
    );
    axes.push(Axis {
        points: leader,
        tip: 1.0,
        snowy: false,
        level: 1,
    });
    for t in 0..12 {
        let y0 = -0.04 + t as f32 * 0.055;
        let y1 = y0 + 0.055;
        let w = 2.0 * (0.022 * (1.0 - y0 / 0.75) + 0.003);
        wood.push((Vec3::new(0.0, y0, 0.0), Vec3::new(0.0, y1, 0.0), w));
    }

    // Needles along the axes.
    let grid = LightGrid::new(&local, LIGHT_REACH);
    let old = Vec3::new(0.020, 0.060, 0.026);
    let fresh = Vec3::new(0.075, 0.18, 0.055);
    let mut needles = Vec::new();
    for axis in &axes {
        let per_unit = if axis.level == 0 { 190.0 } else { 310.0 } * density.sqrt();
        let count = axis.points.len() - 1;
        for k in 0..count {
            let (p0, p1) = (axis.points[k], axis.points[k + 1]);
            let segment = p1 - p0;
            let tangent = segment.normalize_or(Vec3::X);
            let amount = segment.length() * per_unit;
            let mut whole = amount as usize;
            if rng.unit() < amount.fract() {
                whole += 1;
            }
            for _ in 0..whole {
                let t = rng.unit();
                let base = p0 + segment * t;
                let random = Vec3::new(rng.gauss(), rng.gauss(), rng.gauss());
                let perp = (random - tangent * random.dot(tangent)).normalize_or(Vec3::Z);
                let dir = (tangent * 0.6 + perp + Vec3::Y * 0.3).normalize();
                let length = rng.range(0.014, 0.021) * (0.85 + 0.25 * (1.0 - base.y));
                let along = (k as f32 + t) / count as f32;
                let tipness = (axis.tip * along + (t - 0.5) * 0.1).clamp(0.0, 1.0);
                let mix = tipness.powi(3) * rng.range(0.5, 1.0);
                let mut albedo = old.lerp(fresh, mix) * rng.range(0.7, 1.35);
                albedo.z *= rng.range(0.85, 1.4);
                let radius = base.x.hypot(base.z);
                let ao = 0.04
                    + 0.96
                        * (radius / (envelope.radius(base.y) + 0.02) * 1.08)
                            .clamp(0.0, 1.0)
                            .powf(2.8);
                let snow = axis.snowy && dir.y > 0.25 && rng.unit() < 0.13;
                let end = base + dir * length - Vec3::Y * length * 0.12;
                needles.push(Needle {
                    base: frame.to_world(base),
                    dir: (frame.to_world(end) - frame.to_world(base)),
                    width: 0.0024 * frame.height,
                    albedo: albedo.to_array(),
                    ao,
                    snow,
                    lights: grid.nearest(&local, base + dir * length * 0.5),
                });
            }
        }
    }

    let bark = Vec3::new(0.075, 0.042, 0.022);
    let wood = wood
        .into_iter()
        .map(|(a, b, w)| {
            let middle = (a + b) * 0.5;
            let radius = middle.x.hypot(middle.z);
            let ao = 0.15
                + 0.85
                    * (radius / (envelope.radius(middle.y.max(0.0)) + 0.03))
                        .clamp(0.0, 1.0)
                        .powf(1.5);
            Needle {
                base: frame.to_world(a),
                dir: frame.to_world(b) - frame.to_world(a),
                width: w * frame.height,
                albedo: (bark * rng.range(0.7, 1.3)).to_array(),
                ao,
                snow: false,
                lights: grid.nearest(&local, middle),
            }
        })
        .collect();

    let mut radii: Vec<f32> = needles
        .iter()
        .map(|n: &Needle| {
            let p = frame.to_tree(n.base);
            p.x.hypot(p.z)
        })
        .collect();
    radii.sort_by(f32::total_cmp);
    let radius = radii
        .get((radii.len() as f32 * 0.98) as usize)
        .copied()
        .unwrap_or(0.35);
    Tree {
        frame,
        width: 2.0 * radius * frame.height,
        lights: lights.to_vec(),
        needles,
        wood,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cone of lights like the example points file.
    fn cone_of_lights(n: usize) -> Vec<Vec3> {
        let mut rng = Rng::new(7);
        (0..n)
            .map(|i| {
                let h = i as f32 / n as f32;
                let a = h * 40.0 + rng.range(0.0, 0.3);
                let r = 0.7 * (1.0 - h) * rng.range(0.8, 1.0);
                Vec3::new(r * a.sin(), -1.0 + 2.0 * h, r * a.cos())
            })
            .collect()
    }

    /// The distance from `p` to the segment of `n`.
    fn distance_to(n: &Needle, p: Vec3) -> f32 {
        let t = ((p - n.base).dot(n.dir) / n.dir.length_squared()).clamp(0.0, 1.0);
        (n.base + n.dir * t).distance(p)
    }

    #[test]
    fn growing_is_deterministic() {
        let lights = cone_of_lights(200);
        let a = grow(&lights, 0.3);
        let b = grow(&lights, 0.3);
        assert_eq!(a.needles, b.needles);
        assert_eq!(a.wood, b.wood);
    }

    #[test]
    fn every_light_sits_on_a_branch_or_twig() {
        let lights = cone_of_lights(300);
        let tree = grow(&lights, 0.3);
        for (i, light) in lights.iter().enumerate() {
            let nearest = tree
                .needles
                .iter()
                .chain(&tree.wood)
                .map(|n| distance_to(n, *light))
                .fold(f32::INFINITY, f32::min);
            assert!(
                nearest < 0.02 * tree.frame.height,
                "light {i} at {light} is {nearest} from the tree"
            );
        }
    }

    #[test]
    fn the_tree_stays_inside_its_envelope() {
        let lights = cone_of_lights(300);
        let tree = grow(&lights, 0.3);
        let local: Vec<Vec3> = lights.iter().map(|p| tree.frame.to_tree(*p)).collect();
        let envelope = Envelope::from_lights(&local);
        for needle in &tree.needles {
            let p = tree.frame.to_tree(needle.base);
            let r = p.x.hypot(p.z);
            assert!(
                r < envelope.radius(p.y.clamp(0.0, 1.0)) * 1.25 + 0.16,
                "needle at {p} is outside the envelope"
            );
            assert!(p.y > -0.1 && p.y < 1.1, "needle at {p}");
        }
    }

    #[test]
    fn the_frame_puts_the_lights_inside_the_tree() {
        let lights = cone_of_lights(100);
        let frame = TreeFrame::around(&lights);
        for light in &lights {
            let p = frame.to_tree(*light);
            assert!(p.y > 0.05 && p.y < 0.97, "{p}");
            assert!((frame.to_world(p) - *light).length() < 1e-5);
        }
    }

    #[test]
    fn the_envelope_follows_the_lights_and_narrows_upwards() {
        let lights = cone_of_lights(500);
        let frame = TreeFrame::around(&lights);
        let local: Vec<Vec3> = lights.iter().map(|p| frame.to_tree(*p)).collect();
        let envelope = Envelope::from_lights(&local);
        let mut last = f32::INFINITY;
        for i in 0..=100 {
            let r = envelope.radius(i as f32 / 100.0);
            assert!(r <= last + 1e-6, "radius grows at {i}");
            last = r;
        }
        assert!(envelope.radius(0.1) > 0.25, "{}", envelope.radius(0.1));
        assert_eq!(envelope.radius(1.0), 0.0);
    }

    #[test]
    fn needles_are_lit_by_lights_near_them() {
        let lights = cone_of_lights(300);
        let tree = grow(&lights, 0.3);
        let lit = tree.needles.iter().filter(|n| n.lights[0].1 > 0.0).count();
        assert!(
            lit > tree.needles.len() / 10,
            "{lit} of {}",
            tree.needles.len()
        );
        for needle in tree.needles.iter().take(2000) {
            for (i, w) in needle.lights {
                assert!((0.0..=1.0).contains(&w));
                if w > 0.0 {
                    let d = lights[i as usize].distance(needle.base) / tree.frame.height;
                    assert!(d < LIGHT_REACH + 0.03, "{d}");
                }
            }
        }
    }

    /// The size of the tree around the example points; run with `--ignored --nocapture`.
    #[test]
    #[ignore]
    fn reports_the_size_of_the_example_tree() {
        let csv = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../lights.csv.example"
        ))
        .unwrap();
        let lights: Vec<Vec3> = csv
            .lines()
            .filter_map(|l| {
                let v: Vec<f32> = l.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                (v.len() == 3).then(|| Vec3::new(v[0], v[1], -v[2]))
            })
            .collect();
        for density in [1.0, 0.5] {
            let started = std::time::Instant::now();
            let tree = grow(&lights, density);
            println!(
                "density {density}: {} lights, {} needles, {} wood, {:?}",
                lights.len(),
                tree.needles.len(),
                tree.wood.len(),
                started.elapsed()
            );
        }
    }

    #[test]
    fn no_lights_still_give_a_tree() {
        let tree = grow(&[], 0.2);
        assert!(!tree.needles.is_empty());
        assert!(tree.lights.is_empty());
    }
}

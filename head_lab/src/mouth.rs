//! Mouth shapes for speech. Each sound group is described in millimetres (how far the jaw drops,
//! how far the lips part, widen and push forward, where the tongue goes). The GNM numbers that
//! give this on a certain face are then solved for, so lips really meet on M, B and P.

use crate::head::HeadModel;
use glam::Vec3;

#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(usize)]
pub enum Shape { Rest, Mbp, Fv, Th, Td, L, S, Sh, K, R, W, Aa, Ah, Eh, Ee, Oh, Oo }
pub const SHAPES: usize = 17;
pub const ALL: [Shape; SHAPES] = {
    use Shape::*;
    [Rest, Mbp, Fv, Th, Td, L, S, Sh, K, R, W, Aa, Ah, Eh, Ee, Oh, Oo]
};

#[derive(Clone, Copy, PartialEq)]
enum Tongue { Low, Up, Out }

/// All lengths in millimetres, compared with the closed mouth.
struct Aim {
    /// How far the front lower teeth drop.
    jaw: f32,
    /// Gap between the lips in the middle.
    gap: f32,
    /// How far the upper lip lifts.
    lift: f32,
    /// How far each corner moves outwards.
    wide: f32,
    /// How far the lips push forward.
    forward: f32,
    tongue: Tongue,
}

fn aim(shape: Shape) -> Aim {
    use Tongue::*;
    let a = |jaw, gap, lift, wide, forward, tongue| Aim { jaw, gap, lift, wide, forward, tongue };
    match shape {
        Shape::Rest => a(0.0, 0.0, 0.0, 0.0, 0.0, Low),
        Shape::Mbp => a(1.0, -0.7, -0.4, 0.0, -0.3, Low),
        Shape::Fv => a(2.5, 3.6, 2.8, 0.5, -0.5, Low),
        Shape::Th => a(5.0, 6.5, 2.2, 0.5, 0.0, Out),
        Shape::Td => a(3.0, 5.5, 2.0, 0.8, 0.0, Up),
        Shape::L => a(6.0, 8.0, 2.2, 0.6, 0.0, Up),
        Shape::S => a(-0.3, 5.0, 2.4, 2.0, 0.0, Low),
        Shape::Sh => a(0.2, 6.5, 2.8, -4.0, 4.5, Low),
        Shape::K => a(4.5, 6.0, 1.8, 0.5, 0.0, Low),
        Shape::R => a(3.0, 5.0, 1.6, -3.0, 2.8, Low),
        Shape::W => a(3.0, 3.2, 0.5, -8.0, 5.5, Low),
        Shape::Aa => a(13.0, 14.5, 2.0, 0.0, 0.0, Low),
        Shape::Ah => a(8.0, 9.5, 2.0, 0.5, 0.0, Low),
        Shape::Eh => a(7.5, 9.5, 2.5, 2.5, -0.5, Low),
        Shape::Ee => a(2.5, 6.5, 2.6, 4.5, -1.0, Low),
        Shape::Oh => a(9.5, 10.0, 1.4, -5.5, 4.5, Low),
        Shape::Oo => a(3.5, 5.0, 1.0, -8.5, 6.0, Low),
    }
}

const MM: f32 = 0.001;

/// How far the lips part and how far the corners move out, in millimetres, for a mix of shapes.
#[cfg(test)]
pub fn opening(mix: &[f32; SHAPES]) -> [f32; 2] {
    let sum = |f: fn(Aim) -> f32| ALL.iter().zip(mix).map(|(s, w)| f(aim(*s)) * w).sum::<f32>();
    [sum(|a| a.gap).max(0.0), sum(|a| a.wide)]
}
/// The jaw turns around a line just in front of the ears, measured from the middle of the lips.
const HINGE: [f32; 2] = [32.0, -100.0];

/// The points that describe a mouth. Found once on the average head.
pub struct Marks {
    controls: Vec<usize>,
    /// (upper, lower) points that touch when the mouth is shut, and how open the mouth is there.
    pub pairs: Vec<(usize, usize, f32)>,
    /// Red part of the lips: upper middle, lower middle.
    outer: [usize; 2],
    pub corners: [usize; 2],
    lower_teeth: Vec<usize>,
    /// Lowest front point of the upper teeth.
    upper_edge: usize,
    tongue: Vec<(usize, f32)>,
}

fn at(shape: &[f32], i: usize) -> Vec3 {
    Vec3::from_slice(&shape[i * 3..])
}

impl Marks {
    pub fn find(model: &HeadModel) -> Option<Self> {
        let t = &model.template;
        let members = |group: &str| -> Vec<usize> {
            model.group(group).iter().enumerate().filter(|(_, w)| **w > 0.5).map(|(i, _)| i).collect()
        };
        let (upper, lower) = (members("upper_lip"), members("lower_lip"));
        let teeth = members("teeth");
        let of_teeth = |group: &str| -> Vec<usize> {
            members(group).into_iter().filter(|i| teeth.contains(i)).collect()
        };
        let (upper_teeth, lower_teeth) =
            (of_teeth("upper_teeth_and_gums"), of_teeth("lower_teeth_and_gums"));
        let tongue = members("tongue");
        let nearest = |list: &[usize], score: &dyn Fn(Vec3) -> f32| {
            list.iter().copied().min_by(|a, b| score(at(t, *a)).total_cmp(&score(at(t, *b))))
        };
        let corner_x = lower.iter().map(|i| at(t, *i).x).fold(0.0, f32::max);
        let mut pairs = Vec::new();
        for step in -4..=4 {
            let x = step as f32 / 5.0 * corner_x;
            let near: Vec<usize> =
                upper.iter().copied().filter(|i| (at(t, *i).x - x).abs() < 2.5 * MM).collect();
            let u = nearest(&near, &|p| p.y)?;
            let p = at(t, u);
            let l = nearest(&lower, &|q| q.distance(p))?;
            // The opening is an arch: widest in the middle, nothing at the corners.
            pairs.push((u, l, (1.0 - (step as f32 / 5.0).powi(2)).sqrt()));
        }
        let corner = |side: f32| nearest(&lower, &|p| -p.x * side);
        let front = |list: &[usize]| -> Vec<usize> {
            list.iter().copied().filter(|i| at(t, *i).x.abs() < 4.0 * MM).collect()
        };
        let middle = |list: &[usize], up: f32| {
            let strip: Vec<usize> = list.iter().copied().filter(|i| at(t, *i).x.abs() < 1.2 * MM).collect();
            nearest(&strip, &|p| -p.z * 2.0 - p.y * up)
        };
        let back = nearest(&tongue, &|p| p.z)?;
        let tip = nearest(&tongue, &|p| -p.z)?;
        let (z0, z1) = (at(t, back).z, at(t, tip).z);
        let mut marks = Vec::new();
        for along in [0.35, 0.6, 0.8, 1.0] {
            let z = z0 + (z1 - z0) * along;
            marks.push((nearest(&tongue, &|p| (p.z - z).abs() + p.x.abs() - 0.5 * p.y)?, along));
        }
        let some = lower_teeth.len().div_ceil(14).max(1);
        Some(Marks {
            controls: (0..model.expression_names.len())
                .filter(|i| {
                    let n = &model.expression_names[*i];
                    n.starts_with("lower_face") || n.starts_with("tongue")
                })
                .collect(),
            outer: [middle(&upper, 0.0)?, middle(&lower, 0.0)?],
            corners: [corner(-1.0)?, corner(1.0)?],
            upper_edge: nearest(&front(&upper_teeth), &|p| p.y)?,
            lower_teeth: lower_teeth.into_iter().step_by(some).collect(),
            tongue: marks,
            pairs,
        })
    }

    /// Where the marked points of this face should go: (point, axis, metres to move, importance).
    fn aims(&self, rest: &[f32], shape: Shape) -> Vec<(usize, usize, f32, f32)> {
        let a = aim(shape);
        let middle = self.pairs[self.pairs.len() / 2];
        let lips = (at(rest, middle.0) + at(rest, middle.1)) / 2.0;
        let hinge = Vec3::new(0.0, lips.y + HINGE[0] * MM, lips.z + HINGE[1] * MM);
        let angle = a.jaw / -HINGE[1];
        let jaw = |p: Vec3| {
            let d = p - hinge;
            let (s, c) = angle.sin_cos();
            Vec3::new(0.0, d.y * (c - 1.0) - d.z * s, d.y * s + d.z * (c - 1.0))
        };
        let mut out = Vec::new();
        let mut want = |i: usize, move_by: Vec3, weight: Vec3| {
            for axis in 0..3 {
                if weight[axis] > 0.0 {
                    out.push((i, axis, move_by[axis], weight[axis]));
                }
            }
        };
        for i in &self.lower_teeth {
            want(*i, jaw(at(rest, *i)), Vec3::splat(0.6));
        }
        for (u, l, arch) in &self.pairs {
            let (pu, pl) = (at(rest, *u), at(rest, *l));
            let gap = if a.gap > 0.0 { a.gap * arch } else { a.gap };
            let forward = a.forward * MM * (0.45 + 0.55 * arch);
            let side = a.wide * MM * pu.x / at(rest, self.corners[1]).x.abs();
            let mut lower = Vec3::new(side, pu.y + (a.lift * arch - gap) * MM - pl.y, forward);
            let mut upper = Vec3::new(side, a.lift * arch * MM, forward);
            if a.gap <= 0.0 {
                // Closing: both lips meet half way, one right above the other.
                let meet = (pu + pl) / 2.0;
                upper = Vec3::new(0.0, meet.y - a.gap / 2.0 * -MM - pu.y, meet.z - pu.z + forward);
                lower = Vec3::new(pu.x - pl.x, meet.y - a.gap / 2.0 * MM - pl.y, meet.z - pl.z + forward);
                if shape == Shape::Rest {
                    continue;
                }
            } else if shape == Shape::Fv && *arch > 0.7 {
                // The lower lip rests against the edge of the upper teeth.
                let edge = at(rest, self.upper_edge);
                lower.y = edge.y - pl.y - 0.3 * MM;
                lower.z = (edge.z + 1.5 * MM - pl.z) * *arch;
            }
            want(*u, upper, Vec3::new(0.3, 1.5, 0.8));
            want(*l, lower, Vec3::new(0.3, 1.5, 0.8));
        }
        for (i, side) in self.corners.iter().zip([-1.0, 1.0]) {
            let down = if a.gap > 0.0 { -0.28 * a.jaw } else { 0.0 };
            want(*i, Vec3::new(side * a.wide, down, 0.45 * a.forward - 0.35 * a.wide.max(0.0)) * MM,
                 Vec3::new(1.5, 0.6, 0.6));
        }
        for i in self.outer {
            want(i, Vec3::new(0.0, 0.0, a.forward) * MM, Vec3::new(0.0, 0.0, 1.0));
        }
        let edge = at(rest, self.upper_edge);
        for (i, along) in &self.tongue {
            let p = at(rest, *i);
            // An open mouth shows a tongue that lies flat behind the lower teeth.
            let low = jaw(p) - Vec3::new(0.0, 1.0 + 0.35 * a.jaw.max(0.0), 1.0 + 0.2 * a.jaw.max(0.0)) * MM;
            let goal = match a.tongue {
                Tongue::Low => low,
                Tongue::Up if *along == 1.0 => edge + Vec3::new(0.0, 2.5, -5.0) * MM - p,
                Tongue::Out if *along == 1.0 => edge + Vec3::new(0.0, -2.0, 3.5) * MM - p,
                Tongue::Up => low + Vec3::new(0.0, (*along * 6.0 + low.y / -MM * 0.5) * MM, 0.0) * 0.8,
                Tongue::Out => low + Vec3::new(0.0, 0.5, 8.0) * *along * MM,
            };
            want(*i, goal, Vec3::splat(if *along == 1.0 { 0.8 } else { 0.4 }));
        }
        out
    }

    /// The movement of every point of this face, for every mouth shape.
    pub fn solve(&self, model: &HeadModel, rest: &[f32]) -> Vec<Vec<f32>> {
        let mut shapes = Vec::with_capacity(SHAPES);
        for shape in ALL {
            if shape == Shape::Rest {
                shapes.push(vec![0.0; model.points * 3]);
                continue;
            }
            let n = self.controls.len();
            let mut left = vec![0.0f64; n * n];
            let mut right = vec![0.0f64; n];
            for (i, axis, goal, weight) in self.aims(rest, shape) {
                // In millimetres, so the pull towards "no change" has a clear size.
                let row: Vec<f64> = self
                    .controls
                    .iter()
                    .map(|c| (model.control_at(*c, i * 3 + axis) * weight / MM) as f64)
                    .collect();
                let goal = (goal * weight / MM) as f64;
                for a in 0..n {
                    right[a] += row[a] * goal;
                    for b in 0..=a {
                        left[a * n + b] += row[a] * row[b];
                    }
                }
            }
            for a in 0..n {
                left[a * n + a] += 0.12;
            }
            let found = solve_symmetric(&mut left, right);
            let mut values = vec![0.0; model.expression_names.len()];
            for (c, v) in self.controls.iter().zip(found) {
                values[*c] = v as f32;
            }
            shapes.push(model.expression_offsets(&values));
        }
        shapes
    }
}

/// Solves left * x = right (Cholesky; only the lower half of `left` is used).
fn solve_symmetric(left: &mut [f64], mut right: Vec<f64>) -> Vec<f64> {
    let n = right.len();
    for j in 0..n {
        for k in 0..j {
            let f = left[j * n + k];
            for i in j..n {
                left[i * n + j] -= left[i * n + k] * f;
            }
        }
        let d = left[j * n + j].sqrt();
        for i in j..n {
            left[i * n + j] /= d;
        }
    }
    for i in 0..n {
        for k in 0..i {
            right[i] -= left[i * n + k] * right[k];
        }
        right[i] /= left[i * n + i];
    }
    for i in (0..n).rev() {
        for k in i + 1..n {
            right[i] -= left[k * n + i] * right[k];
        }
        right[i] /= left[i * n + i];
    }
    right
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::npz::Npz;
    use std::path::Path;

    /// Every shape on the average head and on each head made from photos.
    #[test]
    fn mouths_do_what_they_should() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let model = HeadModel::load(&root.join("models/v4_0/gnm_head.npz")).unwrap();
        let marks = Marks::find(&model).unwrap();
        let mut heads = vec![("average".to_string(), model.template.clone())];
        for folder in std::fs::read_dir(root.join("output")).into_iter().flatten().flatten() {
            let file = folder.path().join("head_numbers.npz");
            let Ok(z) = Npz::open(&file, &[]) else { continue };
            let name = folder.file_name().to_string_lossy().to_string();
            let mut rest = model.template.clone();
            let mut joints = model.template_joints.clone();
            model.add_identity(&mut rest, &mut joints, &z.floats("identity").unwrap());
            model.add_expression(&mut rest, &z.floats("expression").unwrap());
            heads.push((name, rest));
        }
        for (name, rest) in heads {
            let start = std::time::Instant::now();
            let shapes = marks.solve(&model, &rest);
            println!("{name}: solved in {} ms", start.elapsed().as_millis());
            for (shape, offsets) in ALL.iter().zip(&shapes) {
                let now: Vec<f32> = rest.iter().zip(offsets).map(|(a, b)| a + b).collect();
                let gaps: Vec<f32> = marks.pairs.iter().map(|(u, l, _)| (at(&now, *u).y - at(&now, *l).y) / MM).collect();
                let wide = |s: &[f32]| (at(s, marks.corners[1]).x - at(s, marks.corners[0]).x) / MM;
                let teeth = marks.lower_teeth.iter().map(|i| (at(&now, *i).y - at(&rest, *i).y) / MM).fold(0.0, f32::min);
                let far = offsets.chunks_exact(3).map(|d| Vec3::from_slice(d).length() / MM).fold(0.0, f32::max);
                println!(
                    "  {shape:?}: gap {:.1} (wanted {:.1}), corners {:+.1} ({:+.1}), jaw {:.1} ({:.1}), forward {:+.1} ({:+.1}), furthest {far:.0} mm",
                    gaps[4], aim(*shape).gap, (wide(&now) - wide(&rest)) / 2.0, aim(*shape).wide, -teeth, aim(*shape).jaw,
                    (at(&now, marks.outer[0]).z - at(&rest, marks.outer[0]).z) / MM, aim(*shape).forward,
                );
                if *shape == Shape::Mbp {
                    println!("    lip gaps along the mouth: {gaps:.1?}");
                    assert!(gaps.iter().all(|g| *g < 0.3), "{name}: the lips do not close: {gaps:?}");
                }
                assert!(far < 30.0, "{name} {shape:?} moves too far");
            }
        }
    }
}

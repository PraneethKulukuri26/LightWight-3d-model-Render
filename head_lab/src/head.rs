//! The GNM head model: turns identity, expression and pose numbers into a shape.
//! Follows the formulas in GNM's own gnm_common.py.

use crate::npz::Npz;
use glam::{Mat3, Quat, Vec3};
use std::collections::HashMap;
use std::path::Path;

pub const JOINTS: usize = 4; // neck, head, left eye, right eye
pub const NECK: usize = 0;
pub const HEAD: usize = 1;
pub const LEFT_EYE: usize = 2;
pub const RIGHT_EYE: usize = 3;

pub struct Expression {
    pub name: String,
    pub offsets: Vec<f32>,
}

pub struct HeadModel {
    pub points: usize,
    pub template: Vec<f32>,
    pub template_joints: Vec<Vec3>,
    identity_basis: Vec<f32>,
    joint_basis: Vec<f32>,
    expression_basis: Vec<f32>,
    pub identity_names: Vec<String>,
    pub expression_names: Vec<String>,
    parents: Vec<i32>,
    skinning: Vec<f32>,
    correctives: Vec<f32>,
    joint_regressor: Vec<f32>,
    pub triangles: Vec<[u32; 3]>,
    groups: HashMap<String, Vec<f32>>,
    pub expressions: Vec<Expression>,
    /// Closes both eyes without moving the rest of the face.
    pub blink: Vec<f32>,
    /// Lifts the eyebrows only.
    pub brows: Vec<f32>,
}

fn add_scaled(out: &mut [f32], basis: &[f32], amount: f32) {
    for (o, b) in out.iter_mut().zip(basis) {
        *o += amount * b;
    }
}

impl HeadModel {
    pub fn load(path: &Path) -> Result<Self, String> {
        let z = Npz::open(
            path,
            &[
                "template_vertex_positions", "template_joint_positions", "vertex_identity_basis",
                "joint_identity_basis", "expression_basis", "identity_names", "expression_names",
                "joint_parent_indices", "skinning_weights", "pose_correctives_regressor",
                "joint_regressor", "triangles", "vertex_group_names", "vertex_groups",
            ],
        )?;
        let points = z.shape("template_vertex_positions")?[0];
        let joints = z.floats("template_joint_positions")?;
        if joints.len() != JOINTS * 3 {
            return Err("this is not the GNM head model".into());
        }
        let group_values = z.floats("vertex_groups")?;
        let mut model = HeadModel {
            points,
            template: z.floats("template_vertex_positions")?,
            template_joints: joints.chunks_exact(3).map(Vec3::from_slice).collect(),
            identity_basis: z.floats("vertex_identity_basis")?,
            joint_basis: z.floats("joint_identity_basis")?,
            expression_basis: z.floats("expression_basis")?,
            identity_names: z.strings("identity_names")?,
            expression_names: z.strings("expression_names")?,
            parents: z.ints("joint_parent_indices")?,
            skinning: z.floats("skinning_weights")?,
            correctives: z.floats("pose_correctives_regressor")?,
            joint_regressor: z.floats("joint_regressor")?,
            triangles: z
                .ints("triangles")?
                .chunks_exact(3)
                .map(|t| [t[0] as u32, t[1] as u32, t[2] as u32])
                .collect(),
            groups: z
                .strings("vertex_group_names")?
                .into_iter()
                .zip(group_values.chunks_exact(points).map(<[f32]>::to_vec))
                .collect(),
            expressions: Vec::new(),
            blink: Vec::new(),
            brows: Vec::new(),
        };
        let saved = Npz::from_bytes(include_bytes!("../assets/expressions.npz"))?;
        let names = String::from_utf8_lossy(saved.bytes("names")?).to_string();
        let count = model.expression_names.len();
        let mut eyes_only = vec![0.0; count];
        let mut brows = vec![0.0; count];
        for (name, values) in names.lines().zip(saved.floats("values")?.chunks_exact(count)) {
            let offsets = model.expression_offsets(values);
            if name.starts_with("wink") {
                for (i, control) in model.expression_names.iter().enumerate() {
                    if control.contains("eye_region") {
                        eyes_only[i] += values[i];
                    }
                }
            }
            if name == "surprise" {
                for (i, control) in model.expression_names.iter().enumerate() {
                    if control.contains("eye_region") {
                        brows[i] = values[i];
                    }
                }
            }
            model.expressions.push(Expression { name: name.into(), offsets });
        }
        model.blink = model.expression_offsets(&eyes_only);
        model.brows = model.expression_offsets(&brows);
        Ok(model)
    }

    pub fn group(&self, name: &str) -> &[f32] {
        self.groups.get(name).map_or(&[], Vec::as_slice)
    }

    /// Triangles without the clear front of the eyes, which would hide the iris.
    pub fn visible_triangles(&self) -> Vec<[u32; 3]> {
        let clear = self.group("eye_exteriors");
        let hidden = |i: &u32| clear.get(*i as usize).is_some_and(|w| *w > 0.0);
        self.triangles.iter().filter(|t| !t.iter().any(hidden)).copied().collect()
    }

    /// How much one expression control moves one number of the shape.
    pub fn control_at(&self, control: usize, number: usize) -> f32 {
        self.expression_basis[control * self.points * 3 + number]
    }

    pub fn expression_offsets(&self, values: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0; self.points * 3];
        self.add_expression(&mut out, values);
        out
    }

    pub fn add_expression(&self, out: &mut [f32], values: &[f32]) {
        let size = self.points * 3;
        for (basis, v) in self.expression_basis.chunks_exact(size).zip(values) {
            if *v != 0.0 {
                add_scaled(out, basis, *v);
            }
        }
    }

    /// Adds an identity to a shape and to its joints.
    pub fn add_identity(&self, shape: &mut [f32], joints: &mut [Vec3], values: &[f32]) {
        let size = self.points * 3;
        for (i, v) in values.iter().enumerate().filter(|(_, v)| **v != 0.0) {
            add_scaled(shape, &self.identity_basis[i * size..(i + 1) * size], *v);
            for (j, joint) in joints.iter_mut().enumerate() {
                *joint += Vec3::from_slice(&self.joint_basis[(i * JOINTS + j) * 3..]) * *v;
            }
        }
    }

    /// Estimates where the joints are in a finished shape.
    pub fn joints_of(&self, shape: &[f32]) -> Vec<Vec3> {
        self.joint_regressor
            .chunks_exact(self.points)
            .map(|w| w.iter().zip(shape.chunks_exact(3)).map(|(w, p)| Vec3::from_slice(p) * *w).sum())
            .collect()
    }

    /// Turns the joints. `turns` are axis-angle, `extra` is added to the resting shape.
    /// `spin` receives each point's own rotation.
    pub fn pose(
        &self, shape: &[f32], extra: &[Vec3], joints: &[Vec3], turns: &[Vec3; JOINTS],
        out: &mut [Vec3], spin: &mut [Mat3],
    ) {
        let local = turns.map(|t| Mat3::from_quat(Quat::from_scaled_axis(t)));
        let mut corrected;
        let mut shape = shape;
        if turns.iter().any(|t| *t != Vec3::ZERO) {
            corrected = shape.to_vec();
            for (j, m) in local.iter().enumerate() {
                for row in 0..3 {
                    for col in 0..3 {
                        let amount = m.col(col)[row] - if row == col { 1.0 } else { 0.0 };
                        let start = (j * 9 + row * 3 + col) * self.points * 3;
                        add_scaled(
                            &mut corrected, &self.correctives[start..start + self.points * 3], amount,
                        );
                    }
                }
            }
            shape = &corrected;
        }
        let mut rotation = [Mat3::IDENTITY; JOINTS];
        let mut place = [Vec3::ZERO; JOINTS];
        for j in 0..JOINTS {
            if self.parents[j] < 0 {
                (rotation[j], place[j]) = (local[j], joints[j]);
            } else {
                let p = self.parents[j] as usize;
                rotation[j] = rotation[p] * local[j];
                place[j] = rotation[p] * (joints[j] - joints[p]) + place[p];
            }
        }
        let shift: [Vec3; JOINTS] = std::array::from_fn(|j| place[j] - rotation[j] * joints[j]);
        for i in 0..self.points {
            let mut m = Mat3::ZERO;
            let mut t = Vec3::ZERO;
            for j in 0..JOINTS {
                let w = self.skinning[j * self.points + i];
                if w != 0.0 {
                    m += rotation[j] * w;
                    t += shift[j] * w;
                }
            }
            spin[i] = m;
            out[i] = m * (Vec3::from_slice(&shape[i * 3..]) + extra[i]) + t;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
    }

    #[test]
    fn matches_gnm() {
        let model = HeadModel::load(&root().join("models/v4_0/gnm_head.npz")).unwrap();
        let z = Npz::open(&root().join("head_lab/tests/gnm_reference.npz"), &[]).unwrap();
        let (ids, exs) = (z.floats("identity").unwrap(), z.floats("expression").unwrap());
        let (rots, want) = (z.floats("rotations").unwrap(), z.floats("vertices").unwrap());
        for n in 0..3 {
            let mut shape = model.template.clone();
            let mut joints = model.template_joints.clone();
            model.add_identity(&mut shape, &mut joints, &ids[n * 253..(n + 1) * 253]);
            // The joints can also be found from the finished shape.
            for (a, b) in joints.iter().zip(model.joints_of(&shape)) {
                assert!(a.distance(b) < 0.002, "joint {a} {b}");
            }
            model.add_expression(&mut shape, &exs[n * 383..(n + 1) * 383]);
            let turns = std::array::from_fn(|j| Vec3::from_slice(&rots[(n * 4 + j) * 3..]));
            let mut out = vec![Vec3::ZERO; model.points];
            let mut spin = vec![Mat3::IDENTITY; model.points];
            let extra = vec![Vec3::ZERO; model.points];
            model.pose(&shape, &extra, &joints, &turns, &mut out, &mut spin);
            let size = model.points * 3;
            let worst = out
                .iter()
                .zip(want[n * size..(n + 1) * size].chunks_exact(3))
                .map(|(a, b)| a.distance(Vec3::from_slice(b)))
                .fold(0.0, f32::max);
            println!("head {n}: largest difference from GNM {:.5} mm", worst * 1000.0);
            assert!(worst < 1e-5);
        }
    }
}

//! Everything about the thing on screen: its shape, movement, sculpting and paint.

use crate::head::{HEAD, HeadModel, JOINTS, LEFT_EYE, NECK, RIGHT_EYE};
use crate::mesh::{self, Mesh, Part, Picture};
use crate::mouth::{Marks, SHAPES, Shape};
use crate::npz::Npz;
use crate::view::FLOATS;
use glam::{Mat3, Vec3};
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

/// The parts that only exist for a GNM head.
pub struct Live {
    pub model: Rc<HeadModel>,
    base: Vec<f32>,
    base_joints: Vec<Vec3>,
    /// This person's own identity and expression numbers, when they are known.
    pub own_identity: Vec<f32>,
    own_expression: Vec<f32>,
    pub known_person: bool,
    /// 0 = average person, 1 = this person, 2 = caricature.
    pub likeness: f32,
    pub own_look: f32,
    pub identity: Vec<f32>,
    pub fine: Vec<f32>,
    /// Strength of each named expression, and where it is heading.
    pub weights: Vec<f32>,
    pub goals: Vec<f32>,
    pub blink: f32,
    /// How much of each mouth shape speech uses now, and how much it raises the eyebrows.
    pub mouth: [f32; SHAPES],
    pub brows: f32,
    /// Small head movements while speaking: yaw and pitch (radians).
    pub sway: [f32; 2],
    marks: Option<Marks>,
    /// The mouth shapes for this face; empty until speech needs them.
    mouth_offsets: Vec<Vec<f32>>,
    /// Yaw, pitch and tilt of the head, then yaw and pitch of the eyes (radians).
    pub turn: [f32; 5],
    pub turn_goal: [f32; 5],
    neutral: Vec<f32>,
    joints: Vec<Vec3>,
    fine_offsets: Vec<f32>,
    identity_changed: bool,
    fine_changed: bool,
    eye_points: Vec<usize>,
    /// Points inside the mouth, and how far behind the lips they are (mm).
    inside: Vec<(usize, f32)>,
}

impl Live {
    pub fn identity_changed(&mut self) {
        self.identity_changed = true;
    }

    pub fn fine_changed(&mut self) {
        self.fine_changed = true;
    }

    /// The resting face changed, so the mouth shapes must be worked out again.
    pub fn rest_changed(&mut self) {
        self.mouth_offsets.clear();
    }

    fn rest_shape(&mut self) -> Vec<f32> {
        if self.identity_changed {
            self.neutral.clone_from(&self.base);
            self.joints.clone_from(&self.base_joints);
            let total: Vec<f32> = self
                .identity
                .iter()
                .zip(&self.own_identity)
                .map(|(extra, own)| extra + own * self.likeness)
                .collect();
            self.model.add_identity(&mut self.neutral, &mut self.joints, &total);
            self.identity_changed = false;
            self.mouth_offsets.clear();
        }
        if self.fine_changed {
            self.fine_offsets = self.model.expression_offsets(&self.fine);
            self.fine_changed = false;
        }
        // Mouth shapes start from this person's own resting face.
        let speaking = self.mouth.iter().sum::<f32>().min(1.0);
        if speaking > 0.0 && self.mouth_offsets.is_empty() && let Some(marks) = &self.marks {
            let mut rest = self.neutral.clone();
            rest.iter_mut().zip(&self.own_expression).for_each(|(s, o)| *s += o * self.own_look);
            self.mouth_offsets = marks.solve(&self.model, &rest);
        }
        // A full smile would fight the words, and nothing may keep the lips open on M, B and P.
        let room = (1.0 - 0.65 * speaking - 0.35 * self.mouth[Shape::Mbp as usize]).max(0.0);
        let mut shape = self.neutral.clone();
        let mut add = |offsets: &[f32], amount: f32| {
            if amount.abs() > 1e-4 {
                shape.iter_mut().zip(offsets).for_each(|(s, o)| *s += o * amount);
            }
        };
        add(&self.fine_offsets, 1.0);
        add(&self.own_expression, self.own_look);
        for (e, w) in self.model.expressions.iter().zip(&self.weights) {
            add(&e.offsets, *w * room);
        }
        // Eyes that are already winking or squinting need less closing.
        let closed = |name: &str| {
            let i = self.model.expressions.iter().position(|e| e.name == name);
            i.map_or(0.0, |i| self.weights[i])
        };
        let closed = closed("wink left").max(closed("wink right")).clamp(0.0, 1.0);
        add(&self.model.blink, self.blink * (1.0 - closed));
        for (offsets, w) in self.mouth_offsets.iter().zip(&self.mouth) {
            add(offsets, *w);
        }
        add(&self.model.brows, self.brows);
        shape
    }

    fn joint_turns(&self) -> [Vec3; JOINTS] {
        let [yaw, pitch, tilt, look_x, look_y] = self.turn;
        let mut turns = [Vec3::ZERO; JOINTS];
        let whole = Vec3::new(pitch + self.sway[1], yaw + self.sway[0], tilt);
        turns[NECK] = whole * 0.35;
        turns[HEAD] = whole * 0.65;
        turns[LEFT_EYE] = Vec3::new(look_y, look_x, 0.0);
        turns[RIGHT_EYE] = turns[LEFT_EYE];
        turns
    }
}

pub struct Scene {
    pub name: String,
    pub mesh: Mesh,
    pub live: Option<Live>,
    plain_colors: Vec<[f32; 3]>,
    pub sculpt: Vec<Vec3>,
    pub paint: Vec<[f32; 4]>,
    target: Vec<Vec3>,
    pub shown: Vec<Vec3>,
    speed: Vec<Vec3>,
    spin: Vec<Mat3>,
    weld: Vec<u32>,
    welded: usize,
    neighbours: Option<Vec<Vec<u32>>>,
    softness: Vec<f32>,
    pub center: Vec3,
    pub radius: f32,
    pub jelly: f32,
    wobble: bool,
    pub changed: bool,
    undo: Vec<(Vec<Vec3>, Vec<[f32; 4]>)>,
}

const SKIN: [f32; 3] = [0.80, 0.62, 0.52];

impl Scene {
    pub fn open(path: &Path, model: Option<&Rc<HeadModel>>) -> Result<Self, String> {
        let mut mesh = Mesh::open(path)?;
        let name = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let mut live = None;
        let mut plain_colors = mesh.colors.clone();
        if let Some(model) = model.filter(|m| m.points == mesh.points.len()) {
            let folder = path.parent().unwrap_or(Path::new("."));
            let numbers = folder.join("head_numbers.npz");
            // Only files made from a photo sit next to that person's numbers.
            let numbers = (name.starts_with("head") && numbers.exists())
                .then(|| Npz::open(&numbers, &[]))
                .transpose()?;
            live = Some(make_live(model, &mut mesh, numbers.as_ref(), folder)?);
            plain_colors = head_colors(model);
            mesh.triangles = model.visible_triangles();
            let picture = (!mesh.pictures.is_empty()).then_some(0);
            mesh.parts = vec![Part { first: 0, count: mesh.triangles.len(), picture }];
        } else if mesh.colors.iter().all(|c| *c == mesh.colors[0]) {
            plain_colors.fill(SKIN);
        }
        Ok(Self::new(name, mesh, live, plain_colors))
    }

    fn new(name: String, mesh: Mesh, live: Option<Live>, plain_colors: Vec<[f32; 3]>) -> Self {
        let n = mesh.points.len();
        let low = mesh.points.iter().fold(Vec3::MAX, |a, p| a.min(*p));
        let high = mesh.points.iter().fold(Vec3::MIN, |a, p| a.max(*p));
        let radius = ((high - low).length() / 2.0).max(1e-6);
        // Points in the same place share one normal, so seams stay smooth.
        let mut places = HashMap::new();
        let grid = 1e5 / radius;
        let weld: Vec<u32> = mesh
            .points
            .iter()
            .map(|p| {
                let next = places.len() as u32;
                *places.entry((*p * grid).round().as_ivec3()).or_insert(next)
            })
            .collect();
        let center = (low + high) / 2.0;
        // The far ends of the shape are the softest, like ears, nose and chin.
        let softness =
            mesh.points.iter().map(|p| (p.distance(center) / radius).clamp(0.0, 1.0)).collect();
        Scene {
            name, live, plain_colors, center, radius, softness,
            sculpt: vec![Vec3::ZERO; n],
            paint: vec![[0.0; 4]; n],
            target: mesh.points.clone(),
            shown: mesh.points.clone(),
            speed: vec![Vec3::ZERO; n],
            spin: vec![Mat3::IDENTITY; n],
            welded: places.len(),
            weld,
            neighbours: None,
            jelly: 0.0,
            wobble: false,
            changed: true,
            undo: Vec::new(),
            mesh,
        }
    }

    /// Moves everything forward in time. Returns true while something is moving.
    pub fn step(&mut self, dt: f32) -> bool {
        let mut moving = false;
        if let Some(live) = &mut self.live {
            let ease = 1.0 - (-dt * 11.0).exp();
            let pairs = live.weights.iter_mut().zip(&live.goals);
            for (now, goal) in pairs.chain(live.turn.iter_mut().zip(&live.turn_goal)) {
                if (*goal - *now).abs() > 1e-3 {
                    *now += (*goal - *now) * ease;
                    moving = true;
                } else if *now != *goal {
                    *now = *goal;
                    moving = true;
                }
            }
        }
        if moving || self.changed {
            self.changed = false;
            moving = true;
            if let Some(live) = &mut self.live {
                let shape = live.rest_shape();
                let turns = live.joint_turns();
                let (model, joints) = (live.model.clone(), live.joints.clone());
                model.pose(&shape, &self.sculpt, &joints, &turns, &mut self.target, &mut self.spin);
            } else {
                for ((t, p), s) in self.target.iter_mut().zip(&self.mesh.points).zip(&self.sculpt) {
                    *t = *p + *s;
                }
            }
        }
        let jelly = if self.jelly > 0.0 { self.jelly } else { 0.35 };
        if self.jelly > 0.0 || self.wobble {
            moving |= self.wobble_step(dt, jelly);
        } else if moving {
            self.shown.copy_from_slice(&self.target);
        }
        moving
    }

    /// Each point hangs on a spring; softer points swing more slowly.
    fn wobble_step(&mut self, dt: f32, jelly: f32) -> bool {
        let steps = 4;
        let dt = dt.min(1.0 / 20.0) / steps as f32;
        let mut largest = 0.0f32;
        for i in 0..self.shown.len() {
            let beats = (9.0 - 7.0 * jelly) * (1.0 - 0.45 * self.softness[i]);
            let pull = (std::f32::consts::TAU * beats).powi(2);
            let drag = 2.0 * (0.30 - 0.18 * jelly) * pull.sqrt();
            let (mut p, mut v) = (self.shown[i], self.speed[i]);
            for _ in 0..steps {
                v += ((self.target[i] - p) * pull - v * drag) * dt;
                p += v * dt;
            }
            largest = largest.max(p.distance_squared(self.target[i])).max(v.length_squared() * 1e-3);
            (self.shown[i], self.speed[i]) = (p, v);
        }
        if largest.sqrt() < self.radius * 1e-4 {
            self.shown.copy_from_slice(&self.target);
            self.speed.fill(Vec3::ZERO);
            self.wobble = false;
            return false;
        }
        true
    }

    /// The numbers the graphics card needs for every point.
    pub fn fill_points(&self, plain: bool, out: &mut Vec<f32>) {
        let mut sums = vec![Vec3::ZERO; self.welded];
        for t in &self.mesh.triangles {
            let [a, b, c] = t.map(|i| self.shown[i as usize]);
            let n = (b - a).cross(c - a);
            t.iter().for_each(|i| sums[self.weld[*i as usize] as usize] += n);
        }
        sums.iter_mut().for_each(|n| *n = n.normalize_or_zero());
        let eye_photo = self.eye_photo();
        out.clear();
        out.reserve(self.shown.len() * FLOATS);
        for i in 0..self.shown.len() {
            out.extend(self.shown[i].to_array());
            out.extend(sums[self.weld[i] as usize].to_array());
            out.extend(if plain { self.plain_colors[i] } else { self.mesh.colors[i] });
            out.extend(self.mesh.uv[i]);
            out.push(self.mesh.picture_weight[i]);
            out.extend(self.paint[i]);
        }
        // Less light reaches the back of the mouth; more when it is wide open.
        if let Some(live) = &self.live && let Some(marks) = &live.marks {
            let (upper, lower, _) = marks.pairs[marks.pairs.len() / 2];
            let open = self.shown[upper].distance(self.shown[lower]) * 1000.0;
            for (i, depth) in &live.inside {
                let light = (-(depth + 1.0).max(0.0) / (9.0 + 0.9 * open)).exp();
                out[i * FLOATS + 6..i * FLOATS + 9].iter_mut().for_each(|c| *c *= light);
            }
        }
        if let (Some(live), true) = (&self.live, self.mesh.photo) {
            live.eye_points.iter().for_each(|i| out[i * FLOATS + 11] *= eye_photo);
        }
    }

    /// The photo only shows the eyes looking straight, so it fades when they turn.
    fn eye_photo(&self) -> f32 {
        let Some(live) = &self.live else { return 1.0 };
        let turned = live.turn[3].hypot(live.turn[4]);
        1.0 - ((turned - 0.05) / 0.12).clamp(0.0, 1.0)
    }

    /// The finished colour of each point, for saving.
    pub fn final_colors(&self) -> Vec<[f32; 3]> {
        let mut picture_of = vec![None; self.shown.len()];
        for part in &self.mesh.parts {
            for t in &self.mesh.triangles[part.first..part.first + part.count] {
                t.iter().for_each(|i| picture_of[*i as usize] = part.picture);
            }
        }
        (0..self.shown.len())
            .map(|i| {
                let base = self.mesh.colors[i];
                let w = self.mesh.picture_weight[i];
                let t = picture_of[i].map_or([1.0; 3], |p: usize| self.mesh.pictures[p].sample(self.mesh.uv[i]));
                let [r, g, b, a] = self.paint[i];
                std::array::from_fn(|k| {
                    let c = if self.mesh.photo {
                        base[k] * (1.0 - w) + t[k] * w
                    } else {
                        base[k] * (1.0 - w + w * t[k])
                    };
                    c * (1.0 - a) + [r, g, b][k] * a
                })
            })
            .collect()
    }

    // ---- hands-on tools ----

    /// How strongly a brush at `at` holds each point; also its mirror image if wanted.
    pub fn grip(&self, at: Vec3, size: f32, mirror: bool) -> Vec<(u32, f32, bool)> {
        let other = Vec3::new(2.0 * self.center.x - at.x, at.y, at.z);
        let strength = |d: f32| if d < size { (1.0 - (d / size).powi(2)).powi(2) } else { 0.0 };
        let mut out = Vec::new();
        for (i, p) in self.shown.iter().enumerate() {
            let w = strength(p.distance(at));
            if w > 0.0 {
                out.push((i as u32, w, false));
            }
            let w = if mirror { strength(p.distance(other)) } else { 0.0 };
            if w > 0.0 {
                out.push((i as u32, w, true));
            }
        }
        out
    }

    /// Moves held points from where they were when the drag began.
    pub fn pull(&mut self, grip: &[(u32, f32, bool)], start: &[Vec3], by: Vec3) {
        for (i, _, _) in grip {
            self.sculpt[*i as usize] = start[*i as usize];
        }
        for (i, w, mirrored) in grip {
            let by = if *mirrored { Vec3::new(-by.x, by.y, by.z) } else { by };
            self.sculpt[*i as usize] += self.spin[*i as usize].transpose() * (by * *w);
        }
        self.changed = true;
    }

    /// Lets go: the shape springs back to how it was before the drag.
    pub fn spring_back(&mut self, start: &[Vec3]) {
        self.sculpt.copy_from_slice(start);
        self.wobble = true;
        self.changed = true;
    }

    pub fn puff(&mut self, grip: &[(u32, f32, bool)], amount: f32) {
        let mut sums = vec![Vec3::ZERO; self.welded];
        for t in &self.mesh.triangles {
            let [a, b, c] = t.map(|i| self.shown[i as usize]);
            t.iter().for_each(|i| sums[self.weld[*i as usize] as usize] += (b - a).cross(c - a));
        }
        for (i, w, _) in grip {
            let i = *i as usize;
            let n = sums[self.weld[i] as usize].normalize_or_zero();
            self.sculpt[i] += self.spin[i].transpose() * n * (*w * amount);
        }
        self.changed = true;
    }

    pub fn smooth(&mut self, grip: &[(u32, f32, bool)], amount: f32) {
        if self.neighbours.is_none() {
            let mut lists = vec![Vec::new(); self.welded];
            for t in &self.mesh.triangles {
                for k in 0..3 {
                    let (a, b) = (self.weld[t[k] as usize], t[(k + 1) % 3]);
                    lists[a as usize].push(b);
                    lists[a as usize].push(t[(k + 2) % 3]);
                }
            }
            self.neighbours = Some(lists);
        }
        let lists = self.neighbours.as_ref().unwrap();
        for (i, w, _) in grip {
            let i = *i as usize;
            let near = &lists[self.weld[i] as usize];
            if near.is_empty() {
                continue;
            }
            let middle = near.iter().map(|j| self.target[*j as usize]).sum::<Vec3>() / near.len() as f32;
            let by = (middle - self.target[i]) * (w * amount).min(1.0);
            self.sculpt[i] += self.spin[i].transpose() * by;
        }
        self.changed = true;
    }

    /// Flicks the surface so it wobbles.
    pub fn poke(&mut self, grip: &[(u32, f32, bool)], by: Vec3) {
        for (i, w, mirrored) in grip {
            let by = if *mirrored { Vec3::new(-by.x, by.y, by.z) } else { by };
            self.speed[*i as usize] += by * *w;
        }
        self.wobble = true;
    }

    pub fn paint(&mut self, grip: &[(u32, f32, bool)], color: [f32; 3], amount: f32, erase: bool) {
        for (i, w, _) in grip {
            let p = &mut self.paint[*i as usize];
            let add = (w.sqrt() * amount).min(1.0);
            if erase {
                p[3] *= 1.0 - add;
                continue;
            }
            let total = p[3] + add * (1.0 - p[3]);
            let mix = if total > 0.0 { add / total } else { 0.0 };
            (0..3).for_each(|k| p[k] += (color[k] - p[k]) * mix);
            p[3] = total;
        }
    }

    pub fn remember(&mut self) {
        let size = self.shown.len() * 28;
        while self.undo.len() * size > 200_000_000 || self.undo.len() >= 40 {
            self.undo.remove(0);
        }
        self.undo.push((self.sculpt.clone(), self.paint.clone()));
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn undo(&mut self) {
        if let Some((sculpt, paint)) = self.undo.pop() {
            (self.sculpt, self.paint) = (sculpt, paint);
            self.changed = true;
        }
    }

    pub fn hit(&self, from: Vec3, along: Vec3) -> Option<Vec3> {
        mesh::hit(&self.shown, &self.mesh.triangles, from, along)
    }
}

fn make_live(
    model: &Rc<HeadModel>, mesh: &mut Mesh, numbers: Option<&Npz>, folder: &Path,
) -> Result<Live, String> {
    let (ids, exs) = (model.identity_names.len(), model.expression_names.len());
    let mut live = Live {
        model: model.clone(),
        base: Vec::new(),
        base_joints: Vec::new(),
        own_identity: vec![0.0; ids],
        own_expression: vec![0.0; model.points * 3],
        known_person: numbers.is_some(),
        likeness: 1.0,
        own_look: 1.0,
        identity: vec![0.0; ids],
        fine: vec![0.0; exs],
        weights: vec![0.0; model.expressions.len()],
        goals: vec![0.0; model.expressions.len()],
        blink: 0.0,
        mouth: [0.0; SHAPES],
        brows: 0.0,
        sway: [0.0; 2],
        marks: Marks::find(model),
        mouth_offsets: Vec::new(),
        turn: [0.0; 5],
        turn_goal: [0.0; 5],
        neutral: Vec::new(),
        joints: Vec::new(),
        fine_offsets: vec![0.0; model.points * 3],
        identity_changed: true,
        fine_changed: false,
        eye_points: members(model.group("eyes")).collect(),
        inside: Vec::new(),
    };
    if let Some((upper, ..)) = live.marks.as_ref().map(|m| m.pairs[m.pairs.len() / 2]) {
        let front = model.template[upper * 3 + 2];
        for group in ["mouth_sock", "teeth", "gums", "tongue"] {
            live.inside.extend(
                members(model.group(group)).map(|i| (i, (front - model.template[i * 3 + 2]) * 1000.0)),
            );
        }
        live.inside.sort_by_key(|p| p.0);
        live.inside.dedup_by_key(|p| p.0);
    }
    let Some(numbers) = numbers else {
        // A finished head without numbers: use its shape as the starting point.
        live.base = mesh.points.iter().flat_map(|p| p.to_array()).collect();
        live.base_joints = model.joints_of(&live.base);
        return Ok(live);
    };
    live.base = model.template.clone();
    live.base_joints = model.template_joints.clone();
    live.own_identity = numbers.floats("identity")?;
    let expression = numbers.floats("expression")?;
    if live.own_identity.len() != ids || expression.len() != exs {
        return Err("head_numbers.npz does not fit this GNM model".into());
    }
    live.own_expression = model.expression_offsets(&expression);
    if numbers.has("photo_place") && folder.join("photo.jpg").exists() {
        mesh.pictures = vec![Picture::open(&folder.join("photo.jpg"))?];
        mesh.uv = numbers.floats("photo_place")?.chunks_exact(2).map(|c| [c[0], c[1]]).collect();
        mesh.picture_weight = numbers.floats("photo_weight")?;
        if mesh.uv.len() != model.points || mesh.picture_weight.len() != model.points {
            return Err("head_numbers.npz does not fit this head".into());
        }
        mesh.photo = true;
        // With one photo, the parts it cannot show are made a little darker, to match
        // its shaded edges. Heads from several photos already have colour all around.
        if !numbers.has("whole_head") {
            mesh.colors.iter_mut().flatten().for_each(|c| *c *= 0.72);
        }
        // The photo cannot show the inside of the mouth or the edges of the eyes.
        let plain = head_colors(model);
        for group in ["mouth_sock", "teeth", "gums", "tongue"] {
            for i in members(model.group(group)) {
                mesh.picture_weight[i] = 0.0;
                mesh.colors[i] = plain[i];
            }
        }
        for i in members(model.group("eyes")) {
            mesh.colors[i] = plain[i];
        }
    }
    Ok(live)
}

fn members(weights: &[f32]) -> impl Iterator<Item = usize> + '_ {
    weights.iter().enumerate().filter(|(_, w)| **w > 0.5).map(|(i, _)| i)
}

fn head_colors(model: &HeadModel) -> Vec<[f32; 3]> {
    let mut colors = vec![SKIN; model.points];
    for (group, color) in [
        ("upper_lip", [0.72, 0.42, 0.38]), ("lower_lip", [0.72, 0.42, 0.38]),
        ("mouth_sock", [0.38, 0.12, 0.12]), ("gums", [0.75, 0.38, 0.38]),
        ("teeth", [0.94, 0.91, 0.84]), ("tongue", [0.76, 0.36, 0.37]),
        ("eye_interiors", [0.95, 0.94, 0.92]), ("irises", [0.30, 0.18, 0.10]),
        ("pupils", [0.03, 0.03, 0.03]),
    ] {
        members(model.group(group)).for_each(|i| colors[i] = color);
    }
    colors
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube() -> Scene {
        let points: Vec<Vec3> = (0..8)
            .map(|i| Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32))
            .collect();
        let triangles = vec![[4, 5, 6], [5, 7, 6], [0, 2, 1], [1, 2, 3]];
        let n = points.len();
        let mesh = Mesh {
            points, triangles,
            colors: vec![[0.5; 3]; n], uv: vec![[0.0; 2]; n], picture_weight: vec![0.0; n],
            parts: vec![Part { first: 0, count: 4, picture: None }],
            ..Default::default()
        };
        Scene::new("cube".into(), mesh, None, vec![[0.5; 3]; n])
    }

    #[test]
    fn pulling_undo_and_spring_back() {
        let mut s = cube();
        let start = s.sculpt.clone();
        s.remember();
        let grip = s.grip(Vec3::new(1.0, 1.0, 1.0), 0.5, false);
        assert_eq!(grip.len(), 1);
        s.pull(&grip, &start, Vec3::new(0.0, 0.0, 0.4));
        s.step(0.02);
        assert!((s.shown[7].z - 1.4).abs() < 1e-5);
        s.undo();
        s.step(0.02);
        assert!((s.shown[7].z - 1.0).abs() < 1e-5);

        s.pull(&grip, &start, Vec3::new(0.0, 0.0, 0.4));
        s.step(0.02);
        s.spring_back(&start);
        s.step(0.02);
        assert!(s.shown[7].z > 1.05, "it should swing back, not jump");
        let frames = (0..2000).take_while(|_| s.step(1.0 / 60.0)).count();
        assert!(frames < 600, "the wobble must settle, took {frames} frames");
        assert!((s.shown[7].z - 1.0).abs() < 1e-5);
    }

    #[test]
    fn mirror_and_strong_jelly_stay_stable() {
        let mut s = cube();
        let start = s.sculpt.clone();
        let grip = s.grip(Vec3::new(1.0, 1.0, 1.0), 0.5, true);
        s.pull(&grip, &start, Vec3::new(0.3, 0.0, 0.0));
        s.step(0.02);
        assert!((s.shown[7].x - 1.3).abs() < 1e-5 && (s.shown[6].x + 0.3).abs() < 1e-5);
        for jelly in [0.01, 0.5, 1.0] {
            s.jelly = jelly;
            s.poke(&grip, Vec3::splat(5.0));
            for _ in 0..3000 {
                s.step(0.05); // a slow computer: 20 pictures a second
            }
            assert!((s.shown[7].x - 1.3).abs() < 1e-3, "jelly {jelly}: {}", s.shown[7]);
        }
    }

    #[test]
    fn paint_covers_and_erases() {
        let mut s = cube();
        let grip = s.grip(Vec3::ONE, 0.5, false);
        s.paint(&grip, [1.0, 0.0, 0.0], 1.0, false);
        assert_eq!(s.final_colors()[7], [1.0, 0.0, 0.0]);
        s.paint(&grip, [0.0; 3], 1.0, true);
        assert_eq!(s.final_colors()[7], [0.5; 3]);
    }
}

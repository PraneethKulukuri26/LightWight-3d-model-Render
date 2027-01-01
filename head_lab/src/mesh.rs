//! Loads and saves .glb files, and finds what the mouse is pointing at.

use glam::{Mat4, Vec3};
use std::path::Path;

pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Picture {
    pub fn open(path: &Path) -> Result<Self, String> {
        let image = image::open(path).map_err(|e| format!("{}: {e}", path.display()))?.into_rgba8();
        Ok(Picture { width: image.width(), height: image.height(), rgba: image.into_raw() })
    }

    pub fn sample(&self, uv: [f32; 2]) -> [f32; 3] {
        let place = |v: f32, n: u32| ((v - v.floor()) * n as f32).clamp(0.0, n as f32 - 1.0) as usize;
        let i = (place(uv[1], self.height) * self.width as usize + place(uv[0], self.width)) * 4;
        std::array::from_fn(|k| self.rgba[i + k] as f32 / 255.0)
    }
}

/// A run of triangles that share one picture.
pub struct Part {
    pub first: usize,
    pub count: usize,
    pub picture: Option<usize>,
}

#[derive(Default)]
pub struct Mesh {
    pub points: Vec<Vec3>,
    pub colors: Vec<[f32; 3]>,
    pub uv: Vec<[f32; 2]>,
    /// How much of the picture shows at each point.
    pub picture_weight: Vec<f32>,
    pub triangles: Vec<[u32; 3]>,
    pub parts: Vec<Part>,
    pub pictures: Vec<Picture>,
    /// True when the picture replaces the colour (a photo), false when it tints it.
    pub photo: bool,
}

fn to_display(linear: f32) -> f32 {
    linear.clamp(0.0, 1.0).powf(1.0 / 2.2)
}

impl Mesh {
    pub fn open(path: &Path) -> Result<Self, String> {
        let (file, buffers, images) =
            gltf::import(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut mesh = Mesh::default();
        for image in images {
            use gltf::image::Format;
            let step = match image.format {
                Format::R8 => 1,
                Format::R8G8 => 2,
                Format::R8G8B8 => 3,
                Format::R8G8B8A8 => 4,
                _ => 0, // 16-bit pictures are shown plain white
            };
            let size = (image.width * image.height) as usize;
            let rgba = if step == 0 {
                vec![255; size * 4]
            } else {
                image
                    .pixels
                    .chunks_exact(step)
                    .flat_map(|p| if step < 3 { [p[0], p[0], p[0], 255] } else { [p[0], p[1], p[2], 255] })
                    .collect()
            };
            mesh.pictures.push(Picture { width: image.width, height: image.height, rgba });
        }
        let scene = file.default_scene().or_else(|| file.scenes().next());
        let mut todo: Vec<(gltf::Node, Mat4)> =
            scene.iter().flat_map(|s| s.nodes()).map(|n| (n, Mat4::IDENTITY)).collect();
        while let Some((node, above)) = todo.pop() {
            let place = above * Mat4::from_cols_array_2d(&node.transform().matrix());
            todo.extend(node.children().map(|c| (c, place)));
            for primitive in node.mesh().iter().flat_map(|m| m.primitives()) {
                if primitive.mode() != gltf::mesh::Mode::Triangles {
                    continue;
                }
                let reader = primitive.reader(|b| buffers.get(b.index()).map(|d| &d[..]));
                let Some(positions) = reader.read_positions() else { continue };
                let start = mesh.points.len() as u32;
                mesh.points.extend(positions.map(|p| place.transform_point3(p.into())));
                let count = mesh.points.len() - start as usize;
                let paint = primitive.material().pbr_metallic_roughness();
                let tint = paint.base_color_factor();
                match reader.read_colors(0) {
                    Some(c) => mesh.colors.extend(
                        c.into_rgb_f32().map(|c| std::array::from_fn(|k| c[k] * to_display(tint[k]))),
                    ),
                    None => mesh.colors.extend(
                        std::iter::repeat_n(std::array::from_fn(|k| to_display(tint[k])), count),
                    ),
                }
                let texture = paint.base_color_texture();
                let set = texture.as_ref().map_or(0, |t| t.tex_coord());
                let picture = match reader.read_tex_coords(set) {
                    Some(uv) if texture.is_some() => {
                        mesh.uv.extend(uv.into_f32());
                        texture.map(|t| t.texture().source().index())
                    }
                    _ => None,
                };
                mesh.uv.resize(mesh.points.len(), [0.0; 2]);
                mesh.colors.resize(mesh.points.len(), [0.8; 3]);
                mesh.picture_weight.resize(mesh.points.len(), if picture.is_some() { 1.0 } else { 0.0 });
                let indices: Vec<u32> = match reader.read_indices() {
                    Some(i) => i.into_u32().collect(),
                    None => (0..count as u32).collect(),
                };
                let first = mesh.triangles.len();
                mesh.triangles.extend(
                    indices
                        .chunks_exact(3)
                        .filter(|t| t.iter().all(|i| (*i as usize) < count))
                        .map(|t| [t[0] + start, t[1] + start, t[2] + start]),
                );
                mesh.parts.push(Part { first, count: mesh.triangles.len() - first, picture });
            }
        }
        if mesh.triangles.is_empty() {
            return Err(format!("{}: there are no triangles to show", path.display()));
        }
        Ok(mesh)
    }
}

/// Writes a .glb with one colour per point.
pub fn save_glb(
    path: &Path, points: &[Vec3], colors: &[[f32; 3]], triangles: &[[u32; 3]],
) -> std::io::Result<()> {
    let mut data = Vec::new();
    let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
    for p in points {
        (low, high) = (low.min(*p), high.max(*p));
        p.to_array().iter().for_each(|v| data.extend(v.to_le_bytes()));
    }
    let color_start = data.len();
    for c in colors {
        data.extend(c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
        data.push(255);
    }
    let index_start = data.len();
    triangles.iter().flatten().for_each(|i| data.extend(i.to_le_bytes()));
    let n = points.len();
    let mut json = format!(
        concat!(
            r#"{{"asset":{{"version":"2.0","generator":"Head Lab"}},"scene":0,"scenes":[{{"nodes":[0]}}],"#,
            r#""nodes":[{{"mesh":0}}],"materials":[{{"pbrMetallicRoughness":{{"metallicFactor":0,"roughnessFactor":0.7}}}}],"#,
            r#""meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"COLOR_0":1}},"indices":2,"material":0}}]}}],"#,
            r#""buffers":[{{"byteLength":{total}}}],"bufferViews":[{{"buffer":0,"byteLength":{cs}}},"#,
            r#"{{"buffer":0,"byteOffset":{cs},"byteLength":{cl}}},{{"buffer":0,"byteOffset":{is},"byteLength":{il}}}],"#,
            r#""accessors":[{{"bufferView":0,"componentType":5126,"count":{n},"type":"VEC3","min":{low:?},"max":{high:?}}},"#,
            r#"{{"bufferView":1,"componentType":5121,"normalized":true,"count":{n},"type":"VEC4"}},"#,
            r#"{{"bufferView":2,"componentType":5125,"count":{ic},"type":"SCALAR"}}]}}"#
        ),
        total = data.len(), cs = color_start, cl = index_start - color_start, is = index_start,
        il = data.len() - index_start, n = n, low = low.to_array(), high = high.to_array(),
        ic = triangles.len() * 3,
    );
    while json.len() % 4 != 0 {
        json.push(' ');
    }
    let mut out = Vec::with_capacity(data.len() + json.len() + 28);
    out.extend(b"glTF");
    out.extend(2u32.to_le_bytes());
    out.extend(((28 + json.len() + data.len()) as u32).to_le_bytes());
    out.extend((json.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(json.as_bytes());
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(data);
    std::fs::write(path, out)
}

/// The nearest place where a ray meets the mesh.
pub fn hit(points: &[Vec3], triangles: &[[u32; 3]], from: Vec3, along: Vec3) -> Option<Vec3> {
    let mut best = f32::MAX;
    for t in triangles {
        let [a, b, c] = t.map(|i| points[i as usize]);
        let (e1, e2) = (b - a, c - a);
        let p = along.cross(e2);
        let det = e1.dot(p);
        if det.abs() < 1e-14 {
            continue;
        }
        let s = from - a;
        let u = s.dot(p) / det;
        if !(0.0..=1.0).contains(&u) {
            continue;
        }
        let q = s.cross(e1);
        let v = along.dot(q) / det;
        let distance = e2.dot(q) / det;
        if v >= 0.0 && u + v <= 1.0 && distance > 0.0 && distance < best {
            best = distance;
        }
    }
    (best < f32::MAX).then(|| from + along * best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads_again() {
        let points = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::new(1.0, 1.0, 0.5)];
        let colors = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0; 3]];
        let triangles = [[0, 1, 2], [1, 3, 2]];
        let path = std::env::temp_dir().join("head_lab_test.glb");
        save_glb(&path, &points, &colors, &triangles).unwrap();
        let back = Mesh::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(back.points, points);
        assert_eq!(back.triangles, triangles);
        assert_eq!(back.colors, colors);
    }

    #[test]
    fn ray_finds_the_nearest_side() {
        let points = [
            Vec3::new(-1.0, -1.0, 0.0), Vec3::new(1.0, -1.0, 0.0), Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(-1.0, -1.0, 1.0), Vec3::new(1.0, -1.0, 1.0), Vec3::new(0.0, 1.0, 1.0),
        ];
        let triangles = [[0, 1, 2], [3, 4, 5]];
        let found = hit(&points, &triangles, Vec3::new(0.0, 0.0, 5.0), Vec3::NEG_Z).unwrap();
        assert!((found.z - 1.0).abs() < 1e-5);
        assert!(hit(&points, &triangles, Vec3::new(5.0, 0.0, 5.0), Vec3::NEG_Z).is_none());
    }
}

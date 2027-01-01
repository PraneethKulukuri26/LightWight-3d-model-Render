//! Draws the mesh with OpenGL inside the app window.

use crate::mesh::{Part, Picture};
use eframe::glow::{self, HasContext};
use glam::{Mat4, Vec3};

const VERTEX: &str = r#"#version 330 core
layout(location=0) in vec3 a_pos; layout(location=1) in vec3 a_nrm; layout(location=2) in vec3 a_col;
layout(location=3) in vec3 a_tex; layout(location=4) in vec4 a_paint;
uniform mat4 u_view; uniform mat4 u_proj;
out vec3 v_nrm; out vec3 v_col; out vec3 v_tex; out vec4 v_paint; out vec3 v_eye;
void main() {
  vec4 p = u_view * vec4(a_pos, 1.0);
  v_eye = p.xyz; v_nrm = mat3(u_view) * a_nrm; v_col = a_col; v_tex = a_tex; v_paint = a_paint;
  gl_Position = u_proj * p;
}"#;

const FRAGMENT: &str = r#"#version 330 core
in vec3 v_nrm; in vec3 v_col; in vec3 v_tex; in vec4 v_paint; in vec3 v_eye;
uniform sampler2D u_picture; uniform int u_look; uniform bool u_photo; uniform bool u_lines;
uniform vec3 u_light; uniform float u_ambient; uniform float u_gloss;
out vec4 color;
void main() {
  if (u_lines) { color = vec4(0.05, 0.08, 0.12, 0.55); return; }
  vec3 n = normalize(v_nrm), e = normalize(-v_eye);
  if (dot(n, e) < 0.0) n = -n;
  vec3 base = v_col;
  if (u_look == 0) {
    vec3 t = texture(u_picture, v_tex.xy).rgb;
    base = u_photo ? mix(base, t, v_tex.z) : base * mix(vec3(1.0), t, v_tex.z);
  }
  if (u_look == 3) base = n * 0.5 + 0.5;
  base = mix(base, v_paint.rgb, v_paint.a);
  vec3 l = normalize(u_light);
  float key = max(dot(n, l), 0.0);
  float fill = max(dot(n, normalize(vec3(-l.x, 0.2, 0.6))), 0.0);
  float sky = 0.5 + 0.5 * n.y;
  float shade = u_ambient * (0.8 + 0.2 * sky) + (1.0 - u_ambient) * (0.85 * key + 0.25 * fill);
  float shine = u_gloss * pow(max(dot(n, normalize(l + e)), 0.0), 40.0);
  float rim = u_gloss * 0.25 * pow(1.0 - max(dot(n, e), 0.0), 4.0);
  color = vec4(base * shade * 1.06 + shine + rim, 1.0);
}"#;

pub const FLOATS: usize = 16;

pub struct Style {
    pub look: i32,
    pub photo: bool,
    pub wire: bool,
    pub light: Vec3,
    pub ambient: f32,
    pub gloss: f32,
}

pub struct Renderer {
    program: glow::Program,
    vao: glow::VertexArray,
    points: glow::Buffer,
    indices: glow::Buffer,
    pictures: Vec<glow::Texture>,
    blank: glow::Texture,
    parts: Vec<(i32, i32, Option<usize>)>,
}

fn as_bytes<T: Copy>(data: &[T]) -> &[u8] {
    // Sound: only used with f32 and [u32; 3], which have no padding.
    unsafe { std::slice::from_raw_parts(data.as_ptr().cast(), std::mem::size_of_val(data)) }
}

unsafe fn upload(gl: &glow::Context, picture: &Picture) -> glow::Texture {
    unsafe {
        let t = gl.create_texture().expect("no memory for a picture");
        gl.bind_texture(glow::TEXTURE_2D, Some(t));
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        gl.tex_image_2d(
            glow::TEXTURE_2D, 0, glow::RGBA8 as i32, picture.width as i32, picture.height as i32, 0,
            glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(&picture.rgba)),
        );
        gl.generate_mipmap(glow::TEXTURE_2D);
        for (key, value) in [
            (glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR), (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
            (glow::TEXTURE_WRAP_S, glow::REPEAT), (glow::TEXTURE_WRAP_T, glow::REPEAT),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, key, value as i32);
        }
        t
    }
}

impl Renderer {
    pub fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let program = gl.create_program()?;
            for (kind, source) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, FRAGMENT)] {
                let shader = gl.create_shader(kind)?;
                gl.shader_source(shader, source);
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    return Err(gl.get_shader_info_log(shader));
                }
                gl.attach_shader(program, shader);
            }
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                return Err(gl.get_program_info_log(program));
            }
            let (vao, points, indices) =
                (gl.create_vertex_array()?, gl.create_buffer()?, gl.create_buffer()?);
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(points));
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(indices));
            let mut start = 0;
            for (i, size) in [3, 3, 3, 3, 4].into_iter().enumerate() {
                gl.enable_vertex_attrib_array(i as u32);
                gl.vertex_attrib_pointer_f32(
                    i as u32, size, glow::FLOAT, false, FLOATS as i32 * 4, start * 4,
                );
                start += size;
            }
            gl.bind_vertex_array(None);
            let blank = upload(gl, &Picture { width: 1, height: 1, rgba: vec![255; 4] });
            Ok(Renderer { program, vao, points, indices, pictures: vec![], blank, parts: vec![] })
        }
    }

    pub fn set_mesh(
        &mut self, gl: &glow::Context, triangles: &[[u32; 3]], parts: &[Part], pictures: &[Picture],
    ) {
        unsafe {
            for old in self.pictures.drain(..) {
                gl.delete_texture(old);
            }
            self.pictures = pictures.iter().map(|p| upload(gl, p)).collect();
            gl.bind_vertex_array(Some(self.vao));
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.indices));
            gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, as_bytes(triangles), glow::STATIC_DRAW);
            gl.bind_vertex_array(None);
        }
        self.parts = parts
            .iter()
            .map(|p| (p.first as i32 * 3, p.count as i32 * 3, p.picture))
            .collect();
    }

    pub fn set_points(&mut self, gl: &glow::Context, data: &[f32]) {
        unsafe {
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.points));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, as_bytes(data), glow::STREAM_DRAW);
        }
    }

    pub fn draw(&self, gl: &glow::Context, view: Mat4, projection: Mat4, style: &Style) {
        unsafe {
            gl.enable(glow::DEPTH_TEST);
            gl.depth_mask(true);
            gl.depth_func(glow::LEQUAL);
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::BLEND);
            gl.clear_depth_f32(1.0);
            gl.clear(glow::DEPTH_BUFFER_BIT);
            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.vao));
            gl.active_texture(glow::TEXTURE0);
            let at = |name: &str| gl.get_uniform_location(self.program, name);
            gl.uniform_matrix_4_f32_slice(at("u_view").as_ref(), false, &view.to_cols_array());
            gl.uniform_matrix_4_f32_slice(at("u_proj").as_ref(), false, &projection.to_cols_array());
            gl.uniform_3_f32(at("u_light").as_ref(), style.light.x, style.light.y, style.light.z);
            gl.uniform_1_f32(at("u_ambient").as_ref(), style.ambient);
            gl.uniform_1_f32(at("u_gloss").as_ref(), style.gloss);
            gl.uniform_1_i32(at("u_look").as_ref(), style.look);
            gl.uniform_1_i32(at("u_photo").as_ref(), style.photo as i32);
            gl.uniform_1_i32(at("u_picture").as_ref(), 0);
            gl.uniform_1_i32(at("u_lines").as_ref(), 0);
            if style.wire {
                gl.enable(glow::POLYGON_OFFSET_FILL);
                gl.polygon_offset(1.0, 1.0);
            }
            self.draw_parts(gl);
            if style.wire {
                gl.disable(glow::POLYGON_OFFSET_FILL);
                gl.uniform_1_i32(at("u_lines").as_ref(), 1);
                gl.enable(glow::BLEND);
                gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                gl.polygon_mode(glow::FRONT_AND_BACK, glow::LINE);
                self.draw_parts(gl);
                gl.polygon_mode(glow::FRONT_AND_BACK, glow::FILL);
            }
            gl.disable(glow::DEPTH_TEST);
            gl.bind_vertex_array(None);
        }
    }

    unsafe fn draw_parts(&self, gl: &glow::Context) {
        for (first, count, picture) in &self.parts {
            let t = picture.and_then(|p| self.pictures.get(p)).unwrap_or(&self.blank);
            unsafe {
                gl.bind_texture(glow::TEXTURE_2D, Some(*t));
                gl.draw_elements(glow::TRIANGLES, *count, glow::UNSIGNED_INT, first * 4);
            }
        }
    }
}

//! Head Lab: a small 3D playground for GNM heads and any other .glb file.
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod head;
mod listen;
mod mesh;
mod mouth;
mod npz;
mod scene;
mod speech;
mod talk;
mod script;
mod view;
mod voice;

use eframe::egui::{self, Color32, RichText};
use eframe::{egui_glow, glow};
use glam::{Mat4, Vec3};
use scene::Scene;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Look,
    Pull,
    Puff,
    Dent,
    Smooth,
    Poke,
    Paint,
    Erase,
}

const TOOLS: [(Tool, &str, &str); 8] = [
    (Tool::Look, "Look", "Drag to turn the view"),
    (Tool::Pull, "Pull", "Drag the surface like clay"),
    (Tool::Puff, "Puff", "Hold to blow the surface out"),
    (Tool::Dent, "Dent", "Hold to press the surface in"),
    (Tool::Smooth, "Smooth", "Hold to smooth the surface"),
    (Tool::Poke, "Poke", "Click to make it wobble"),
    (Tool::Paint, "Paint", "Drag to paint"),
    (Tool::Erase, "Erase", "Drag to remove paint"),
];

/// Sound files that can make the head speak.
const SOUNDS: [&str; 9] = ["wav", "mp3", "m4a", "aac", "wma", "flac", "ogg", "opus", "mp4"];

const LOOKS: [&str; 4] = ["Photo", "Skin", "Clay", "Rainbow"];

struct Camera {
    yaw: f32,
    pitch: f32,
    distance: f32,
    target: Vec3,
}

impl Camera {
    fn for_scene(s: &Scene) -> Self {
        Camera { yaw: 0.0, pitch: 0.05, distance: s.radius * 4.1, target: s.center }
    }

    fn eye(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        self.target + Vec3::new(sy * cp, sp, cy * cp) * self.distance
    }

    fn matrices(&self, aspect: f32, radius: f32) -> (Mat4, Mat4) {
        let near = (self.distance - radius * 3.0).max(self.distance * 0.02);
        let far = self.distance + radius * 6.0;
        (
            Mat4::look_at_rh(self.eye(), self.target, Vec3::Y),
            Mat4::perspective_rh_gl(28f32.to_radians(), aspect, near, far),
        )
    }
}

/// What is happening while the mouse button is down.
struct Drag {
    grip: Vec<(u32, f32, bool)>,
    start: Vec<Vec3>,
    from: Vec3,
    facing: Vec3,
}

struct HeadLab {
    gl: Arc<glow::Context>,
    renderer: Arc<Mutex<view::Renderer>>,
    model: Option<Rc<head::HeadModel>>,
    scene: Option<Scene>,
    library: Vec<PathBuf>,
    message: String,
    camera: Camera,
    tool: Tool,
    brush: f32,
    strength: f32,
    mirror: bool,
    bounce: bool,
    color: [u8; 3],
    drag: Option<Drag>,
    look: usize,
    wire: bool,
    light: f32,
    ambient: f32,
    gloss: f32,
    spin: bool,
    follow: bool,
    alive: bool,
    chatter: bool,
    next_blink: f32,
    next_sound: f32,
    clock: f32,
    last: Instant,
    filter: String,
    points: Vec<f32>,
    dirty: bool,
    random: u64,
    save_picture: Option<PathBuf>,
    view_area: egui::Rect,
    talk: talk::Talk,
    script: Option<script::Script>,
    work: f32,
}

impl HeadLab {
    fn new(cc: &eframe::CreationContext, home: Option<PathBuf>, file: Option<PathBuf>,
           script: Option<script::Script>) -> Result<Self, String> {
        let gl = cc.gl.clone().ok_or("this computer has no OpenGL")?;
        let renderer = Arc::new(Mutex::new(view::Renderer::new(&gl)?));
        cc.egui_ctx.set_theme(egui::Theme::Dark); // also on a computer in light mode
        cc.egui_ctx.all_styles_mut(|s| {
            s.spacing.item_spacing = egui::vec2(6.0, 6.0);
            s.spacing.slider_width = 130.0;
        });
        let mut message = String::new();
        let model = home.as_ref().and_then(|h| {
            head::HeadModel::load(&h.join("models/v4_0/gnm_head.npz"))
                .map_err(|e| message = format!("Faces cannot move: {e}"))
                .ok()
                .map(Rc::new)
        });
        if home.is_none() {
            message = "GNM's model data was not found, so faces cannot move. Viewing and sculpting still work.".into();
        }
        let library = home.as_deref().map(|h| find_models(&[h.join("output"), h.join("examples")])).unwrap_or_default();
        let first = file.or_else(|| library.first().cloned());
        let mut app = HeadLab {
            gl, renderer, model, scene: None, library, message,
            camera: Camera { yaw: 0.0, pitch: 0.0, distance: 1.0, target: Vec3::ZERO },
            tool: Tool::Look, brush: 0.16, strength: 0.5, mirror: false, bounce: false,
            color: [217, 38, 51], drag: None, look: 0, wire: false, light: 0.45, ambient: 0.35,
            gloss: 0.12, spin: false, follow: false, alive: false, chatter: false, next_blink: 1.0,
            next_sound: 0.0, clock: 0.0, last: Instant::now(), filter: String::new(),
            points: Vec::new(), dirty: true, save_picture: None,
            random: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.as_nanos() as u64 | 1),
            view_area: egui::Rect::NOTHING, talk: talk::Talk::new(script.is_some()), script, work: 0.0,
        };
        if let Some(f) = first {
            app.open(&f);
        }
        Ok(app)
    }

    fn open(&mut self, path: &Path) {
        match Scene::open(path, self.model.as_ref()) {
            Ok(scene) => {
                self.camera = Camera::for_scene(&scene);
                let m = &scene.mesh;
                self.renderer.lock().unwrap().set_mesh(&self.gl, &m.triangles, &m.parts, &m.pictures);
                self.ambient = if m.photo { 0.62 } else { 0.35 };
                self.look = 0;
                self.scene = Some(scene);
                self.drag = None;
                self.talk.stop();
                self.dirty = true;
                self.message.clear();
            }
            Err(e) => self.message = format!("Could not open it. {e}"),
        }
    }

    fn random(&mut self) -> f32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        (self.random >> 40) as f32 / (1u64 << 24) as f32
    }

    fn random_person(&mut self) {
        let numbers: Vec<f32> = (0..253)
            .map(|_| {
                let (a, b) = (self.random().max(1e-6), self.random());
                (-2.0 * a.ln()).sqrt() * (std::f32::consts::TAU * b).cos()
            })
            .collect();
        if let Some(live) = self.scene.as_mut().and_then(|s| s.live.as_mut()) {
            for ((slot, name), n) in
                live.identity.iter_mut().zip(&live.model.identity_names).zip(numbers)
            {
                *slot = if name.starts_with("head") { n } else { 0.0 };
            }
            live.likeness = 0.0;
            live.own_look = 0.0;
            live.identity_changed();
            self.changed();
        }
    }

    fn changed(&mut self) {
        if let Some(s) = &mut self.scene {
            s.changed = true;
        }
    }

    // ---- the panel on the left ----

    fn panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.button("Open...").clicked()
                && let Some(p) = rfd::FileDialog::new().add_filter("3D model", &["glb", "gltf"]).pick_file()
            {
                self.open(&p);
            }
            if ui.button("Save 3D...").clicked()
                && let Some(p) = rfd::FileDialog::new()
                    .add_filter("3D model", &["glb"]).set_file_name("my_head.glb").save_file()
            {
                self.save(&p);
            }
            if ui.button("Save picture...").clicked()
                && let Some(p) = rfd::FileDialog::new()
                    .add_filter("Picture", &["png"]).set_file_name("my_head.png").save_file()
            {
                self.save_picture = Some(p);
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
        });
        if !self.library.is_empty() {
            let current = self.scene.as_ref().map_or("Choose a model", |s| &s.name).to_string();
            let mut pick = None;
            egui::ComboBox::from_id_salt("library").selected_text(current).width(268.0).show_ui(ui, |ui| {
                for p in &self.library {
                    if ui.selectable_label(false, label_of(p)).clicked() {
                        pick = Some(p.clone());
                    }
                }
            });
            if let Some(p) = pick {
                self.open(&p);
            }
        }
        ui.separator();
        self.hands_panel(ui);
        if self.scene.as_ref().is_some_and(|s| s.live.is_some()) {
            self.talk_panel(ui);
            self.face_panel(ui);
            self.shape_panel(ui);
        } else if self.scene.is_some() {
            ui.separator();
            ui.label(RichText::new("Expressions and face shape work with GNM heads only.").weak());
        }
        self.look_panel(ui);
    }

    fn hands_panel(&mut self, ui: &mut egui::Ui) {
        ui.strong("Hands-on tools");
        egui::Grid::new("tools").num_columns(4).spacing([6.0, 6.0]).show(ui, |ui| {
            for (i, (tool, name, tip)) in TOOLS.iter().enumerate() {
                let button = egui::Button::selectable(self.tool == *tool, *name).min_size(egui::vec2(62.0, 26.0));
                if ui.add(button).on_hover_text(format!("{tip} (key {})", i + 1)).clicked() {
                    self.tool = *tool;
                }
                if i % 4 == 3 {
                    ui.end_row();
                }
            }
        });
        // Options are greyed out rather than hidden, so nothing jumps around.
        let tool = self.tool;
        ui.add_enabled(
            tool != Tool::Look,
            egui::Slider::new(&mut self.brush, 0.03..=0.7).text("Size").show_value(false),
        );
        ui.add_enabled(
            !matches!(tool, Tool::Look | Tool::Pull),
            egui::Slider::new(&mut self.strength, 0.05..=1.0).text("Strength").show_value(false),
        );
        ui.horizontal(|ui| {
            ui.add_enabled(tool != Tool::Look, egui::Checkbox::new(&mut self.mirror, "Both sides"));
            ui.add_enabled(tool == Tool::Pull, egui::Checkbox::new(&mut self.bounce, "Spring back"));
            ui.add_enabled_ui(tool == Tool::Paint, |ui| ui.color_edit_button_srgb(&mut self.color));
        });
        let Some(scene) = &mut self.scene else { return };
        if ui.add(egui::Slider::new(&mut scene.jelly, 0.0..=1.0).text("Jelly").show_value(false)).changed() {
            scene.changed = true;
        }
        ui.horizontal(|ui| {
            if ui.add_enabled(scene.can_undo(), egui::Button::new("Undo")).clicked() {
                scene.undo();
                self.dirty = true;
            }
            if ui.button("Clear sculpting and paint").clicked() {
                scene.remember();
                scene.sculpt.fill(Vec3::ZERO);
                scene.paint.fill([0.0; 4]);
                scene.changed = true;
            }
        });
    }

    fn talk_panel(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.strong("Speech");
        ui.add(
            egui::TextEdit::multiline(&mut self.talk.text).desired_rows(3).desired_width(268.0)
                .hint_text("Type what he should say"),
        );
        ui.horizontal(|ui| {
            if self.talk.busy() {
                if ui.add(egui::Button::new("Stop").min_size(egui::vec2(62.0, 26.0))).clicked() {
                    self.talk.stop();
                }
            } else if ui.add(egui::Button::new("Speak").min_size(egui::vec2(62.0, 26.0))).clicked() {
                self.chatter = false;
                self.talk.say(ui.ctx());
            }
            if ui.button("Use a recording...").on_hover_text("Any sound file: wav, mp3, m4a...").clicked()
                && let Some(p) = rfd::FileDialog::new().add_filter("Sound", &SOUNDS).pick_file()
            {
                self.chatter = false;
                self.talk.play_recording(&p, ui.ctx());
            }
            if ui.add_enabled(self.talk.can_repeat(), egui::Button::new("Again")).clicked() {
                self.talk.repeat();
            }
        });
        if !self.talk.voices.is_empty() {
            let voices = &self.talk.voices;
            let chosen = voices[self.talk.voice.min(voices.len() - 1)].clone();
            egui::ComboBox::from_id_salt("voice").selected_text(chosen).width(268.0).show_ui(ui, |ui| {
                for (i, name) in self.talk.voices.iter().enumerate() {
                    ui.selectable_value(&mut self.talk.voice, i, name);
                }
            });
        }
        ui.add(egui::Slider::new(&mut self.talk.speed, -6..=6).text("Speed"));
        ui.add(egui::Slider::new(&mut self.talk.size, 0.4..=1.5).text("Mouth movement").fixed_decimals(1));
        if !self.talk.note.is_empty() {
            ui.label(RichText::new(&self.talk.note).color(Color32::from_rgb(240, 190, 90)));
        }
    }

    fn face_panel(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        let Some(scene) = &mut self.scene else { return };
        let Some(live) = &mut scene.live else { return };
        ui.horizontal(|ui| {
            ui.strong("Expression");
            if ui.small_button("Relax").clicked() {
                live.goals.fill(0.0);
                live.fine.fill(0.0);
                live.fine_changed();
                self.chatter = false;
            }
        });
        let count = live.goals.len();
        egui::Grid::new("faces").num_columns(4).spacing([6.0, 6.0]).show(ui, |ui| {
            for i in 0..count {
                let name = short_name(&live.model.expressions[i].name);
                let on = live.goals[i] > 0.01;
                let text = RichText::new(name).size(11.5);
                if ui.add(egui::Button::selectable(on, text).min_size(egui::vec2(62.0, 24.0))).clicked() {
                    self.chatter = false;
                    live.goals.fill(0.0);
                    live.goals[i] = if on { 0.0 } else { 1.0 };
                }
                if i % 4 == 3 {
                    ui.end_row();
                }
            }
        });
        egui::CollapsingHeader::new("Mix expressions").show(ui, |ui| {
            for i in 0..count {
                let name = live.model.expressions[i].name.clone();
                ui.add(egui::Slider::new(&mut live.goals[i], 0.0..=2.0).text(name));
            }
        });
        ui.separator();
        ui.strong("Head and eyes");
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.follow, "Follow mouse");
            ui.checkbox(&mut self.alive, "Blink");
            ui.checkbox(&mut self.chatter, "Chatter");
        });
        let degrees = |ui: &mut egui::Ui, v: &mut f32, limit: f32, name: &str| {
            let mut d = v.to_degrees();
            if ui.add(egui::Slider::new(&mut d, -limit..=limit).text(name).fixed_decimals(0)).changed() {
                *v = d.to_radians();
            }
        };
        ui.add_enabled_ui(!self.follow, |ui| {
            degrees(ui, &mut live.turn_goal[0], 70.0, "Turn");
            degrees(ui, &mut live.turn_goal[1], 40.0, "Nod");
            degrees(ui, &mut live.turn_goal[2], 35.0, "Tilt");
            degrees(ui, &mut live.turn_goal[3], 35.0, "Eyes across");
            degrees(ui, &mut live.turn_goal[4], 25.0, "Eyes up/down");
        });
        if ui.small_button("Face forward").clicked() {
            self.follow = false;
            live.turn_goal = [0.0; 5];
        }
    }

    fn shape_panel(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        let mut surprise = false;
        let Some(scene) = &mut self.scene else { return };
        let Some(live) = &mut scene.live else { return };
        let mut changed = false;
        ui.strong("Face shape");
        ui.horizontal(|ui| {
            surprise = ui.button("Random person").clicked();
            if ui.button(if live.known_person { "Back to photo" } else { "Reset shape" }).clicked() {
                live.identity.fill(0.0);
                (live.likeness, live.own_look) = (1.0, 1.0);
                changed = true;
                self.look = 0;
                self.dirty = true;
            }
        });
        if live.known_person {
            changed |= ui
                .add(egui::Slider::new(&mut live.likeness, -1.0..=2.5).text("Likeness").fixed_decimals(1))
                .on_hover_text("0 is an average person, 1 is the person in the photo, 2 is a caricature")
                .changed();
            if ui.add(egui::Slider::new(&mut live.own_look, 0.0..=1.0).text("Photo's look").fixed_decimals(1))
                .on_hover_text("How much of the expression in the photo is kept")
                .changed()
            {
                live.rest_changed();
                scene.changed = true;
            }
        }
        for i in 0..8 {
            let name = format!("Shape {}", i + 1);
            changed |= ui
                .add(egui::Slider::new(&mut live.identity[i], -4.0..=4.0).text(name).fixed_decimals(1))
                .changed();
        }
        egui::CollapsingHeader::new("All 636 GNM controls").show(ui, |ui| {
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("Filter, for example: tongue"));
            let wanted = self.filter.to_lowercase();
            let model = live.model.clone();
            let names = model.identity_names.iter().map(|n| (true, n)).enumerate();
            let more = model.expression_names.iter().map(|n| (false, n)).enumerate();
            let list: Vec<_> = names.chain(more).filter(|(_, (_, n))| n.contains(&wanted)).collect();
            egui::ScrollArea::vertical().max_height(260.0).show_rows(ui, 20.0, list.len(), |ui, rows| {
                for (i, (shape, name)) in &list[rows] {
                    let slot = if *shape { &mut live.identity[*i] } else { &mut live.fine[*i] };
                    let label = RichText::new(name.as_str()).size(11.0);
                    if ui.add(egui::Slider::new(slot, -4.0..=4.0).text(label).fixed_decimals(1)).changed() {
                        if *shape {
                            changed = true;
                        } else {
                            live.fine_changed();
                            scene.changed = true;
                        }
                    }
                }
            });
        });
        if changed {
            live.identity_changed();
            scene.changed = true;
        }
        if surprise {
            self.random_person();
            self.look = self.look.max(1);
            self.dirty = true;
        }
    }

    fn look_panel(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.strong("Appearance");
        ui.horizontal(|ui| {
            for (i, name) in LOOKS.iter().enumerate() {
                let name = if i == 0 && !self.scene.as_ref().is_some_and(|s| s.mesh.photo) { "File" } else { name };
                if ui.add(egui::Button::selectable(self.look == i, name)).clicked() {
                    self.look = i;
                    self.dirty = true;
                }
            }
        });
        ui.add(egui::Slider::new(&mut self.light, -3.1..=3.1).text("Light direction").show_value(false));
        ui.add(egui::Slider::new(&mut self.ambient, 0.0..=1.0).text("Soft light").show_value(false));
        ui.add(egui::Slider::new(&mut self.gloss, 0.0..=1.0).text("Shine").show_value(false));
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.wire, "Show mesh");
            ui.checkbox(&mut self.spin, "Turntable");
            if ui.button("Reset view").clicked()
                && let Some(s) = &self.scene
            {
                self.camera = Camera::for_scene(s);
            }
        });
    }

    fn save(&mut self, path: &Path) {
        let Some(s) = &self.scene else { return };
        self.message = match mesh::save_glb(path, &s.shown, &s.final_colors(), &s.mesh.triangles) {
            Ok(()) => format!("Saved {}", path.display()),
            Err(e) => format!("Could not save: {e}"),
        };
    }

    // ---- the 3D view ----

    fn ray(&self, at: egui::Pos2) -> (Vec3, Vec3) {
        let r = self.view_area;
        let radius = self.scene.as_ref().map_or(1.0, |s| s.radius);
        let (v, p) = self.camera.matrices(r.aspect_ratio(), radius);
        let x = (at.x - r.left()) / r.width() * 2.0 - 1.0;
        let y = 1.0 - (at.y - r.top()) / r.height() * 2.0;
        let far = (p * v).inverse().project_point3(Vec3::new(x, y, 1.0));
        let eye = self.camera.eye();
        (eye, (far - eye).normalize())
    }

    fn brush_size(&self) -> f32 {
        self.brush * self.scene.as_ref().map_or(1.0, |s| s.radius)
    }

    fn use_mouse(&mut self, response: &egui::Response, ui: &egui::Ui, dt: f32) {
        let (wheel, shift, pressed, down, moved) = ui.input(|i| {
            (i.smooth_scroll_delta.y, i.modifiers.shift, i.pointer.primary_pressed(),
             i.pointer.primary_down(), i.pointer.delta())
        });
        if response.hovered() && wheel != 0.0 {
            self.camera.distance *= (-wheel * 0.0025).exp();
            if let Some(s) = &self.scene {
                self.camera.distance = self.camera.distance.clamp(s.radius * 0.3, s.radius * 40.0);
            }
        }
        let pointer = response.hover_pos().or(response.interact_pointer_pos());
        if pressed && response.contains_pointer() && self.tool != Tool::Look && !shift
            && let Some(at) = pointer
        {
            let (from, along) = self.ray(at);
            let size = self.brush_size();
            let mirror = self.mirror;
            if let Some(s) = &mut self.scene
                && let Some(hit) = s.hit(from, along)
            {
                let grip = s.grip(hit, size, mirror);
                if self.tool == Tool::Poke {
                    s.poke(&grip, along * s.radius * 14.0 * self.strength);
                } else {
                    s.remember();
                }
                self.drag = Some(Drag { grip, start: s.sculpt.clone(), from: hit, facing: along });
            }
        }
        if !down && let Some(drag) = self.drag.take()
            && self.tool == Tool::Pull && self.bounce
            && let Some(s) = &mut self.scene
        {
            s.spring_back(&drag.start);
        }
        if self.drag.is_some() {
            if let Some(at) = response.interact_pointer_pos() {
                self.use_tool(at, dt);
            }
            return;
        }
        let per_pixel = self.camera.distance * 0.5 / response.rect.height().max(1.0);
        let pan = response.dragged_by(egui::PointerButton::Middle)
            || (shift && response.dragged_by(egui::PointerButton::Primary));
        if pan {
            let (sy, cy) = self.camera.yaw.sin_cos();
            let right = Vec3::new(cy, 0.0, -sy);
            self.camera.target += (Vec3::Y * moved.y - right * moved.x) * per_pixel;
        } else if response.dragged() {
            self.camera.yaw -= moved.x * 0.008;
            self.camera.pitch = (self.camera.pitch + moved.y * 0.008).clamp(-1.5, 1.5);
        }
    }

    fn use_tool(&mut self, at: egui::Pos2, dt: f32) {
        let (from, along) = self.ray(at);
        let (size, mirror, power) = (self.brush_size(), self.mirror, self.strength);
        let (Some(s), Some(drag)) = (&mut self.scene, &mut self.drag) else { return };
        if self.tool == Tool::Pull {
            // Move across the plane that faced the viewer where the drag began.
            let steep = along.dot(drag.facing);
            if steep > 0.05 {
                let now = from + along * ((drag.from - from).dot(drag.facing) / steep);
                s.pull(&drag.grip, &drag.start, now - drag.from);
            }
            return;
        }
        let Some(hit) = s.hit(from, along) else { return };
        let grip = s.grip(hit, size, mirror);
        match self.tool {
            Tool::Puff => s.puff(&grip, size * power * dt * 1.5),
            Tool::Dent => s.puff(&grip, -size * power * dt * 1.5),
            Tool::Smooth => s.smooth(&grip, power * dt * 25.0),
            Tool::Paint => s.paint(&grip, self.color.map(|c| c as f32 / 255.0), power * dt * 20.0, false),
            Tool::Erase => s.paint(&grip, [0.0; 3], power * dt * 20.0, true),
            _ => return,
        }
        self.dirty = true;
    }

    /// Things the head does by itself. Returns true while any of them is on.
    fn act(&mut self, pointer: Option<egui::Pos2>, dt: f32) -> bool {
        self.clock += dt;
        if self.spin {
            self.camera.yaw += dt * 0.6;
        }
        let (clock, area, camera_yaw) = (self.clock, self.view_area, self.camera.yaw);
        let new_sound = self.chatter && clock > self.next_sound;
        let (pick, size, gap) = (self.random(), self.random(), self.random());
        let moment = self.talk.step(dt);
        let talking = self.talk.busy();
        let Some(live) = self.scene.as_mut().and_then(|s| s.live.as_mut()) else { return self.spin };
        let was_talking = live.mouth.iter().any(|w| *w != 0.0) || live.sway != [0.0; 2];
        let holding = self.script.as_ref().is_some_and(|s| s.holding);
        if let Some(m) = &moment {
            live.mouth = m.mouth;
            live.brows = 0.3 * m.beat;
            // Nobody keeps the head perfectly still while speaking.
            let t = m.clock;
            live.sway = [
                m.life * (0.022 * (t * 1.3).sin() + 0.014 * (t * 2.9 + 1.0).sin()),
                m.life * (0.012 * (t * 1.9 + 2.0).sin() + 0.035 * m.beat),
            ];
        } else if !holding {
            live.mouth = [0.0; mouth::SHAPES];
            (live.brows, live.sway) = (0.0, [0.0; 2]);
        }
        if self.follow && let Some(at) = pointer {
            let x = ((at.x - area.center().x) / area.height() * 1.6).clamp(-1.3, 1.3);
            let y = ((at.y - area.center().y) / area.height() * 1.4).clamp(-0.8, 0.8);
            let yaw = (camera_yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI + x;
            let head = (yaw * 0.65).clamp(-1.0, 1.0);
            live.turn_goal = [
                head, (y * 0.6).clamp(-0.5, 0.5), 0.0,
                (yaw - head).clamp(-0.5, 0.5), (y * 0.4).clamp(-0.3, 0.3),
            ];
        }
        let before = live.blink;
        live.blink = 0.0;
        if self.alive || moment.is_some() {
            // A blink takes about a fifth of a second.
            let t = (clock - self.next_blink) / 0.2;
            if t > 1.0 {
                self.next_blink = clock + 1.5 + gap * 3.5;
            } else if t > 0.0 {
                live.blink = (1.25 * (std::f32::consts::PI * t).sin()).min(1.1);
            }
        }
        let blinked = live.blink != before;
        if new_sound {
            self.next_sound = clock + 0.09 + gap * 0.12;
            live.goals.fill(0.0);
            let mouths = ["surprise", "pucker", "funneler", "smile wide", "lips roll in", "blow"];
            let mouth = mouths[(pick * mouths.len() as f32) as usize % mouths.len()];
            if let Some(i) = live.model.expressions.iter().position(|e| e.name == mouth) {
                live.goals[i] = 0.25 + 0.75 * size;
            }
        }
        if blinked || moment.is_some() || (was_talking && !holding) {
            self.changed();
        }
        self.spin || self.alive || self.chatter || talking
    }

    fn view(&mut self, ui: &mut egui::Ui, dt: f32) -> bool {
        let (area, response) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        self.view_area = area;
        self.use_mouse(&response, ui, dt);
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let mut busy = self.act(pointer, dt) || self.drag.is_some();
        let Some(scene) = &mut self.scene else {
            ui.painter().text(
                area.center(), egui::Align2::CENTER_CENTER, "Drop a .glb file here",
                egui::FontId::proportional(22.0), Color32::GRAY,
            );
            return false;
        };
        let moved = scene.step(dt);
        if moved || self.dirty {
            scene.fill_points(self.look == 1, &mut self.points);
            if self.look >= 2 {
                for p in self.points.chunks_exact_mut(view::FLOATS) {
                    p[6..9].copy_from_slice(&[0.78, 0.76, 0.73]);
                }
            }
            self.renderer.lock().unwrap().set_points(&self.gl, &self.points);
            self.dirty = false;
        }
        busy |= moved;
        let (v, p) = self.camera.matrices(area.aspect_ratio(), scene.radius);
        let style = view::Style {
            look: self.look as i32, photo: scene.mesh.photo, wire: self.wire,
            light: Vec3::new(self.light.sin(), 0.45, self.light.cos()),
            ambient: self.ambient, gloss: self.gloss,
        };
        let renderer = self.renderer.clone();
        ui.painter().add(egui::PaintCallback {
            rect: area,
            callback: Arc::new(egui_glow::CallbackFn::new(move |_, painter| {
                renderer.lock().unwrap().draw(painter.gl(), v, p, &style);
            })),
        });
        if self.tool != Tool::Look && let Some(at) = response.hover_pos() {
            let pixels = self.brush * scene.radius / self.camera.distance
                / (14f32.to_radians().tan() * 2.0) * area.height();
            ui.painter().circle_stroke(at, pixels, egui::Stroke::new(1.5_f32, Color32::from_white_alpha(170)));
        }
        ui.painter().text(
            area.left_top() + egui::vec2(14.0, 12.0), egui::Align2::LEFT_TOP, &self.message,
            egui::FontId::proportional(14.0), Color32::from_rgb(240, 190, 90),
        );
        let hint = TOOLS.iter().find(|t| t.0 == self.tool).map_or("", |t| t.2);
        let text = format!("{hint}.  Right-drag: turn   Shift-drag: move   Wheel: zoom");
        ui.painter().text(
            area.left_bottom() + egui::vec2(14.0, -12.0), egui::Align2::LEFT_BOTTOM, text,
            egui::FontId::proportional(13.0), Color32::from_gray(170),
        );
        ui.painter().text(
            area.right_bottom() + egui::vec2(-14.0, -12.0), egui::Align2::RIGHT_BOTTOM,
            format!("{} points   {:.1} ms", scene.shown.len(), self.work * 1000.0),
            egui::FontId::proportional(12.0), Color32::from_gray(120),
        );
        busy
    }

    fn keep_screenshot(&mut self, ctx: &egui::Context) {
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        let Some(image) = image else { return };
        let testing = self.script.as_mut().and_then(|s| {
            s.waiting_for_shot = false;
            s.shot.take()
        });
        let (path, image) = match (testing, self.save_picture.take()) {
            (Some(p), _) => (p, (*image).clone()),
            (None, Some(p)) => (p, image.region(&self.view_area, Some(ctx.pixels_per_point()))),
            _ => return,
        };
        let bytes: Vec<u8> = image.pixels.iter().flat_map(|c| [c.r(), c.g(), c.b()]).collect();
        self.message = match image::save_buffer(
            &path, &bytes, image.width() as u32, image.height() as u32, image::ColorType::Rgb8,
        ) {
            Ok(()) => format!("Saved {}", path.display()),
            Err(e) => format!("Could not save: {e}"),
        };
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        let keys = [
            egui::Key::Num1, egui::Key::Num2, egui::Key::Num3, egui::Key::Num4, egui::Key::Num5,
            egui::Key::Num6, egui::Key::Num7, egui::Key::Num8,
        ];
        for (key, (tool, ..)) in keys.iter().zip(TOOLS) {
            if ctx.input(|i| i.key_pressed(*key)) {
                self.tool = tool;
                self.drag = None;
            }
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z))
            && let Some(s) = &mut self.scene
        {
            s.undo();
            self.dirty = true;
        }
    }
}

impl eframe::App for HeadLab {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        if let Some(script) = &mut self.script {
            script.feed(input);
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = Instant::now();
        let mut dt = (now - self.last).as_secs_f32().min(0.1);
        self.last = now;
        if let Some(script) = &self.script {
            // Tests always give the same result, and time stands still while a picture is taken.
            dt = if script.waiting_for_shot { 0.0 } else { 1.0 / 60.0 };
        }
        self.keep_screenshot(ctx);
        let dropped = ctx.input(|i| i.raw.dropped_files.iter().find_map(|f| f.path.clone()));
        if let Some(path) = dropped {
            let kind = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
            if SOUNDS.contains(&kind.as_str()) {
                self.talk.play_recording(&path, ctx);
            } else {
                self.open(&path);
            }
        }
        if let Some(script) = &mut self.script {
            if let Some(text) = script.say.take() {
                self.talk.text = text;
                self.talk.say(ctx);
            }
            if let Some(path) = script.sound.take() {
                self.talk.save_sound(&path);
            }
            if let Some(path) = script.listen.take() {
                self.talk.play_recording(&path, ctx);
            }
        }
        self.keys(ctx);
        egui::SidePanel::left("controls").exact_width(300.0).resizable(false).show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
                ui.add_space(6.0);
                self.panel(ui);
                ui.add_space(10.0);
            });
        });
        let frame = egui::Frame::new().fill(Color32::from_rgb(38, 42, 50));
        let busy = egui::CentralPanel::default().frame(frame).show(ctx, |ui| self.view(ui, dt)).inner;
        self.work += (now.elapsed().as_secs_f32() - self.work) * 0.1;
        // Only keep drawing while something moves, so an idle window costs nothing.
        if busy {
            ctx.request_repaint();
        }
        if let Some((name, amount)) = self.script.as_mut().and_then(|s| s.mouth.take())
            && let Some(live) = self.scene.as_mut().and_then(|s| s.live.as_mut())
        {
            live.mouth = [0.0; mouth::SHAPES];
            if let Some(s) = &mut self.script {
                s.holding = true;
            }
            if let Some(s) = mouth::ALL.iter().find(|s| format!("{s:?}").eq_ignore_ascii_case(&name)) {
                live.mouth[*s as usize] = amount;
            }
            self.changed();
        }
        let mut save = None;
        if let Some(script) = &mut self.script {
            if script.shot.is_some() && script.waiting_for_shot {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            save = script.save.take();
            if script.finished() && save.is_none() {
                println!("script done, {:.2} ms of work per picture", self.work * 1000.0);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ctx.request_repaint();
        }
        if let Some(path) = save {
            self.save(&path);
        }
    }
}

fn short_name(name: &str) -> String {
    let name = match name {
        "compress face" => "squash",
        "stretch face" => "stretch",
        "smile wide" => "big smile",
        "corners down" => "sad",
        "mouth left" => "mouth L",
        "mouth right" => "mouth R",
        "wink left" => "wink L",
        "wink right" => "wink R",
        "lips roll in" => "lips in",
        "tongue center" => "tongue",
        "funneler" => "ooh",
        "platysma" => "neck tense",
        other => other,
    };
    name[..1].to_uppercase() + &name[1..]
}

fn label_of(path: &Path) -> String {
    let name = path.file_stem().unwrap_or_default().to_string_lossy().replace('_', " ");
    match path.parent().and_then(Path::file_name).map(|f| f.to_string_lossy()) {
        Some(folder) if folder != "output" => format!("{}: {name}", folder.replace('_', " ")),
        _ => name,
    }
}

/// Every .glb in these folders; heads made from photos come first.
fn find_models(folders: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut todo = folders.to_vec();
    while let Some(f) = todo.pop() {
        for entry in std::fs::read_dir(f).into_iter().flatten().flatten() {
            let p = entry.path();
            if p.is_dir() {
                todo.push(p);
            } else if p.extension().is_some_and(|e| e == "glb") {
                found.push(p);
            }
        }
    }
    found.sort_by_key(|p| {
        let from_photo = p.with_file_name("head_numbers.npz").exists();
        (!from_photo, !p.ends_with("head_photo_colors.glb"), p.clone())
    });
    found
}

/// The folder that holds GNM's model data: looks upwards from the app.
fn find_home() -> Option<PathBuf> {
    let starts = [std::env::current_exe().ok(), std::env::current_dir().ok()];
    starts.into_iter().flatten().find_map(|s| {
        // A Mac app keeps its files in the Resources folder.
        let places = s.ancestors().flat_map(|a| [a.to_path_buf(), a.join("Resources")]);
        places.into_iter().find(|a| a.join("models/v4_0/gnm_head.npz").exists())
    })
}

fn main() -> eframe::Result {
    let mut file = None;
    let mut script = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--script" {
            match script::Script::parse(&args.next().unwrap_or_default()) {
                Ok(s) => script = Some(s),
                Err(e) => {
                    println!("{e}");
                    std::process::exit(2);
                }
            }
        } else {
            file = Some(PathBuf::from(a));
        }
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(match option_env!("HEADLAB_VERSION") {
                Some(version) => format!("Head Lab {version}"),
                None => "Head Lab".into(),
            })
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([720.0, 480.0])
            .with_drag_and_drop(true),
        depth_buffer: 24,
        multisampling: 4,
        ..Default::default()
    };
    eframe::run_native(
        "Head Lab",
        options,
        Box::new(|cc| Ok(Box::new(HeadLab::new(cc, find_home(), file, script)?))),
    )
}

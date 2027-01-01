//! Plays back mouse and keyboard steps, so the real interface can be tested.
//! Also: say TEXT, listen FILE, sound FILE, mouth SHAPE AMOUNT. Tests make no noise.
//! Example: head-lab --script "move 600 400; down; move 660 380; up; wait 20; shot a.png"

use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2};
use std::collections::VecDeque;
use std::path::PathBuf;

enum Step {
    Move(Pos2),
    Button(PointerButton, bool),
    Wheel(f32),
    Wait(u32),
    Key(Key),
    Drop(PathBuf),
    Shot(PathBuf),
    Save(PathBuf),
    Mouth(String, f32),
    Say(String),
    Listen(PathBuf),
    Sound(PathBuf),
}

pub struct Script {
    steps: VecDeque<Step>,
    at: Pos2,
    pub shot: Option<PathBuf>,
    pub save: Option<PathBuf>,
    /// Holds one mouth shape: its name and how strongly.
    pub mouth: Option<(String, f32)>,
    /// A test is holding a mouth shape.
    pub holding: bool,
    pub say: Option<String>,
    pub listen: Option<PathBuf>,
    /// Writes what he says to a .wav file.
    pub sound: Option<PathBuf>,
    pub waiting_for_shot: bool,
}

impl Script {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut steps = VecDeque::new();
        for line in text.split(';').map(str::trim).filter(|l| !l.is_empty()) {
            let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
            let numbers: Vec<f32> = rest.split_whitespace().filter_map(|n| n.parse().ok()).collect();
            let first = || numbers.first().copied().ok_or(format!("'{line}' needs a number"));
            match word {
                "move" if numbers.len() == 2 => steps.push_back(Step::Move(Pos2::new(numbers[0], numbers[1]))),
                "down" => steps.push_back(Step::Button(PointerButton::Primary, true)),
                "up" => steps.push_back(Step::Button(PointerButton::Primary, false)),
                "click" if numbers.len() == 2 => steps.extend([
                    Step::Move(Pos2::new(numbers[0], numbers[1])),
                    Step::Button(PointerButton::Primary, true),
                    Step::Button(PointerButton::Primary, false),
                ]),
                "wheel" => steps.push_back(Step::Wheel(first()?)),
                "wait" => steps.push_back(Step::Wait(first()? as u32)),
                "key" => steps.push_back(Step::Key(Key::from_name(rest).ok_or("unknown key")?)),
                "drop" => steps.push_back(Step::Drop(rest.into())),
                "shot" => steps.push_back(Step::Shot(rest.into())),
                "mouth" => {
                    let (name, amount) = rest.split_once(' ').unwrap_or((rest, "1"));
                    steps.push_back(Step::Mouth(name.into(), amount.parse().unwrap_or(1.0)));
                }
                "say" => steps.push_back(Step::Say(rest.into())),
                "listen" => steps.push_back(Step::Listen(rest.into())),
                "sound" => steps.push_back(Step::Sound(rest.into())),
                "save" => steps.push_back(Step::Save(rest.into())),
                _ => return Err(format!("cannot understand '{line}'")),
            }
        }
        // Give the window a moment to open and settle first.
        steps.push_front(Step::Wait(5));
        Ok(Script { steps, at: Pos2::ZERO, shot: None, save: None, mouth: None, holding: false, say: None, listen: None, sound: None, waiting_for_shot: false })
    }

    pub fn finished(&self) -> bool {
        self.steps.is_empty() && !self.waiting_for_shot && self.save.is_none()
    }

    /// Adds the next step to this frame's input.
    pub fn feed(&mut self, input: &mut egui::RawInput) {
        // The real mouse must not disturb a test.
        input.events.retain(|e| matches!(e, Event::Screenshot { .. }));
        input.focused = true;
        if self.waiting_for_shot {
            return;
        }
        match self.steps.pop_front() {
            Some(Step::Move(to)) => {
                self.at = to;
                input.events.push(Event::PointerMoved(to));
            }
            Some(Step::Button(button, pressed)) => input.events.push(Event::PointerButton {
                pos: self.at, button, pressed, modifiers: Modifiers::NONE,
            }),
            Some(Step::Wheel(y)) => input.events.push(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line, delta: egui::vec2(0.0, y), modifiers: Modifiers::NONE,
            }),
            Some(Step::Wait(n)) if n > 1 => self.steps.push_front(Step::Wait(n - 1)),
            Some(Step::Key(key)) => input.events.push(Event::Key {
                key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE,
            }),
            Some(Step::Drop(path)) => {
                input.dropped_files.push(egui::DroppedFile { path: Some(path), ..Default::default() })
            }
            Some(Step::Shot(path)) => {
                self.shot = Some(path);
                self.waiting_for_shot = true;
            }
            Some(Step::Save(path)) => self.save = Some(path),
            Some(Step::Say(text)) => self.say = Some(text),
            Some(Step::Sound(path)) => self.sound = Some(path),
            Some(Step::Listen(path)) => self.listen = Some(path),
            Some(Step::Mouth(name, amount)) => self.mouth = Some((name, amount)),
            _ => {}
        }
    }
}

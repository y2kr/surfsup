pub(crate) mod mdl;

use glam::Mat4;
use mdl::Clip;
use soloud::{FromExt, Soloud, SoloudError, Wav};
use std::collections::HashMap;

const INSPECT: [&str; 3] = ["inspect_1", "inspect_2", "inspect_3"];

struct Sounds {
    engine: Soloud,
    samples: HashMap<&'static str, Wav>,
}

impl Sounds {
    fn new() -> Result<Self, SoloudError> {
        let mut engine = Soloud::default()?;
        engine.set_global_volume(0.45);
        Ok(Self {
            engine,
            samples: Self::samples()?,
        })
    }

    fn samples() -> Result<HashMap<&'static str, Wav>, SoloudError> {
        macro_rules! sample {
            ($file:literal) => {
                Wav::from_mem(include_bytes!(concat!("../../assets/butterfly/", $file)))?
            };
        }
        // The pack uses alternate file names for two Studio sound events.
        Ok(HashMap::from([
            ("bknife_draw02.wav", sample!("draw_2.wav")),
            ("bknife_backstab02.wav", sample!("backstab.wav")),
            ("bknife_look01_a.wav", sample!("bknife_look01_a.wav")),
            ("bknife_look01_b.wav", sample!("bknife_look01_b.wav")),
            ("bknife_look02_a.wav", sample!("bknife_look02_a.wav")),
            ("bknife_look02_b.wav", sample!("bknife_look02_b.wav")),
            ("bknife_look03_a.wav", sample!("bknife_look03_a.wav")),
            ("bknife_look03_b.wav", sample!("bknife_look03_b.wav")),
        ]))
    }
}

/// Cosmetic playback runs at render time and never changes the movement simulation.
pub(crate) struct Knife {
    clips: HashMap<&'static str, Clip>,
    current: &'static str,
    frame: f32,
    next_inspect: usize,
    next_slash: usize,
    sounds: Option<Sounds>,
}

impl Knife {
    pub fn new() -> Self {
        let sounds = Sounds::new()
            .map_err(|e| log::warn!("Knife audio unavailable: {e}"))
            .ok();
        Self::with_sounds(sounds)
    }

    fn with_sounds(sounds: Option<Sounds>) -> Self {
        let clips = ["idle", "draw", "slash1", "slash2", "stab"]
            .into_iter()
            .chain(INSPECT)
            .map(|name| (name, Clip::load(name)))
            .collect();
        Self {
            clips,
            current: "draw",
            frame: 0.0,
            next_inspect: 0,
            next_slash: 0,
            sounds,
        }
    }

    fn play(&mut self, name: &'static str) {
        if let Some(sounds) = &self.sounds {
            sounds.engine.stop_all();
        }
        self.current = name;
        self.frame = 0.0;
    }

    pub fn draw(&mut self) {
        self.play("draw");
    }

    pub fn inspect(&mut self) {
        self.play(INSPECT[self.next_inspect]);
        self.next_inspect = (self.next_inspect + 1) % INSPECT.len();
    }

    pub fn slash(&mut self) {
        self.play(["slash1", "slash2"][self.next_slash]);
        self.next_slash ^= 1;
    }

    pub fn stab(&mut self) {
        self.play("stab");
    }

    pub fn pause(&mut self, paused: bool) {
        if let Some(sounds) = &mut self.sounds {
            sounds.engine.set_pause_all(paused);
        }
    }

    pub fn advance(&mut self, dt: f32) {
        let clip = &self.clips[self.current];
        let next = self.frame + dt * clip.fps;
        if let Some(sounds) = &self.sounds {
            for &(frame, name) in &clip.events {
                if self.frame <= frame && frame < next {
                    sounds.engine.play(&sounds.samples[name]);
                }
            }
        }
        if next >= clip.end() {
            let remaining = (next - clip.end()) / clip.fps;
            self.current = "idle";
            let idle = &self.clips["idle"];
            self.frame = (remaining * idle.fps) % idle.end();
        } else {
            self.frame = next;
        }
    }

    pub fn pose(&self) -> [Mat4; mdl::BONES] {
        self.clips[self.current].pose(self.frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_animate_with_valid_poses_and_matching_sound_events() {
        let knife = Knife::with_sounds(None);
        let samples = Sounds::samples().unwrap();
        for clip in knife.clips.values() {
            for &(frame, name) in &clip.events {
                assert!(frame < clip.end() && samples.contains_key(name));
            }
            for i in 0..=clip.end() as usize * 2 {
                let pose = clip.pose(i as f32 * 0.5);
                assert!(pose.iter().all(|m| m.is_finite()));
            }
        }
    }

    #[test]
    fn actions_cycle_and_return_to_looping_idle() {
        let mut knife = Knife::with_sounds(None);
        assert_eq!(knife.current, "draw");
        knife.advance(1.0);
        assert_eq!(knife.current, "idle");
        let idle = knife.pose();
        knife.advance(2.0);
        assert_eq!(idle, knife.pose());
        for name in INSPECT.into_iter().chain(["inspect_1"]) {
            knife.inspect();
            assert_eq!(knife.current, name);
            knife.advance(0.4);
            assert_ne!(idle, knife.pose());
            knife.advance(5.0);
            assert_eq!(knife.current, "idle");
        }
        knife.slash();
        assert_eq!(knife.current, "slash1");
        knife.slash();
        assert_eq!(knife.current, "slash2");
        knife.stab();
        assert_eq!(knife.current, "stab");
        knife.draw();
        assert_eq!(knife.frame, 0.0);
    }
}

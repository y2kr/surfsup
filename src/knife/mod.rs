pub(crate) mod mdl;

use glam::Mat4;
use mdl::{Clip, LocalPose};
use soloud::{FromExt, Soloud, SoloudError, Wav};
use std::collections::HashMap;

const COMMON_INSPECTS: [&str; 2] = ["inspect_1", "inspect_2"];
const RARE_SPIN_INSPECT: &str = "inspect_3";
const ALL_INSPECTS: [&str; 3] = ["inspect_1", "inspect_2", RARE_SPIN_INSPECT];

// Frame landmarks derived from assets/butterfly/v_knife.mdl:
// - draw (24f @ 23fps): handles swing open over frames 0..11 (0.48s), settle over 11..23.
const DRAW_CHAIN_FRAME: f32 = 11.0;
// - slash1/slash2 (36f @ 30fps): active swipe is frames 0..7 (0.23s), backswing is 7..35.
const SLASH_CANCEL_FRAME: f32 = 7.0;
// - stab (36f @ 30fps): forward lunge is frames 0..5 (0.17s), heavy recovery is 5..35.
const STAB_CANCEL_FRAME: f32 = 5.0;
// - inspect_3 (146f @ 30fps): continuous finger-spin runs over frames 6..36, catch finishes at 52.
//   Cancelling with Reload in this window and pressing Inspect within SPIN_LOOP_WINDOW_SECS loops it.
const SPIN_LOOP_MIN_FRAME: f32 = 24.0;
const SPIN_LOOP_MAX_FRAME: f32 = 62.0;
const SPIN_LOOP_WINDOW_SECS: f32 = 0.45;

// CS:GO-style hold-Inspect + tap-Reload bounce delay before auto-retriggering inspect.
const HOLD_REINSPECT_BOUNCE_SECS: f32 = 0.10;

// Smooth bone crossfade durations (seconds) for responsive CS-feel transitions.
const BLEND_RELOAD_CANCEL: f32 = 0.11;
const BLEND_FLIP_SPAM: f32 = 0.07;
const BLEND_SPIN_LOOP: f32 = 0.08;
const BLEND_DRAW_CHAIN: f32 = 0.07;
const BLEND_SLASH_CANCEL: f32 = 0.06;
const BLEND_STAB_CANCEL: f32 = 0.05;
const BLEND_DRAW_SPAM: f32 = 0.04;
const BLEND_ATTACK: f32 = 0.04;

// Guarantee the rare spin triggers regularly when pressing Inspect looking for it.
const RARE_SPIN_PITY_THRESHOLD: u32 = 4;

struct Sounds {
    engine: Soloud,
    samples: HashMap<&'static str, Wav>,
}

impl Sounds {
    #[cfg(not(test))]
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

struct PoseBlend {
    from: LocalPose,
    elapsed: f32,
    duration: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum QueuedAction {
    DrawToSpin,
    SlashCancelFlip,
    StabCancelFlick,
}

#[inline]
fn is_inspect(name: &str) -> bool {
    ALL_INSPECTS.contains(&name)
}

#[inline]
fn is_slash(name: &str) -> bool {
    matches!(name, "slash1" | "slash2")
}

/// Showcase hold range for each inspect clip while the Inspect key is held down.
#[inline]
fn inspect_hold_range(name: &str) -> Option<(f32, f32)> {
    match name {
        "inspect_1" => Some((36.0, 78.0)),
        "inspect_2" => Some((48.0, 90.0)),
        "inspect_3" => Some((58.0, 100.0)),
        _ => None,
    }
}

/// Cosmetic playback runs at render time and never changes the movement simulation.
pub(crate) struct Knife {
    clips: HashMap<&'static str, Clip>,
    current: &'static str,
    frame: f32,
    blend: Option<PoseBlend>,
    next_common_inspect: usize,
    inspects_since_rare: u32,
    rng: u32,
    next_slash: usize,
    inspect_held: bool,
    spin_loop_timer: f32,
    hold_reinspect_timer: Option<f32>,
    queued_action: Option<QueuedAction>,
    sounds: Option<Sounds>,
}

impl Knife {
    pub fn new() -> Self {
        #[cfg(test)]
        let sounds = None;
        #[cfg(not(test))]
        let sounds = Sounds::new()
            .map_err(|e| log::warn!("Knife audio unavailable: {e}"))
            .ok();
        Self::with_sounds(sounds)
    }

    fn with_sounds(sounds: Option<Sounds>) -> Self {
        let clips = ["idle", "draw", "slash1", "slash2", "stab"]
            .into_iter()
            .chain(ALL_INSPECTS)
            .map(|name| (name, Clip::load(name)))
            .collect();
        Self {
            clips,
            current: "draw",
            frame: 0.0,
            blend: None,
            next_common_inspect: 0,
            inspects_since_rare: 0,
            rng: 0x5F37_59DF,
            next_slash: 0,
            inspect_held: false,
            spin_loop_timer: 0.0,
            hold_reinspect_timer: None,
            queued_action: None,
            sounds,
        }
    }

    fn next_rand(&mut self) -> u32 {
        // Lightweight xorshift32 for rare spin rolls (no extra dependencies).
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        x
    }

    fn pick_inspect(&mut self, prefer_spin: bool) -> &'static str {
        let roll_rare = if self.inspects_since_rare == 0 {
            false
        } else if self.inspects_since_rare >= RARE_SPIN_PITY_THRESHOLD {
            true
        } else {
            let threshold = if prefer_spin { 35 } else { 25 };
            (self.next_rand() % 100) < threshold
        };

        if roll_rare {
            self.inspects_since_rare = 0;
            RARE_SPIN_INSPECT
        } else {
            self.inspects_since_rare += 1;
            if prefer_spin {
                // inspect_2 opens with a smooth spin-roll, ideal for Draw-to-Spin chaining.
                "inspect_2"
            } else {
                let name = COMMON_INSPECTS[self.next_common_inspect];
                self.next_common_inspect ^= 1;
                name
            }
        }
    }

    fn current_local_pose(&self) -> LocalPose {
        let target = self.clips[self.current].sample(self.frame);
        match &self.blend {
            Some(blend) if blend.duration > 0.0 => {
                let raw = (blend.elapsed / blend.duration).clamp(0.0, 1.0);
                let alpha = raw * raw * (3.0 - 2.0 * raw);
                mdl::blend_local(&blend.from, &target, alpha)
            }
            _ => target,
        }
    }

    fn transition_to(&mut self, name: &'static str, blend_secs: f32) {
        if blend_secs > 0.0 {
            let from = self.current_local_pose();
            self.blend = Some(PoseBlend {
                from,
                elapsed: 0.0,
                duration: blend_secs,
            });
        } else {
            self.blend = None;
        }
        if let Some(sounds) = &self.sounds {
            sounds.engine.stop_all();
            for &(frame, sample) in &self.clips[name].events {
                if frame == 0.0 {
                    sounds.engine.play(&sounds.samples[sample]);
                }
            }
        }
        self.current = name;
        self.frame = 0.0;
    }

    fn start_inspect(&mut self, blend_secs: f32, prefer_spin: bool) {
        let clip = if self.spin_loop_timer > 0.0 {
            self.spin_loop_timer = 0.0;
            self.inspects_since_rare = 0;
            RARE_SPIN_INSPECT
        } else {
            self.pick_inspect(prefer_spin)
        };
        let blend = if clip == RARE_SPIN_INSPECT && blend_secs == BLEND_FLIP_SPAM {
            BLEND_SPIN_LOOP
        } else {
            blend_secs
        };
        self.transition_to(clip, blend);
    }

    /// Cleanly resets into the draw animation on level start or stage/map restart.
    pub fn reset_draw(&mut self) {
        self.queued_action = None;
        self.spin_loop_timer = 0.0;
        self.hold_reinspect_timer = None;
        self.transition_to("draw", 0.0);
    }

    /// Draw / Pull-Out Spam & Stab-Cancel Flick.
    pub fn draw(&mut self) {
        self.spin_loop_timer = 0.0;
        self.hold_reinspect_timer = None;
        if self.current == "stab" {
            if self.frame < STAB_CANCEL_FRAME
                && self.queued_action != Some(QueuedAction::StabCancelFlick)
            {
                // Let the initial forward lunge register, then cut off the heavy recovery.
                self.queued_action = Some(QueuedAction::StabCancelFlick);
            } else {
                self.queued_action = None;
                self.transition_to("draw", BLEND_STAB_CANCEL);
            }
            return;
        }
        self.queued_action = None;
        self.transition_to("draw", BLEND_DRAW_SPAM);
    }

    /// Inspect Knife: Classic Flip Spam, Infinite Spin Loop, Seamless Draw-to-Spin, Slash-Cancel Flip.
    pub fn inspect(&mut self) {
        self.hold_reinspect_timer = None;
        if self.current == "draw" {
            if self.frame < DRAW_CHAIN_FRAME {
                // Buffer the inspect to fire right as the opening flick lands (zero idle pause).
                self.queued_action = Some(QueuedAction::DrawToSpin);
            } else {
                self.queued_action = None;
                self.start_inspect(BLEND_DRAW_CHAIN, true);
            }
            return;
        }
        if is_slash(self.current) {
            if self.frame < SLASH_CANCEL_FRAME {
                // Let the light slash swipe land, then cut off the backswing into a flip.
                self.queued_action = Some(QueuedAction::SlashCancelFlip);
            } else {
                self.queued_action = None;
                self.start_inspect(BLEND_SLASH_CANCEL, false);
            }
            return;
        }
        self.queued_action = None;
        self.start_inspect(BLEND_FLIP_SPAM, false);
    }

    /// Reload / Cancel: cancels inspect mid-flip (Flip Spam) or arms the rare spin loop.
    pub fn reload(&mut self) {
        if self.queued_action == Some(QueuedAction::DrawToSpin)
            || self.queued_action == Some(QueuedAction::SlashCancelFlip)
        {
            self.queued_action = None;
        }
        if !is_inspect(self.current) {
            return;
        }

        // Arm Infinite Spin Loop if Reload is timed right before the rare finger-spin settles.
        if self.current == RARE_SPIN_INSPECT
            && (SPIN_LOOP_MIN_FRAME..=SPIN_LOOP_MAX_FRAME).contains(&self.frame)
        {
            self.spin_loop_timer = SPIN_LOOP_WINDOW_SECS;
        } else {
            self.spin_loop_timer = 0.0;
        }

        // Cancel inspect smoothly back toward idle so the handles visibly bounce back.
        self.transition_to("idle", BLEND_RELOAD_CANCEL);

        // CS:GO-style hold-Inspect + tap-Reload automatically bounces straight into the next flip.
        if self.inspect_held {
            self.hold_reinspect_timer = Some(HOLD_REINSPECT_BOUNCE_SECS);
        }
    }

    /// Track whether the Inspect bind is currently held (for hold-to-inspect & CS:GO flip spam).
    pub fn set_inspect_held(&mut self, held: bool) {
        self.inspect_held = held;
        if !held {
            self.hold_reinspect_timer = None;
        }
    }

    pub fn slash(&mut self) {
        self.queued_action = None;
        self.spin_loop_timer = 0.0;
        self.hold_reinspect_timer = None;
        let clip = ["slash1", "slash2"][self.next_slash];
        self.next_slash ^= 1;
        self.transition_to(clip, BLEND_ATTACK);
    }

    pub fn stab(&mut self) {
        self.queued_action = None;
        self.spin_loop_timer = 0.0;
        self.hold_reinspect_timer = None;
        self.transition_to("stab", BLEND_ATTACK);
    }

    pub fn pause(&mut self, paused: bool) {
        if let Some(sounds) = &mut self.sounds {
            sounds.engine.set_pause_all(paused);
        }
    }

    fn advance_clip_step(&mut self, dt: f32) -> f32 {
        let clip = &self.clips[self.current];
        let fps = clip.fps;
        let end = clip.end();
        let prev = self.frame;
        let mut next = prev + dt * fps;

        // Check queued seamless animation cancels before advancing past the cancel landmark.
        if let Some(queued) = self.queued_action {
            let trigger_frame = match (queued, self.current) {
                (QueuedAction::DrawToSpin, "draw") => Some(DRAW_CHAIN_FRAME),
                (QueuedAction::SlashCancelFlip, name) if is_slash(name) => Some(SLASH_CANCEL_FRAME),
                (QueuedAction::StabCancelFlick, "stab") => Some(STAB_CANCEL_FRAME),
                _ => None,
            };
            if let Some(target_frame) = trigger_frame {
                if next >= target_frame {
                    let leftover_dt = ((next - target_frame) / fps).max(0.0);
                    self.frame = target_frame;
                    self.queued_action = None;
                    match queued {
                        QueuedAction::DrawToSpin => self.start_inspect(BLEND_DRAW_CHAIN, true),
                        QueuedAction::SlashCancelFlip => {
                            self.start_inspect(BLEND_SLASH_CANCEL, false);
                        }
                        QueuedAction::StabCancelFlick => {
                            self.transition_to("draw", BLEND_STAB_CANCEL);
                        }
                    }
                    return leftover_dt;
                }
            } else {
                self.queued_action = None;
            }
        }

        // Hold the inspect showcase pose while the player keeps holding the Inspect key.
        if self.inspect_held
            && let Some((hold_start, hold_end)) = inspect_hold_range(self.current)
            && prev <= hold_end
            && next >= hold_end
        {
            let span = (hold_end - hold_start).max(1.0);
            next = hold_start + (next - hold_start) % span;
        }

        if let Some(sounds) = &self.sounds {
            for &(frame, name) in &clip.events {
                if prev < frame && frame <= next {
                    sounds.engine.play(&sounds.samples[name]);
                }
            }
        }

        if next >= end {
            let remaining = (next - end) / fps;
            self.current = "idle";
            let idle = &self.clips["idle"];
            self.frame = (remaining * idle.fps) % idle.end();
        } else {
            self.frame = next;
        }
        0.0
    }

    pub fn advance(&mut self, dt: f32) {
        if dt <= 0.0 {
            return;
        }

        if self.spin_loop_timer > 0.0 {
            self.spin_loop_timer = (self.spin_loop_timer - dt).max(0.0);
        }

        if let Some(blend) = &mut self.blend {
            blend.elapsed += dt;
            if blend.elapsed >= blend.duration {
                self.blend = None;
            }
        }

        // Handle CS:GO-style hold-Inspect + tap-Reload auto re-flip right after the bounce delay.
        if let Some(rem) = self.hold_reinspect_timer {
            if rem <= dt {
                self.hold_reinspect_timer = None;
                let before = rem.max(0.0);
                let after = (dt - before).max(0.0);
                if before > 0.0 {
                    let _ = self.advance_clip_step(before);
                }
                if self.inspect_held {
                    self.start_inspect(BLEND_FLIP_SPAM, false);
                }
                if after > 0.0 {
                    let _ = self.advance_clip_step(after);
                }
                return;
            } else {
                self.hold_reinspect_timer = Some(rem - dt);
            }
        }

        let leftover = self.advance_clip_step(dt);
        if leftover > 0.0 {
            let _ = self.advance_clip_step(leftover);
        }
    }

    pub fn pose(&self) -> [Mat4; mdl::BONES] {
        mdl::compose_pose(&self.current_local_pose())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn advance_steps(knife: &mut Knife, total_secs: f32, step: f32) {
        let mut t = 0.0;
        while t < total_secs {
            let dt = step.min(total_secs - t);
            knife.advance(dt);
            t += dt;
        }
    }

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
    fn actions_return_to_looping_idle() {
        let mut knife = Knife::with_sounds(None);
        assert_eq!(knife.current, "draw");
        knife.advance(1.0);
        assert_eq!(knife.current, "idle");
        let idle = knife.pose();
        knife.advance(2.0);
        assert_eq!(idle, knife.pose());

        knife.inspect();
        assert!(is_inspect(knife.current));
        knife.advance(0.4);
        assert_ne!(idle, knife.pose());
        knife.advance(5.0);
        assert_eq!(knife.current, "idle");

        knife.slash();
        assert_eq!(knife.current, "slash1");
        knife.slash();
        assert_eq!(knife.current, "slash2");
        knife.stab();
        assert_eq!(knife.current, "stab");
        knife.reset_draw();
        assert_eq!(knife.current, "draw");
        assert_eq!(knife.frame, 0.0);
    }

    #[test]
    fn classic_flip_spam_alternating_and_hold_tap() {
        let mut knife = Knife::with_sounds(None);
        knife.advance(1.5);
        assert_eq!(knife.current, "idle");

        // CS2 style: rapidly alternate Inspect -> Reload -> Inspect -> Reload.
        knife.inspect();
        let first = knife.current;
        assert!(is_inspect(first));
        advance_steps(&mut knife, 0.20, 0.016);
        knife.reload();
        assert_eq!(knife.current, "idle");
        assert!(knife.blend.is_some());
        advance_steps(&mut knife, 0.06, 0.016);
        knife.inspect();
        assert!(is_inspect(knife.current));
        assert_ne!(knife.current, first);
        assert!(knife.pose().iter().all(|m| m.is_finite()));

        // CS:GO style: hold Inspect and tap Reload to bounce and auto-retrigger.
        knife.set_inspect_held(true);
        advance_steps(&mut knife, 0.20, 0.016);
        knife.reload();
        assert_eq!(knife.current, "idle");
        assert!(knife.hold_reinspect_timer.is_some());
        advance_steps(&mut knife, HOLD_REINSPECT_BOUNCE_SECS + 0.02, 0.016);
        assert!(is_inspect(knife.current));
        assert!(knife.pose().iter().all(|m| m.is_finite()));
    }

    #[test]
    fn infinite_spin_loop_keeps_triggering_rare_spin() {
        let mut knife = Knife::with_sounds(None);
        knife.advance(1.5);

        // Press Inspect until the rare finger-spin triggers (guaranteed within pity cap).
        let mut hit_rare = false;
        for _ in 0..=RARE_SPIN_PITY_THRESHOLD + 1 {
            knife.inspect();
            if knife.current == RARE_SPIN_INSPECT {
                hit_rare = true;
                break;
            }
            knife.reload();
        }
        assert!(hit_rare, "rare spin inspect should trigger within pity cap");

        // Time Reload -> Inspect right before the spin ends, looping continuously.
        for _ in 0..5 {
            assert_eq!(knife.current, RARE_SPIN_INSPECT);
            advance_steps(&mut knife, 1.35, 0.016);
            assert!((SPIN_LOOP_MIN_FRAME..=SPIN_LOOP_MAX_FRAME).contains(&knife.frame));
            knife.reload();
            assert_eq!(knife.current, "idle");
            assert!(knife.spin_loop_timer > 0.0);
            advance_steps(&mut knife, 0.08, 0.016);
            knife.inspect();
            assert_eq!(knife.current, RARE_SPIN_INSPECT);
            assert!(knife.frame < 5.0);
        }
    }

    #[test]
    fn draw_spam_and_seamless_draw_to_spin() {
        let mut knife = Knife::with_sounds(None);
        advance_steps(&mut knife, 0.30, 0.016);
        assert_eq!(knife.current, "draw");
        assert!(knife.frame > 4.0);

        // Draw spam resets cleanly back to the opening pull-out flick.
        knife.draw();
        assert_eq!(knife.current, "draw");
        assert_eq!(knife.frame, 0.0);

        // Seamless Draw-to-Spin: press Inspect immediately after Draw.
        advance_steps(&mut knife, 0.05, 0.016);
        knife.inspect();
        assert_eq!(knife.current, "draw");
        // Advance just past the opening flick (11 frames @ 23fps ~= 0.48s) with zero idle pause.
        advance_steps(&mut knife, 0.46, 0.016);
        assert!(is_inspect(knife.current));
        assert_ne!(knife.current, "idle");
    }

    #[test]
    fn slash_cancel_flip_and_stab_cancel_flick() {
        let mut knife = Knife::with_sounds(None);
        knife.advance(1.5);

        // Slash-Cancel Flip: LMB -> immediately press Inspect cuts off the backswing.
        knife.slash();
        assert_eq!(knife.current, "slash1");
        advance_steps(&mut knife, 0.05, 0.016);
        knife.inspect();
        assert_eq!(knife.current, "slash1");
        advance_steps(&mut knife, 0.22, 0.016);
        assert!(is_inspect(knife.current));

        // Stab-Cancel Flick: RMB -> immediately press Draw cancels the heavy stab recovery.
        knife.stab();
        assert_eq!(knife.current, "stab");
        advance_steps(&mut knife, 0.05, 0.016);
        knife.draw();
        advance_steps(&mut knife, 0.16, 0.016);
        assert_eq!(knife.current, "draw");
        assert!(knife.frame < 4.0);
    }

    #[test]
    fn holding_inspect_holds_showcase_until_released() {
        let mut knife = Knife::with_sounds(None);
        knife.advance(1.5);
        knife.set_inspect_held(true);
        knife.inspect();
        let name = knife.current;
        advance_steps(&mut knife, 6.0, 0.016);
        assert_eq!(knife.current, name, "should remain in inspect while held");
        knife.set_inspect_held(false);
        advance_steps(&mut knife, 3.0, 0.016);
        assert_eq!(knife.current, "idle", "should settle to idle after release");
    }
}

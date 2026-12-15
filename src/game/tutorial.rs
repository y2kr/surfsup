use crate::level::{Aabb, Lesson, Level, ZoneKind};
use crate::physics::{InputCmd, PlayerState};
use glam::Vec3;

// A small deliberate sweep is enough. Judge degrees, not frames or mouse sensitivity.
const TURN_DEGREES: f32 = 8.0;
// Cue just before the 56-unit painted band so there's time to react at running speed.
const JUMP_CUE_DISTANCE: f32 = 76.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    Ready,
    Jump,
    ReleaseForward,
    Coast,
    Left,
    Right,
    OnTarget,
    MissedJump,
    MissedLanding,
    MissedTurn,
    JumpedEarly,
    MissedSwitch,
}

#[derive(Clone, Copy, Debug)]
pub struct Guide {
    pub lesson: Lesson,
    pub cue: Cue,
}

#[derive(Default)]
struct Flight {
    jumped: bool,
    early: bool,
    released: bool,
    left: f32,
    right: f32,
}

pub(super) struct Tutorial {
    pub guide: Guide,
    runway: Aabb,
    flight: Flight,
}

impl Tutorial {
    pub fn new(level: &Level) -> Option<Self> {
        let start = level.triggers.iter().find(|zone| {
            zone.kind == ZoneKind::Lesson(Lesson::Coast)
                && zone
                    .bounds
                    .intersects(&Aabb::new(level.spawn.origin, level.spawn.origin))
        })?;
        Some(Self {
            guide: Guide {
                lesson: Lesson::Coast,
                cue: Cue::Ready,
            },
            runway: start.bounds,
            flight: Flight::default(),
        })
    }

    fn airborne_cue(&self) -> Cue {
        let f = &self.flight;
        match self.guide.lesson {
            Lesson::Coast => Cue::Coast,
            Lesson::Left | Lesson::Switch if f.left < TURN_DEGREES => Cue::Left,
            Lesson::Right | Lesson::Switch if f.right < TURN_DEGREES => Cue::Right,
            _ => Cue::OnTarget,
        }
    }

    pub fn fly(&mut self, player: &PlayerState, cmd: InputCmd, delta_yaw: f32) {
        let f = &mut self.flight;
        if !f.jumped && player.velocity.z > 0.0 && cmd.jump {
            f.jumped = true;
            f.early = player.origin.x < self.runway.max.x - JUMP_CUE_DISTANCE;
        }
        if !f.jumped {
            self.guide.cue = Cue::MissedJump;
        } else if cmd.forward_move.abs() > 0.1 {
            self.guide.cue = Cue::ReleaseForward;
        } else {
            f.released = true;
            if cmd.side_move < -0.1 {
                f.left += delta_yaw.max(0.0);
            } else if cmd.side_move > 0.1
                && (self.guide.lesson != Lesson::Switch || f.left >= TURN_DEGREES)
            {
                f.right += (-delta_yaw).max(0.0);
            }
            self.guide.cue =
                if self.guide.lesson == Lesson::Switch && player.velocity.z > 0.0 && f.right == 0.0
                {
                    Cue::Left
                } else {
                    self.airborne_cue()
                };
        }
    }

    // Return a checkpoint only on a retry or a successful transition. Align the next
    // run-up so beginners don't have to undo the previous turn before practicing.
    pub fn land(
        &mut self,
        x: f32,
        runway: Option<(Lesson, Aabb)>,
        finish: bool,
        fell: bool,
    ) -> Option<Vec3> {
        let lesson = self.guide.lesson;
        if !fell && !finish && !self.flight.jumped && runway.is_some_and(|(next, _)| next == lesson)
        {
            if x >= self.runway.max.x - JUMP_CUE_DISTANCE {
                self.guide.cue = Cue::Jump;
            } else if self.guide.cue == Cue::Jump {
                self.guide.cue = Cue::Ready;
            }
            self.flight = Flight::default();
            return None;
        }

        let next = match lesson {
            Lesson::Coast => Some(Lesson::Left),
            Lesson::Left => Some(Lesson::Right),
            Lesson::Right => Some(Lesson::Switch),
            Lesson::Switch => None,
        };
        let cue = self.airborne_cue();
        self.guide.cue = if !self.flight.jumped {
            Cue::MissedJump
        } else if self.flight.early && (fell || runway.is_some_and(|(l, _)| l == lesson)) {
            Cue::JumpedEarly
        } else if !self.flight.released {
            Cue::ReleaseForward
        } else if cue == Cue::Right && lesson == Lesson::Switch {
            Cue::MissedSwitch
        } else if matches!(cue, Cue::Left | Cue::Right) {
            Cue::MissedTurn
        } else if fell || runway.map(|(l, _)| l) != next {
            Cue::MissedLanding
        } else if let Some((new_lesson, bounds)) = runway {
            self.guide.lesson = new_lesson;
            self.runway = bounds;
            Cue::Ready
        } else if finish {
            return None;
        } else {
            Cue::MissedLanding
        };
        self.flight = Flight::default();
        let center = self.runway.center();
        Some(Vec3::new(center.x, center.y, self.runway.min.z + 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{GameSession, RunPhase};
    use crate::level::load_level;
    use crate::persistence::RecordsStore;
    use crate::physics::{MovementRules, TickRate};
    use std::path::Path;

    fn course(rules: MovementRules, rate: TickRate) -> GameSession {
        let map = Path::new(env!("CARGO_MANIFEST_DIR")).join("levels/03_airstrafe_tutorial.map");
        let level = load_level(&map).unwrap();
        assert_eq!(
            level.solid_brushes.len(),
            5,
            "only the decks should collide"
        );
        GameSession::with_rules(level, rules, rate)
    }

    fn guide(session: &GameSession) -> Guide {
        session.tutorial.as_ref().unwrap().guide
    }

    // Play from rest with real acceleration, a single jump press, and a gentle mouse sweep.
    fn jump(session: &mut GameSession, rate: TickRate, offset: f32, turn: impl Fn(f32) -> f32) {
        let dt = rate.interval();
        let edge = session.tutorial.as_ref().unwrap().runway.max.x;
        let mut records = RecordsStore::default();
        let mut tick = |session: &mut GameSession, cmd| {
            session.step_tick(cmd, dt, &mut records, Path::new("/dev/null"));
        };
        for _ in 0..200 {
            if session.player.origin.x >= edge - offset {
                break;
            }
            tick(
                session,
                InputCmd {
                    forward_move: 1.0,
                    ..Default::default()
                },
            );
        }
        assert_eq!(guide(session).cue, Cue::Jump);
        tick(
            session,
            InputCmd {
                jump: true,
                forward_move: 1.0,
                ..Default::default()
            },
        );
        assert!(!session.player.on_ground);
        for i in 0..200 {
            let speed = turn(i as f32 * dt);
            let cmd = InputCmd {
                yaw: session.player.yaw + speed * dt,
                side_move: -speed.clamp(-1.0, 1.0),
                ..Default::default()
            };
            tick(session, cmd);
            if session.player.needs_categorize || session.phase == RunPhase::Finished {
                return;
            }
        }
        panic!("no landing or retry at {:?}", session.player.origin);
    }

    #[test]
    fn complete_four_lessons_at_both_tick_rates() {
        for rules in [MovementRules::Local, MovementRules::Surf] {
            for rate in TickRate::ALL {
                for (offset, speed) in [(12.0, 60.0), (52.0, 35.0), (76.0, 60.0)] {
                    let mut session = course(rules, rate);
                    assert_eq!(guide(&session).lesson, Lesson::Coast);
                    jump(&mut session, rate, offset, |_| 0.0);
                    assert_eq!(
                        guide(&session).lesson,
                        Lesson::Left,
                        "{:?}",
                        guide(&session)
                    );
                    jump(&mut session, rate, offset, |_| speed);
                    assert_eq!(
                        guide(&session).lesson,
                        Lesson::Right,
                        "{:?}",
                        guide(&session)
                    );
                    jump(&mut session, rate, offset, |_| -speed);
                    assert_eq!(
                        guide(&session).lesson,
                        Lesson::Switch,
                        "{:?}",
                        guide(&session)
                    );
                    jump(&mut session, rate, offset, |t| {
                        if t < 0.4 { speed } else { -speed }
                    });
                    assert_eq!(session.phase, RunPhase::Finished, "{:?}", guide(&session));
                    assert!(session.finish_summary.is_some());
                    session.reset_to_start();
                    assert_eq!(guide(&session).lesson, Lesson::Coast);
                    assert_eq!(session.phase, RunPhase::InStartZone);
                }
            }
        }
    }

    #[test]
    fn missed_turn_retries_only_the_current_lesson() {
        let mut session = course(MovementRules::Local, TickRate::Tick66);
        jump(&mut session, TickRate::Tick66, 32.0, |_| 0.0);
        let checkpoint = session.player.origin;
        jump(&mut session, TickRate::Tick66, 32.0, |_| -45.0);
        assert_eq!(guide(&session).lesson, Lesson::Left);
        assert_eq!(guide(&session).cue, Cue::MissedTurn);
        assert_eq!(session.player.origin, checkpoint);
        assert_eq!(session.phase, RunPhase::Running);
        assert_eq!(session.player.velocity, Vec3::ZERO);
    }

    #[test]
    fn holding_forward_or_running_off_the_edge_retries_the_first_jump() {
        for (takeoff, expected) in [
            (Some(-32.0), Cue::ReleaseForward),
            (None, Cue::MissedJump),
            (Some(-200.0), Cue::JumpedEarly),
        ] {
            let mut session = course(MovementRules::Local, TickRate::Tick66);
            let mut jumped = false;
            for _ in 0..200 {
                let jump = !jumped && takeoff.is_some_and(|x| session.player.origin.x >= x);
                jumped |= jump;
                session.step_tick(
                    InputCmd {
                        forward_move: 1.0,
                        jump,
                        ..Default::default()
                    },
                    TickRate::Tick66.interval(),
                    &mut RecordsStore::default(),
                    Path::new("/dev/null"),
                );
                if session.player.needs_categorize {
                    break;
                }
            }
            assert_eq!(session.player.origin, session.level.spawn.origin);
            assert_eq!(guide(&session).lesson, Lesson::Coast);
            assert_eq!(guide(&session).cue, expected);
            assert_eq!(session.phase, RunPhase::InStartZone);
        }
    }

    #[test]
    fn switch_prompt_tracks_the_apex_and_ignores_out_of_order_turns() {
        let session = course(MovementRules::Local, TickRate::Tick66);
        let mut tutorial = session.tutorial.unwrap();
        tutorial.guide.lesson = Lesson::Switch;
        let mut player = session.player;
        player.velocity.z = 100.0;
        let right = InputCmd {
            jump: true,
            side_move: 1.0,
            ..Default::default()
        };
        let left = InputCmd {
            side_move: -1.0,
            ..right
        };
        tutorial.fly(&player, right, -10.0);
        tutorial.fly(&player, left, -10.0);
        assert_eq!(tutorial.flight.left, 0.0);
        tutorial.fly(&player, left, 10.0);
        assert_eq!(tutorial.guide.cue, Cue::Left);
        player.velocity.z = -5.0;
        tutorial.fly(&player, left, 1.0);
        assert_eq!(tutorial.guide.cue, Cue::Right);
        tutorial.fly(&player, right, -10.0);
        assert_eq!(tutorial.guide.cue, Cue::OnTarget);
    }

    #[test]
    fn final_gate_requires_a_midair_switch_before_recording_a_finish() {
        let rate = TickRate::Tick66;
        let mut session = course(MovementRules::Local, rate);
        for speed in [0.0, 45.0, -45.0] {
            jump(&mut session, rate, 30.0, |_| speed);
        }
        let checkpoint = session.player.origin;
        jump(&mut session, rate, 30.0, |_| 35.0);
        assert_eq!(guide(&session).cue, Cue::MissedSwitch);
        assert_eq!(session.player.origin, checkpoint);
        assert!(session.finish_summary.is_none());
        assert_eq!(session.phase, RunPhase::Running);
    }
}

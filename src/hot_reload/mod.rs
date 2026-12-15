//! Development-only file watching and rebuilds. The game loop only polls the channel.
mod build;

use crate::config::GameConfig;
use crate::level::{Level, LevelEntry, discover_levels, load_level};
use crate::renderer::Shader;
use serde::Deserialize;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, SystemTime};

const POLL: Duration = Duration::from_millis(180);
const ROOT: &str = env!("CARGO_MANIFEST_DIR");
const PHYSICS_FILE: &str = "surfsup_physics.json";

#[derive(Default, Debug, Clone, Copy, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Physics {
    pub gravity: Option<f32>,
    pub acceleration: Option<f32>,
    pub air_acceleration: Option<f32>,
    pub friction: Option<f32>,
    pub air_speed_cap: Option<f32>,
    pub jump_impulse: Option<f32>,
}

// Movement runs on the event-loop thread. No locks or shared mutable state per tick.
thread_local! {
    pub(crate) static PHYSICS: Cell<Physics> = Cell::default();
}

impl Physics {
    fn parse(text: &str) -> Result<Self, String> {
        let p: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        for value in [
            p.gravity,
            p.acceleration,
            p.air_acceleration,
            p.friction,
            p.air_speed_cap,
            p.jump_impulse,
        ]
        .into_iter()
        .flatten()
        {
            if !(0.0..=100_000.0).contains(&value) {
                return Err("physics values must be finite and between 0 and 100000".into());
            }
        }
        Ok(p)
    }
}

impl Shader {
    const FILES: [(Self, &'static str); 3] = [
        (Self::World, "shader.wgsl"),
        (Self::Bsp, "bsp.wgsl"),
        (Self::Viewmodel, "viewmodel.wgsl"),
    ];

    pub fn env_key(self) -> &'static str {
        match self {
            Self::World => "SURFSUP_WORLD_WGSL",
            Self::Bsp => "SURFSUP_BSP_WGSL",
            Self::Viewmodel => "SURFSUP_VIEWMODEL_WGSL",
        }
    }
}

pub(crate) enum Event {
    Shader(Shader, String),
    Config(Box<GameConfig>),
    Physics(Physics),
    Courses(Vec<LevelEntry>),
    Level(Box<Level>),
    Restart(File),
}

pub(crate) struct HotReload {
    pub events: Receiver<Event>,
    pub shaders: BTreeMap<Shader, String>,
    active: Sender<Option<PathBuf>>,
}

impl HotReload {
    pub fn new(levels: PathBuf) -> Self {
        let (send, events) = mpsc::channel();
        let (active, receive) = mpsc::channel();
        let shaders = Shader::FILES
            .map(|(shader, _)| (shader, shader.initial().into_owned()))
            .into();
        let root = Path::new(ROOT);
        let mut files = Files::new(root, levels);
        files.poll(&send, None);
        let mut code = build::sources(root);
        log::info!("Hot reload enabled for {}", root.display());
        thread::spawn(move || {
            let mut current = None;
            let mut building: Option<thread::JoinHandle<std::io::Result<File>>> = None;
            let mut dirty = false;
            loop {
                // Debounce editor save bursts, including atomic file replacements.
                match receive.recv_timeout(POLL) {
                    Ok(path) => {
                        current = path;
                        continue;
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
                files.poll(&send, current.as_deref());
                let next = build::sources(root);
                if next != code {
                    code = next;
                    dirty = true;
                    continue;
                }
                if building.as_ref().is_some_and(|job| job.is_finished()) {
                    let result = building.take().unwrap().join();
                    match result {
                        Ok(Ok(binary)) if !dirty => {
                            let _ = send.send(Event::Restart(binary));
                        }
                        Ok(Ok(_)) => log::info!("Sources changed during build, rebuilding"),
                        Ok(Err(e)) => log::error!("Build failed, keeping current game: {e}"),
                        Err(_) => log::error!("Build worker failed, keeping current game"),
                    }
                }
                if dirty && building.is_none() {
                    dirty = false;
                    building = Some(thread::spawn(build::compile));
                }
            }
        });
        Self {
            events,
            active,
            shaders,
        }
    }

    pub fn watch_level(&self, path: Option<PathBuf>) {
        let _ = self.active.send(path);
    }
}

type Stamp = (SystemTime, u64);
type Snapshot = BTreeMap<PathBuf, Stamp>;

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

struct Files {
    levels: PathBuf,
    shaders: BTreeMap<PathBuf, Shader>,
    physics: PathBuf,
    config: PathBuf,
    previous: Snapshot,
    applied: Snapshot,
}

impl Files {
    fn new(root: &Path, levels: PathBuf) -> Self {
        let shaders = Shader::FILES
            .map(|(shader, name)| (root.join("src/renderer").join(name), shader))
            .into();
        let mut files = Self {
            levels,
            shaders,
            physics: root.join(PHYSICS_FILE),
            config: GameConfig::default_path(),
            previous: Snapshot::new(),
            applied: Snapshot::new(),
        };
        files.previous = files.snapshot();
        files.applied = files.previous.clone();
        // Catch disk changes since compilation, including a failed edit across exec.
        for path in files.shaders.keys().chain([&files.physics]) {
            files.applied.remove(path);
        }
        files
    }

    fn snapshot(&self) -> Snapshot {
        let mut paths = Snapshot::new();
        for path in self.shaders.keys().chain([&self.physics, &self.config]) {
            if let Some(s) = stamp(path) {
                paths.insert(path.clone(), s);
            }
        }
        if let Ok(entries) = fs::read_dir(&self.levels) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("map") || e.eq_ignore_ascii_case("bsp"))
                    && let Some(s) = stamp(&path)
                {
                    paths.insert(path, s);
                }
            }
        }
        paths
    }

    fn poll(&mut self, send: &Sender<Event>, active: Option<&Path>) {
        let next = self.snapshot();
        if self.previous != next {
            self.previous = next;
            return;
        }
        if self.applied == next {
            return;
        }
        let mut courses_changed = self
            .applied
            .keys()
            .any(|p| p.starts_with(&self.levels) && !next.contains_key(p));
        if self.applied.contains_key(&self.physics) && !next.contains_key(&self.physics) {
            let _ = send.send(Event::Physics(Physics::default()));
        }
        for (path, s) in &next {
            if self.applied.get(path) == Some(s) {
                continue;
            }
            if path.starts_with(&self.levels) {
                courses_changed = true;
                if Some(path.as_path()) != active {
                    continue;
                }
            }
            match self.read(path) {
                Ok(event) => {
                    let _ = send.send(event);
                }
                Err(e) => log::error!("Ignoring invalid edit in {}: {e}", path.display()),
            }
        }
        if courses_changed {
            let _ = send.send(Event::Courses(discover_levels(&self.levels)));
        }
        self.applied = next;
    }

    fn read(&self, path: &Path) -> Result<Event, String> {
        if path.starts_with(&self.levels) {
            return std::panic::catch_unwind(|| load_level(path))
                .map_err(|_| "level loader panicked".to_string())?
                .map(|level| Event::Level(Box::new(level)));
        }
        let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
        if let Some(&shader) = self.shaders.get(path) {
            return Ok(Event::Shader(shader, text));
        }
        if path == self.physics {
            return Physics::parse(&text).map(Event::Physics);
        }
        let cfg: GameConfig = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        if !(1.0..179.0).contains(&cfg.fov_y)
            || !(0.0..=1000.0).contains(&cfg.sensitivity)
            || !(0.0..=10000.0).contains(&cfg.yaw_speed)
        {
            return Err("invalid camera settings".into());
        }
        Ok(Event::Config(Box::new(cfg)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::{InputCmd, PlayerState, movement::step_player};
    use glam::Vec3;

    #[test]
    fn sparse_overrides_apply_next_tick_and_reset_to_source_defaults() {
        let cmd = InputCmd {
            forward_move: 1.0,
            ..Default::default()
        };
        let mut p = PlayerState::spawn_at(Vec3::ZERO, 0.0);
        PHYSICS.set(Physics::parse(r#"{"gravity":400,"air_acceleration":0}"#).unwrap());
        step_player(&mut p, &[], cmd);
        assert_eq!(p.velocity, Vec3::new(0.0, 0.0, -6.0));
        PHYSICS.set(Physics::parse(r#"{"gravity":null}"#).unwrap());
        step_player(&mut p, &[], cmd);
        assert_eq!(p.velocity, Vec3::new(30.0, 0.0, -18.0));
        for bad in [
            r#"{"friction":-1}"#,
            r#"{"gravty":0}"#,
            r#"{"gravity":1e40}"#,
            "{",
        ] {
            assert!(Physics::parse(bad).is_err());
        }
    }

    #[test]
    fn watcher_debounces_saves_recovers_from_parse_errors_and_separates_rust_edits() {
        let root = std::env::temp_dir().join(format!(
            "surfsup-watch-{}-{:?}",
            std::process::id(),
            SystemTime::now()
        ));
        let levels = root.join("levels");
        let renderer = root.join("src/renderer");
        fs::create_dir_all(&levels).unwrap();
        fs::create_dir_all(&renderer).unwrap();
        let level = levels.join("demo.map");
        let physics = root.join(PHYSICS_FILE);
        let mut files = Files::new(&root, levels);
        files.config = root.join("settings.json");
        files.previous.clear();
        files.applied.clear();
        let (send, events) = mpsc::channel();
        fs::write(&physics, "{").unwrap();
        fs::write(&level, "invalid").unwrap();
        files.poll(&send, Some(&level));
        assert!(events.try_recv().is_err());
        files.poll(&send, Some(&level));
        assert!(matches!(events.try_recv(), Ok(Event::Courses(_))));
        assert!(events.try_recv().is_err());
        fs::write(&physics, r#"{"friction":0}"#).unwrap();
        fs::write(
            &files.config,
            r#"{"theme":"Pacific","theme_tuning":{"Pacific":{"card_radius":9}}}"#,
        )
        .unwrap();
        fs::write(renderer.join("shader.wgsl"), "edited").unwrap();
        fs::copy("levels/01_single_ramp.map", root.join("replacement")).unwrap();
        fs::rename(root.join("replacement"), &level).unwrap();
        files.poll(&send, Some(&level));
        files.poll(&send, Some(&level));
        files.poll(&send, Some(&level));
        let mut count = 0;
        for event in events.try_iter() {
            count += 1;
            match event {
                Event::Config(cfg) => assert_eq!(cfg.palette().radius_card, 9.0),
                Event::Physics(p) => assert_eq!(p.friction, Some(0.0)),
                Event::Level(l) => assert_eq!(l.path, level),
                Event::Courses(courses) => assert_eq!(courses.len(), 1),
                Event::Shader(Shader::World, text) => assert_eq!(text, "edited"),
                _ => panic!("unexpected event"),
            }
        }
        assert_eq!(count, 5);
        assert!(build::sources(&root).is_empty());
        fs::write(renderer.join("nested.rs"), "").unwrap();
        assert_eq!(build::sources(&root).len(), 1);
        fs::remove_dir_all(&root).unwrap();
    }
}

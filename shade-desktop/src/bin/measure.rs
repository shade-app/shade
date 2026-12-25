//! Opens the real window, plays with it, and times every frame.
use freya::{prelude::*, winit::window::WindowId};
use freya_winit::plugins::{FreyaPlugin, PluginEvent, PluginHandle};
use freya_core::integration::{MouseEventName, PlatformEvent, WheelEventName, WheelSource};
use std::{sync::{Arc, Mutex}, thread::sleep, time::{Duration, Instant}};

type Frames = Arc<Mutex<Vec<(Instant, f32)>>>;
struct Timer { frames: Frames, begun: Instant, started: Instant, ready: bool }

impl FreyaPlugin for Timer {
    fn plugin_id(&self) -> &'static str { "timer" }
    fn on_event(&mut self, event: &mut PluginEvent, handle: PluginHandle) {
        match event {
            PluginEvent::WindowCreated { window, graphics_driver, .. } => {
                println!("drawing with {graphics_driver}, scale {}, screen {:?} Hz", window.scale_factor(), window.current_monitor().and_then(|m| m.refresh_rate_millihertz()).map(|h| h / 1000));
                let (id, frames) = (window.id(), self.frames.clone());
                std::thread::spawn(move || play(handle, id, frames));
            }
            PluginEvent::BeforeRender { .. } => self.begun = Instant::now(),
            PluginEvent::AfterPresenting { .. } => {
                if !self.ready { self.ready = true; println!("first picture {:.0} ms after start", self.started.elapsed().as_secs_f32() * 1000.); }
                self.frames.lock().unwrap().push((Instant::now(), self.begun.elapsed().as_secs_f32() * 1000.));
            }
            _ => {}
        }
    }
}

fn play(handle: PluginHandle, id: WindowId, frames: Frames) {
    let mouse = |name, x: f64, y: f64| handle.send_platform_event(PlatformEvent::Mouse { name, cursor: (x, y).into(), button: Some(MouseButton::Left) }, id);
    let step = Duration::from_micros(8000);
    let part = |name: &str, run: &dyn Fn()| {
        frames.lock().unwrap().clear();
        let t = Instant::now(); run(); let took = t.elapsed().as_secs_f32();
        let f = frames.lock().unwrap().clone();
        let sort = |mut v: Vec<f32>| { v.sort_by(f32::total_cmp); v };
        let (work, gaps) = (sort(f.iter().map(|x| x.1).collect()), sort(f.windows(2).map(|w| (w[1].0 - w[0].0).as_secs_f32() * 1000.).collect()));
        let at = |v: &[f32], q: f32| v.get(((v.len() as f32 - 1.) * q).max(0.) as usize).copied().unwrap_or(0.);
        println!("{name:22} {:4} frames, {:5.1} a second | draw ms: middle {:5.2}  95% {:5.2}  worst {:5.2} | gap ms: middle {:5.2}  95% {:5.2}  worst {:5.2}", f.len(), f.len() as f32 / took, at(&work, 0.5), at(&work, 0.95), at(&work, 1.), at(&gaps, 0.5), at(&gaps, 0.95), at(&gaps, 1.));
    };
    sleep(Duration::from_millis(1500));
    part("doing nothing", &|| sleep(Duration::from_secs(4)));
    part("pulling the shade", &|| {
        mouse(MouseEventName::MouseMove, 888., 94.); mouse(MouseEventName::MouseDown, 888., 94.);
        for k in 0..600 { let y = 94. + 350. * (1. - (k as f64 / 600. * std::f64::consts::TAU * 3.).cos()); mouse(MouseEventName::MouseMove, 888., y); sleep(step); }
        mouse(MouseEventName::MouseUp, 888., 94.); sleep(Duration::from_millis(450));
    });
    part("scrolling", &|| for k in 0..400 {
        handle.send_platform_event(PlatformEvent::Wheel { name: WheelEventName::Wheel, scroll: (0., if k / 50 % 2 == 0 { 12. } else { -12. }).into(), cursor: (888., 500.).into(), source: WheelSource::Pixel, phase: TouchPhase::Moved }, id); sleep(step);
    });
    part("switching chats", &|| for k in 0..24 {
        let y = 352. + 68. * (k % 6) as f64; mouse(MouseEventName::MouseMove, 170., y); mouse(MouseEventName::MouseDown, 170., y); sleep(Duration::from_millis(20)); mouse(MouseEventName::MouseUp, 170., y); sleep(Duration::from_millis(100));
    });
    println!("done"); sleep(Duration::from_secs(1)); std::process::exit(0);
}

fn main() {
    let now = Instant::now();
    // --wall measures with a background behind every chat
    let app = if std::env::args().any(|a| a == "--wall") { || shade::window::scene(|m| m.prefs["wall"] = serde_json::json!({"kind": "Drift", "set": null})).into_element() } else { || shade::window::demo().into_element() };
    launch(shade::config(app).with_plugin(Timer { frames: Frames::default(), begun: now, started: now, ready: false }));
}

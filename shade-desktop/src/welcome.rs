//! The way in: make an account, or sign in with a key.
use crate::{design::*, model::{self, State_}, pop::{BRIGHT, Boxed, PLAIN, field, if_on, wide}, window::{Kept, pen}};
use freya::prelude::*;

#[derive(Clone, Copy, PartialEq)]
enum Step { None, Name, Save, Key }

#[derive(PartialEq)]
pub struct Welcome { pub model: State_ }
impl Component for Welcome {
    fn render(&self) -> impl IntoElement {
        let model = self.model;
        let mut step = use_state(|| Step::None);
        let around = Platform::get().current_window().root_size;
        let around = *around.read();
        // The phone design is 844 high. Everything keeps its place as the window grows
        let k = (around.height / 844.).clamp(0.72, 1.25);
        let stops = [(0xFFBA7AECu32, 0.), (0xFF9F52DC, 10.), (0xFF8439C9, 18.), (0xFF6D29B0, 26.), (0xFF561E99, 34.), (0xFF41197A, 43.), (0xFF2F1159, 51.), (0xFF1F0B40, 59.), (0xFF15062D, 67.), (0xFF0D031B, 75.), (0xFF080210, 84.), (0xFF040108, 92.), (0xFF000000, 100.)];
        let sky = LinearGradient::new().dither(true).stops(stops.map(|(c, at)| GradientStop::new(Color::from(c), at)));
        rect().expanded().background(0xFF000000)
            .child(rect().width(Size::fill()).height(Size::px(540. * k)).background(sky))
            .child(rect().position(Position::new_absolute().left(((around.width - 304. * k) / 2.).round()).top(160. * k)).layer(1).child(Logo { size: 304. * k, plain: false }))
            .child(rect().position(Position::new_absolute().left(0.).top(60. * k)).layer(1).width(Size::percent(100.)).cross_align(Alignment::Center).child(txt("Shade", 19., 600, 24., -0.02)))
            .child(rect().position(Position::new_absolute().left(0.).top(around.height - 28. - 104. - 40. - 82.)).layer(2).width(Size::percent(100.)).cross_align(Alignment::Center).spacing(40.)
                .child(rect().cross_align(Alignment::Center).spacing(12.).child(txt("Talk in the shade", 40., 600, 46., -0.04)).child(txt("No phone number or email", 17., 400, 24., -0.01).color(QUIET)))
                .child(rect().width(Size::px(342.)).spacing(0.)
                    .child(wide("Create account", BRIGHT, 56., 17., move |_| step.set(Step::Name)))
                    .child(wide("Sign in", PLAIN, 48., 17., move |_| step.set(Step::Key)))))
            .maybe_child((step() != Step::None).then_some(Enter { model, step }))
    }
}

#[derive(PartialEq)]
struct Enter { model: State_, step: State<Step> }
impl Component for Enter {
    fn render(&self) -> impl IntoElement {
        let (model, mut step) = (self.model, self.step);
        let name = use_state(String::new);
        let mut seed = use_state(|| 1u32);
        let key = use_state(String::new);
        let mut busy = use_state(|| false);
        let mut wrong = use_state(String::new);
        let shut = move |_: Event<PressEventData>| if *busy.peek() { } else if *step.peek() == Step::Save { model::enter(model) } else { step.set(Step::None) };
        let done = move |r: Result<(), String>, next: Option<Step>| { busy.set(false); match (r, next) { (Err(p), _) => wrong.set(p), (_, Some(s)) => step.set(s), _ => model::enter(model) } };
        let (title, inner) = match step() {
            Step::Save => ("Save your login", {
                rect().width(Size::fill()).spacing(20.)
                    .child(rect().width(Size::fill()).padding(12.).corner_radius(20.).background(0xFF2E2E2E).horizontal().cross_align(Alignment::Center).spacing(12.).content(Content::Flex).child(picture(crate::model::face("", seed()), 48., 16.))
                        .child(rect().width(Size::flex(1.)).spacing(2.).child(line(name.read().trim().to_string(), 16., 500, 22., 0.)).child(txt("nsec1 ••••••••••••••", 14., 400, 20., 0.).color(0xFFB3B3B3))))
                    .child(rect().width(Size::fill()).padding((0., 4.)).child(txt("This key is the only way back into your account. We can’t reset it for you. Paste it into your password app.", 15., 400, 22., 0.).color(0xFFB3B3B3)))
                    .child(rect().width(Size::fill()).spacing(8.)
                        .child(wide("Copy my key", BRIGHT, 52., 16., move |_| {
                            let engine = model.peek().engine.clone();
                            if let Some(e) = engine && let Some(secret) = e.secret() { e.set_saved(); model::enter(model); model::copy_secret(model, secret); }
                        }))
                        .child(wide("Remind me later", PLAIN, 48., 16., move |_| model::enter(model))))
            }),
            Step::Key => ("Sign in", {
                let v = key.read().trim().to_string();
                let valid = v.len() == 63 && v.starts_with("nsec1") && v[5..].chars().all(|c| "023456789acdefghjklmnpqrstuvwxyz".contains(c));
                let (hint, bad) = if v.starts_with("npub") { ("That one is public. Paste the key that starts with nsec".into(), true) } else if v.len() >= 63 && !valid { ("This key has a typo. Try copying it again".into(), true) }
                    else if !wrong.read().is_empty() { (wrong.read().clone(), true) } else { ("It stays on this computer".to_string(), false) };
                let on = valid && !busy();
                let mut done = done;
                let go = move || {
                    let v = key.peek().trim().to_string();
                    if !on { return; }
                    busy.set(true);
                    model::ask(model, move |e| async move { e.sign_in(&v).await.map_err(|_| "This key has a typo. Try copying it again".to_string()) }, move |r| done(r, None));
                };
                let (mut a, mut b) = (go, go);
                rect().width(Size::fill()).spacing(8.)
                    .child(rect().padding((0., 0., 0., 4.)).child(txt("Private key", 15., 500, 20., 0.)))
                    .child(rect().width(Size::fill()).height(Size::px(52.)).padding((0., 16.)).corner_radius(16.).background(0xFF2E2E2E).main_align(Alignment::Center).font_size(16.).child(pen(key, "nsec1").width(Size::fill()).mode(InputMode::Hidden('•')).auto_focus(true).on_submit(move |_| a())))
                    .child(rect().padding((0., 0., 0., 4.)).child(txt(hint, 14., 400, 20., 0.).color(if bad { 0xFFFF9B93 } else { QUIET })))
                    .child(rect().width(Size::fill()).padding((8., 0., 0., 0.)).child(wide(if busy() { "Signing in" } else { "Sign in" }, if_on(on), 52., 16., move |_| b())))
            }),
            _ => ("Create account", {
                let named = !name.read().trim().is_empty() && !busy();
                let mut done = done;
                let make = move |_| {
                    if !named { return; }
                    busy.set(true);
                    let (who, face) = (name.peek().trim().chars().take(30).collect::<String>(), *seed.peek());
                    model::ask(model, move |e| async move { e.create(&who, face).await.map_err(|p| p.to_string()) }, move |r| done(r, Some(Step::Save)));
                };
                rect().width(Size::fill()).spacing(20.).cross_align(Alignment::Center)
                    .child(rect().width(Size::px(96.)).height(Size::px(96.)).on_press(move |_| *seed.write() += 1).child(picture(crate::model::face("", seed()), 96., 32.))
                        .child(rect().position(Position::new_absolute().left(70.).top(70.)).layer(2).width(Size::px(34.)).height(Size::px(34.)).padding(3.).corner_radius(17.).background(FIELD).child(rect().expanded().corner_radius(14.).background(0xFF3A3A3A).center().child(icon(icons::AGAIN, 16., WHITE).stroke(2.2)))))
                    .child(rect().width(Size::fill()).spacing(8.).child(rect().padding((0., 0., 0., 4.)).child(txt("Name", 15., 500, 20., 0.))).child(field(name, "What friends call you", true))
                        .maybe_child((!wrong.read().is_empty()).then(|| crate::pop::wrong(&wrong.read()))))
                    .child(wide(if busy() { "Creating" } else { "Continue" }, if_on(named), 52., 16., make))
            }),
        };
        Boxed { title: title.into(), back: None, shut: shut.into(), inner: Kept(inner.into_element()) }
    }
}

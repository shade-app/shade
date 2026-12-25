use shade::engine::{Engine, Setup};
use std::{cell::RefCell, rc::Rc};

fn main() {
    // --demo shows the design's own people, without an account or a network
    if std::env::args().any(|a| a == "--demo") { return freya::prelude::launch(shade::config(shade::window::demo)); }
    let run = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("threads");
    let opened = Setup::real().and_then(|setup| Engine::open(setup, run.handle().clone()));
    let (engine, updates) = match opened {
        Ok(v) => v,
        Err(problem) => {
            // Better no window than one that quietly starts an empty account over the old one
            rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("Shade can’t open your chats").set_description(format!("{problem}\n\nNothing was deleted. Close Shade and try again.")).show();
            return;
        }
    };
    let updates = Rc::new(RefCell::new(Some(updates)));
    let shown = engine.clone();
    freya::prelude::launch(shade::config(move || shade::window::live(shown.clone(), updates.clone())));
    run.block_on(engine.stop());
}

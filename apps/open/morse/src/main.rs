//! Telegraph: key Morse with one finger or two, hear a typed message, and learn the characters by ear.
mod code;
mod engine;
mod keyer;
mod koch;
mod store;
mod timing;
mod tone;
mod ui;

use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::Instant;

enum Message {
    Input(violet::Event),
    Sound(engine::Report),
}

fn main() {
    let mut screen = violet::Screen::open().expect("display");
    let input = violet::events().expect("input");
    violet::enable_multitouch();
    let (tx, rx) = channel();
    let sound = tx.clone();
    std::thread::spawn(move || {
        while let Ok(e) = input.recv() {
            if tx.send(Message::Input(e)).is_err() {
                return;
            }
        }
    });
    let mut app = ui::App::new(store::Store::new(store::DIR), move |r| {
        let _ = sound.send(Message::Sound(r));
    });
    let mut canvas = screen.canvas();
    println!("telegraph: ready");
    loop {
        let area = app.take_dirty().intersect(canvas.bounds());
        if !area.is_empty() {
            app.draw(&mut canvas, area);
            screen.show(&canvas, area);
        }
        let mut message = match app.next() {
            Some(at) => match rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
            None => match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => return,
            },
        };
        // everything that has come is taken before the next picture
        while let Some(m) = message {
            match m {
                Message::Input(e) if e.kind == violet::device::LIFECYCLE && e.value == violet::device::QUIT => {
                    app.leave();
                    return;
                }
                Message::Input(e) => app.input(&e),
                Message::Sound(r) => app.sound(r),
            }
            message = rx.try_recv().ok();
        }
        app.tick(Instant::now());
    }
}

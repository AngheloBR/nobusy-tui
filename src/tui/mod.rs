//! Arranque y restauración de la terminal y bucle de eventos.
//!
//! - Salida normal: `ratatui::restore()` tras el bucle.
//! - Panic: `ratatui::try_init()` instala un hook que restaura antes de imprimir.
//! - Ctrl+C: en raw mode llega como tecla y sale del bucle.
//! - SIGTERM / SIGHUP / SIGINT: activan `stop` y el bucle sale limpio; una segunda
//!   señal termina el proceso sin esperar al bucle.

pub mod app;
mod digits;
mod layout;
mod panels;
#[cfg(test)]
mod snapshot;
#[cfg(test)]
mod svg;
mod theme;
mod ui;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use ratatui::{
    DefaultTerminal,
    crossterm::event::{self, Event, KeyEventKind},
};

use crate::{notify::NotifySend, proc};
use app::{App, ProcSource};
use ui::Chrome;

const FRAME: Duration = Duration::from_millis(100);

pub fn run() -> anyhow::Result<()> {
    let stop = Arc::new(AtomicBool::new(false));
    for sig in [
        signal_hook::consts::SIGTERM,
        signal_hook::consts::SIGHUP,
        signal_hook::consts::SIGINT,
    ] {
        // Orden documentado por signal-hook: primero el comportamiento por defecto
        // condicionado al flag y después el registro. La primera señal activa `stop`
        // y el bucle sale limpio; una segunda, con el flag ya activo, termina el
        // proceso aunque el bucle esté bloqueado.
        signal_hook::flag::register_conditional_default(sig, Arc::clone(&stop))?;
        signal_hook::flag::register(sig, Arc::clone(&stop))?;
    }

    let mut app = App::new(
        Box::new(ProcSource::new()),
        Box::new(proc::SysKiller),
        Box::new(NotifySend::new()),
        rustix::process::getuid().as_raw(),
        proc::clock_hz(),
        Instant::now(),
    );
    // `try_init` en vez de `init`: si la terminal no se deja preparar, error limpio, sin panic.
    let mut terminal = match ratatui::try_init() {
        Ok(t) => t,
        Err(e) => {
            ratatui::restore();
            return Err(anyhow::Error::new(e).context("no se pudo preparar la terminal"));
        }
    };
    let res = event_loop(&mut terminal, &mut app, &stop);
    ratatui::restore();
    res
}

fn event_loop(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    stop: &AtomicBool,
) -> anyhow::Result<()> {
    let env = ui::env_label();
    let mut time = clock_now();
    let mut dirty = true;
    while !app.quit && !stop.load(Ordering::Relaxed) {
        dirty |= app.tick(Instant::now());
        // La cabecera muestra HH:MM: se redibuja al cambiar el minuto.
        let now_time = clock_now();
        if now_time != time {
            time = now_time;
            dirty = true;
        }
        if dirty {
            let chrome = Chrome {
                time: time.clone(),
                env: env.clone(),
            };
            let now = Instant::now();
            terminal.draw(|f| ui::draw(f, app, &chrome, now))?;
            dirty = false;
        }
        if event::poll(FRAME)? {
            match event::read()? {
                Event::Key(k) if k.kind == KeyEventKind::Press => {
                    app.on_key(k, Instant::now());
                    dirty = true;
                }
                Event::Resize(..) => dirty = true,
                _ => {}
            }
        }
    }
    Ok(())
}

fn clock_now() -> String {
    ui::clock(Some(jiff::Timestamp::now()))
}

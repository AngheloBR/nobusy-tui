//! Ventanas emergentes centradas: confirmar, cerrando, forzar, detalles y ayuda.

use std::time::Instant;

use jiff::Timestamp;
use ratatui::{
    Frame,
    layout::{Margin, Rect},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Clear, Paragraph},
};

use crate::{
    APP_NAME,
    proc::Sig,
    tui::{
        app::{App, Modal},
        theme::{DIM, ERR, FAINT, MUTED, TEXT, WARN, accent, bold, fg},
        ui::{ago, clock, ellipsize, key_hint, tilde, wrap},
    },
};

/// Ancho preferido de los modales (bordes incluidos).
const WIDTH: u16 = 64;
/// Columnas de margen a cada lado del texto, dentro del borde.
const PAD: usize = 2;

pub fn draw(f: &mut Frame, area: Rect, app: &App, modal: &Modal, now: Instant) {
    // Los modales se quedan dentro del marco de la terminal.
    let area = area.inner(Margin::new(1, 1));
    let w = WIDTH.min(area.width.saturating_sub(2)).max(1);
    // Ancho útil del texto.
    let text_w = usize::from(w).saturating_sub(2 + 2 * PAD);
    match modal {
        Modal::Confirm {
            pid,
            comm,
            ports,
            sig,
            origin,
            ..
        } => {
            let kill = *sig == Sig::Kill;
            let mut lines = vec![Line::default()];
            lines.extend(question(comm, *pid, ports, text_w));
            if let Some(o) = origin {
                lines.push(Line::default());
                lines.extend(note(&format!("⚠ {}.", o.warning()), text_w, WARN));
                let puerto = ports.first().copied().unwrap_or(0);
                lines.extend(note(&format!("Mejor: {}", o.advice(puerto)), text_w, MUTED));
            }
            if kill {
                lines.push(Line::default());
                lines.extend(note(
                    "SIGKILL termina el proceso al instante, sin avisarle.",
                    text_w,
                    DIM,
                ));
            }
            lines.push(Line::default());
            lines.push(hint(&[("⏎", "cerrar"), ("esc", "cancelar")]));
            let (title, color) = if kill {
                ("Forzar cierre (SIGKILL)", ERR)
            } else {
                ("cerrar", accent(0.5))
            };
            show(f, area, w, title, color, lines);
        }
        Modal::Closing {
            closer,
            comm,
            ports,
        } => {
            let secs = closer.elapsed(now).as_secs();
            let wait = closer.wait();
            let sig = match closer.sig {
                Sig::Term => "SIGTERM",
                Sig::Kill => "SIGKILL",
            };
            let frac = closer.elapsed(now).as_secs_f64() / wait.as_secs_f64().max(f64::EPSILON);
            let mut lines = vec![
                Line::default(),
                padded(
                    ellipsize(&format!("Cerrando {comm} (pid {})…", closer.pid), text_w),
                    bold(TEXT),
                ),
            ];
            if !ports.is_empty() {
                lines.push(padded(
                    ellipsize(&format!("Libera: {}", join(ports)), text_w),
                    fg(MUTED),
                ));
            }
            lines.push(Line::default());
            lines.push(bar(frac, text_w));
            lines.push(padded(
                format!("{sig} · {secs} s de {} s", wait.as_secs()),
                fg(DIM),
            ));
            show(f, area, w, "cerrando", accent(0.5), lines);
        }
        Modal::OfferForce { closer, comm, .. } => {
            let mut lines = vec![Line::default()];
            lines.extend(
                wrap(
                    &format!(
                        "{comm} sigue abierto tras {} s. ¿Forzar?",
                        closer.wait().as_secs()
                    ),
                    text_w,
                )
                .into_iter()
                .map(|l| padded(l, bold(TEXT))),
            );
            lines.extend(note(
                "SIGKILL lo termina al instante, sin avisarle.",
                text_w,
                DIM,
            ));
            lines.push(Line::default());
            lines.push(hint(&[("⏎", "forzar"), ("esc", "dejarlo")]));
            show(f, area, w, "no responde", WARN, lines);
        }
        Modal::Details => details(f, area, app, 76.min(area.width.saturating_sub(2)).max(1)),
        Modal::Help => help(f, area, w),
    }
}

/// «¿Cerrar node (pid 4242)? Libera: 3000, 3001»: en una línea si cabe; si no, en dos.
fn question(comm: &str, pid: u32, ports: &[u16], text_w: usize) -> Vec<Line<'static>> {
    let q = format!("¿Cerrar {comm} (pid {pid})?");
    let libera = (!ports.is_empty()).then(|| format!("Libera: {}", join(ports)));
    let one_line = match &libera {
        Some(l) => format!("{q} {l}"),
        None => q.clone(),
    };
    if Span::raw(one_line.as_str()).width() <= text_w {
        let mut spans = vec![pad(), Span::styled(q, bold(TEXT))];
        if let Some(l) = libera {
            spans.push(Span::styled(format!(" {l}"), fg(MUTED)));
        }
        return vec![Line::from(spans)];
    }
    let mut lines: Vec<Line<'static>> = wrap(&q, text_w)
        .into_iter()
        .map(|l| padded(l, bold(TEXT)))
        .collect();
    if let Some(l) = libera {
        lines.extend(wrap(&l, text_w).into_iter().map(|l| padded(l, fg(MUTED))));
    }
    lines
}

/// Texto de apoyo ajustado al ancho, con sangría.
fn note(text: &str, text_w: usize, color: Color) -> Vec<Line<'static>> {
    wrap(text, text_w)
        .into_iter()
        .map(|l| padded(l, fg(color)))
        .collect()
}

fn join(ports: &[u16]) -> String {
    ports
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Barra de progreso del plazo: degradado del acento hasta donde va.
fn bar(frac: f64, w: usize) -> Line<'static> {
    let filled = (frac.clamp(0.0, 1.0) * w as f64).round() as usize;
    let mut spans = vec![pad()];
    spans.extend((0..w).map(|i| {
        let c = if i < filled {
            accent(i as f64 / w.max(1) as f64)
        } else {
            FAINT
        };
        Span::styled("━", fg(c))
    }));
    Line::from(spans)
}

/// `⏎ cerrar · esc cancelar`
fn hint(pairs: &[(&str, &str)]) -> Line<'static> {
    let mut spans = vec![pad()];
    for (i, (k, d)) in pairs.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" · ", fg(FAINT)));
        }
        spans.extend(key_hint(k, d));
    }
    Line::from(spans)
}

fn pad() -> Span<'static> {
    Span::raw(" ".repeat(PAD))
}

/// Una línea de texto con la sangría del modal.
fn padded(text: String, style: Style) -> Line<'static> {
    Line::from(vec![pad(), Span::styled(text, style)])
}

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}

fn show(f: &mut Frame, area: Rect, w: u16, title: &str, border: Color, lines: Vec<Line<'static>>) {
    let h = u16::try_from(lines.len())
        .unwrap_or(u16::MAX)
        .saturating_add(2);
    let r = centered(area, w, h);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(fg(border))
        .title(Line::from(vec![
            Span::raw(" "),
            Span::styled(
                title.to_owned(),
                bold(if border == ERR { ERR } else { TEXT }),
            ),
            Span::raw(" "),
        ]));
    f.render_widget(Clear, r);
    f.render_widget(Paragraph::new(lines).block(block), r);
}

// ───────────────────────────── detalles ─────────────────────────────

fn details(f: &mut Frame, area: Rect, app: &App, w: u16) {
    const LABEL_W: usize = 12;
    let text_w = usize::from(w).saturating_sub(2 + 2 * PAD + LABEL_W).max(1);
    let row = |label: &str, value: &str| {
        Line::from(vec![
            pad(),
            Span::styled(format!("{label:<LABEL_W$}"), fg(DIM)),
            Span::styled(value.to_owned(), fg(TEXT)),
        ])
    };
    let Some(l) = app.selected() else {
        let lines = vec![
            Line::default(),
            padded("Ese puerto ya no está.".into(), fg(MUTED)),
            Line::default(),
            hint(&[("esc", "cerrar")]),
        ];
        show(f, area, w, "detalles", accent(0.5), lines);
        return;
    };
    let user = l.user.clone().unwrap_or_else(|| l.uid.to_string());
    let mut lines = vec![Line::default()];
    let title = match &l.owner {
        Some(o) => {
            let i = &o.info;
            // Alto que queda para el comando una vez puestas las demás filas y el pie.
            let fixed = 1 + 7 + 1 + 1 + 2 + usize::from(i.origin.is_some());
            let room = usize::from(area.height).saturating_sub(fixed).max(1);
            let mut cmd = wrap(&i.cmdline, text_w);
            if cmd.len() > room {
                cmd.truncate(room);
                if let Some(last) = cmd.last_mut() {
                    *last = ellipsize(&format!("{last}…"), text_w);
                }
            }
            for (n, part) in cmd.iter().enumerate() {
                lines.push(row(if n == 0 { "comando" } else { "" }, part));
            }
            let home = std::env::var("HOME").ok();
            let cwd = i
                .cwd
                .as_deref()
                .map_or_else(|| "—".to_owned(), |p| tilde(p, home.as_deref()));
            lines.push(row("carpeta", &cwd));
            lines.push(row("puertos", &join(&app.snap.ports_of(i.pid))));
            if let Some(origen) = &i.origin {
                lines.push(row("origen", &origen.label()));
            }
            lines.push(row("pid", &i.pid.to_string()));
            lines.push(row("usuario", &user));
            let since = match i.started {
                Some(t) => format!(
                    "{} · {}",
                    clock(Some(t)),
                    ago(Timestamp::now().as_second() - t.as_second())
                ),
                None => "—".to_owned(),
            };
            lines.push(row("desde", &since));
            lines.push(row("conexiones", &o.conns.to_string()));
            i.comm.clone()
        }
        None => {
            lines.push(row("puertos", &l.port.to_string()));
            lines.push(row("usuario", &user));
            lines.push(Line::default());
            lines.push(Line::from(vec![
                pad(),
                Span::styled(
                    if app.me == 0 {
                        "No se ve el proceso.".to_owned()
                    } else {
                        format!("No se ve el proceso. Prueba sudo {APP_NAME}.")
                    },
                    fg(WARN),
                ),
            ]));
            l.service
                .map_or_else(|| "sin dueño".to_owned(), str::to_owned)
        }
    };
    lines.push(Line::default());
    lines.push(hint(&[("esc", "cerrar")]));
    show(f, area, w, &title, accent(0.5), lines);
}

// ───────────────────────────── ayuda ─────────────────────────────

fn help(f: &mut Frame, area: Rect, w: u16) {
    const ROWS: [(&str, &str); 9] = [
        ("↑ ↓", "mover la selección"),
        ("PgUp PgDn", "saltar 10 filas"),
        ("Home End", "primera · última"),
        ("⏎", "detalles del proceso"),
        ("/", "buscar por puerto o programa"),
        ("tab", "siguiente filtro"),
        ("k", "cerrar el proceso (pide confirmar)"),
        ("K", "forzar con SIGKILL (pide confirmar)"),
        ("w", "avisar cuando el puerto se libere"),
    ];
    let mut lines: Vec<Line<'static>> = ROWS
        .iter()
        .map(|(k, d)| {
            Line::from(vec![
                pad(),
                Span::styled(format!("{k:<10}"), bold(accent(0.35))),
                Span::styled((*d).to_owned(), fg(TEXT)),
            ])
        })
        .collect();
    lines.push(Line::default());
    lines.push(hint(&[("esc", "cerrar"), ("q", "salir")]));
    show(f, area, w, "atajos", accent(0.5), lines);
}

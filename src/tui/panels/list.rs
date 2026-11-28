//! Lista «en escucha»: un puerto por fila, con filtro, búsqueda y selección.

use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    text::{Line, Span},
    widgets::Paragraph,
};

use crate::{
    model::{Filter, Listener, counts},
    net::{Proto, Scope},
    tui::{
        app::App,
        theme::{DIM, FAINT, MUTED, OK, TEXT, WARN, accent, bold, fg},
        ui::{clock, fit, right_title, spans_block, width},
    },
};

const FILTERS: [Filter; 4] = [Filter::All, Filter::Mine, Filter::System, Filter::Exposed];
const PORT_W: usize = 9;
/// Ancho de SERVICIO: más holgado cuando sobra pantalla («Cockpit / Prometheus»).
const SERVICE_W: usize = 12;
const SERVICE_WIDE_W: usize = 22;
const PID_W: usize = 6;
const SCOPE_W: usize = 7;
const SINCE_W: usize = 5;
/// Ancho mínimo de PROGRAMA para que quepa «de sistema 🔒».
const PROGRAM_MIN: usize = 13;
const MARKER_W: usize = 2;

/// Qué columnas se dibujan: al faltar ancho caen primero DESDE y luego SERVICIO.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Columns {
    service: bool,
    service_w: usize,
    since: bool,
    /// Espacios entre columnas.
    gap: usize,
    program: usize,
}

fn columns(w: usize) -> Columns {
    let gap = match w {
        90.. => 3,
        70.. => 2,
        _ => 1,
    };
    let service_w = if w >= 100 { SERVICE_WIDE_W } else { SERVICE_W };
    let fixed = |service: bool, since: bool| {
        let cols = [
            (true, PORT_W),
            (service, service_w),
            (true, PID_W),
            (true, SCOPE_W),
            (since, SINCE_W),
        ];
        let shown = cols.iter().filter(|(on, _)| *on).count();
        // PROGRAMA cuenta como una columna más.
        let widths: usize = cols.iter().filter(|(on, _)| *on).map(|(_, w)| w).sum();
        MARKER_W + widths + gap * shown
    };
    for (service, since) in [(true, true), (true, false), (false, false)] {
        let used = fixed(service, since);
        if used + PROGRAM_MIN <= w || (!service && !since) {
            return Columns {
                service,
                service_w,
                since,
                gap,
                program: w.saturating_sub(used).max(1),
            };
        }
    }
    unreachable!("el último caso siempre devuelve")
}

pub fn draw(f: &mut Frame, area: Rect, app: &App) {
    let visible = app.visible();
    let aw = usize::from(area.width).saturating_sub(2);

    let mut left = vec![Span::styled("en escucha", bold(TEXT))];
    if let Some(q) = app.query.as_deref().filter(|q| !q.is_empty()) {
        left.push(Span::styled(" · ", fg(FAINT)));
        left.push(Span::styled(format!("«{q}»"), bold(accent(0.35))));
    }
    // Los contadores van a la derecha si caben junto al título; si no, solo el filtro activo.
    let left_w = 2 + width(&left);
    let mut block = spans_block(left, accent(0.5));
    let full = counts_spans(app, false);
    let counts = if left_w + 2 + width(&full) + 2 <= aw {
        full
    } else {
        counts_spans(app, true)
    };
    if left_w + 2 + width(&counts) + 2 <= aw {
        block = block.title(right_title(counts));
    }

    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    if visible.is_empty() {
        let (msg, hint) = empty_message(app);
        let mut lines = vec![Line::styled(msg, fg(MUTED))];
        if let Some(h) = hint {
            lines.push(Line::styled(h, fg(DIM)));
        }
        let pad = (usize::from(inner.height).saturating_sub(lines.len()) / 2) as u16;
        let r = Rect::new(inner.x, inner.y + pad, inner.width, inner.height - pad);
        f.render_widget(Paragraph::new(lines).alignment(Alignment::Center), r);
        return;
    }

    // Un hueco a la derecha para que la última columna no pegue con el borde.
    let inner = Rect::new(
        inner.x,
        inner.y,
        inner.width.saturating_sub(1).max(1),
        inner.height,
    );
    let cols = columns(usize::from(inner.width));
    f.render_widget(
        Paragraph::new(header_line(&cols)),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );
    let rows_area = Rect::new(inner.x, inner.y + 1, inner.width, inner.height - 1);
    let cap = usize::from(rows_area.height);
    // La selección siempre a la vista: la ventana avanza cuando se sale por abajo.
    let top = (app.index + 1).saturating_sub(cap);
    let lines: Vec<Line> = visible
        .iter()
        .enumerate()
        .skip(top)
        .take(cap)
        .map(|(i, l)| row_line(l, i == app.index, &cols))
        .collect();
    f.render_widget(Paragraph::new(lines), rows_area);
}

fn empty_message(app: &App) -> (String, Option<String>) {
    match (app.query.as_deref().filter(|q| !q.is_empty()), app.filter) {
        (Some(q), _) => (
            format!("Nada coincide con «{q}»"),
            Some("esc borra la búsqueda".into()),
        ),
        (None, Filter::All) => ("Nada escucha ahora mismo".into(), None),
        (None, f) => (
            format!("Nada en «{}»", f.label()),
            Some("tab cambia de filtro".into()),
        ),
    }
}

/// `todos 9 · tuyos 4 · sistema 3 · expuestos 2` con el filtro activo resaltado.
/// `only_active`: solo ese (cuando falta ancho).
fn counts_spans(app: &App, only_active: bool) -> Vec<Span<'static>> {
    let n = counts(&app.snap, app.me);
    let mut spans = Vec::new();
    for (f, n) in FILTERS.into_iter().zip(n) {
        let active = f == app.filter;
        if only_active && !active {
            continue;
        }
        if !spans.is_empty() {
            spans.push(Span::styled(" · ", fg(FAINT)));
        }
        let style = if active { bold(accent(0.4)) } else { fg(DIM) };
        spans.push(Span::styled(format!("{} {n}", f.label()), style));
    }
    spans
}

fn header_line(c: &Columns) -> Line<'static> {
    let gap = " ".repeat(c.gap);
    let mut s = " ".repeat(MARKER_W);
    s += &fit("PUERTO", PORT_W);
    s += &gap;
    if c.service {
        s += &fit("SERVICIO", c.service_w);
        s += &gap;
    }
    s += &fit("PROGRAMA", c.program);
    s += &gap;
    s += &fit("PID", PID_W);
    s += &gap;
    s += &fit("ALCANCE", SCOPE_W);
    if c.since {
        s += &gap;
        s += &fit("DESDE", SINCE_W);
    }
    Line::styled(s, bold(DIM))
}

fn row_line(l: &Listener, selected: bool, c: &Columns) -> Line<'static> {
    let gap = || Span::raw(" ".repeat(c.gap));
    let text = |s: String| {
        if selected {
            Span::styled(s, bold(TEXT))
        } else {
            Span::styled(s, fg(TEXT))
        }
    };
    let marker = if selected {
        Span::styled("› ", bold(accent(0.5)))
    } else {
        Span::raw("  ")
    };
    let port_style = if selected {
        bold(accent(0.5))
    } else {
        fg(TEXT)
    };
    let mut spans = vec![marker];
    spans.push(Span::styled(l.port.to_string(), port_style));
    let port_used = l.port.to_string().len();
    let proto = if l.proto == Proto::Udp { " udp" } else { "" };
    spans.push(Span::styled(proto, fg(DIM)));
    spans.push(Span::raw(
        " ".repeat(PORT_W.saturating_sub(port_used + proto.len())),
    ));
    spans.push(gap());
    if c.service {
        let s = l.service.unwrap_or("—");
        spans.push(Span::styled(
            fit(s, c.service_w),
            fg(if l.service.is_some() { MUTED } else { DIM }),
        ));
        spans.push(gap());
    }
    match &l.owner {
        Some(o) => spans.push(text(fit(&o.info.comm, c.program))),
        None => spans.push(Span::styled(fit("de sistema 🔒", c.program), fg(MUTED))),
    }
    spans.push(gap());
    let pid = l
        .owner
        .as_ref()
        .map_or_else(|| "—".to_owned(), |o| o.info.pid.to_string());
    spans.push(Span::styled(
        fit(&pid, PID_W),
        fg(if l.owner.is_some() { MUTED } else { DIM }),
    ));
    spans.push(gap());
    spans.push(match l.scope {
        Scope::Local => Span::styled(fit("● LOCAL", SCOPE_W), fg(OK)),
        Scope::Network => Span::styled(fit("▲ RED", SCOPE_W), fg(WARN)),
    });
    if c.since {
        spans.push(gap());
        let since = l.owner.as_ref().and_then(|o| o.info.started);
        spans.push(Span::styled(fit(&clock(since), SINCE_W), fg(DIM)));
    }
    Line::from(spans)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columnas_caen_por_prioridad() {
        let c = columns(54);
        assert!(c.service && !c.since, "{c:?}");
        assert!(c.program >= PROGRAM_MIN);
        let c = columns(40);
        assert!(!c.service && !c.since, "{c:?}");
        let c = columns(110);
        assert!(c.service && c.since && c.gap == 3, "{c:?}");
    }

    #[test]
    fn las_columnas_ocupan_justo_el_ancho() {
        for w in 20..200 {
            let c = columns(w);
            let line = header_line(&c);
            if w >= MARKER_W + 40 {
                assert_eq!(line.width(), w, "ancho {w}: {c:?}");
            }
        }
    }
}

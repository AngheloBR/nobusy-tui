//! Tarjeta del proceso seleccionado: quién es, qué ejecuta y desde cuándo.

use jiff::Timestamp;
use ratatui::{
    Frame,
    layout::{Margin, Rect},
    text::{Line, Span},
    widgets::Paragraph,
};

use crate::{
    APP_NAME,
    model::Listener,
    tui::{
        app::App,
        theme::{BORDER, DIM, MUTED, OK, TEXT, WARN, bold, fg},
        ui::{ago, clock, ellipsize, ellipsize_start, panel_block, right_title, tilde},
    },
};

/// Ancho de la columna de etiquetas («conexiones» es la más larga).
const LABEL_W: usize = 11;

pub fn draw(f: &mut Frame, area: Rect, app: &App) {
    let sel = app.selected();
    let owner = sel.and_then(|l| l.owner.as_ref());
    let title = match (sel, owner) {
        (_, Some(o)) => o.info.comm.clone(),
        (Some(l), None) => l
            .service
            .map_or_else(|| "sin dueño".to_owned(), str::to_owned),
        (None, _) => "proceso".to_owned(),
    };
    let mut block = panel_block(
        &ellipsize(&title, usize::from(area.width).saturating_sub(19)),
        BORDER,
        TEXT,
    );
    if let Some(l) = sel {
        let mine = owner.is_some_and(|_| l.uid == app.me);
        block = block.title(right_title(vec![if mine {
            Span::styled("● TUYO", bold(OK))
        } else {
            Span::styled("de sistema 🔒", fg(MUTED))
        }]));
    }
    let inner = block.inner(area);
    f.render_widget(block, area);
    let inner = inner.inner(Margin::new(1, 0));
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let value_w = usize::from(inner.width).saturating_sub(LABEL_W);
    let mut lines = match sel {
        None => vec![Line::styled("no hay nada seleccionado", fg(DIM))],
        Some(l) => rows(l, value_w, app.me != 0),
    };
    // Sin alto para los huecos entre grupos, se quitan.
    if lines.len() > usize::from(inner.height) {
        lines.retain(|l| l.width() > 0);
    }
    // Centrado en vertical si sobra alto.
    let spare = usize::from(inner.height).saturating_sub(lines.len());
    let top = u16::try_from(spare / 2).unwrap_or(0);
    let body = Rect::new(inner.x, inner.y + top, inner.width, inner.height - top);
    f.render_widget(Paragraph::new(lines), body);
}

fn row(label: &str, value: Span<'static>) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{label:<LABEL_W$}"), fg(DIM)),
        value,
    ])
}

/// `sudo`: sugerir `sudo` cuando falta el dueño (no tiene sentido siendo root).
fn rows(l: &Listener, value_w: usize, sudo: bool) -> Vec<Line<'static>> {
    let text = |s: &str| Span::styled(s.to_owned(), fg(TEXT));
    let service = l.service.map_or_else(|| Span::styled("—", fg(DIM)), text);
    let user = l.user.clone().unwrap_or_else(|| l.uid.to_string());

    let Some(o) = &l.owner else {
        let mut lines = vec![
            row("servicio", service),
            row("usuario", text(&user)),
            Line::default(),
            Line::styled("no se ve el proceso", fg(WARN)),
        ];
        if sudo {
            lines.push(Line::styled(format!("prueba sudo {APP_NAME}"), fg(DIM)));
        }
        return lines;
    };
    let i = &o.info;
    let home = std::env::var("HOME").ok();
    let cwd = i
        .cwd
        .as_deref()
        .map_or_else(|| "—".to_owned(), |p| tilde(p, home.as_deref()));
    let since = match i.started {
        Some(t) => format!(
            "{} · {}",
            clock(Some(t)),
            ago(Timestamp::now().as_second() - t.as_second())
        ),
        None => "—".to_owned(),
    };
    let conns = match o.conns {
        0 => "ninguna".to_owned(),
        1 => "1 activa".to_owned(),
        n => format!("{n} activas"),
    };
    let mut lines = vec![row("servicio", service)];
    if let Some(origen) = &i.origin {
        lines.push(row(
            "origen",
            Span::styled(ellipsize(&origen.label(), value_w), fg(WARN)),
        ));
    }
    lines.extend([
        row("comando", text(&ellipsize(&i.cmdline, value_w))),
        row("carpeta", text(&ellipsize_start(&cwd, value_w))),
        Line::default(),
        row("pid", text(&i.pid.to_string())),
        row("usuario", text(&user)),
        row("desde", text(&since)),
        row("conexiones", text(&conns)),
    ]);
    lines
}

//! Mapa de puertos: una línea de 0 a 65535 en tres tramos, con un punto por socket.

use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::Paragraph,
};

use crate::{
    net::Scope,
    tui::{
        app::App,
        layout::map_column,
        theme::{BORDER, DIM, FAINT, MUTED, OK, WARN, accent, bold, fg},
        ui::{panel_block, right_title, width},
    },
};

const LABELS: &str = "0 · sistema · 1024 · desarrollo · 10000 · altos · 65535";

pub fn draw(f: &mut Frame, area: Rect, app: &App) {
    let mut block = panel_block("mapa de puertos", BORDER, MUTED);
    // Las etiquetas de los tramos, solo si caben junto al título.
    let labels = vec![Span::styled(LABELS, fg(DIM))];
    if 2 + "mapa de puertos".len() + 2 + width(&labels) + 2
        <= usize::from(area.width).saturating_sub(2)
    {
        block = block.title(right_title(labels));
    }
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let w = usize::from(inner.width);
    let mut cells: Vec<(&str, Style)> = vec![("·", fg(FAINT)); w];
    let col = |port| usize::from(map_column(port, inner.width));
    // Primero los locales y luego los de red (más importantes); la selección encima de todo.
    for scope in [Scope::Local, Scope::Network] {
        for l in app.snap.listeners.iter().filter(|l| l.scope == scope) {
            cells[col(l.port)] = match scope {
                Scope::Local => ("●", fg(OK)),
                Scope::Network => ("▲", fg(WARN)),
            };
        }
    }
    if let Some(l) = app.selected() {
        let glyph = if l.scope == Scope::Local {
            "●"
        } else {
            "▲"
        };
        cells[col(l.port)] = (glyph, bold(accent(0.5)));
    }
    let line = Line::from(
        cells
            .into_iter()
            .map(|(s, style)| Span::styled(s, style))
            .collect::<Vec<_>>(),
    );
    f.render_widget(
        Paragraph::new(line),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );
}

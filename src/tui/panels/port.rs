//! Panel del puerto seleccionado: número en dígitos grandes, dirección y CPU/RAM.

use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Layout, Rect},
    text::{Line, Span},
    widgets::Paragraph,
};

use crate::{
    model::Listener,
    net::Scope,
    sampler::Sampler,
    tui::{
        app::App,
        digits::{self, Scale},
        theme::{BORDER, DIM, FAINT, IDLE_DIGITS, MUTED, OK, TEXT, WARN, accent, bold, fg},
        ui::panel_block,
    },
};

const LEVELS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
/// Puntos de historial que dibuja cada sparkline como máximo.
const SPARK_MAX: usize = 12;
/// Un pico de CPU por debajo de esto no estira la escala: la actividad ligera se ve ligera.
const CPU_FLOOR: f64 = 10.0;

pub fn draw(f: &mut Frame, area: Rect, app: &App, sparks: bool) {
    let block = panel_block("puerto", BORDER, MUTED);
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    let sel = app.selected();
    let text = sel.map_or_else(|| "---".to_owned(), |l| l.port.to_string());
    let w = usize::from(inner.width);
    // Quedan libres: la línea de dirección y, si toca, la de CPU y RAM.
    let rest = 1 + usize::from(sparks);
    let avail = usize::from(inner.height).saturating_sub(rest);
    let scale = [Scale::BIG, Scale::WIDE, Scale::SMALL]
        .into_iter()
        .find(|s| digits::width(&text, *s) <= w && s.rows() <= avail)
        .unwrap_or(Scale::SMALL);
    let rows = u16::try_from(scale.rows()).unwrap_or(5);

    // El sobrante separa los bloques (dígitos / dirección / sparks) y centra el conjunto.
    let mut spare = inner
        .height
        .saturating_sub(rows + u16::try_from(rest).unwrap_or(1));
    let gap1 = spare.min(1);
    spare -= gap1;
    let gap2 = if sparks { spare.min(1) } else { 0 };
    spare -= gap2;
    let [_, digits_r, _, info_r, _, sparks_r, _] = Layout::vertical([
        Constraint::Length(spare / 2),
        Constraint::Length(rows),
        Constraint::Length(gap1),
        Constraint::Length(1),
        Constraint::Length(gap2),
        Constraint::Length(u16::from(sparks)),
        Constraint::Fill(1),
    ])
    .areas(inner);

    f.render_widget(
        Paragraph::new(digit_lines(&text, scale, sel.is_some())).alignment(Alignment::Center),
        digits_r,
    );
    f.render_widget(
        Paragraph::new(info_line(sel)).alignment(Alignment::Center),
        info_r,
    );
    if sparks {
        f.render_widget(
            Paragraph::new(spark_line(app, sel, w)).alignment(Alignment::Center),
            sparks_r,
        );
    }
}

/// Dígitos con el degradado del acento repartido por columnas.
fn digit_lines(text: &str, scale: Scale, live: bool) -> Vec<Line<'static>> {
    let last = digits::width(text, scale).saturating_sub(1).max(1) as f64;
    digits::render(text, scale)
        .into_iter()
        .map(|row| {
            Line::from(
                row.chars()
                    .enumerate()
                    .map(|(x, c)| {
                        let color = if live {
                            accent(x as f64 / last)
                        } else {
                            IDLE_DIGITS
                        };
                        Span::styled(c.to_string(), fg(color))
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .collect()
}

/// `tcp · local · 127.0.0.1`
fn info_line(sel: Option<&Listener>) -> Line<'static> {
    let Some(l) = sel else {
        return Line::styled("nada que mostrar", fg(DIM));
    };
    let sep = || Span::styled(" · ", fg(FAINT));
    let (scope, color) = match l.scope {
        Scope::Local => ("local", OK),
        Scope::Network => ("red", WARN),
    };
    Line::from(vec![
        Span::styled(l.proto.as_str(), fg(MUTED)),
        sep(),
        Span::styled(scope, fg(color)),
        sep(),
        Span::styled(l.addr.to_string(), fg(DIM)),
    ])
}

/// `CPU ▁▂▃ 4%   RAM ▃▄ 182 MB`; con `—` si el proceso no es visible.
fn spark_line(app: &App, sel: Option<&Listener>, w: usize) -> Line<'static> {
    if sel.is_none() {
        return Line::default();
    }
    let Some(s) = app
        .sampler
        .as_ref()
        .filter(|_| sel.is_some_and(|l| l.owner.is_some()))
    else {
        return Line::from(vec![
            Span::styled("CPU ", fg(DIM)),
            Span::styled("—", fg(FAINT)),
            Span::raw("   "),
            Span::styled("RAM ", fg(DIM)),
            Span::styled("—", fg(FAINT)),
        ]);
    };
    sampler_spans(s, w)
}

fn sampler_spans(s: &Sampler, w: usize) -> Line<'static> {
    let cpu: Vec<f64> = s.cpu().iter().copied().collect();
    let ram: Vec<f64> = s.ram().iter().map(|&b| b as f64).collect();
    let cpu_now = cpu.last().map(|v| format!("{v:.0}%"));
    let ram_now = ram.last().map(|&b| format!("{:.0} MB", b / 1_048_576.0));

    // Texto fijo: «CPU », « 100%», tres espacios, «RAM » y « 1024 MB».
    let fixed = 4 + 5 + 3 + 4 + 8;
    let n = (w.saturating_sub(fixed) / 2).min(SPARK_MAX);

    let cpu_hi = cpu.iter().copied().fold(CPU_FLOOR, f64::max);
    let (ram_lo, ram_hi) = ram
        .iter()
        .fold((f64::MAX, 0.0_f64), |(lo, hi), &v| (lo.min(v), hi.max(v)));
    let mut spans = vec![Span::styled("CPU ", fg(DIM))];
    if n > 0 && !cpu.is_empty() {
        spans.push(Span::styled(spark(&cpu, 0.0, cpu_hi, n), fg(accent(0.2))));
        spans.push(Span::raw(" "));
    }
    spans.push(value(cpu_now));
    spans.push(Span::raw("   "));
    spans.push(Span::styled("RAM ", fg(DIM)));
    if n > 0 && !ram.is_empty() {
        spans.push(Span::styled(
            spark(&ram, ram_lo, ram_hi, n),
            fg(accent(0.8)),
        ));
        spans.push(Span::raw(" "));
    }
    spans.push(value(ram_now));
    Line::from(spans)
}

fn value(v: Option<String>) -> Span<'static> {
    match v {
        Some(t) => Span::styled(t, bold(TEXT)),
        None => Span::styled("—", fg(FAINT)),
    }
}

/// Los últimos `n` valores como bloques de ocho alturas entre `lo` y `hi`.
/// Una serie plana (o de un solo punto) se dibuja a media altura.
fn spark(values: &[f64], lo: f64, hi: f64, n: usize) -> String {
    let tail = &values[values.len().saturating_sub(n)..];
    tail.iter()
        .map(|&v| {
            let t = if hi > lo {
                ((v - lo) / (hi - lo)).clamp(0.0, 1.0)
            } else {
                0.4
            };
            LEVELS[(t * 7.0).round() as usize]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spark_escala_entre_lo_y_hi() {
        assert_eq!(spark(&[0.0, 5.0, 10.0], 0.0, 10.0, 8), "▁▅█");
        assert_eq!(spark(&[3.0, 3.0], 3.0, 3.0, 8), "▄▄");
        assert_eq!(spark(&[1.0, 2.0, 3.0, 4.0], 0.0, 4.0, 2), "▆█");
        assert_eq!(spark(&[], 0.0, 1.0, 4), "");
    }

    #[test]
    fn spark_acota_fuera_de_rango() {
        assert_eq!(spark(&[-5.0, 50.0], 0.0, 10.0, 4), "▁█");
    }
}

//! Dibujo: marco con cabecera y pie en el borde, paneles y modales.

use std::time::Instant;

use jiff::{Timestamp, tz::TimeZone};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Layout, Rect},
    style::Color,
    text::{Line, Span},
    widgets::{Block, BorderType, Paragraph},
};

use super::{
    app::{App, Level, REFRESH},
    layout::{self, MIN_H, MIN_W},
    panels,
    theme::{BORDER, DIM, ERR, FAINT, MUTED, OK, TEXT, WARN, accent, bold, fg},
};
use crate::APP_NAME;

/// Lo que cambia por fotograma y no sale del estado de la aplicación.
pub struct Chrome {
    /// Hora local `HH:MM`.
    pub time: String,
    /// Sesión y terminal (`X11 · kitty`); vacío si no se conocen.
    pub env: String,
}

pub fn draw(f: &mut Frame, app: &App, chrome: &Chrome, now: Instant) {
    let area = f.area();
    let Some(screen) = layout::compute(area) else {
        too_small(f, area);
        return;
    };
    f.render_widget(
        Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(fg(BORDER)),
        area,
    );
    draw_header(f, area, app, chrome);
    draw_footer(f, area, app, now);
    if let Some((port, card)) = screen.top {
        panels::port::draw(f, port, app, screen.sparks);
        panels::card::draw(f, card, app);
    }
    panels::list::draw(f, screen.list, app);
    if let Some(map) = screen.map {
        panels::map::draw(f, map, app);
    }
    if let Some(modal) = &app.modal {
        panels::modal::draw(f, area, app, modal, now);
    }
}

/// Sesión gráfica y terminal del entorno, para la cabecera. Vacío si no hay nada.
pub fn env_label() -> String {
    let var = |k: &str| std::env::var(k).ok();
    env_text(
        var("XDG_SESSION_TYPE").as_deref(),
        var("TERM_PROGRAM").or_else(|| var("TERM")).as_deref(),
    )
}

/// `x11` → `X11`, `wayland` → `Wayland`; el resto tal cual. Se unen con « · ».
fn env_text(session: Option<&str>, term: Option<&str>) -> String {
    let session = session.filter(|s| !s.is_empty()).map(|s| match s {
        "x11" => "X11".to_owned(),
        "wayland" => "Wayland".to_owned(),
        otro => otro.to_owned(),
    });
    let term = term.filter(|s| !s.is_empty()).map(str::to_owned);
    [session, term]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

// ───────────────────────────── piezas ─────────────────────────────

pub fn panel_block(title: &str, border: Color, title_color: Color) -> Block<'static> {
    spans_block(
        vec![Span::styled(title.to_owned(), bold(title_color))],
        border,
    )
}

/// Panel redondeado con un título hecho de varios tramos.
pub fn spans_block(mut title: Vec<Span<'static>>, border: Color) -> Block<'static> {
    title.insert(0, Span::styled(" ", fg(border)));
    title.push(Span::styled(" ", fg(border)));
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(fg(border))
        .title(Line::from(title))
}

/// Título alineado a la derecha del borde superior, con un espacio a cada lado.
pub fn right_title(mut spans: Vec<Span<'static>>) -> Line<'static> {
    spans.insert(0, Span::raw(" "));
    spans.push(Span::raw(" "));
    Line::from(spans).alignment(Alignment::Right)
}

pub fn gradient(text: &str) -> Vec<Span<'static>> {
    let n = text.chars().count().max(2) - 1;
    text.chars()
        .enumerate()
        .map(|(i, c)| Span::styled(c.to_string(), bold(accent(i as f64 / n as f64))))
        .collect()
}

pub fn width(spans: &[Span]) -> usize {
    spans.iter().map(Span::width).sum()
}

/// Recorta a `max` columnas con «…» al final si hace falta.
pub fn ellipsize(s: &str, max: usize) -> String {
    if Span::raw(s).width() <= max {
        return s.to_owned();
    }
    let mut out = String::new();
    for c in s.chars() {
        if Span::raw(format!("{out}{c}…")).width() > max {
            break;
        }
        out.push(c);
    }
    out.push('…');
    out
}

/// Como `ellipsize`, pero conserva el final (lo útil de una ruta).
pub fn ellipsize_start(s: &str, max: usize) -> String {
    if Span::raw(s).width() <= max {
        return s.to_owned();
    }
    let mut out = String::new();
    for c in s.chars().rev() {
        if Span::raw(format!("…{c}{out}")).width() > max {
            break;
        }
        out.insert(0, c);
    }
    format!("…{out}")
}

/// `s` recortado y rellenado con espacios hasta `w` columnas.
pub fn fit(s: &str, w: usize) -> String {
    let s = ellipsize(s, w);
    let pad = w.saturating_sub(Span::raw(s.as_str()).width());
    format!("{s}{}", " ".repeat(pad))
}

/// Ruta con `$HOME` abreviado a `~`.
pub fn tilde(path: &std::path::Path, home: Option<&str>) -> String {
    let p = path.to_string_lossy();
    match home.filter(|h| !h.is_empty() && *h != "/") {
        Some(h) if p == h => "~".to_owned(),
        Some(h) => match p.strip_prefix(h).and_then(|r| r.strip_prefix('/')) {
            Some(rest) => format!("~/{rest}"),
            None => p.into_owned(),
        },
        None => p.into_owned(),
    }
}

/// Hora local `HH:MM` de un instante; `—` si no se conoce.
pub fn clock(ts: Option<Timestamp>) -> String {
    ts.map_or_else(
        || "—".to_owned(),
        |t| {
            t.to_zoned_datetime(TimeZone::system())
                .strftime("%H:%M")
                .to_string()
        },
    )
}

/// «hace 5 s», «hace 12 min», «hace 2 h», «hace 3 d».
pub fn ago(secs: i64) -> String {
    let s = secs.max(0);
    match s {
        0..60 => format!("hace {s} s"),
        60..3600 => format!("hace {} min", s / 60),
        3600..86400 => format!("hace {} h", s / 3600),
        _ => format!("hace {} d", s / 86400),
    }
}

/// Parte `text` en líneas de como mucho `max` columnas, sin partir palabras
/// (salvo las que no caben solas).
pub fn wrap(text: &str, max: usize) -> Vec<String> {
    let max = max.max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let mut word = word;
        if Span::raw(word).width() > max {
            // Palabra más larga que la línea: se corta por caracteres en una sola
            // pasada (sin recalcular el ancho de lo ya recorrido).
            if !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
            }
            let (mut start, mut ancho) = (0, 0);
            for (i, c) in word.char_indices() {
                let mut buf = [0u8; 4];
                let w = Span::raw(&*c.encode_utf8(&mut buf)).width();
                // Un solo carácter más ancho que `max` se emite igual para avanzar.
                if ancho + w > max && i > start {
                    lines.push(word[start..i].to_owned());
                    (start, ancho) = (i, 0);
                }
                ancho += w;
            }
            word = &word[start..];
            if ancho > max {
                lines.push(word.to_owned());
                continue;
            }
        }
        let extra = usize::from(!cur.is_empty());
        if Span::raw(cur.as_str()).width() + extra + Span::raw(word).width() > max {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() || lines.is_empty() {
        lines.push(cur);
    }
    lines
}

fn too_small(f: &mut Frame, area: Rect) {
    let [_, mid, _] = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(2),
        Constraint::Fill(1),
    ])
    .areas(area);
    let p = Paragraph::new(vec![
        Line::styled(
            format!("agranda la terminal · mínimo {MIN_W}×{MIN_H}"),
            bold(WARN),
        ),
        Line::styled(format!("ahora {}×{}", area.width, area.height), fg(DIM)),
    ])
    .alignment(Alignment::Center);
    f.render_widget(p, mid);
}

// ───────────────────────────── borde: cabecera y pie ─────────────────────────────

/// Línea de borde `╭─ a ──── b ──── c ── d ─╮` con los `segments` separados por tramos
/// de `─`. El último hueco entre cuatro segmentos (entorno y hora) es corto.
/// `None` si no caben.
fn border_row(
    total: usize,
    (left, right): (&'static str, &'static str),
    segments: Vec<Vec<Span<'static>>>,
) -> Option<Line<'static>> {
    let n = segments.len();
    let used: usize = segments.iter().map(|s| width(s) + 2).sum();
    // Esquinas y un tramo de borde a cada extremo.
    let free = total.checked_sub(used + 4)?;
    let gaps = n.saturating_sub(1);
    if free < gaps {
        return None;
    }
    let gap_sizes: Vec<usize> = match n {
        0 | 1 => Vec::new(),
        4 => {
            let rest = free - 2;
            vec![rest - rest / 2, rest / 2, 2]
        }
        _ => (0..gaps)
            .map(|i| free / gaps + usize::from(i < free % gaps))
            .collect(),
    };
    let trailing = free - gap_sizes.iter().sum::<usize>();
    let dash = |k: usize| Span::styled("─".repeat(k), fg(BORDER));
    let mut spans = vec![Span::styled(left, fg(BORDER)), dash(1)];
    for (i, seg) in segments.into_iter().enumerate() {
        spans.push(Span::raw(" "));
        spans.extend(seg);
        spans.push(Span::raw(" "));
        if let Some(g) = gap_sizes.get(i) {
            spans.push(dash(*g));
        }
    }
    spans.push(dash(1 + trailing));
    spans.push(Span::styled(right, fg(BORDER)));
    Some(Line::from(spans))
}

fn draw_header(f: &mut Frame, area: Rect, app: &App, chrome: &Chrome) {
    let mut brand = vec![Span::styled("⊘ ", fg(accent(0.0)))];
    brand.extend(gradient(APP_NAME));
    brand.push(Span::styled(
        format!("  v{}", env!("CARGO_PKG_VERSION")),
        fg(DIM),
    ));
    let status = status_spans(app);
    let env = (!chrome.env.is_empty()).then(|| vec![Span::styled(chrome.env.clone(), fg(DIM))]);
    let time = vec![Span::styled(chrome.time.clone(), fg(MUTED))];

    // De más a menos: lo que no cabe se quita (primero el entorno, luego el estado).
    let candidates = [
        vec![
            Some(brand.clone()),
            Some(status.clone()),
            env,
            Some(time.clone()),
        ],
        vec![Some(brand.clone()), Some(status), None, Some(time.clone())],
        vec![Some(brand.clone()), None, None, Some(time)],
        vec![Some(brand), None, None, None],
    ];
    let w = usize::from(area.width);
    let line = candidates
        .into_iter()
        .find_map(|c| border_row(w, ("╭", "╮"), c.into_iter().flatten().collect()));
    if let Some(line) = line {
        f.render_widget(
            Paragraph::new(line),
            Rect::new(area.x, area.y, area.width, 1),
        );
    }
}

/// Estado en vivo: refresco, o la espera de un puerto.
fn status_spans(app: &App) -> Vec<Span<'static>> {
    match app.watch {
        Some(port) => vec![
            Span::styled("👁 ", fg(WARN)),
            Span::styled("esperando ", fg(MUTED)),
            Span::styled(port.to_string(), bold(WARN)),
        ],
        None => vec![
            Span::styled("● ", fg(OK)),
            Span::styled("en vivo", fg(TEXT)),
            Span::styled(format!(" · {}s", REFRESH.as_secs()), fg(DIM)),
        ],
    }
}

/// Atajos del pie (tecla, descripción).
const KEYS: [(&str, &str); 8] = [
    ("⏎", "detalles"),
    ("/", "buscar"),
    ("tab", "filtro"),
    ("k", "cerrar"),
    ("K", "forzar"),
    ("w", "esperar libre"),
    ("?", "ayuda"),
    ("q", "salir"),
];
/// Orden en que entran los atajos cuando falta ancho (índices de `KEYS`).
const KEY_PRIORITY: [usize; 8] = [3, 0, 1, 6, 2, 7, 4, 5];

/// `tecla descripción`, con la tecla resaltada.
pub fn key_hint(k: &str, d: &str) -> Vec<Span<'static>> {
    vec![
        Span::styled(k.to_owned(), bold(accent(0.35))),
        Span::styled(format!(" {d}"), fg(MUTED)),
    ]
}

fn draw_footer(f: &mut Frame, area: Rect, app: &App, now: Instant) {
    // Esquinas y un tramo de borde a cada lado, con su espacio.
    let max = usize::from(area.width).saturating_sub(6);
    let content = if let Some(t) = app.toast(now) {
        let (icon, c) = match t.level {
            Level::Ok => ("✓ ", OK),
            Level::Info => ("· ", accent(0.6)),
            Level::Warn => ("! ", WARN),
            Level::Err => ("✗ ", ERR),
        };
        let msg = t.text.trim_start_matches("✓ ");
        vec![Span::styled(ellipsize(&format!("{icon}{msg}"), max), fg(c))]
    } else if app.editing {
        search_spans(app, max)
    } else {
        key_spans(app, max)
    };
    let row = Rect::new(area.x, area.bottom() - 1, area.width, 1);
    if let Some(line) = border_row(usize::from(area.width), ("╰", "╯"), vec![content]) {
        // Un solo segmento: el hueco sobrante queda como borde a la derecha.
        f.render_widget(Paragraph::new(line), row);
    }
}

/// Mientras se escribe la búsqueda: lo escrito y cómo salir.
fn search_spans(app: &App, max: usize) -> Vec<Span<'static>> {
    let query = app.query.as_deref().unwrap_or("");
    let mut spans = vec![
        Span::styled("/ ", bold(accent(0.35))),
        Span::styled(
            ellipsize_start(query, max.saturating_sub(30).max(8)),
            bold(TEXT),
        ),
        Span::styled("▏", fg(accent(0.5))),
        Span::raw("   "),
    ];
    spans.extend(key_hint("⏎", "fijar"));
    spans.push(Span::raw("  "));
    spans.extend(key_hint("esc", "cancelar"));
    spans
}

/// Atajos que caben en `max` columnas, por prioridad y en su orden, y la pista de `sudo`.
fn key_spans(app: &App, max: usize) -> Vec<Span<'static>> {
    let piece = |i: usize| key_hint(KEYS[i].0, KEYS[i].1);
    let mut keep = [false; KEYS.len()];
    let mut used = 0;
    for i in KEY_PRIORITY {
        let w = width(&piece(i)) + if used == 0 { 0 } else { 2 };
        if used + w <= max {
            keep[i] = true;
            used += w;
        }
    }
    let mut spans: Vec<Span<'static>> = Vec::new();
    for i in (0..KEYS.len()).filter(|&i| keep[i]) {
        if !spans.is_empty() {
            spans.push(Span::raw("  "));
        }
        spans.extend(piece(i));
    }
    // Sin permiso para ver todos los procesos: se sugiere `sudo`.
    if app.snap.any_hidden() && app.me != 0 {
        let sudo = format!("sudo {APP_NAME}");
        for tail in [format!("{sudo} para ver todo"), sudo] {
            let hint = vec![Span::styled("· ", fg(FAINT)), Span::styled(tail, fg(DIM))];
            let w = width(&hint) + if spans.is_empty() { 0 } else { 2 };
            if used + w <= max {
                if !spans.is_empty() {
                    spans.push(Span::raw("  "));
                }
                spans.extend(hint);
                break;
            }
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn env_une_sesion_y_terminal() {
        assert_eq!(env_text(Some("x11"), Some("kitty")), "X11 · kitty");
        assert_eq!(
            env_text(Some("wayland"), Some("alacritty")),
            "Wayland · alacritty"
        );
        assert_eq!(env_text(Some("tty"), None), "tty");
        assert_eq!(env_text(None, Some("xterm-256color")), "xterm-256color");
        assert_eq!(env_text(Some(""), Some("")), "");
        assert_eq!(env_text(None, None), "");
    }

    #[test]
    fn hace_n_unidades() {
        assert_eq!(ago(4), "hace 4 s");
        assert_eq!(ago(59), "hace 59 s");
        assert_eq!(ago(60), "hace 1 min");
        assert_eq!(ago(3599), "hace 59 min");
        assert_eq!(ago(2 * 3600 + 5), "hace 2 h");
        assert_eq!(ago(3 * 86400), "hace 3 d");
        assert_eq!(ago(-5), "hace 0 s");
    }

    #[test]
    fn tilde_solo_en_el_home() {
        let home = Some("/home/anghelo");
        assert_eq!(tilde(Path::new("/home/anghelo"), home), "~");
        assert_eq!(tilde(Path::new("/home/anghelo/app"), home), "~/app");
        assert_eq!(
            tilde(Path::new("/home/anghelo2/app"), home),
            "/home/anghelo2/app"
        );
        assert_eq!(tilde(Path::new("/srv/app"), home), "/srv/app");
        assert_eq!(tilde(Path::new("/srv/app"), None), "/srv/app");
        assert_eq!(tilde(Path::new("/srv/app"), Some("/")), "/srv/app");
    }

    #[test]
    fn recortes() {
        assert_eq!(ellipsize("node server.js", 20), "node server.js");
        assert_eq!(ellipsize("node server.js", 6), "node …");
        assert_eq!(ellipsize_start("/home/u/proyectos/app", 10), "…ectos/app");
        assert_eq!(fit("ab", 4), "ab  ");
        assert_eq!(fit("abcdef", 4), "abc…");
        assert_eq!(fit("🔒", 4), "🔒  ");
    }

    #[test]
    fn palabra_enorme_es_lineal() {
        // Un comando de 200 000 caracteres sin espacios no debe tardar.
        let enorme = "x".repeat(200_000);
        let t = std::time::Instant::now();
        let lineas = wrap(&enorme, 60);
        assert!(
            t.elapsed() < std::time::Duration::from_secs(1),
            "{:?}",
            t.elapsed()
        );
        assert_eq!(lineas.len(), 200_000_usize.div_ceil(60));
        assert_eq!(lineas.concat(), enorme);
    }

    #[test]
    fn ajuste_de_linea() {
        assert_eq!(wrap("uno dos tres", 7), ["uno dos", "tres"]);
        assert_eq!(wrap("", 5), [""]);
        // Una palabra más larga que la línea se parte.
        assert_eq!(wrap("abcdefgh", 3), ["abc", "def", "gh"]);
        // Carácter de ancho 2 con max = 1: avanza de uno en uno en vez de colgarse.
        assert_eq!(wrap("日本", 1), ["日", "本"]);
        // Tras partir, el resto se junta con las palabras siguientes si cabe.
        assert_eq!(wrap("ab abcdefgh x", 3), ["ab", "abc", "def", "gh", "x"]);
        assert_eq!(wrap("abcdefg h", 3), ["abc", "def", "g h"]);
        assert_eq!(wrap("a日本b", 2), ["a", "日", "本", "b"]);
        for l in wrap(
            "node --max-old-space-size=4096 --inspect=0.0.0.0:9229 server.js",
            16,
        ) {
            assert!(Span::raw(l.as_str()).width() <= 16, "{l}");
        }
    }

    #[test]
    fn borde_cuadra_con_el_ancho() {
        let seg = |t: &'static str| vec![Span::raw(t)];
        for w in 20..90 {
            for n in 1..=4 {
                let segs: Vec<_> = ["uno", "dos", "tres", "cuatro"][..n]
                    .iter()
                    .map(|t| seg(t))
                    .collect();
                if let Some(l) = border_row(w, ("╭", "╮"), segs) {
                    assert_eq!(l.width(), w, "n={n} w={w}");
                }
            }
        }
        assert!(border_row(10, ("╭", "╮"), vec![seg("demasiado largo")]).is_none());
    }
}

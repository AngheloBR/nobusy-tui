//! Layout adaptable: decide qué paneles caben y dónde, sin dibujar nada.
//!
//! | terminal            | disposición                                                  |
//! |---------------------|--------------------------------------------------------------|
//! | ≥ 80×24             | tarjetas (puerto · proceso), lista, mapa de 3 filas, sparklines |
//! | resto, alto ≥ 20    | tarjetas y lista; sin mapa ni sparklines                     |
//! | alto < 20           | solo la lista                                                |
//! | < 60×15             | no cabe: se pide agrandar                                    |
//!
//! Todo va dentro de un marco redondeado de la terminal entera (la cabecera y el pie
//! viven en su borde), con un margen interior de 2 columnas si hay ancho y 1 si no.

use ratatui::layout::{Margin, Rect};

pub const MIN_W: u16 = 60;
pub const MIN_H: u16 = 15;
/// Ancho y alto desde los que aparecen el mapa y las sparklines.
const FULL_W: u16 = 80;
const FULL_H: u16 = 24;
/// Alto mínimo para las tarjetas.
const CARDS_H: u16 = 20;
/// Alto de las tarjetas: dígitos pequeños y grandes (con sus bordes).
const TOP_H: u16 = 9;
const TOP_BIG_H: u16 = 16;
/// Alto del mapa (bordes incluidos): una sola fila de puntos.
const MAP_H: u16 = 3;
/// Alto mínimo de la lista (bordes incluidos) para ceder espacio a unas tarjetas grandes.
const LIST_MIN_H: u16 = 9;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    /// Panel del puerto y tarjeta del proceso, lado a lado.
    pub top: Option<(Rect, Rect)>,
    pub list: Rect,
    pub map: Option<Rect>,
    /// Hay sitio para las sparklines de CPU y RAM bajo el número del puerto.
    pub sparks: bool,
}

/// Reparte `area` (la terminal entera). `None` bajo el mínimo usable.
pub fn compute(area: Rect) -> Option<Screen> {
    if area.width < MIN_W || area.height < MIN_H {
        return None;
    }
    let full = area.width >= FULL_W && area.height >= FULL_H;
    let margin = if area.width >= FULL_W { 2 } else { 1 };
    // Marco de la terminal (1) más el margen lateral; arriba y abajo solo el marco.
    let c = area.inner(Margin::new(1 + margin, 1));

    let map_h = if full { MAP_H } else { 0 };
    let top_h = if area.height < CARDS_H {
        0
    } else if full && c.height >= MAP_H + TOP_BIG_H + LIST_MIN_H {
        TOP_BIG_H
    } else {
        TOP_H
    };

    let top = (top_h > 0).then(|| {
        let port_w = port_width(c.width);
        let port = Rect::new(c.x, c.y, port_w, top_h);
        let card = Rect::new(c.x + port_w + 1, c.y, c.width - port_w - 1, top_h);
        (port, card)
    });
    let list = Rect::new(c.x, c.y + top_h, c.width, c.height - top_h - map_h);
    let map = full.then(|| Rect::new(c.x, list.bottom(), c.width, map_h));
    Some(Screen {
        top,
        list,
        map,
        sparks: full,
    })
}

/// El número del puerto necesita ancho para los dígitos grandes; la tarjeta, para el texto.
fn port_width(total: u16) -> u16 {
    let w = match total {
        ..70 => total * 2 / 5,
        70..100 => total / 2,
        _ => total * 5 / 9,
    };
    w.max(22)
}

/// Columna del mapa (`0..width`) de un puerto: tres tramos de igual ancho
/// (0–1023, 1024–9999, 10000–65535), lineales dentro de cada uno.
pub fn map_column(port: u16, width: u16) -> u16 {
    if width == 0 {
        return 0;
    }
    let width = u32::from(width);
    let seg = width / 3;
    let port = u32::from(port);
    let (start, len, from, to) = match port {
        0..1024 => (0, seg, 0, 1023),
        1024..10000 => (seg, seg, 1024, 9999),
        _ => (2 * seg, width - 2 * seg, 10000, 65535),
    };
    // El último tramo absorbe el resto del ancho; el primer puerto de cada tramo cae en `start`.
    let col = start + (port - from) * len.saturating_sub(1) / (to - from);
    u16::try_from(col.min(width - 1)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(w: u16, h: u16) -> Option<Screen> {
        compute(Rect::new(0, 0, w, h))
    }

    fn rects(s: &Screen) -> Vec<Rect> {
        let mut v = vec![s.list];
        v.extend(s.top.into_iter().flat_map(|(a, b)| [a, b]));
        v.extend(s.map);
        v
    }

    /// Nada se sale del marco ni se solapa, y todo tiene tamaño.
    fn sane(s: &Screen, w: u16, h: u16) {
        let inner = Rect::new(1, 1, w - 2, h - 2);
        let all = rects(s);
        for (i, a) in all.iter().enumerate() {
            assert!(a.height > 0 && a.width > 0, "{w}x{h}: {a:?}");
            assert_eq!(a.intersection(inner), *a, "{a:?} fuera de {w}x{h}");
            for b in &all[i + 1..] {
                assert!(!a.intersects(*b), "{w}x{h}: {a:?} solapa {b:?}");
            }
        }
    }

    #[test]
    fn bajo_el_minimo_no_hay_layout() {
        assert!(at(59, 24).is_none());
        assert!(at(80, 14).is_none());
        assert!(at(60, 15).is_some());
    }

    #[test]
    fn compacto_60x15_solo_lista() {
        let Some(s) = at(60, 15) else { panic!() };
        assert!(s.top.is_none() && s.map.is_none() && !s.sparks);
        assert_eq!(s.list, Rect::new(2, 1, 56, 13));
    }

    #[test]
    fn tarjetas_desde_20_filas_sin_mapa() {
        let Some(s) = at(100, 20) else { panic!() };
        assert!(s.top.is_some() && s.map.is_none() && !s.sparks);
        let Some(s) = at(79, 30) else { panic!() };
        assert!(s.top.is_some() && s.map.is_none() && !s.sparks);
        let Some(s) = at(100, 19) else { panic!() };
        assert!(s.top.is_none());
    }

    #[test]
    fn completo_desde_80x24() {
        let Some(s) = at(80, 24) else { panic!() };
        assert!(s.top.is_some() && s.sparks);
        assert_eq!(s.map.map(|m| m.height), Some(3));
        assert_eq!(s.top.map(|(p, _)| p.height), Some(9));
        let Some(s) = at(120, 34) else { panic!() };
        assert_eq!(s.top.map(|(p, _)| p.height), Some(16), "dígitos grandes");
        let Some(s) = at(120, 26) else { panic!() };
        assert_eq!(s.top.map(|(p, _)| p.height), Some(9));
    }

    #[test]
    fn todo_el_alto_queda_ocupado() {
        for (w, h) in [(60, 15), (80, 24), (120, 34), (100, 20), (200, 60)] {
            let Some(s) = at(w, h) else { panic!() };
            let top = s.top.map_or(s.list.y, |(p, _)| p.y);
            let bottom = s.map.map_or(s.list.bottom(), |m| m.bottom());
            assert_eq!((top, bottom), (1, h - 1), "{w}x{h}");
        }
    }

    #[test]
    fn todos_los_tamanos_son_sanos() {
        for w in 60..=220 {
            for h in 15..=70 {
                if let Some(s) = at(w, h) {
                    sane(&s, w, h);
                }
            }
        }
    }
}

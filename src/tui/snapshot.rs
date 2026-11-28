//! Tests de render con `TestBackend`: el mismo código que dibuja la TUI.

use std::time::{Duration, Instant};

use jiff::{SignedDuration, Timestamp};
use ratatui::{
    Terminal, backend::TestBackend, crossterm::event::KeyCode, layout::Rect, style::Color,
};

use super::{
    app::{
        App, REFRESH,
        tests_support::{ME, app, key, listener},
    },
    layout::{self, MIN_H, MIN_W, map_column},
    theme::accent,
    ui::{self, Chrome},
};
use crate::{
    model::Listener,
    net::Scope,
    proc::{KILL_WAIT, Origin, TERM_WAIT},
};

/// Dibuja `app` en un buffer `w`×`h` y lo devuelve como texto (una línea por fila).
pub fn render(app: &App, w: u16, h: u16, now: Instant) -> String {
    let chrome = Chrome {
        time: "14:32".into(),
        env: "X11 · kitty".into(),
    };
    // El error de `TestBackend` es `Infallible`.
    let Ok(mut t) = Terminal::new(TestBackend::new(w, h));
    if t.draw(|f| ui::draw(f, app, &chrome, now)).is_err() {
        return String::new();
    }
    let buf = t.backend().buffer();
    (0..h)
        .map(|y| {
            (0..w)
                .map(|x| buf[(x, y)].symbol().to_owned())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Texto de la celda `(x, y)` del render, para comprobar colores.
fn colors_at(app: &App, w: u16, h: u16, now: Instant, needle: &str) -> Vec<Option<Color>> {
    let chrome = Chrome {
        time: "14:32".into(),
        env: String::new(),
    };
    let Ok(mut t) = Terminal::new(TestBackend::new(w, h));
    t.draw(|f| ui::draw(f, app, &chrome, now)).unwrap();
    let buf = t.backend().buffer();
    let mut out = Vec::new();
    for y in 0..h {
        let row: String = (0..w).map(|x| buf[(x, y)].symbol().to_owned()).collect();
        if let Some(i) = row.find(needle) {
            let x = u16::try_from(row[..i].chars().count()).unwrap();
            out.push(buf[(x, y)].style().fg);
        }
    }
    out
}

/// node 3000 y vite 5173 locales, postgres 5432 de sistema, ssh 22 sin dueño en red.
fn fixture() -> Vec<Listener> {
    let mut node = listener(3000, Some("node"), ME, Scope::Local);
    let mut vite = listener(5173, Some("vite"), ME, Scope::Local);
    let mut pg = listener(5432, Some("postgres"), 70, Scope::Local);
    let mut ssh = listener(22, None, 0, Scope::Network);
    let hace_2h = Timestamp::now() - SignedDuration::from_hours(2);
    for (l, pid, service) in [
        (&mut node, 4242, "dev server"),
        (&mut vite, 4243, "Vite"),
        (&mut pg, 900, "PostgreSQL"),
    ] {
        l.service = Some(service);
        l.user = Some(if l.uid == ME { "anghelo" } else { "postgres" }.into());
        if let Some(o) = &mut l.owner {
            o.info.pid = pid;
            o.info.started = Some(hace_2h);
            o.info.cwd = Some("/home/anghelo/Proyectos/mi-app".into());
            o.conns = 3;
        }
    }
    ssh.service = Some("SSH");
    ssh.user = Some("root".into());
    vec![node, vite, pg, ssh]
}

/// Con la fixture, la selección en node (la fila 0 es ssh) y una muestra de CPU/RAM.
fn con_node() -> (App, Instant) {
    let (mut a, _, _, _, now) = app(fixture());
    a.on_key(key(KeyCode::Down), now);
    let now = now + REFRESH;
    a.tick(now);
    (a, now)
}

#[test]
fn completo_120x34() {
    let (a, now) = con_node();
    let s = render(&a, 120, 34, now);
    for t in [
        "nobusy",
        "en escucha",
        "todos 4",
        "mapa de puertos",
        "██",
        "● LOCAL",
        "▲ RED",
        "de sistema 🔒",
        "k cerrar",
        "sudo nobusy",
        "CPU",
        "RAM",
        "● en vivo",
        "X11 · kitty",
        "14:32",
        "╭ puerto",
        "╭ node",
        "● TUYO",
        "hace 2 h",
        "PUERTO",
        "PROGRAMA",
    ] {
        assert!(s.contains(t), "falta «{t}»\n{s}");
    }
    assert!(!s.contains("premium"), "{s}");
}

#[test]
fn compacto_60x15() {
    let (a, now) = con_node();
    let s = render(&a, 60, 15, now);
    assert!(s.contains("en escucha") && s.contains("3000"), "{s}");
    assert!(!s.contains("mapa de puertos"), "{s}");
    assert!(!s.contains("CPU"), "{s}");
    assert!(s.contains("k cerrar"), "pie con atajos\n{s}");
    assert_eq!(s.lines().count(), 15);
}

#[test]
fn mediano_80x24_con_mapa_y_tarjetas() {
    let (a, now) = con_node();
    let s = render(&a, 80, 24, now);
    for t in ["╭ puerto", "╭ node", "en escucha", "mapa de puertos", "CPU"] {
        assert!(s.contains(t), "falta «{t}»\n{s}");
    }
}

#[test]
fn sin_tarjetas_bajo_20_filas() {
    let (a, now) = con_node();
    let s = render(&a, 100, 19, now);
    assert!(s.contains("en escucha"), "{s}");
    assert!(!s.contains("╭ puerto") && !s.contains("╭ node"), "{s}");
}

#[test]
fn minimo_59x14() {
    let (a, now) = con_node();
    let s = render(&a, 59, 14, now);
    assert!(s.contains("agranda la terminal"), "{s}");
    assert!(s.contains("60×15"), "{s}");
    let s = render(&a, 60, 15, now);
    assert!(!s.contains("agranda la terminal"), "{s}");
}

#[test]
fn sin_dueno_muestra_candado_y_sugiere_sudo() {
    // La fila 0 es ssh: sin dueño.
    let (a, _, _, _, now) = app(fixture());
    let s = render(&a, 120, 34, now);
    assert!(s.contains("╭ SSH"), "título de la tarjeta\n{s}");
    assert!(s.contains("de sistema 🔒"), "{s}");
    assert!(s.contains("sudo nobusy"), "{s}");
}

#[test]
fn sin_pista_de_sudo_si_eres_root_o_no_falta_nada() {
    let (mut a, _, _, _, now) = app(fixture());
    a.me = 0;
    assert!(!render(&a, 120, 34, now).contains("sudo nobusy"));
    let (a, _, _, _, now) = app(vec![listener(3000, Some("node"), ME, Scope::Local)]);
    assert!(!render(&a, 120, 34, now).contains("sudo nobusy"));
}

#[test]
fn modal_confirmar() {
    let (mut a, _, _, _, now) = app(vec![
        listener(3000, Some("node"), ME, Scope::Local),
        listener(3001, Some("node"), ME, Scope::Local),
    ]);
    a.on_key(key(KeyCode::Char('k')), now);
    let s = render(&a, 100, 30, now);
    assert!(
        s.contains("¿Cerrar node (pid 4242)? Libera: 3000, 3001"),
        "{s}"
    );
    assert!(s.contains("⏎ cerrar · esc cancelar"), "{s}");
    assert!(!s.contains("SIGKILL"), "{s}");
    // También cabe en la terminal mínima.
    let s = render(&a, 60, 15, now);
    assert!(s.contains("Libera: 3000, 3001"), "{s}");
}

#[test]
fn origen_en_tarjeta_y_al_confirmar() {
    let mut nginx = listener(8080, Some("nginx"), ME, Scope::Network);
    if let Some(o) = &mut nginx.owner {
        o.info.origin = Some(Origin::Service {
            unit: "nginx.service".into(),
            user: false,
        });
    }
    let (mut a, _, _, _, now) = app(vec![nginx]);
    let s = render(&a, 120, 34, now);
    assert!(s.contains("origen     nginx.service"), "{s}");
    a.on_key(key(KeyCode::Char('k')), now);
    let s = render(&a, 100, 30, now);
    assert!(
        s.contains("⚠ nginx.service es un servicio de systemd"),
        "{s}"
    );
    assert!(
        s.contains("Mejor: sudo systemctl stop nginx.service"),
        "{s}"
    );
    // En la terminal mínima el aviso se ajusta sin romper el modal.
    let s = render(&a, 60, 15, now);
    assert!(s.contains("⏎ cerrar"), "{s}");
}

#[test]
fn modal_forzar() {
    let (mut a, _, _, _, now) = app(vec![listener(3000, Some("node"), ME, Scope::Local)]);
    a.on_key(key(KeyCode::Char('K')), now);
    let s = render(&a, 100, 30, now);
    assert!(s.contains("Forzar cierre (SIGKILL)"), "{s}");
    assert!(s.contains("node (pid 4242)"), "{s}");
    assert!(s.contains("⏎ cerrar · esc cancelar"), "{s}");
    let bordes = colors_at(&a, 100, 30, now, "╭ Forzar");
    assert_eq!(bordes, [Some(super::theme::ERR)], "borde ERR");
}

#[test]
fn modal_cerrando_muestra_progreso() {
    let (mut a, _, killer, _, now) = app(vec![listener(3000, Some("node"), ME, Scope::Local)]);
    // Sigue vivo mientras dure la prueba.
    killer.clone().with_alive(&[true]);
    a.on_key(key(KeyCode::Char('k')), now);
    a.on_key(key(KeyCode::Enter), now);
    let s = render(&a, 100, 30, now);
    assert!(s.contains("Cerrando node (pid 4242)"), "{s}");
    assert!(s.contains("SIGTERM") && s.contains("0 s de 5 s"), "{s}");
    let s = render(&a, 100, 30, now + Duration::from_secs(2));
    assert!(s.contains("2 s de 5 s") && s.contains('━'), "{s}");
}

#[test]
fn modal_ofrece_forzar() {
    let (mut a, _, killer, _, now) = app(vec![listener(3000, Some("node"), ME, Scope::Local)]);
    killer.clone().with_alive(&[true]);
    a.on_key(key(KeyCode::Char('k')), now);
    a.on_key(key(KeyCode::Enter), now);
    a.tick(now + TERM_WAIT);
    let s = render(&a, 100, 30, now + TERM_WAIT);
    assert!(s.contains("node sigue abierto tras 5 s. ¿Forzar?"), "{s}");
    assert!(s.contains("⏎ forzar · esc dejarlo"), "{s}");
    // El plazo de SIGKILL es otro.
    assert!(KILL_WAIT < TERM_WAIT);
}

#[test]
fn modal_detalles_con_comando_completo() {
    let (mut a, _, _, _, now) = app(fixture());
    a.on_key(key(KeyCode::Down), now);
    if let Some(l) = a.snap.listeners.iter_mut().find(|l| l.port == 3000)
        && let Some(o) = &mut l.owner
    {
        o.info.cmdline = format!("node {}", "--flag-muy-largo ".repeat(12));
    }
    a.on_key(key(KeyCode::Enter), now);
    let s = render(&a, 100, 30, now);
    for t in ["node", "comando", "carpeta", "puertos", "3000", "pid"] {
        assert!(s.contains(t), "falta «{t}»\n{s}");
    }
    assert!(
        s.matches("--flag-muy-largo").count() >= 12,
        "comando completo, con ajuste de línea\n{s}"
    );
    assert!(s.contains("esc cerrar"), "{s}");
}

#[test]
fn modal_ayuda() {
    let (mut a, _, _, _, now) = app(fixture());
    a.on_key(key(KeyCode::Char('?')), now);
    for (w, h) in [(100, 30), (60, 15)] {
        let s = render(&a, w, h, now);
        assert!(s.contains("atajos"), "{w}x{h}\n{s}");
        assert!(s.contains("cerrar") && s.contains("forzar"), "{w}x{h}\n{s}");
    }
}

#[test]
fn lista_vacia_filtro() {
    let (mut a, _, _, _, now) = app(vec![listener(3000, Some("node"), ME, Scope::Local)]);
    for _ in 0..3 {
        a.on_key(key(KeyCode::Tab), now);
    }
    let s = render(&a, 100, 30, now);
    assert!(s.contains("Nada en «expuestos»"), "{s}");
    assert!(s.contains("expuestos 0"), "{s}");
}

#[test]
fn lista_vacia_sin_puertos() {
    let (a, _, _, _, now) = app(Vec::new());
    for (w, h) in [(120, 34), (60, 15)] {
        let s = render(&a, w, h, now);
        assert!(s.contains("Nada escucha ahora mismo"), "{w}x{h}\n{s}");
    }
}

#[test]
fn busqueda_sin_resultados() {
    let (mut a, _, _, _, now) = app(fixture());
    a.on_key(key(KeyCode::Char('/')), now);
    for c in "zzz".chars() {
        a.on_key(key(KeyCode::Char(c)), now);
    }
    let s = render(&a, 100, 30, now);
    assert!(s.contains("Nada coincide con «zzz»"), "{s}");
    assert!(s.contains("/ zzz"), "se ve lo que se escribe\n{s}");
    assert!(s.contains("esc cancelar"), "{s}");
}

#[test]
fn aviso_sustituye_al_pie() {
    let (mut a, _, _, _, now) = app(fixture());
    a.on_key(key(KeyCode::Down), now);
    a.on_key(key(KeyCode::Char('w')), now);
    let s = render(&a, 120, 34, now);
    assert!(s.contains("vigilando el 3000"), "{s}");
    assert!(!s.contains("k cerrar"), "el aviso ocupa el pie\n{s}");
    assert!(s.contains("esperando 3000"), "cabecera con watch\n{s}");
    // Caduca.
    let s = render(&a, 120, 34, now + Duration::from_secs(5));
    assert!(
        s.contains("k cerrar") && !s.contains("vigilando el 3000"),
        "{s}"
    );
}

#[test]
fn filtro_activo_en_el_titulo() {
    let (mut a, _, _, _, now) = app(fixture());
    a.on_key(key(KeyCode::Tab), now);
    let s = render(&a, 120, 34, now);
    assert!(
        s.contains("todos 4 · tuyos 2 · sistema 2 · expuestos 1"),
        "{s}"
    );
    let activo = colors_at(&a, 120, 34, now, "tuyos 2");
    assert!(
        activo.iter().any(|c| matches!(c, Some(Color::Rgb(..)))),
        "{activo:?}"
    );
}

#[test]
fn tamanos_extremos_no_rompen() {
    let (a, now) = con_node();
    for (w, h) in [(60, 15), (60, 60), (200, 15), (200, 60), (80, 24), (61, 19)] {
        let s = render(&a, w, h, now);
        assert_eq!(s.lines().count(), usize::from(h), "{w}x{h}");
        assert!(s.contains("en escucha"), "{w}x{h}\n{s}");
    }
}

#[test]
fn map_column_limites() {
    assert_eq!(map_column(0, 90), 0);
    assert_eq!(map_column(1023, 90), 29);
    assert_eq!(map_column(1024, 90), 30);
    assert_eq!(map_column(9999, 90), 59);
    assert_eq!(map_column(10000, 90), 60);
    assert_eq!(map_column(65535, 90), 89);
    for w in 1..=200 {
        for p in [0, 1, 1023, 1024, 5000, 9999, 10000, 40000, 65535] {
            assert!(map_column(p, w) < w, "puerto {p} ancho {w}");
        }
    }
}

#[test]
fn map_column_es_monotono() {
    let mut prev = 0;
    for p in 0..=65535u32 {
        let c = map_column(u16::try_from(p).unwrap(), 97);
        assert!(c >= prev, "puerto {p}");
        prev = c;
    }
}

#[test]
fn acento_extremos() {
    assert_eq!(accent(0.0), Color::Rgb(232, 121, 249));
    assert_eq!(accent(1.0), Color::Rgb(251, 113, 133));
}

#[test]
fn layout_corta_en_el_minimo() {
    assert!(layout::compute(Rect::new(0, 0, MIN_W - 1, MIN_H)).is_none());
    assert!(layout::compute(Rect::new(0, 0, MIN_W, MIN_H - 1)).is_none());
    assert!(layout::compute(Rect::new(0, 0, MIN_W, MIN_H)).is_some());
}

// ───────────────────── capturas del README (docs/*.svg) ─────────────────────

mod docs {
    //! `cargo test snapshots -- --ignored` reescribe `docs/tui*.svg` y `docs/cli.svg`.
    //! Todos los datos son ficticios: procesos y rutas inventados, nunca los de la máquina.

    use std::time::{Duration, Instant};

    use jiff::{SignedDuration, Timestamp};
    use ratatui::{
        Terminal,
        backend::TestBackend,
        buffer::Buffer,
        crossterm::event::KeyCode,
        layout::Rect,
        style::{Color, Style},
    };

    use super::super::{
        app::{
            App, REFRESH,
            tests_support::{ME, app, key, listener, snapshot},
        },
        svg,
        theme::{MUTED, OK, TEXT, WARN},
        ui::{self, Chrome},
    };
    use crate::{
        APP_NAME, killcmd,
        model::{Listener, Snapshot},
        net::Scope,
        proc::{Usage, kill::fake::ScriptKiller},
        report::port_line,
        sampler::Sampler,
    };

    /// Un proceso inventado: puerto, programa, pid, usuario, línea de comandos y carpeta.
    struct Fake {
        port: u16,
        comm: &'static str,
        pid: u32,
        uid: u32,
        user: &'static str,
        service: &'static str,
        cmdline: &'static str,
        cwd: &'static str,
        scope: Scope,
        horas: i64,
        conns: usize,
    }

    const PROYECTO: &str = "/home/anghelo/Proyectos/mi-app";

    fn fakes() -> Vec<Fake> {
        vec![
            Fake {
                port: 3000,
                comm: "node",
                pid: 4242,
                uid: ME,
                user: "anghelo",
                service: "dev server",
                cmdline: "node server.js",
                cwd: PROYECTO,
                scope: Scope::Local,
                horas: 2,
                conns: 3,
            },
            Fake {
                port: 5173,
                comm: "vite",
                pid: 4310,
                uid: ME,
                user: "anghelo",
                service: "Vite",
                cmdline: "node /home/anghelo/Proyectos/mi-app/node_modules/.bin/vite --host",
                cwd: PROYECTO,
                scope: Scope::Network,
                horas: 1,
                conns: 1,
            },
            Fake {
                port: 5432,
                comm: "postgres",
                pid: 900,
                uid: 26,
                user: "postgres",
                service: "PostgreSQL",
                cmdline: "/usr/bin/postgres -D /var/lib/pgsql/data",
                cwd: "/var/lib/pgsql/data",
                scope: Scope::Local,
                horas: 30,
                conns: 4,
            },
            Fake {
                port: 6379,
                comm: "redis-server",
                pid: 1175,
                uid: ME,
                user: "anghelo",
                service: "Redis",
                cmdline: "redis-server 127.0.0.1:6379",
                cwd: "/home/anghelo/Proyectos/mi-app/.cache",
                scope: Scope::Local,
                horas: 5,
                conns: 2,
            },
            Fake {
                port: 8000,
                comm: "python3",
                pid: 5120,
                uid: ME,
                user: "anghelo",
                service: "dev server",
                cmdline: "python3 -m http.server 8000",
                cwd: "/home/anghelo/Proyectos/mi-app/dist",
                scope: Scope::Network,
                horas: 0,
                conns: 0,
            },
        ]
    }

    fn listeners() -> Vec<Listener> {
        let mut ls: Vec<Listener> = fakes()
            .into_iter()
            .map(|f| {
                let mut l = listener(f.port, Some(f.comm), f.uid, f.scope);
                l.service = Some(f.service);
                l.user = Some(f.user.into());
                if let Some(o) = &mut l.owner {
                    o.info.pid = f.pid;
                    o.info.cmdline = f.cmdline.into();
                    o.info.cwd = Some(f.cwd.into());
                    o.info.started = Some(Timestamp::now() - SignedDuration::from_hours(f.horas));
                    o.conns = f.conns;
                }
                l
            })
            .collect();
        // ssh: escucha en la red y su dueño es de root, así que no se ve (candado).
        let mut ssh = listener(22, None, 0, Scope::Network);
        ssh.service = Some("SSH");
        ssh.user = Some("root".into());
        ls.push(ssh);
        ls
    }

    /// App con la fixture y la selección en node (:3000), con ~40 puntos de CPU y RAM.
    fn demo_app() -> (App, Instant) {
        let (mut a, _, _, _, now) = app(listeners());
        // La fila 0 es ssh: una flecha abajo deja node seleccionado.
        a.on_key(key(KeyCode::Down), now);
        let now = now + REFRESH;
        a.tick(now);
        a.sampler = Some(historial(4242, now));
        (a, now)
    }

    /// Historial inventado y determinista: CPU con picos, RAM subiendo despacio.
    fn historial(pid: u32, now: Instant) -> Sampler {
        const HZ: u64 = 100;
        let mut s = Sampler::new(pid, HZ);
        let (mut ticks, mut rss) = (1_000u64, 150u64 << 20);
        let t0 = now - Duration::from_secs(41);
        for i in 0..41u64 {
            let onda = ((i as f64 / 4.0).sin() + 1.0) * 9.0;
            let pico = if i % 13 == 7 { 30.0 } else { 0.0 };
            let cpu = 3.0 + onda + pico + (i * 7 % 5) as f64;
            ticks += (cpu * HZ as f64 / 100.0).round() as u64;
            rss += (i * 37 % 11 + 3) * (1 << 17);
            s.push(
                Usage {
                    cpu_ticks: ticks,
                    rss_bytes: rss,
                },
                t0 + Duration::from_secs(i),
            );
        }
        s
    }

    /// La hora es la real al generar: «desde» y «hace 2 h» de las tarjetas salen del reloj
    /// del sistema, y con una hora fija la captura se contradiría a sí misma.
    fn chrome() -> Chrome {
        Chrome {
            time: ui::clock(Some(Timestamp::now())),
            env: "X11 · kitty".into(),
        }
    }

    fn draw(app: &App, w: u16, h: u16, now: Instant) -> Buffer {
        let Ok(mut t) = Terminal::new(TestBackend::new(w, h));
        let _ = t.draw(|f| ui::draw(f, app, &chrome(), now));
        t.backend().buffer().clone()
    }

    /// Terminal con comandos y su salida real, en colores de la paleta.
    fn shell(lines: &[(&str, Color)], w: u16) -> Buffer {
        let h = u16::try_from(lines.len() + 2).unwrap_or(10);
        let mut b = Buffer::empty(Rect::new(0, 0, w, h));
        for (i, (text, color)) in lines.iter().enumerate() {
            let y = u16::try_from(i + 1).unwrap_or(0);
            if let Some(cmd) = text.strip_prefix("$ ") {
                b.set_string(1, y, "$ ", Style::new().fg(OK));
                b.set_string(3, y, cmd, Style::new().fg(TEXT));
            } else {
                b.set_string(1, y, text, Style::new().fg(*color));
            }
        }
        let y = u16::try_from(lines.len() + 1).unwrap_or(0);
        b.set_string(1, y, "$ ", Style::new().fg(OK));
        b
    }

    fn write(name: &str, svg: &str) {
        let path = format!("{}/docs/{name}", env!("CARGO_MANIFEST_DIR"));
        if let Err(e) = std::fs::write(&path, svg) {
            panic!("{path}: {e}");
        }
    }

    #[test]
    fn demo_dibuja_en_todos_los_tamanos() {
        let (a, now) = demo_app();
        assert_eq!(a.selected().map(|l| l.port), Some(3000));
        assert_eq!(a.sampler.as_ref().map(|s| s.cpu().len()), Some(40));
        for (w, h) in [(60, 15), (70, 18), (140, 40), (220, 60)] {
            let _ = draw(&a, w, h, now);
        }
    }

    #[test]
    #[ignore = "regenera docs/tui*.svg y docs/cli.svg"]
    fn snapshots() {
        let name = APP_NAME;
        let (mut a, now) = demo_app();
        write("tui.svg", &svg::to_svg(&draw(&a, 140, 40, now), name));
        write(
            "tui-compacto.svg",
            &svg::to_svg(&draw(&a, 70, 18, now), name),
        );

        // Cierre en curso: SIGTERM enviado hace 2,5 s, a mitad de la barra de 5 s.
        a.on_key(key(KeyCode::Char('k')), now);
        a.on_key(key(KeyCode::Enter), now);
        let medio = now + Duration::from_millis(2500);
        write(
            "tui-cerrar.svg",
            &svg::to_svg(&draw(&a, 120, 34, medio), name),
        );

        let snap = snapshot(listeners());
        let (ocupado, _) = port_line(&snap, 3000);
        let (libre, _) = port_line(&snap, 3001);
        let buf = shell(
            &[
                (&format!("$ {name} 3000"), TEXT),
                (&ocupado, WARN),
                ("$ echo $?", TEXT),
                ("1", MUTED),
                (&format!("$ {name} 3001"), TEXT),
                (&libre, OK),
            ],
            80,
        );
        write("cli.svg", &svg::to_svg(&buf, name));

        // `nobusy kill` con su salida real (el proceso sale al primer vistazo).
        let mut fotos = vec![snap.clone(), Snapshot::default()].into_iter();
        let mut collect = || fotos.next().unwrap_or_default();
        let mut ask = |_: &str| Some(true);
        let killer = ScriptKiller::new().with_alive(&[false]);
        let mut env = killcmd::Env {
            collect: &mut collect,
            killer: &killer,
            ask: &mut ask,
        };
        let opts = killcmd::Opts {
            port: 3000,
            yes: true,
            force: false,
            term_wait: Duration::from_secs(5),
            kill_wait: Duration::from_secs(2),
        };
        let mut out = Vec::new();
        killcmd::run(&opts, &mut env, &mut out).unwrap();
        let out = String::from_utf8(out).unwrap();
        let mut lineas: Vec<(String, Color)> = vec![(format!("$ {name} kill 3000 --yes"), TEXT)];
        lineas.extend(out.lines().map(|l| {
            let color = if l.starts_with('✓') { OK } else { MUTED };
            (l.to_owned(), color)
        }));
        let refs: Vec<(&str, Color)> = lineas.iter().map(|(t, c)| (t.as_str(), *c)).collect();
        let buf = shell(&refs, 80);
        write("cli-kill.svg", &svg::to_svg(&buf, name));
    }
}

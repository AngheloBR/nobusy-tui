//! `nobusy kill <puerto>`: cierra lo que ocupa un puerto sin abrir la interfaz.

use std::{
    io::{self, Write},
    thread,
    time::{Duration, Instant},
};

use crate::{
    APP_NAME,
    model::Snapshot,
    proc::{CloseState, Closer, KillError, Killer, ProcInfo, Sig, guard},
    report::sanea,
};

/// Resultado de `nobusy kill`: 0 libre, 1 sigue ocupado / sin permiso / cancelado, 2 uso.
pub const LIBRE: u8 = 0;
pub const OCUPADO: u8 = 1;
pub const USO: u8 = 2;

/// Cada cuánto se mira si el proceso ya salió.
const PASO: Duration = Duration::from_millis(50);

pub struct Opts {
    pub port: u16,
    pub yes: bool,
    pub force: bool,
    pub term_wait: Duration,
    pub kill_wait: Duration,
}

/// Lo que `run` necesita del mundo: la foto de puertos, las señales y la
/// pregunta al usuario (`None` si no hay terminal para preguntar).
pub struct Env<'a> {
    pub collect: &'a mut dyn FnMut() -> Snapshot,
    pub killer: &'a dyn Killer,
    pub ask: &'a mut dyn FnMut(&str) -> Option<bool>,
}

pub fn run(o: &Opts, env: &mut Env, out: &mut dyn Write) -> io::Result<u8> {
    let port = o.port;
    let snap = (env.collect)();
    let ls = snap.by_port(port);
    if ls.is_empty() {
        writeln!(out, "{port} libre")?;
        return Ok(LIBRE);
    }

    // Un proceso por pid, aunque escuche en IPv4, IPv6, TCP y UDP.
    let mut procs: Vec<&ProcInfo> = Vec::new();
    for l in &ls {
        if let Some(o) = &l.owner
            && !procs.iter().any(|p| p.pid == o.info.pid)
        {
            procs.push(&o.info);
        }
    }
    let ocultos = ls.iter().any(|l| l.owner.is_none());
    if procs.is_empty() {
        writeln!(
            out,
            "{port} ocupado por un proceso que no se ve (de otro usuario) · prueba sudo {APP_NAME} kill {port}"
        )?;
        return Ok(OCUPADO);
    }

    for p in &procs {
        writeln!(
            out,
            "{port} · {} (pid {}) · {}",
            sanea(&p.comm),
            p.pid,
            sanea(&p.cmdline)
        )?;
        if let Some(origen) = &p.origin {
            writeln!(out, "  ⚠ {}", sanea(&origen.warning()))?;
            writeln!(out, "  → mejor: {}", sanea(&origen.advice(port)))?;
        }
    }
    if ocultos {
        writeln!(
            out,
            "  además hay un proceso que no se ve · prueba sudo {APP_NAME} kill {port}"
        )?;
    }

    if !o.yes {
        let pregunta = if procs.len() == 1 {
            "¿Cerrarlo? [s/N] "
        } else {
            "¿Cerrarlos? [s/N] "
        };
        out.flush()?;
        match (env.ask)(pregunta) {
            Some(true) => {}
            Some(false) => {
                writeln!(out, "cancelado")?;
                return Ok(OCUPADO);
            }
            None => {
                writeln!(
                    out,
                    "sin terminal para preguntar: usa --yes para cerrar sin confirmar"
                )?;
                return Ok(USO);
            }
        }
    }

    let mut fallo = false;
    for p in &procs {
        fallo |= !close(p, o, env.killer, out)?;
    }

    // El resultado lo decide el puerto, no las señales: otro proceso pudo tomarlo.
    let ls_despues = (env.collect)();
    let quedan = ls_despues.by_port(port);
    if quedan.is_empty() {
        writeln!(out, "✓ {port} libre")?;
        return Ok(LIBRE);
    }
    if !fallo {
        let quien = quedan.iter().find_map(|l| l.owner.as_ref()).map_or_else(
            || "un proceso que no se ve".to_owned(),
            |o| format!("{} (pid {})", sanea(&o.info.comm), o.info.pid),
        );
        writeln!(out, "{port} sigue ocupado por {quien}")?;
    }
    Ok(OCUPADO)
}

/// Cierra un proceso; `true` si salió.
fn close(p: &ProcInfo, o: &Opts, k: &dyn Killer, out: &mut dyn Write) -> io::Result<bool> {
    let comm = sanea(&p.comm);
    if let Err(e) = guard(p.pid) {
        writeln!(out, "{comm} (pid {}): {e}", p.pid)?;
        return Ok(false);
    }
    write!(out, "cerrando {comm} (pid {}) con SIGTERM…", p.pid)?;
    out.flush()?;
    let closer = match Closer::start(
        k,
        p.pid,
        p.starttime,
        Sig::Term,
        o.term_wait,
        Instant::now(),
    ) {
        Ok(c) => c,
        // Ya no es el proceso que se mostró: salió por su cuenta.
        Err(KillError::Gone) => {
            writeln!(out, " ya había cerrado")?;
            return Ok(true);
        }
        Err(e) => {
            writeln!(out, " {}", denied_hint(&e, o.port))?;
            return Ok(false);
        }
    };
    if wait(&closer, k) {
        writeln!(out, " listo")?;
        return Ok(true);
    }
    if !o.force {
        writeln!(
            out,
            " no respondió en {} s · usa --force para terminarlo con SIGKILL",
            o.term_wait.as_secs()
        )?;
        return Ok(false);
    }
    write!(out, " no respondió · SIGKILL…")?;
    out.flush()?;
    let closer = match closer.escalate(k, o.kill_wait, Instant::now()) {
        Ok(c) => c,
        Err(KillError::Gone) => {
            writeln!(out, " listo")?;
            return Ok(true);
        }
        Err(e) => {
            writeln!(out, " {}", denied_hint(&e, o.port))?;
            return Ok(false);
        }
    };
    if wait(&closer, k) {
        writeln!(out, " listo")?;
        Ok(true)
    } else {
        writeln!(out, " sigue vivo tras {} s", o.kill_wait.as_secs())?;
        Ok(false)
    }
}

/// Espera a que el proceso salga; `false` si se agota el plazo.
fn wait(c: &Closer, k: &dyn Killer) -> bool {
    loop {
        match c.poll(k, Instant::now()) {
            CloseState::Exited(_) => return true,
            CloseState::TimedOut => return false,
            CloseState::Waiting(_) => thread::sleep(PASO),
        }
    }
}

fn denied_hint(e: &KillError, port: u16) -> String {
    match e {
        KillError::Denied => {
            format!("sin permiso: es de otro usuario · prueba sudo {APP_NAME} kill {port}")
        }
        otro => otro.to_string(),
    }
}

/// Lee la respuesta de la terminal: `s`, `si`, `sí`, `y` o `yes`.
pub fn es_si(respuesta: &str) -> bool {
    matches!(
        respuesta.trim().to_lowercase().as_str(),
        "s" | "si" | "sí" | "y" | "yes"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{Listener, Owner},
        net::{Proto, Scope},
        proc::{KillError, Origin, kill::fake::ScriptKiller},
    };
    use std::cell::RefCell;

    fn info(pid: u32, comm: &str) -> ProcInfo {
        ProcInfo {
            pid,
            comm: comm.into(),
            cmdline: format!("{comm} server.js"),
            cwd: None,
            uid: 1000,
            started: None,
            starttime: 1,
            origin: None,
        }
    }

    fn l(port: u16, addr: &str, owner: Option<ProcInfo>) -> Listener {
        let addr = addr.parse().unwrap();
        Listener {
            proto: Proto::Tcp,
            addr,
            port,
            inode: 1,
            scope: Scope::Local,
            uid: 1000,
            user: None,
            service: None,
            owner: owner.map(|info| Owner { info, conns: 0 }),
        }
    }

    fn snap(ls: Vec<Listener>) -> Snapshot {
        Snapshot { listeners: ls }
    }

    fn opts(yes: bool, force: bool) -> Opts {
        Opts {
            port: 3000,
            yes,
            force,
            term_wait: Duration::from_millis(120),
            kill_wait: Duration::from_millis(120),
        }
    }

    /// Ejecuta `run` con fotos sucesivas y respuestas guionizadas.
    fn correr(
        o: &Opts,
        fotos: Vec<Snapshot>,
        k: &ScriptKiller,
        respuesta: Option<bool>,
    ) -> (u8, String, Vec<String>) {
        let fotos = RefCell::new(fotos.into_iter());
        let ultima = RefCell::new(Snapshot::default());
        let mut collect = || {
            if let Some(s) = fotos.borrow_mut().next() {
                *ultima.borrow_mut() = s;
            }
            ultima.borrow().clone()
        };
        let mut preguntas = Vec::new();
        let mut ask = |q: &str| {
            preguntas.push(q.to_owned());
            respuesta
        };
        let mut env = Env {
            collect: &mut collect,
            killer: k,
            ask: &mut ask,
        };
        let mut out = Vec::new();
        let code = run(o, &mut env, &mut out).unwrap();
        (code, String::from_utf8(out).unwrap(), preguntas)
    }

    fn ocupado() -> Snapshot {
        snap(vec![
            l(3000, "127.0.0.1", Some(info(4242, "node"))),
            l(3000, "::1", Some(info(4242, "node"))),
        ])
    }

    #[test]
    fn puerto_libre_no_hace_nada() {
        let k = ScriptKiller::new();
        let (code, out, preguntas) = correr(&opts(false, false), vec![snap(vec![])], &k, None);
        assert_eq!((code, out.as_str()), (LIBRE, "3000 libre\n"));
        assert!(preguntas.is_empty() && k.sent().is_empty());
    }

    #[test]
    fn pregunta_y_cierra_una_vez_por_pid() {
        let k = ScriptKiller::new().with_alive(&[false]);
        let (code, out, preguntas) = correr(
            &opts(false, false),
            vec![ocupado(), snap(vec![])],
            &k,
            Some(true),
        );
        assert_eq!(code, LIBRE, "{out}");
        assert_eq!(preguntas, ["¿Cerrarlo? [s/N] "]);
        assert_eq!(k.sent(), vec![(4242, Sig::Term)]);
        assert_eq!(out.matches("3000 · node (pid 4242)").count(), 1, "{out}");
        assert!(
            out.contains("cerrando node (pid 4242) con SIGTERM… listo"),
            "{out}"
        );
        assert!(out.ends_with("✓ 3000 libre\n"), "{out}");
    }

    #[test]
    fn decir_que_no_cancela() {
        let k = ScriptKiller::new();
        let (code, out, _) = correr(&opts(false, false), vec![ocupado()], &k, Some(false));
        assert_eq!(code, OCUPADO);
        assert!(out.ends_with("cancelado\n"), "{out}");
        assert!(k.sent().is_empty());
    }

    #[test]
    fn sin_terminal_y_sin_yes_es_error_de_uso() {
        let k = ScriptKiller::new();
        let (code, out, _) = correr(&opts(false, false), vec![ocupado()], &k, None);
        assert_eq!(code, USO);
        assert!(out.contains("usa --yes"), "{out}");
        assert!(k.sent().is_empty());
    }

    #[test]
    fn yes_no_pregunta() {
        let k = ScriptKiller::new().with_alive(&[false]);
        let (code, _, preguntas) =
            correr(&opts(true, false), vec![ocupado(), snap(vec![])], &k, None);
        assert_eq!(code, LIBRE);
        assert!(preguntas.is_empty());
    }

    #[test]
    fn no_responde_sin_force_sugiere_force() {
        let k = ScriptKiller::new().with_alive(&[true]);
        let (code, out, _) = correr(&opts(true, false), vec![ocupado()], &k, None);
        assert_eq!(code, OCUPADO);
        assert!(out.contains("usa --force"), "{out}");
        assert_eq!(k.sent(), vec![(4242, Sig::Term)]);
    }

    #[test]
    fn force_pasa_a_sigkill() {
        // Vivo durante el plazo de SIGTERM; sale tras SIGKILL.
        let k = ScriptKiller::new().with_alive(&[true]);
        let k2 = k.clone();
        let mut fotos = vec![ocupado(), snap(vec![])].into_iter();
        let mut collect = || fotos.next().unwrap_or_default();
        let mut ask = |_: &str| None;
        // Al llegar SIGKILL el fake debe responder "muerto": se cambia la identidad.
        struct Tras(ScriptKiller);
        impl Killer for Tras {
            fn send(&self, pid: u32, id: u64, sig: Sig) -> Result<(), KillError> {
                let r = self.0.send(pid, id, sig);
                if sig == Sig::Kill {
                    self.0.set_identity(Some(99));
                }
                r
            }
            fn alive(&self, pid: u32) -> bool {
                self.0.alive(pid)
            }
            fn identity(&self, pid: u32) -> Option<u64> {
                self.0.identity(pid)
            }
        }
        let tras = Tras(k);
        let mut env = Env {
            collect: &mut collect,
            killer: &tras,
            ask: &mut ask,
        };
        let mut out = Vec::new();
        let code = run(&opts(true, true), &mut env, &mut out).unwrap();
        let out = String::from_utf8(out).unwrap();
        assert_eq!(code, LIBRE, "{out}");
        assert_eq!(k2.sent(), vec![(4242, Sig::Term), (4242, Sig::Kill)]);
        assert!(out.contains("no respondió · SIGKILL… listo"), "{out}");
    }

    #[test]
    fn sin_permiso_sugiere_sudo() {
        let k = ScriptKiller::new().with_send(Err(KillError::Denied));
        let (code, out, _) = correr(&opts(true, false), vec![ocupado()], &k, None);
        assert_eq!(code, OCUPADO);
        assert!(out.contains("prueba sudo nobusy kill 3000"), "{out}");
    }

    #[test]
    fn proceso_que_no_se_ve() {
        let k = ScriptKiller::new();
        let (code, out, preguntas) = correr(
            &opts(false, false),
            vec![snap(vec![l(3000, "0.0.0.0", None)])],
            &k,
            None,
        );
        assert_eq!(code, OCUPADO);
        assert!(out.contains("prueba sudo nobusy kill 3000"), "{out}");
        assert!(preguntas.is_empty());
    }

    #[test]
    fn otro_proceso_toma_el_puerto() {
        let k = ScriptKiller::new().with_alive(&[false]);
        let otro = snap(vec![l(3000, "127.0.0.1", Some(info(5000, "python3")))]);
        let (code, out, _) = correr(&opts(true, false), vec![ocupado(), otro], &k, None);
        assert_eq!(code, OCUPADO);
        assert!(
            out.ends_with("3000 sigue ocupado por python3 (pid 5000)\n"),
            "{out}"
        );
    }

    #[test]
    fn pid_protegido_no_se_senala() {
        let k = ScriptKiller::new();
        let (code, out, _) = correr(
            &opts(true, false),
            vec![snap(vec![l(3000, "0.0.0.0", Some(info(1, "systemd")))])],
            &k,
            None,
        );
        assert_eq!(code, OCUPADO);
        assert!(out.contains("nobusy no cierra ese proceso"), "{out}");
        assert!(k.sent().is_empty());
    }

    #[test]
    fn muestra_origen_y_sanea() {
        let mut p = info(80, "ngi\x1bnx");
        p.origin = Some(Origin::Service {
            unit: "nginx.service".into(),
            user: false,
        });
        let k = ScriptKiller::new();
        let (_, out, _) = correr(
            &opts(false, false),
            vec![snap(vec![l(3000, "0.0.0.0", Some(p))])],
            &k,
            Some(false),
        );
        assert!(out.contains("3000 · ngi?nx (pid 80)"), "{out}");
        assert!(
            out.contains("⚠ nginx.service es un servicio de systemd"),
            "{out}"
        );
        assert!(
            out.contains("→ mejor: sudo systemctl stop nginx.service"),
            "{out}"
        );
        assert!(!out.contains('\x1b'));
    }

    #[test]
    fn respuestas_afirmativas() {
        for r in ["s", "S", "si", "sí", "Sí\n", "y", "yes", " YES "] {
            assert!(es_si(r), "{r:?}");
        }
        for r in ["", "n", "no", "nope", "x"] {
            assert!(!es_si(r), "{r:?}");
        }
    }
}

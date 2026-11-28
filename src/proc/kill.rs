//! Cierre seguro de procesos: SIGTERM primero, SIGKILL solo si el llamador lo pide.

use rustix::{
    io::Errno,
    process::{Pid, PidfdFlags, Signal, kill_process, pidfd_open, pidfd_send_signal},
};
use std::{
    fmt,
    time::{Duration, Instant},
};

/// Señal que nobusy sabe enviar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sig {
    Term,
    Kill,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KillError {
    Protected,
    Gone,
    Denied,
    Other(String),
}

impl fmt::Display for KillError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KillError::Protected => f.write_str("nobusy no cierra ese proceso"),
            KillError::Gone => f.write_str("el proceso ya no existe"),
            KillError::Denied => {
                f.write_str("sin permiso: es de otro usuario (prueba sudo nobusy)")
            }
            KillError::Other(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for KillError {}

pub trait Killer {
    /// Envía `sig` solo si `pid` sigue siendo el proceso con esa `identity`;
    /// si no, `Gone` sin señalar a nadie.
    fn send(&self, pid: u32, identity: u64, sig: Sig) -> Result<(), KillError>;
    fn alive(&self, pid: u32) -> bool;
    /// Identidad estable del proceso (hora de arranque, campo 22 de `stat`), o
    /// `None` si ya no existe. Distingue al proceso original de un pid reutilizado.
    fn identity(&self, pid: u32) -> Option<u64>;
}

/// Espera tras SIGTERM antes de ofrecer el cierre forzado.
pub const TERM_WAIT: Duration = Duration::from_secs(5);
/// Espera tras SIGKILL antes de rendirse.
pub const KILL_WAIT: Duration = Duration::from_secs(2);

/// Rechaza los PID que nobusy nunca debe señalar: 0 (grupo propio), 1 (init),
/// el propio nobusy y cualquiera que no quepa en un `i32` positivo (como
/// negativo, `kill(-n)` señalaría un grupo de procesos entero).
pub fn guard(pid: u32) -> Result<(), KillError> {
    if pid == 0 || pid == 1 || pid == std::process::id() || i32::try_from(pid).is_err() {
        return Err(KillError::Protected);
    }
    Ok(())
}

/// `true` si el contenido de `/proc/<pid>/stat` describe un proceso no zombi.
/// El estado es el primer carácter tras el último `)` (el comm puede contener `)`).
fn estado_vivo(stat: &str) -> bool {
    stat.rfind(')')
        .and_then(|i| stat[i + 1..].trim_start().chars().next())
        .is_some_and(|estado| estado != 'Z')
}

/// Hora de arranque (campo 22) del contenido de `/proc/<pid>/stat`.
fn starttime(stat: &str) -> Option<u64> {
    // Tras el último `)` los campos empiezan en el 3 (estado); el 22 es el 20.º.
    let resto = &stat[stat.rfind(')')? + 1..];
    resto.split_whitespace().nth(22 - 3)?.parse().ok()
}

/// Señala procesos reales con `kill(2)`.
pub struct SysKiller;

fn kill_error(e: Errno) -> KillError {
    match e {
        Errno::SRCH => KillError::Gone,
        Errno::PERM => KillError::Denied,
        otro => KillError::Other(otro.to_string()),
    }
}

impl Killer for SysKiller {
    fn send(&self, raw: u32, identity: u64, sig: Sig) -> Result<(), KillError> {
        // Segunda barrera: aunque el llamador olvide `guard`, nunca se señala
        // 0, 1, a nobusy ni un pid que se convertiría en negativo.
        guard(raw)?;
        let pid = i32::try_from(raw)
            .ok()
            .and_then(Pid::from_raw)
            .ok_or(KillError::Protected)?;
        let signal = match sig {
            Sig::Term => Signal::TERM,
            Sig::Kill => Signal::KILL,
        };
        match pidfd_open(pid, PidfdFlags::empty()) {
            // El pidfd apunta a un proceso concreto: si la identidad coincide con
            // él ya abierto, la señal no puede caer en otro aunque el pid se reutilice.
            Ok(fd) => {
                if self.identity(raw) != Some(identity) {
                    return Err(KillError::Gone);
                }
                pidfd_send_signal(&fd, signal).map_err(kill_error)
            }
            // Kernel sin pidfd (< 5.3): se comprueba la identidad y se usa kill(2).
            Err(Errno::NOSYS) => {
                if self.identity(raw) != Some(identity) {
                    return Err(KillError::Gone);
                }
                kill_process(pid, signal).map_err(kill_error)
            }
            Err(e) => Err(kill_error(e)),
        }
    }

    fn alive(&self, pid: u32) -> bool {
        std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| estado_vivo(&s))
    }

    fn identity(&self, pid: u32) -> Option<u64> {
        std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|s| starttime(&s))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseState {
    /// Sigue vivo; lleva este tiempo esperando.
    Waiting(Duration),
    /// Ya no existe (o es zombi); tardó este tiempo.
    Exited(Duration),
    /// Sigue vivo y se agotó el plazo.
    TimedOut,
}

/// Cierre en curso de un proceso: señal enviada y plazo de espera.
pub struct Closer {
    pub pid: u32,
    pub sig: Sig,
    started: Instant,
    wait: Duration,
    identity: u64,
}

impl Closer {
    /// Envía `sig` (tras `guard`) al proceso `pid` con esa `identity` (la que vio
    /// el usuario) y empieza a contar desde `now`.
    pub fn start(
        k: &dyn Killer,
        pid: u32,
        identity: u64,
        sig: Sig,
        wait: Duration,
        now: Instant,
    ) -> Result<Closer, KillError> {
        guard(pid)?;
        k.send(pid, identity, sig)?;
        Ok(Closer {
            pid,
            sig,
            started: now,
            wait,
            identity,
        })
    }

    /// Pasa a SIGKILL sobre el mismo proceso. Si ya no es el original
    /// (salió y su pid pudo reutilizarse) devuelve `Gone` sin enviar nada.
    pub fn escalate(
        &self,
        k: &dyn Killer,
        wait: Duration,
        now: Instant,
    ) -> Result<Closer, KillError> {
        guard(self.pid)?;
        if !self.is_original(k) {
            return Err(KillError::Gone);
        }
        k.send(self.pid, self.identity, Sig::Kill)?;
        Ok(Closer {
            pid: self.pid,
            sig: Sig::Kill,
            started: now,
            wait,
            identity: self.identity,
        })
    }

    /// Tiempo transcurrido desde que se envió la señal.
    pub fn elapsed(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.started)
    }

    /// Plazo que se espera a que el proceso salga.
    pub fn wait(&self) -> Duration {
        self.wait
    }

    /// `true` si el pid sigue siendo el proceso original (misma identidad).
    fn is_original(&self, k: &dyn Killer) -> bool {
        k.identity(self.pid) == Some(self.identity)
    }

    /// Estado del cierre en `now`. Si ya salió (o su pid cambió de dueño) gana a `TimedOut`.
    pub fn poll(&self, k: &dyn Killer, now: Instant) -> CloseState {
        let elapsed = now.saturating_duration_since(self.started);
        // Si el pid ya es de otro proceso, el original salió aunque `alive` diga true.
        if !self.is_original(k) || !k.alive(self.pid) {
            CloseState::Exited(elapsed)
        } else if elapsed >= self.wait {
            CloseState::TimedOut
        } else {
            CloseState::Waiting(elapsed)
        }
    }
}

/// Fakes de prueba reutilizables por otros módulos.
#[cfg(test)]
pub mod fake {
    use super::*;
    use std::{cell::RefCell, collections::VecDeque, rc::Rc};

    struct State {
        alive: VecDeque<bool>,
        last: bool,
        send_result: Result<(), KillError>,
        sent: Vec<(u32, Sig)>,
        identity: Option<u64>,
    }

    /// `Killer` guionizado. Es `Clone` y comparte estado: el test conserva un
    /// clon mientras otro vive dentro de un `Box<dyn Killer>`.
    ///
    /// - `alive` consume la cola de respuestas; cuando se vacía repite la
    ///   última respuesta entregada, y si nunca hubo ninguna devuelve `false`.
    /// - `send` registra `(pid, sig)` y devuelve el resultado configurado
    ///   (`Ok(())` por defecto).
    /// - `identity` devuelve la identidad configurada (`Some(1)` por defecto).
    #[derive(Clone)]
    pub struct ScriptKiller(Rc<RefCell<State>>);

    impl ScriptKiller {
        pub fn new() -> Self {
            ScriptKiller(Rc::new(RefCell::new(State {
                alive: VecDeque::new(),
                last: false,
                send_result: Ok(()),
                sent: Vec::new(),
                identity: Some(1),
            })))
        }

        /// Encola respuestas de `alive`.
        pub fn with_alive(self, answers: &[bool]) -> Self {
            self.0.borrow_mut().alive.extend(answers.iter().copied());
            self
        }

        /// Configura el resultado de `send`.
        pub fn with_send(self, result: Result<(), KillError>) -> Self {
            self.0.borrow_mut().send_result = result;
            self
        }

        /// Cambia la identidad a mitad de test (simula un pid reutilizado).
        pub fn set_identity(&self, identity: Option<u64>) {
            self.0.borrow_mut().identity = identity;
        }

        /// Señales enviadas hasta ahora, en orden.
        pub fn sent(&self) -> Vec<(u32, Sig)> {
            self.0.borrow().sent.clone()
        }
    }

    impl Killer for ScriptKiller {
        fn send(&self, pid: u32, identity: u64, sig: Sig) -> Result<(), KillError> {
            let mut s = self.0.borrow_mut();
            if s.identity != Some(identity) {
                return Err(KillError::Gone);
            }
            s.sent.push((pid, sig));
            s.send_result.clone()
        }

        fn alive(&self, _pid: u32) -> bool {
            let mut s = self.0.borrow_mut();
            if let Some(a) = s.alive.pop_front() {
                s.last = a;
            }
            s.last
        }

        fn identity(&self, _pid: u32) -> Option<u64> {
            self.0.borrow().identity
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::ScriptKiller;
    use super::*;
    use rustix::process::{Pid, Signal, kill_process_group};
    use std::{
        io::{BufRead, BufReader},
        os::unix::process::CommandExt,
        process::{Child, Command, Stdio},
        thread::sleep,
    };

    /// Mata y recoge al hijo (y a su grupo) al terminar, incluso si el test falla.
    struct Reaper(Child);

    impl Drop for Reaper {
        fn drop(&mut self) {
            if let Some(pgid) = i32::try_from(self.0.id()).ok().and_then(Pid::from_raw) {
                let _ = kill_process_group(pgid, Signal::KILL);
            }
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// Lanza un hijo en su propio grupo de procesos.
    fn spawn(cmd: &mut Command) -> Reaper {
        Reaper(cmd.process_group(0).spawn().unwrap())
    }

    /// Recoge zombis y consulta `poll` hasta `limit`; devuelve el último estado.
    fn esperar(r: &mut Reaper, c: &Closer, limit: Duration) -> CloseState {
        let t0 = Instant::now();
        loop {
            let _ = r.0.try_wait();
            let st = c.poll(&SysKiller, Instant::now());
            if matches!(st, CloseState::Exited(_)) || t0.elapsed() >= limit {
                return st;
            }
            sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn guard_protege_init_y_a_si_mismo() {
        assert_eq!(guard(0), Err(KillError::Protected));
        assert_eq!(guard(1), Err(KillError::Protected));
        assert_eq!(guard(std::process::id()), Err(KillError::Protected));
        // Un u32 > i32::MAX sería negativo como i32: kill(-n) señala un grupo.
        assert_eq!(guard(i32::MAX as u32 + 1), Err(KillError::Protected));
        assert_eq!(guard(u32::MAX), Err(KillError::Protected));
        assert_eq!(guard(4242), Ok(()));
        assert_eq!(guard(i32::MAX as u32), Ok(()));
    }

    #[test]
    fn syskiller_send_tambien_protege() {
        assert_eq!(SysKiller.send(1, 1, Sig::Kill), Err(KillError::Protected));
        assert_eq!(
            SysKiller.send(std::process::id(), 1, Sig::Term),
            Err(KillError::Protected)
        );
        assert_eq!(
            SysKiller.send(u32::MAX, 1, Sig::Kill),
            Err(KillError::Protected)
        );
    }

    #[test]
    fn display_de_errores() {
        assert_eq!(
            KillError::Protected.to_string(),
            "nobusy no cierra ese proceso"
        );
        assert_eq!(KillError::Gone.to_string(), "el proceso ya no existe");
        assert_eq!(
            KillError::Denied.to_string(),
            "sin permiso: es de otro usuario (prueba sudo nobusy)"
        );
        assert_eq!(KillError::Other("boom".into()).to_string(), "boom");
    }

    #[test]
    fn sigterm_cierra_hijo() {
        let mut h = spawn(Command::new("sleep").arg("30"));
        let id = SysKiller.identity(h.0.id()).unwrap();
        let c = Closer::start(
            &SysKiller,
            h.0.id(),
            id,
            Sig::Term,
            TERM_WAIT,
            Instant::now(),
        )
        .unwrap();
        assert!(matches!(
            esperar(&mut h, &c, Duration::from_secs(2)),
            CloseState::Exited(_)
        ));
    }

    #[test]
    fn hijo_que_ignora_term_agota_tiempo() {
        let mut h = spawn(
            Command::new("sh")
                .args([
                    "-c",
                    r#"trap "" TERM; echo ready; while :; do sleep 1; done"#,
                ])
                .stdout(Stdio::piped()),
        );
        // Esperar a que el trap esté instalado antes de enviar SIGTERM.
        let mut linea = String::new();
        BufReader::new(h.0.stdout.take().unwrap())
            .read_line(&mut linea)
            .unwrap();
        assert_eq!(linea.trim(), "ready");

        let pid = h.0.id();
        let c = Closer::start(
            &SysKiller,
            pid,
            SysKiller.identity(pid).unwrap(),
            Sig::Term,
            Duration::from_millis(300),
            Instant::now(),
        )
        .unwrap();
        sleep(Duration::from_millis(400));
        let _ = h.0.try_wait();
        assert_eq!(c.poll(&SysKiller, Instant::now()), CloseState::TimedOut);

        let c = c.escalate(&SysKiller, KILL_WAIT, Instant::now()).unwrap();
        assert_eq!((c.pid, c.sig), (pid, Sig::Kill));
        assert!(matches!(
            esperar(&mut h, &c, Duration::from_secs(2)),
            CloseState::Exited(_)
        ));
    }

    #[test]
    fn pid_inexistente_es_gone() {
        let mut h = spawn(&mut Command::new("true"));
        let pid = h.0.id();
        h.0.wait().unwrap();
        let r = Closer::start(&SysKiller, pid, 1, Sig::Term, TERM_WAIT, Instant::now());
        assert_eq!(r.err(), Some(KillError::Gone));
    }

    #[test]
    fn identidad_distinta_no_senala() {
        // El pid existe pero no es el proceso que vio el usuario: no se toca.
        let mut h = spawn(Command::new("sleep").arg("30"));
        let pid = h.0.id();
        let otra = SysKiller.identity(pid).unwrap() + 1;
        let r = Closer::start(&SysKiller, pid, otra, Sig::Kill, KILL_WAIT, Instant::now());
        assert_eq!(r.err(), Some(KillError::Gone));
        sleep(Duration::from_millis(50));
        assert!(h.0.try_wait().unwrap().is_none(), "el hijo sigue vivo");
    }

    #[test]
    fn alive_lee_estado_de_proc() {
        let mut h = spawn(Command::new("sleep").arg("30"));
        assert!(SysKiller.alive(h.0.id()));
        assert!(SysKiller.alive(std::process::id()));
        h.0.kill().unwrap();
        h.0.wait().unwrap();
        assert!(!SysKiller.alive(h.0.id()));
        assert!(!SysKiller.alive(0));
    }

    #[test]
    fn zombi_no_cuenta_como_vivo() {
        assert!(!estado_vivo("42 (sleep) Z 1 42 42 0 -1\n"));
        assert!(estado_vivo("42 (sleep) S 1 42 42 0 -1\n"));
        // El comm puede contener ") Z (": manda el último ')'.
        assert!(estado_vivo("42 (a) Z (b) S 1 42 42 0 -1\n"));
        assert!(!estado_vivo("42 (a) S (b) Z 1 42 42 0 -1\n"));
        assert!(!estado_vivo("basura"));
    }

    #[test]
    fn start_rechaza_protegidos_sin_enviar() {
        let k = ScriptKiller::new();
        let r = Closer::start(&k, 1, 1, Sig::Kill, KILL_WAIT, Instant::now());
        assert_eq!(r.err(), Some(KillError::Protected));
        assert!(k.sent().is_empty());
    }

    #[test]
    fn start_propaga_error_de_send() {
        for e in [
            KillError::Gone,
            KillError::Denied,
            KillError::Other("x".into()),
        ] {
            let k = ScriptKiller::new().with_send(Err(e.clone()));
            let r = Closer::start(&k, 4242, 1, Sig::Term, TERM_WAIT, Instant::now());
            assert_eq!(r.err(), Some(e));
            assert_eq!(k.sent(), vec![(4242, Sig::Term)]);
        }
    }

    #[test]
    fn poll_recorre_waiting_exited_y_timedout() {
        let t0 = Instant::now();
        let wait = Duration::from_secs(5);

        let k = ScriptKiller::new().with_alive(&[true, true, false]);
        let c = Closer::start(&k, 4242, 1, Sig::Term, wait, t0).unwrap();
        assert_eq!((c.pid, c.sig), (4242, Sig::Term));
        assert_eq!(k.sent(), vec![(4242, Sig::Term)]);
        let d1 = Duration::from_secs(1);
        assert_eq!(c.poll(&k, t0 + d1), CloseState::Waiting(d1));
        // Vivo pero ya pasado el plazo: TimedOut.
        assert_eq!(c.poll(&k, t0 + wait), CloseState::TimedOut);
        // Sale justo cuando vence el plazo: Exited gana a TimedOut.
        assert_eq!(c.poll(&k, t0 + wait), CloseState::Exited(wait));
    }

    #[test]
    fn pid_reutilizado_cuenta_como_salido() {
        let t0 = Instant::now();
        let k = ScriptKiller::new().with_alive(&[true]);
        let c = Closer::start(&k, 4242, 1, Sig::Term, TERM_WAIT, t0).unwrap();
        let d1 = Duration::from_secs(1);
        assert_eq!(c.poll(&k, t0 + d1), CloseState::Waiting(d1));
        // Otro proceso heredó el pid: alive sigue en true, pero no es el original.
        k.set_identity(Some(2));
        let d2 = Duration::from_secs(2);
        assert_eq!(c.poll(&k, t0 + d2), CloseState::Exited(d2));
        // Y si ni siquiera se puede leer la identidad, también.
        k.set_identity(None);
        assert_eq!(c.poll(&k, t0 + d2), CloseState::Exited(d2));
    }

    #[test]
    fn escalate_no_mata_pid_reutilizado() {
        let t0 = Instant::now();
        let k = ScriptKiller::new().with_alive(&[true]);
        let c = Closer::start(&k, 4242, 1, Sig::Term, TERM_WAIT, t0).unwrap();
        k.set_identity(Some(2));
        let r = c.escalate(&k, KILL_WAIT, t0 + TERM_WAIT);
        assert_eq!(r.err(), Some(KillError::Gone));
        assert_eq!(k.sent(), vec![(4242, Sig::Term)]);
        k.set_identity(None);
        assert_eq!(
            c.escalate(&k, KILL_WAIT, t0 + TERM_WAIT).err(),
            Some(KillError::Gone)
        );
        assert_eq!(k.sent(), vec![(4242, Sig::Term)]);
    }

    #[test]
    fn escalate_manda_kill() {
        let t0 = Instant::now();
        let k = ScriptKiller::new().with_alive(&[true]);
        let c = Closer::start(&k, 4242, 1, Sig::Term, TERM_WAIT, t0).unwrap();
        let t1 = t0 + TERM_WAIT;
        let e = c.escalate(&k, KILL_WAIT, t1).unwrap();
        assert_eq!((e.pid, e.sig), (4242, Sig::Kill));
        assert_eq!(k.sent(), vec![(4242, Sig::Term), (4242, Sig::Kill)]);
        // El nuevo Closer cuenta desde `t1` con su propio plazo y misma identidad.
        assert_eq!(e.poll(&k, t1 + KILL_WAIT), CloseState::TimedOut);
        k.set_identity(Some(2));
        assert!(matches!(e.poll(&k, t1), CloseState::Exited(_)));
    }

    #[test]
    fn escalate_protege_pid_peligroso() {
        // Aunque un Closer llegara a existir, escalate pasa por guard.
        let k = ScriptKiller::new();
        let c = Closer {
            pid: 1,
            sig: Sig::Term,
            started: Instant::now(),
            wait: TERM_WAIT,
            identity: 1,
        };
        assert_eq!(
            c.escalate(&k, KILL_WAIT, Instant::now()).err(),
            Some(KillError::Protected)
        );
        assert!(k.sent().is_empty());
    }

    #[test]
    fn starttime_es_el_campo_22() {
        let stat = "4242 (no) (de) S 1 4242 4242 0 -1 4194560 100 0 0 0 120 30 0 0 20 0 1 0 250050 1000000 100 18446744073709551615\n";
        assert_eq!(starttime(stat), Some(250050));
        assert_eq!(starttime("basura"), None);
        assert_eq!(starttime("1 (a) S 1 2"), None);
    }

    #[test]
    fn identity_real_distingue_procesos() {
        let mut a = spawn(Command::new("sleep").arg("30"));
        let b = spawn(Command::new("sleep").arg("30"));
        let ia = SysKiller.identity(a.0.id());
        assert!(ia.is_some());
        assert_eq!(ia, SysKiller.identity(a.0.id()));
        assert!(SysKiller.identity(b.0.id()).is_some());
        a.0.kill().unwrap();
        a.0.wait().unwrap();
        assert_eq!(SysKiller.identity(a.0.id()), None);
        assert_eq!(SysKiller.identity(0), None);
    }

    #[test]
    fn fake_repite_ultima_respuesta_y_por_defecto_false() {
        let k = ScriptKiller::new();
        assert!(!k.alive(1));
        let k = ScriptKiller::new().with_alive(&[true, false]);
        let k2 = k.clone();
        assert!(k.alive(1));
        assert!(!k2.alive(1));
        assert!(!k.alive(1));
        k.send(7, 1, Sig::Kill).unwrap();
        assert_eq!(k.send(7, 2, Sig::Kill), Err(KillError::Gone));
        assert_eq!(k2.sent(), vec![(7, Sig::Kill)]);
    }
}

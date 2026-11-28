//! Estado de la TUI: teclas, filtros, búsqueda, selección, cierre y vigilancia de puertos.

use std::{
    net::IpAddr,
    path::PathBuf,
    time::{Duration, Instant},
};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::{
    APP_NAME,
    model::{self, Filter, Listener, Snapshot},
    net::Proto,
    notify::Notifier,
    proc::{
        self, CloseState, Closer, KILL_WAIT, KillError, Killer, Origin, Sig, TERM_WAIT, Usage,
        guard,
    },
    sampler::Sampler,
};

/// Cada cuánto se vuelve a leer `/proc`.
pub const REFRESH: Duration = Duration::from_secs(1);
/// Cuánto se muestra un aviso.
const TOAST_TTL: Duration = Duration::from_secs(4);
/// Filas que saltan PgUp y PgDn.
const PAGE: usize = 10;

/// De dónde salen los datos: `/proc` en producción, un fake en las pruebas.
pub trait Source {
    fn snapshot(&self) -> Snapshot;
    fn usage(&self, pid: u32) -> Option<Usage>;
}

/// Lee `/proc` de verdad. `/etc/passwd` se lee una sola vez (si falta, queda vacío).
pub struct ProcSource {
    root: PathBuf,
    passwd: String,
}

impl ProcSource {
    pub fn new() -> Self {
        let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
        Self::with_root(PathBuf::from("/proc"), passwd)
    }

    pub fn with_root(root: PathBuf, passwd: String) -> Self {
        Self { root, passwd }
    }
}

impl Source for ProcSource {
    fn snapshot(&self) -> Snapshot {
        model::collect(&self.root, &self.passwd)
    }

    fn usage(&self, pid: u32) -> Option<Usage> {
        proc::usage(&self.root, pid)
    }
}

/// Ventana emergente activa. Solo hay una a la vez.
pub enum Modal {
    Help,
    Details,
    /// Pide confirmación antes de enviar `sig` al proceso. `identity` es la del
    /// proceso que vio el usuario: si al confirmar cambió, el pid es de otro.
    Confirm {
        pid: u32,
        identity: Option<u64>,
        comm: String,
        ports: Vec<u16>,
        sig: Sig,
        /// Servicio o contenedor: el modal avisa y sugiere la forma correcta.
        origin: Option<Origin>,
    },
    /// Señal enviada; se espera a que el proceso salga.
    Closing {
        closer: Closer,
        comm: String,
        ports: Vec<u16>,
    },
    /// SIGTERM ignorado: ofrece SIGKILL sobre el mismo proceso (conserva su identidad).
    OfferForce {
        closer: Closer,
        comm: String,
        ports: Vec<u16>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Ok,
    Warn,
    Err,
}

/// Aviso temporal en la barra inferior.
#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    pub text: String,
    pub level: Level,
    pub until: Instant,
}

pub struct App {
    pub snap: Snapshot,
    pub filter: Filter,
    /// `Some` mientras haya búsqueda (escribiéndose o ya fijada con Enter).
    pub query: Option<String>,
    /// `true` mientras la búsqueda captura el teclado.
    pub editing: bool,
    pub modal: Option<Modal>,
    pub watch: Option<u16>,
    pub sampler: Option<Sampler>,
    pub me: u32,
    pub quit: bool,
    /// Posición de la selección dentro de `visible()`.
    pub index: usize,
    selected_key: Option<(u16, Proto, IpAddr, u64)>,
    toast: Option<Toast>,
    last_refresh: Instant,
    hz: u64,
    source: Box<dyn Source>,
    killer: Box<dyn Killer>,
    notifier: Box<dyn Notifier>,
}

impl App {
    /// Hace la primera lectura. `hz` son los ticks de reloj por segundo (`proc::clock_hz()`).
    pub fn new(
        source: Box<dyn Source>,
        killer: Box<dyn Killer>,
        notifier: Box<dyn Notifier>,
        me: u32,
        hz: u64,
        now: Instant,
    ) -> App {
        let mut app = App {
            snap: source.snapshot(),
            filter: Filter::All,
            query: None,
            editing: false,
            modal: None,
            watch: None,
            sampler: None,
            me,
            quit: false,
            index: 0,
            selected_key: None,
            toast: None,
            last_refresh: now,
            hz,
            source,
            killer,
            notifier,
        };
        app.reselect();
        app.sample(now);
        app
    }

    /// Avanza el reloj: refresca, retira avisos caducados y sigue el cierre en curso.
    /// Devuelve si hay que redibujar.
    pub fn tick(&mut self, now: Instant) -> bool {
        let mut redraw = false;
        if self.toast.as_ref().is_some_and(|t| t.until <= now) {
            self.toast = None;
            redraw = true;
        }
        if now.saturating_duration_since(self.last_refresh) >= REFRESH {
            self.refresh(now);
            redraw = true;
        }
        if matches!(self.modal, Some(Modal::Closing { .. })) {
            self.advance_closing(now);
            redraw = true;
        }
        redraw
    }

    pub fn on_key(&mut self, k: KeyEvent, now: Instant) {
        if k.kind == KeyEventKind::Release {
            return;
        }
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && k.code == KeyCode::Char('c') {
            self.quit = true;
        } else if self.modal.is_some() {
            self.on_key_modal(k.code, now);
        } else if self.editing {
            let atajo = ctrl || k.modifiers.contains(KeyModifiers::ALT);
            self.on_key_search(k.code, atajo);
        } else if !ctrl {
            self.on_key_list(k.code, now);
        }
    }

    /// Listeners que pasan el filtro y la búsqueda (prefijo de puerto o nombre sin mayúsculas).
    pub fn visible(&self) -> Vec<&Listener> {
        let q = self.query.as_deref().map(str::to_lowercase);
        self.snap
            .listeners
            .iter()
            .filter(|l| self.filter.matches(l, self.me))
            .filter(|l| match q.as_deref() {
                None | Some("") => true,
                Some(q) => {
                    l.port.to_string().starts_with(q)
                        || l.owner
                            .as_ref()
                            .is_some_and(|o| o.info.comm.to_lowercase().contains(q))
                }
            })
            .collect()
    }

    pub fn selected(&self) -> Option<&Listener> {
        self.visible().get(self.index).copied()
    }

    /// El aviso vigente en `now`, si queda alguno.
    pub fn toast(&self, now: Instant) -> Option<&Toast> {
        self.toast.as_ref().filter(|t| t.until > now)
    }

    fn say(&mut self, text: impl Into<String>, level: Level, now: Instant) {
        self.toast = Some(Toast {
            text: text.into(),
            level,
            until: now + TOAST_TTL,
        });
    }

    // --- datos ---------------------------------------------------------

    fn refresh(&mut self, now: Instant) {
        self.last_refresh = now;
        self.snap = self.source.snapshot();
        self.reselect();
        self.sample(now);
        self.check_watch(now);
    }

    /// Mantiene la selección en el mismo puerto; si desapareció, en el vecino.
    fn reselect(&mut self) {
        let claves: Vec<_> = self.visible().iter().map(|l| l.key()).collect();
        self.index = match self
            .selected_key
            .and_then(|k| claves.iter().position(|c| *c == k))
        {
            Some(i) => i,
            None => self.index.min(claves.len().saturating_sub(1)),
        };
        self.selected_key = claves.get(self.index).copied();
        self.sync_sampler();
    }

    fn select(&mut self, index: usize) {
        self.index = index;
        self.selected_key = None;
        self.reselect();
    }

    /// El sampler es del PID seleccionado; al cambiar de PID empieza de cero.
    fn sync_sampler(&mut self) {
        let pid = self
            .selected()
            .and_then(|l| l.owner.as_ref())
            .map(|o| o.info.pid);
        if self.sampler.as_ref().map(Sampler::pid) != pid {
            self.sampler = pid.map(|p| Sampler::new(p, self.hz));
        }
    }

    fn sample(&mut self, now: Instant) {
        if let Some(s) = &mut self.sampler
            && let Some(u) = self.source.usage(s.pid())
        {
            s.push(u, now);
        }
    }

    fn check_watch(&mut self, now: Instant) {
        let Some(port) = self.watch else { return };
        if self.snap.listeners.iter().any(|l| l.port == port) {
            return;
        }
        self.watch = None;
        self.say(format!("✓ puerto {port} libre"), Level::Ok, now);
        // Sin `notify-send` el aviso en pantalla basta.
        let _ = self
            .notifier
            .notify(APP_NAME, &format!("El puerto {port} ya está libre"));
    }

    // --- teclas --------------------------------------------------------

    fn on_key_list(&mut self, code: KeyCode, now: Instant) {
        let n = self.visible().len();
        match code {
            KeyCode::Up => self.select(self.index.saturating_sub(1)),
            KeyCode::Down => self.select((self.index + 1).min(n.saturating_sub(1))),
            KeyCode::PageUp => self.select(self.index.saturating_sub(PAGE)),
            KeyCode::PageDown => self.select((self.index + PAGE).min(n.saturating_sub(1))),
            KeyCode::Home => self.select(0),
            KeyCode::End => self.select(n.saturating_sub(1)),
            KeyCode::Tab => {
                self.filter = self.filter.next();
                self.reselect();
            }
            KeyCode::Char('/') => {
                self.query.get_or_insert_with(String::new);
                self.editing = true;
            }
            KeyCode::Enter if self.selected().is_some() => self.modal = Some(Modal::Details),
            KeyCode::Char('k') => self.ask_close(Sig::Term, now),
            KeyCode::Char('K') => self.ask_close(Sig::Kill, now),
            KeyCode::Char('w') => self.toggle_watch(now),
            KeyCode::Char('?') => self.modal = Some(Modal::Help),
            KeyCode::Esc if self.query.is_some() => self.clear_search(),
            KeyCode::Esc => self.quit = true,
            KeyCode::Char('q') if self.query.is_none() => self.quit = true,
            _ => {}
        }
    }

    /// `atajo`: la tecla lleva Ctrl o Alt, así que no es texto.
    fn on_key_search(&mut self, code: KeyCode, atajo: bool) {
        match code {
            KeyCode::Char(_) if atajo => {}
            KeyCode::Char(c) => {
                self.query.get_or_insert_with(String::new).push(c);
                self.reselect();
            }
            KeyCode::Backspace => {
                if let Some(q) = &mut self.query {
                    q.pop();
                }
                self.reselect();
            }
            KeyCode::Enter => {
                self.editing = false;
                // Una búsqueda vacía fijada no filtra nada: se descarta.
                if self.query.as_deref() == Some("") {
                    self.query = None;
                }
            }
            KeyCode::Esc => self.clear_search(),
            KeyCode::Up => self.select(self.index.saturating_sub(1)),
            KeyCode::Down => {
                let n = self.visible().len();
                self.select((self.index + 1).min(n.saturating_sub(1)));
            }
            _ => {}
        }
    }

    fn clear_search(&mut self) {
        self.query = None;
        self.editing = false;
        self.reselect();
    }

    fn on_key_modal(&mut self, code: KeyCode, now: Instant) {
        match self.modal.take() {
            Some(Modal::Help)
                if !matches!(code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('?')) =>
            {
                self.modal = Some(Modal::Help);
            }
            Some(Modal::Details) if !matches!(code, KeyCode::Esc | KeyCode::Enter) => {
                self.modal = Some(Modal::Details);
            }
            Some(Modal::Confirm {
                pid,
                identity,
                comm,
                ports,
                sig,
                origin,
            }) => match code {
                KeyCode::Enter => self.confirm(pid, identity, comm, ports, sig, now),
                KeyCode::Esc | KeyCode::Char('n') => {}
                _ => {
                    self.modal = Some(Modal::Confirm {
                        pid,
                        identity,
                        comm,
                        ports,
                        sig,
                        origin,
                    })
                }
            },
            Some(Modal::OfferForce {
                closer,
                comm,
                ports,
            }) => match code {
                KeyCode::Enter => self.force(closer, comm, ports, now),
                KeyCode::Esc => {}
                _ => {
                    self.modal = Some(Modal::OfferForce {
                        closer,
                        comm,
                        ports,
                    })
                }
            },
            // Cerrar es cosa del tick: las teclas no interrumpen la espera.
            modal @ Some(Modal::Closing { .. }) => self.modal = modal,
            _ => {}
        }
    }

    // --- cierre y vigilancia ------------------------------------------

    fn ask_close(&mut self, sig: Sig, now: Instant) {
        let Some(owner) = self.selected().map(|l| l.owner.clone()) else {
            return;
        };
        let Some(owner) = owner else {
            self.say(
                format!("de sistema 🔒 · prueba sudo {APP_NAME}"),
                Level::Warn,
                now,
            );
            return;
        };
        let pid = owner.info.pid;
        if let Err(e) = guard(pid) {
            self.say(e.to_string(), Level::Err, now);
            return;
        }
        let ports = self.snap.ports_of(pid);
        self.modal = Some(Modal::Confirm {
            pid,
            // Lo que el usuario vio en pantalla, no lo que haya ahora en ese pid.
            identity: Some(owner.info.starttime),
            comm: owner.info.comm,
            ports,
            sig,
            origin: owner.info.origin,
        });
    }

    /// Enter en `Confirm`: solo señala si el pid sigue siendo el proceso que vio el usuario.
    fn confirm(
        &mut self,
        pid: u32,
        identity: Option<u64>,
        comm: String,
        ports: Vec<u16>,
        sig: Sig,
        now: Instant,
    ) {
        match identity {
            Some(identity) => self.start_close(pid, identity, comm, ports, sig, now),
            None => self.already_closed(&comm, &ports, now),
        }
    }

    /// El proceso original ya salió (su pid, si existe, es de otro): no se envía nada.
    fn already_closed(&mut self, comm: &str, ports: &[u16], now: Instant) {
        self.refresh(now);
        let ocupados = self.ocupados(ports);
        if ocupados.is_empty() {
            self.say(
                format!("✓ {} · {comm} ya había cerrado", libres(ports)),
                Level::Ok,
                now,
            );
        } else {
            self.say(
                format!(
                    "{comm} ya había cerrado, pero {}",
                    siguen_ocupados(&ocupados)
                ),
                Level::Warn,
                now,
            );
        }
    }

    /// Los `ports` que la foto actual aún tiene en escucha.
    fn ocupados(&self, ports: &[u16]) -> Vec<u16> {
        ports
            .iter()
            .copied()
            .filter(|&p| !self.snap.by_port(p).is_empty())
            .collect()
    }

    fn start_close(
        &mut self,
        pid: u32,
        identity: u64,
        comm: String,
        ports: Vec<u16>,
        sig: Sig,
        now: Instant,
    ) {
        let wait = match sig {
            Sig::Term => TERM_WAIT,
            Sig::Kill => KILL_WAIT,
        };
        match Closer::start(&*self.killer, pid, identity, sig, wait, now) {
            Ok(closer) => {
                self.modal = Some(Modal::Closing {
                    closer,
                    comm,
                    ports,
                })
            }
            // El pid ya no es el proceso que vio el usuario: no se envió nada.
            Err(KillError::Gone) => self.already_closed(&comm, &ports, now),
            Err(e) => self.say(e.to_string(), Level::Err, now),
        }
    }

    /// SIGKILL sobre el proceso original: `escalate` no señala un PID reutilizado.
    fn force(&mut self, closer: Closer, comm: String, ports: Vec<u16>, now: Instant) {
        match closer.escalate(&*self.killer, KILL_WAIT, now) {
            Ok(closer) => {
                self.modal = Some(Modal::Closing {
                    closer,
                    comm,
                    ports,
                })
            }
            // El original ya salió: el pid, si existe, es de otro proceso.
            Err(KillError::Gone) => self.already_closed(&comm, &ports, now),
            Err(e) => self.say(e.to_string(), Level::Err, now),
        }
    }

    fn advance_closing(&mut self, now: Instant) {
        let Some(Modal::Closing {
            closer,
            comm,
            ports,
        }) = self.modal.take()
        else {
            return;
        };
        match closer.poll(&*self.killer, now) {
            CloseState::Waiting(_) => {
                self.modal = Some(Modal::Closing {
                    closer,
                    comm,
                    ports,
                })
            }
            CloseState::Exited(d) => {
                // Primero se refresca (puede disparar la vigilancia); el resultado del cierre gana.
                self.refresh(now);
                let como = match closer.sig {
                    Sig::Term => "cerró limpio",
                    Sig::Kill => "forzado",
                };
                let ocupados = self.ocupados(&ports);
                if ocupados.is_empty() {
                    let texto = format!(
                        "✓ {} · {comm} {como} en {:.1}s",
                        libres(&ports),
                        d.as_secs_f64()
                    );
                    self.say(texto, Level::Ok, now);
                } else {
                    self.say(
                        format!("{comm} cerró, pero {}", siguen_ocupados(&ocupados)),
                        Level::Warn,
                        now,
                    );
                }
            }
            CloseState::TimedOut => match closer.sig {
                Sig::Term => {
                    self.modal = Some(Modal::OfferForce {
                        closer,
                        comm,
                        ports,
                    })
                }
                Sig::Kill => {
                    self.say(format!("{comm} no respondió ni a SIGKILL"), Level::Err, now);
                }
            },
        }
    }

    fn toggle_watch(&mut self, now: Instant) {
        let Some(port) = self.selected().map(|l| l.port) else {
            return;
        };
        if self.watch == Some(port) {
            self.watch = None;
            self.say(format!("ya no se vigila el {port}"), Level::Info, now);
        } else {
            self.watch = Some(port);
            self.say(
                format!("vigilando el {port} · te aviso al liberarse"),
                Level::Info,
                now,
            );
        }
    }
}

/// "el puerto 3000 sigue ocupado" / "los puertos 3000, 3001 siguen ocupados".
fn siguen_ocupados(ports: &[u16]) -> String {
    let lista = ports
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    if ports.len() == 1 {
        format!("el puerto {lista} sigue ocupado")
    } else {
        format!("los puertos {lista} siguen ocupados")
    }
}

/// "puerto 3000 libre" / "puertos 3000, 3001 libres".
fn libres(ports: &[u16]) -> String {
    let lista = ports
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    if ports.len() == 1 {
        format!("puerto {lista} libre")
    } else {
        format!("puertos {lista} libres")
    }
}

/// Fakes y atajos para las pruebas de la TUI.
#[cfg(test)]
pub mod tests_support {
    use std::{cell::RefCell, net::IpAddr, rc::Rc};

    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    use super::*;
    use crate::{
        model::Owner,
        net::Scope,
        notify::Recorder,
        proc::{ProcInfo, kill::fake::ScriptKiller},
    };

    /// `Source` de pruebas: la foto vive en un `Rc` que el test sigue controlando.
    pub struct FakeSource(pub Rc<RefCell<Snapshot>>);

    impl Source for FakeSource {
        fn snapshot(&self) -> Snapshot {
            self.0.borrow().clone()
        }

        fn usage(&self, _pid: u32) -> Option<Usage> {
            Some(Usage {
                cpu_ticks: 100,
                rss_bytes: 1 << 20,
            })
        }
    }

    pub const ME: u32 = 1000;
    pub const PID: u32 = 4242;

    /// App con `listeners` (ordenados por clave) y los fakes que el test conserva.
    pub fn app(
        listeners: Vec<Listener>,
    ) -> (App, Rc<RefCell<Snapshot>>, ScriptKiller, Recorder, Instant) {
        let snap = Rc::new(RefCell::new(snapshot(listeners)));
        let killer = ScriptKiller::new();
        let rec = Recorder::default();
        let now = Instant::now();
        let app = App::new(
            Box::new(FakeSource(snap.clone())),
            Box::new(killer.clone()),
            Box::new(rec.clone()),
            ME,
            100,
            now,
        );
        (app, snap, killer, rec, now)
    }

    pub fn snapshot(mut listeners: Vec<Listener>) -> Snapshot {
        listeners.sort_by_key(Listener::key);
        Snapshot { listeners }
    }

    /// Listener TCP de `PID`; con `comm` tiene dueño, sin él no.
    pub fn listener(port: u16, comm: Option<&str>, uid: u32, scope: Scope) -> Listener {
        let addr: IpAddr = match scope {
            Scope::Local => "127.0.0.1".parse().unwrap(),
            Scope::Network => "0.0.0.0".parse().unwrap(),
        };
        Listener {
            proto: Proto::Tcp,
            addr,
            port,
            inode: u64::from(port),
            scope,
            uid,
            user: None,
            service: None,
            owner: comm.map(|c| Owner {
                info: ProcInfo {
                    pid: PID,
                    comm: c.into(),
                    cmdline: format!("{c} server.js"),
                    cwd: None,
                    uid,
                    started: None,
                    // Coincide con la identidad por defecto de `ScriptKiller`.
                    starttime: 1,
                    origin: None,
                },
                conns: 0,
            }),
        }
    }

    pub fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    use super::tests_support::*;
    use super::*;
    use crate::proc::{KILL_WAIT, TERM_WAIT};
    use crate::{net::Scope, notify::Recorder, proc::kill::fake::ScriptKiller, testdir::TestDir};

    fn node(port: u16) -> Listener {
        listener(port, Some("node"), ME, Scope::Local)
    }

    fn pulsa(app: &mut App, now: Instant, teclas: &[KeyCode]) {
        for &t in teclas {
            app.on_key(key(t), now);
        }
    }

    fn escribe(app: &mut App, now: Instant, texto: &str) {
        for c in texto.chars() {
            app.on_key(key(KeyCode::Char(c)), now);
        }
    }

    fn puertos(app: &App) -> Vec<u16> {
        app.visible().iter().map(|l| l.port).collect()
    }

    fn seleccionar(app: &mut App, now: Instant, puerto: u16) {
        for _ in 0..app.visible().len() {
            if app.selected().is_some_and(|l| l.port == puerto) {
                return;
            }
            app.on_key(key(KeyCode::Down), now);
        }
        panic!("puerto {puerto} no está en la lista");
    }

    #[test]
    fn seleccion_sigue_al_puerto() {
        let (mut app, snap, _k, _r, now) = app(vec![node(3000), node(8080)]);
        seleccionar(&mut app, now, 8080);
        snap.borrow_mut().listeners.push(node(22));
        snap.borrow_mut().listeners.sort_by_key(Listener::key);
        assert!(app.tick(now + REFRESH));
        assert_eq!(puertos(&app), vec![22, 3000, 8080]);
        assert_eq!(app.selected().unwrap().port, 8080);
    }

    #[test]
    fn seleccion_distingue_sockets_con_misma_direccion() {
        // SO_REUSEPORT: mismo puerto, protocolo y dirección; cambian inodo y proceso.
        let mut a = node(5353);
        a.inode = 10;
        a.owner.as_mut().unwrap().info.pid = 100;
        let mut b = node(5353);
        b.inode = 20;
        b.owner.as_mut().unwrap().info.pid = 200;
        let (mut app, _s, _k, _r, now) = app(vec![a, b]);
        pulsa(&mut app, now, &[KeyCode::Down]);
        assert_eq!(app.index, 1);
        assert_eq!(app.sampler.as_ref().unwrap().pid(), 200);
        assert!(app.tick(now + REFRESH));
        assert_eq!(app.index, 1);
        let o = app.selected().unwrap().owner.as_ref().unwrap();
        assert_eq!(o.info.pid, 200);
        assert_eq!(app.sampler.as_ref().unwrap().pid(), 200);
    }

    #[test]
    fn seleccion_cae_al_vecino_si_desaparece() {
        let (mut app, snap, _k, _r, now) = app(vec![node(3000), node(8080), node(9000)]);
        seleccionar(&mut app, now, 8080);
        snap.borrow_mut().listeners.retain(|l| l.port != 8080);
        app.tick(now + REFRESH);
        assert_eq!(app.selected().unwrap().port, 9000);

        // Si era el último, cae al anterior.
        snap.borrow_mut().listeners.retain(|l| l.port != 9000);
        app.tick(now + REFRESH * 2);
        assert_eq!(app.selected().unwrap().port, 3000);

        // Lista vacía: sin selección; al volver a llenarse hay selección otra vez.
        snap.borrow_mut().listeners.clear();
        app.tick(now + REFRESH * 3);
        assert!(app.selected().is_none());
        snap.borrow_mut().listeners.push(node(5000));
        app.tick(now + REFRESH * 4);
        assert_eq!(app.selected().unwrap().port, 5000);
    }

    #[test]
    fn navegacion_con_flechas_y_extremos() {
        let ls: Vec<_> = (1..=30).map(|i| node(3000 + i)).collect();
        let (mut app, _s, _k, _r, now) = app(ls);
        assert_eq!(app.selected().unwrap().port, 3001);
        pulsa(&mut app, now, &[KeyCode::Up]);
        assert_eq!(app.selected().unwrap().port, 3001);
        pulsa(&mut app, now, &[KeyCode::Down, KeyCode::Down]);
        assert_eq!(app.selected().unwrap().port, 3003);
        pulsa(&mut app, now, &[KeyCode::PageDown]);
        assert_eq!(app.selected().unwrap().port, 3013);
        pulsa(&mut app, now, &[KeyCode::PageUp]);
        assert_eq!(app.selected().unwrap().port, 3003);
        pulsa(&mut app, now, &[KeyCode::End]);
        assert_eq!(app.selected().unwrap().port, 3030);
        pulsa(&mut app, now, &[KeyCode::Down]);
        assert_eq!(app.selected().unwrap().port, 3030);
        pulsa(&mut app, now, &[KeyCode::Home]);
        assert_eq!(app.selected().unwrap().port, 3001);
    }

    #[test]
    fn j_y_k_no_navegan() {
        let (mut app, _s, _k, _r, now) = app(vec![node(3000), node(8080)]);
        pulsa(&mut app, now, &[KeyCode::Char('j')]);
        assert_eq!(app.selected().unwrap().port, 3000);
        assert!(app.modal.is_none());
        pulsa(&mut app, now, &[KeyCode::Char('k')]);
        assert_eq!(app.selected().unwrap().port, 3000);
        assert!(matches!(
            app.modal,
            Some(Modal::Confirm { sig: Sig::Term, .. })
        ));
    }

    #[test]
    fn tab_cicla_filtros() {
        let ls = vec![
            node(3000),
            listener(22, None, 0, Scope::Network),
            listener(631, Some("cupsd"), 0, Scope::Local),
        ];
        let (mut app, _s, _k, _r, now) = app(ls);
        assert_eq!(app.filter, Filter::All);
        assert_eq!(puertos(&app), vec![22, 631, 3000]);
        pulsa(&mut app, now, &[KeyCode::Tab]);
        assert_eq!((app.filter, puertos(&app)), (Filter::Mine, vec![3000]));
        pulsa(&mut app, now, &[KeyCode::Tab]);
        assert_eq!((app.filter, puertos(&app)), (Filter::System, vec![22, 631]));
        pulsa(&mut app, now, &[KeyCode::Tab]);
        assert_eq!((app.filter, puertos(&app)), (Filter::Exposed, vec![22]));
        assert_eq!(app.selected().unwrap().port, 22);
        pulsa(&mut app, now, &[KeyCode::Tab]);
        assert_eq!(app.filter, Filter::All);
    }

    #[test]
    fn busqueda_por_puerto_y_nombre() {
        let ls = vec![
            node(3000),
            listener(5432, Some("postgres"), ME, Scope::Local),
            listener(8080, Some("node"), ME, Scope::Local),
        ];
        let (mut app, _s, _k, _r, now) = app(ls);
        pulsa(&mut app, now, &[KeyCode::Char('/')]);
        assert_eq!(app.query.as_deref(), Some(""));
        escribe(&mut app, now, "30");
        assert_eq!(puertos(&app), vec![3000]);
        // Backspace amplía de nuevo.
        pulsa(&mut app, now, &[KeyCode::Backspace, KeyCode::Backspace]);
        assert_eq!(puertos(&app), vec![3000, 5432, 8080]);
        escribe(&mut app, now, "NODE");
        assert_eq!(puertos(&app), vec![3000, 8080]);
        // Enter fija el filtro y deja de capturar texto.
        pulsa(&mut app, now, &[KeyCode::Enter]);
        assert!(!app.editing);
        assert_eq!(app.query.as_deref(), Some("NODE"));
        assert_eq!(puertos(&app), vec![3000, 8080]);
        // Con la búsqueda fijada, `q` no sale; Esc la limpia; otro Esc sale.
        pulsa(&mut app, now, &[KeyCode::Char('q')]);
        assert!(!app.quit);
        pulsa(&mut app, now, &[KeyCode::Esc]);
        assert_eq!(app.query, None);
        assert_eq!(puertos(&app), vec![3000, 5432, 8080]);
        assert!(!app.quit);
        pulsa(&mut app, now, &[KeyCode::Esc]);
        assert!(app.quit);
    }

    #[test]
    fn escribiendo_q_y_k_no_actuan() {
        let (mut app, _s, _k, _r, now) = app(vec![node(3000)]);
        pulsa(&mut app, now, &[KeyCode::Char('/')]);
        escribe(&mut app, now, "qkKw?");
        assert!(!app.quit && app.modal.is_none() && app.watch.is_none());
        assert_eq!(app.query.as_deref(), Some("qkKw?"));
        // Esc durante la edición limpia y no sale.
        pulsa(&mut app, now, &[KeyCode::Esc]);
        assert_eq!(app.query, None);
        assert!(!app.quit);
    }

    #[test]
    fn salir_con_q_y_ctrl_c() {
        let (mut app, _s, _k, _r, now) = app(vec![node(3000)]);
        pulsa(&mut app, now, &[KeyCode::Char('?')]);
        assert!(matches!(app.modal, Some(Modal::Help)));
        // Con modal, `q` no sale.
        pulsa(&mut app, now, &[KeyCode::Char('q')]);
        assert!(!app.quit);
        pulsa(&mut app, now, &[KeyCode::Esc]);
        assert!(app.modal.is_none() && !app.quit);
        pulsa(&mut app, now, &[KeyCode::Char('q')]);
        assert!(app.quit);
    }

    #[test]
    fn ctrl_c_sale_incluso_buscando() {
        let (mut otra, _s, _k, _r, now) = app(vec![node(3000)]);
        pulsa(&mut otra, now, &[KeyCode::Char('/')]);
        otra.on_key(
            ratatui::crossterm::event::KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
            now,
        );
        assert!(otra.quit);
    }

    #[test]
    fn enter_abre_detalle() {
        let (mut app, _s, _k, _r, now) = app(vec![node(3000)]);
        pulsa(&mut app, now, &[KeyCode::Enter]);
        assert!(matches!(app.modal, Some(Modal::Details)));
        pulsa(&mut app, now, &[KeyCode::Esc]);
        assert!(app.modal.is_none());
    }

    #[test]
    fn confirmar_cierre_limpio() {
        let (mut app, snap, killer, _r, now) = app(vec![node(3000)]);
        // alive: sigue vivo en la primera consulta y sale en la segunda.
        let killer2 = killer.with_alive(&[true, false]);
        pulsa(&mut app, now, &[KeyCode::Char('k')]);
        // Pedir confirmación no envía nada.
        assert!(killer2.sent().is_empty());
        pulsa(&mut app, now, &[KeyCode::Enter]);
        assert_eq!(killer2.sent(), vec![(4242, Sig::Term)]);
        assert!(matches!(app.modal, Some(Modal::Closing { .. })));
        assert!(app.tick(now + Duration::from_millis(500)));
        assert!(matches!(app.modal, Some(Modal::Closing { .. })));
        // El puerto se libera al salir el proceso.
        snap.borrow_mut().listeners.clear();
        app.tick(now + REFRESH);
        assert!(app.modal.is_none());
        let t = app.toast(now + REFRESH).unwrap();
        assert_eq!(t.level, Level::Ok);
        assert_eq!(t.text, "✓ puerto 3000 libre · node cerró limpio en 1.0s");
    }

    #[test]
    fn cerro_pero_el_puerto_sigue_ocupado() {
        // 3000 queda en la foto tras salir el proceso (otro lo retomó).
        let (mut app, _s, killer, _r, now) = app(vec![node(3000)]);
        let _killer = killer.with_alive(&[false]);
        pulsa(&mut app, now, &[KeyCode::Char('k'), KeyCode::Enter]);
        app.tick(now + REFRESH);
        assert!(app.modal.is_none());
        let t = app.toast(now + REFRESH).unwrap();
        assert_eq!(
            (t.level, t.text.as_str()),
            (Level::Warn, "node cerró, pero el puerto 3000 sigue ocupado")
        );
    }

    #[test]
    fn confirmar_no_cierra_pid_reutilizado() {
        for tecla in ['k', 'K'] {
            let (mut app, snap, killer, _r, now) = app(vec![node(3000)]);
            pulsa(&mut app, now, &[KeyCode::Char(tecla)]);
            assert!(matches!(app.modal, Some(Modal::Confirm { .. })));
            // El original sale y otro proceso hereda el pid mientras se confirma.
            killer.set_identity(Some(2));
            snap.borrow_mut().listeners.clear();
            app.tick(now + REFRESH);
            pulsa(&mut app, now + REFRESH, &[KeyCode::Enter]);
            assert!(killer.sent().is_empty(), "tecla {tecla}");
            assert!(app.modal.is_none());
            let t = app.toast(now + REFRESH).unwrap();
            assert_eq!(
                (t.level, t.text.as_str()),
                (Level::Ok, "✓ puerto 3000 libre · node ya había cerrado")
            );
        }
    }

    #[test]
    fn ya_habia_cerrado_pero_el_puerto_sigue_ocupado() {
        // Otro proceso retomó el 3000: no se promete "libre".
        let (mut app, _s, killer, _r, now) = app(vec![node(3000), node(3001)]);
        pulsa(&mut app, now, &[KeyCode::Char('k')]);
        killer.set_identity(Some(2));
        pulsa(&mut app, now, &[KeyCode::Enter]);
        assert!(killer.sent().is_empty());
        let t = app.toast(now).unwrap();
        assert_eq!(
            (t.level, t.text.as_str()),
            (
                Level::Warn,
                "node ya había cerrado, pero los puertos 3000, 3001 siguen ocupados"
            )
        );
    }

    #[test]
    fn identidad_es_la_que_vio_el_usuario() {
        // El pid cambia de dueño entre el último refresco y la `k`: la identidad
        // del diálogo sale de lo que la pantalla mostraba, no de lo que hay ahora.
        let (mut app, _s, killer, _r, now) = app(vec![node(3000)]);
        killer.set_identity(Some(2));
        pulsa(&mut app, now, &[KeyCode::Char('k'), KeyCode::Enter]);
        assert!(killer.sent().is_empty());
        assert!(app.modal.is_none());
    }

    #[test]
    fn confirmar_sin_identidad_no_envia() {
        let (mut app, _s, killer, _r, now) = app(vec![node(3000)]);
        killer.set_identity(None);
        pulsa(&mut app, now, &[KeyCode::Char('K'), KeyCode::Enter]);
        assert!(killer.sent().is_empty());
        assert!(app.modal.is_none());
    }

    #[test]
    fn confirm_mantiene_pid_aunque_cambie_la_seleccion() {
        let mut otro = node(8080);
        otro.owner.as_mut().unwrap().info.pid = 777;
        let mut bajo = node(22);
        bajo.owner.as_mut().unwrap().info.pid = 555;
        let (mut app, snap, killer, _r, now) = app(vec![node(3000), otro]);
        pulsa(&mut app, now, &[KeyCode::Char('k')]);
        // Aparece un puerto más bajo y 3000 desaparece: la selección salta a otro pid.
        {
            let mut s = snap.borrow_mut();
            s.listeners.push(bajo);
            s.listeners.retain(|l| l.port != 3000);
            s.listeners.sort_by_key(Listener::key);
        }
        app.tick(now + REFRESH);
        assert_ne!(app.selected().unwrap().port, 3000);
        pulsa(&mut app, now + REFRESH, &[KeyCode::Enter]);
        assert_eq!(killer.sent(), vec![(4242, Sig::Term)]);
    }

    #[test]
    fn buscando_no_escribe_caracteres_con_ctrl_o_alt() {
        let (mut app, _s, _k, _r, now) = app(vec![node(3000)]);
        pulsa(&mut app, now, &[KeyCode::Char('/')]);
        for m in [KeyModifiers::CONTROL, KeyModifiers::ALT] {
            app.on_key(KeyEvent::new(KeyCode::Char('a'), m), now);
        }
        assert_eq!(app.query.as_deref(), Some(""));
        app.on_key(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT), now);
        assert_eq!(app.query.as_deref(), Some("A"));
    }

    #[test]
    fn cancelar_confirmacion_no_envia() {
        for cancelar in [KeyCode::Esc, KeyCode::Char('n')] {
            let (mut app, _s, killer, _r, now) = app(vec![node(3000)]);
            pulsa(&mut app, now, &[KeyCode::Char('k'), cancelar]);
            assert!(app.modal.is_none());
            assert!(killer.sent().is_empty());
        }
    }

    #[test]
    fn term_ignorado_ofrece_forzar() {
        let (mut app, _s, killer, _r, now) = app(vec![node(3000)]);
        let killer = killer.with_alive(&[true]);
        pulsa(&mut app, now, &[KeyCode::Char('k'), KeyCode::Enter]);
        app.tick(now + TERM_WAIT - Duration::from_millis(1));
        assert!(matches!(app.modal, Some(Modal::Closing { .. })));
        app.tick(now + TERM_WAIT);
        assert!(matches!(app.modal, Some(Modal::OfferForce { .. })));
        assert_eq!(killer.sent(), vec![(4242, Sig::Term)]);
        pulsa(&mut app, now + TERM_WAIT, &[KeyCode::Enter]);
        assert_eq!(killer.sent(), vec![(4242, Sig::Term), (4242, Sig::Kill)]);
        let Some(Modal::Closing { closer, .. }) = &app.modal else {
            panic!("debía pasar a Closing");
        };
        assert_eq!(closer.sig, Sig::Kill);
        // Y sigue vivo pasado KILL_WAIT: error claro.
        app.tick(now + TERM_WAIT + KILL_WAIT);
        assert!(app.modal.is_none());
        let t = app.toast(now + TERM_WAIT + KILL_WAIT).unwrap();
        assert_eq!(
            (t.level, t.text.as_str()),
            (Level::Err, "node no respondió ni a SIGKILL")
        );
    }

    #[test]
    fn forzar_tras_term_sale_forzado() {
        let (mut app, snap, killer, _r, now) = app(vec![node(3000)]);
        let _killer = killer.with_alive(&[true, false]);
        pulsa(&mut app, now, &[KeyCode::Char('k'), KeyCode::Enter]);
        app.tick(now + TERM_WAIT);
        let t1 = now + TERM_WAIT;
        pulsa(&mut app, t1, &[KeyCode::Enter]);
        snap.borrow_mut().listeners.clear();
        app.tick(t1 + Duration::from_millis(300));
        assert!(app.modal.is_none());
        assert_eq!(
            app.toast(t1).unwrap().text,
            "✓ puerto 3000 libre · node forzado en 0.3s"
        );
    }

    #[test]
    fn forzar_usa_escalate_y_respeta_identidad() {
        let (mut app, snap, killer, _r, now) = app(vec![node(3000)]);
        let killer = killer.with_alive(&[true]);
        pulsa(&mut app, now, &[KeyCode::Char('k'), KeyCode::Enter]);
        app.tick(now + TERM_WAIT);
        assert!(matches!(app.modal, Some(Modal::OfferForce { .. })));
        // El pid cambió de dueño mientras se mostraba el aviso y el puerto quedó libre.
        killer.set_identity(Some(2));
        snap.borrow_mut().listeners.clear();
        pulsa(&mut app, now + TERM_WAIT, &[KeyCode::Enter]);
        assert_eq!(killer.sent(), vec![(4242, Sig::Term)]);
        assert!(app.modal.is_none());
        let t = app.toast(now + TERM_WAIT).unwrap();
        assert_eq!(
            (t.level, t.text.as_str()),
            (Level::Ok, "✓ puerto 3000 libre · node ya había cerrado")
        );
    }

    #[test]
    fn esc_en_offer_force_cancela() {
        let (mut app, _s, killer, _r, now) = app(vec![node(3000)]);
        let killer = killer.with_alive(&[true]);
        pulsa(&mut app, now, &[KeyCode::Char('k'), KeyCode::Enter]);
        app.tick(now + TERM_WAIT);
        pulsa(&mut app, now + TERM_WAIT, &[KeyCode::Esc]);
        assert!(app.modal.is_none());
        assert_eq!(killer.sent(), vec![(4242, Sig::Term)]);
    }

    #[test]
    fn mayuscula_k_pide_confirmacion() {
        let (mut app, _s, killer, _r, now) = app(vec![node(3000)]);
        pulsa(&mut app, now, &[KeyCode::Char('K')]);
        assert!(matches!(
            app.modal,
            Some(Modal::Confirm { sig: Sig::Kill, .. })
        ));
        assert!(killer.sent().is_empty());
        pulsa(&mut app, now, &[KeyCode::Enter]);
        assert_eq!(killer.sent(), vec![(4242, Sig::Kill)]);
        let Some(Modal::Closing { closer, .. }) = &app.modal else {
            panic!("debía pasar a Closing");
        };
        assert_eq!(closer.sig, Sig::Kill);
    }

    #[test]
    fn pid_gone_se_trata_como_ya_cerrado() {
        let (mut app, _s, killer, _r, now) = app(vec![node(3000)]);
        let killer = killer.with_send(Err(crate::proc::KillError::Gone));
        pulsa(&mut app, now, &[KeyCode::Char('k'), KeyCode::Enter]);
        assert_eq!(killer.sent(), vec![(4242, Sig::Term)]);
        assert!(app.modal.is_none());
        let t = app.toast(now).unwrap();
        assert_eq!(t.level, Level::Warn);
        assert!(t.text.starts_with("node ya había cerrado"), "{}", t.text);
    }

    #[test]
    fn sin_dueno_no_abre_cierre() {
        let (mut app, _s, killer, _r, now) = app(vec![listener(22, None, 0, Scope::Network)]);
        for t in [KeyCode::Char('k'), KeyCode::Char('K')] {
            pulsa(&mut app, now, &[t]);
            assert!(app.modal.is_none());
        }
        assert!(killer.sent().is_empty());
        let t = app.toast(now).unwrap();
        assert_eq!(
            (t.level, t.text.as_str()),
            (Level::Warn, "de sistema 🔒 · prueba sudo nobusy")
        );
    }

    #[test]
    fn pid_protegido_no_abre_confirmacion() {
        let mut l = node(3000);
        l.owner.as_mut().unwrap().info.pid = 1;
        let (mut app, _s, killer, _r, now) = app(vec![l]);
        pulsa(&mut app, now, &[KeyCode::Char('K')]);
        assert!(app.modal.is_none());
        assert!(killer.sent().is_empty());
        assert_eq!(app.toast(now).unwrap().level, Level::Err);
    }

    #[test]
    fn confirm_lista_todos_los_puertos() {
        let mut v6 = node(3000);
        v6.addr = "::1".parse().unwrap();
        let (mut app, _s, _k, _r, now) = app(vec![node(3000), v6, node(3001)]);
        pulsa(&mut app, now, &[KeyCode::Char('k')]);
        let Some(Modal::Confirm {
            pid, comm, ports, ..
        }) = &app.modal
        else {
            panic!("debía abrir Confirm");
        };
        assert_eq!((*pid, comm.as_str()), (4242, "node"));
        assert_eq!(ports, &vec![3000, 3001]);
    }

    #[test]
    fn esperar_libre_notifica() {
        let (mut app, snap, _k, rec, now) = app(vec![node(3000), node(8080)]);
        pulsa(&mut app, now, &[KeyCode::Char('w')]);
        assert_eq!(app.watch, Some(3000));
        // Mientras siga ocupado no pasa nada.
        app.tick(now + REFRESH);
        assert_eq!(app.watch, Some(3000));
        assert!(rec.sent.borrow().is_empty());
        snap.borrow_mut().listeners.retain(|l| l.port != 3000);
        app.tick(now + REFRESH * 2);
        let t = app.toast(now + REFRESH * 2).unwrap();
        assert_eq!(
            (t.level, t.text.as_str()),
            (Level::Ok, "✓ puerto 3000 libre")
        );
        assert_eq!(
            *rec.sent.borrow(),
            vec![(
                "nobusy".to_string(),
                "El puerto 3000 ya está libre".to_string()
            )]
        );
        assert_eq!(app.watch, None);
    }

    #[test]
    fn esperar_libre_sin_notify_send_no_falla() {
        let snap = Rc::new(RefCell::new(snapshot(vec![node(3000)])));
        let rec = Recorder {
            missing: true,
            ..Default::default()
        };
        let now = Instant::now();
        let mut app = App::new(
            Box::new(FakeSource(snap.clone())),
            Box::new(ScriptKiller::new()),
            Box::new(rec),
            ME,
            100,
            now,
        );
        pulsa(&mut app, now, &[KeyCode::Char('w')]);
        snap.borrow_mut().listeners.clear();
        app.tick(now + REFRESH);
        assert_eq!(app.watch, None);
        assert_eq!(
            app.toast(now + REFRESH).unwrap().text,
            "✓ puerto 3000 libre"
        );
    }

    #[test]
    fn w_otra_vez_cancela() {
        let (mut app, _s, _k, rec, now) = app(vec![node(3000)]);
        pulsa(&mut app, now, &[KeyCode::Char('w')]);
        pulsa(&mut app, now, &[KeyCode::Char('w')]);
        assert_eq!(app.watch, None);
        assert_eq!(app.toast(now).unwrap().text, "ya no se vigila el 3000");
        assert!(rec.sent.borrow().is_empty());
    }

    #[test]
    fn el_toast_caduca() {
        let (mut app, _s, _k, _r, now) = app(vec![node(3000)]);
        pulsa(&mut app, now, &[KeyCode::Char('w'), KeyCode::Char('w')]);
        assert!(app.toast(now + Duration::from_secs(3)).is_some());
        assert!(app.toast(now + Duration::from_secs(4)).is_none());
        // tick lo retira y pide redibujar.
        assert!(app.tick(now + Duration::from_secs(5)));
    }

    #[test]
    fn sampler_sigue_al_seleccionado() {
        let mut otro = node(8080);
        otro.owner.as_mut().unwrap().info.pid = 777;
        let (mut app, _s, _k, _r, now) = app(vec![node(3000), otro]);
        assert_eq!(app.sampler.as_ref().unwrap().pid(), 4242);
        assert_eq!(app.sampler.as_ref().unwrap().ram().len(), 1);
        app.tick(now + REFRESH);
        assert_eq!(app.sampler.as_ref().unwrap().ram().len(), 2);
        pulsa(&mut app, now, &[KeyCode::Down]);
        assert_eq!(app.sampler.as_ref().unwrap().pid(), 777);
        assert!(app.sampler.as_ref().unwrap().ram().is_empty());
    }

    #[test]
    fn sin_dueno_no_hay_sampler() {
        let (app, _s, _k, _r, _now) = app(vec![listener(22, None, 0, Scope::Network)]);
        assert!(app.sampler.is_none());
    }

    #[test]
    fn proc_source_lee_un_arbol_falso() {
        use crate::proc::fixtures::fake_proc;
        let t = TestDir::new("tui-source");
        std::fs::create_dir_all(t.path().join("net")).unwrap();
        fake_proc(&t, 4242, "node", b"node\0", 1000);
        let s = ProcSource::with_root(t.path().to_path_buf(), String::new());
        assert!(s.snapshot().listeners.is_empty());
        let u = s.usage(4242).unwrap();
        assert_eq!((u.cpu_ticks, u.rss_bytes), (150, 186_368 * 1024));
        assert!(s.usage(9999).is_none());
    }
}

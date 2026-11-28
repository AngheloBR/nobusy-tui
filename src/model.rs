//! Modelo de la pantalla: puertos en escucha con su dueño, filtros y agrupación.

use std::{collections::HashMap, net::IpAddr, path::Path};

use crate::{
    net::{self, Proto, Scope},
    proc::{self, ProcInfo},
    services,
};

/// Proceso que tiene abierto el socket y cuántas conexiones establecidas atiende.
#[derive(Debug, Clone, PartialEq)]
pub struct Owner {
    pub info: ProcInfo,
    /// Conexiones TCP establecidas del proceso (sockets establecidos con el mismo PID).
    pub conns: usize,
}

/// Un socket en escucha. `uid` y `user` salen de la línea de `/proc/net`, no del proceso.
#[derive(Debug, Clone, PartialEq)]
pub struct Listener {
    pub proto: Proto,
    pub addr: IpAddr,
    pub port: u16,
    /// Inodo del socket: distingue sockets con la misma dirección (SO_REUSEPORT).
    pub inode: u64,
    pub scope: Scope,
    pub uid: u32,
    pub user: Option<String>,
    pub service: Option<&'static str>,
    /// `None` si el proceso no es visible (otro usuario, sin permisos) o ya desapareció.
    pub owner: Option<Owner>,
}

impl Listener {
    /// Clave única de un listener: el inodo desempata sockets con la misma dirección.
    pub fn key(&self) -> (u16, Proto, IpAddr, u64) {
        (self.port, self.proto, self.addr, self.inode)
    }
}

/// Foto de los puertos en escucha, ordenada por `Listener::key`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Snapshot {
    pub listeners: Vec<Listener>,
}

impl Snapshot {
    pub fn by_port(&self, port: u16) -> Vec<&Listener> {
        self.listeners.iter().filter(|l| l.port == port).collect()
    }

    /// Puertos que escucha un proceso: ordenados y sin repetidos (IPv4 e IPv6 cuentan una vez).
    pub fn ports_of(&self, pid: u32) -> Vec<u16> {
        let mut puertos: Vec<u16> = self
            .listeners
            .iter()
            .filter(|l| l.owner.as_ref().is_some_and(|o| o.info.pid == pid))
            .map(|l| l.port)
            .collect();
        puertos.sort_unstable();
        puertos.dedup();
        puertos
    }

    /// Algún listener sin dueño visible.
    pub fn any_hidden(&self) -> bool {
        self.listeners.iter().any(|l| l.owner.is_none())
    }
}

/// Lee `/proc` (o un árbol falso) y arma la foto. `passwd` es el texto de `/etc/passwd`.
pub fn collect(proc_root: &Path, passwd: &str) -> Snapshot {
    let sockets = net::read_all(proc_root);
    let duenos = proc::owners(proc_root);
    let boot = proc::boot_time(proc_root);
    let hz = proc::clock_hz();

    // Una sola lectura de `ProcInfo` por PID, aunque tenga varios sockets.
    let mut infos: HashMap<u32, Option<ProcInfo>> = HashMap::new();
    let mut info_de = |pid: u32| {
        infos
            .entry(pid)
            .or_insert_with(|| proc::info(proc_root, pid, boot, hz))
            .clone()
    };

    // Conexiones establecidas por PID dueño del socket.
    let mut conns: HashMap<u32, usize> = HashMap::new();
    for s in sockets.iter().filter(|s| s.is_established()) {
        if let Some(&pid) = duenos.get(&s.inode) {
            *conns.entry(pid).or_default() += 1;
        }
    }

    let mut listeners: Vec<Listener> = sockets
        .iter()
        .filter(|s| s.is_listening())
        .map(|s| {
            let port = s.local.port();
            let owner = duenos
                .get(&s.inode)
                .and_then(|&pid| info_de(pid))
                .map(|info| Owner {
                    conns: conns.get(&info.pid).copied().unwrap_or(0),
                    info,
                });
            Listener {
                proto: s.proto,
                addr: s.local.ip(),
                port,
                inode: s.inode,
                scope: net::scope(s.local.ip()),
                uid: s.uid,
                user: proc::user_name(passwd, s.uid),
                service: services::lookup(port, s.proto),
                owner,
            }
        })
        .collect();
    listeners.sort_by_key(Listener::key);
    Snapshot { listeners }
}

/// Filtro de la lista de puertos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Mine,
    System,
    Exposed,
}

impl Filter {
    const ORDEN: [Filter; 4] = [Filter::All, Filter::Mine, Filter::System, Filter::Exposed];

    pub fn next(self) -> Self {
        let i = Self::ORDEN.iter().position(|&f| f == self).unwrap_or(0);
        Self::ORDEN[(i + 1) % Self::ORDEN.len()]
    }

    pub fn label(self) -> &'static str {
        match self {
            Filter::All => "todos",
            Filter::Mine => "tuyos",
            Filter::System => "sistema",
            Filter::Exposed => "expuestos",
        }
    }

    /// `me` es el uid del usuario actual.
    pub fn matches(self, l: &Listener, me: u32) -> bool {
        match self {
            Filter::All => true,
            Filter::Mine => l.uid == me,
            Filter::System => l.uid != me,
            Filter::Exposed => l.scope == Scope::Network,
        }
    }
}

/// Cuántos listeners pasa cada filtro, en el orden `[todos, tuyos, sistema, expuestos]`.
pub fn counts(snap: &Snapshot, me: u32) -> [usize; 4] {
    Filter::ORDEN.map(|f| snap.listeners.iter().filter(|l| f.matches(l, me)).count())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::Scope;
    use crate::proc::fixtures::fake_proc;
    use crate::testdir::TestDir;
    use std::{fs, os::unix::fs::symlink};

    const PASSWD: &str =
        "root:x:0:0::/root:/bin/bash\nanghelo:x:1000:1000::/home/anghelo:/bin/bash\n";
    const CAB: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";
    // 127.0.0.1:3000 (LISTEN, uid 1000, inodo 123456), 0.0.0.0:22 (LISTEN, uid 0,
    // inodo 222) y una conexión establecida a :3000 (inodo 123457).
    const TCP: &str = "   0: 0100007F:0BB8 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 123456 1 0000000000000000 100 0 0 10 0\n   1: 00000000:0016 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 222 1 0000000000000000 100 0 0 10 0\n   2: 0100007F:0BB8 0100007F:C350 01 00000000:00000000 00:00000000 00000000  1000        0 123457 1 0000000000000000 20 4 30 10 -1\n";

    /// Árbol falso de `/proc` con `net/tcp` y, si se pasa, `net/tcp6`.
    fn arbol(nombre: &str, tcp: &str, tcp6: Option<&str>) -> TestDir {
        let t = TestDir::new(nombre);
        fs::create_dir_all(t.path().join("net")).unwrap();
        fs::write(t.path().join("net/tcp"), format!("{CAB}{tcp}")).unwrap();
        if let Some(t6) = tcp6 {
            fs::write(t.path().join("net/tcp6"), format!("{CAB}{t6}")).unwrap();
        }
        t
    }

    /// pid 4242 (`node`, uid 1000) con el socket que escucha y la conexión establecida.
    fn con_node(t: &TestDir) {
        fake_proc(t, 4242, "node", b"node\0server.js\0", 1000);
        symlink("socket:[123457]", t.path().join("4242/fd/4")).unwrap();
    }

    #[test]
    fn collect_une_socket_y_proceso() {
        let t = arbol("model-une", TCP, None);
        con_node(&t);
        let snap = collect(t.path(), PASSWD);
        let l = snap.by_port(3000)[0];
        let o = l.owner.as_ref().unwrap();
        assert_eq!(o.info.pid, 4242);
        assert_eq!(o.info.comm, "node");
        assert_eq!(o.conns, 1);
        assert_eq!(l.service, Some("dev server"));
        assert_eq!(l.scope, Scope::Local);
        assert_eq!(l.user.as_deref(), Some("anghelo"));
        assert_eq!(l.uid, 1000);
        // La conexión establecida no es un listener.
        assert_eq!(snap.listeners.len(), 2);
    }

    #[test]
    fn conns_se_cuentan_por_pid_no_por_puerto() {
        // Dos listeners de 4242 (:3000 y :8080) y dos conexiones establecidas suyas:
        // una entrante a :3000 (123457) y una saliente 127.0.0.1:50000 -> :5432 (123459).
        let extra = "   3: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 123460 1 0000000000000000 100 0 0 10 0\n   4: 0100007F:C350 0100007F:1538 01 00000000:00000000 00:00000000 00000000  1000        0 123459 1 0000000000000000 20 4 30 10 -1\n";
        let t = arbol("model-conns-pid", &format!("{TCP}{extra}"), None);
        con_node(&t);
        symlink("socket:[123459]", t.path().join("4242/fd/5")).unwrap();
        symlink("socket:[123460]", t.path().join("4242/fd/6")).unwrap();
        let snap = collect(t.path(), PASSWD);
        for puerto in [3000, 8080] {
            let o = snap.by_port(puerto)[0].owner.as_ref().unwrap();
            assert_eq!(o.conns, 2, "puerto {puerto}");
        }
    }

    #[test]
    fn collect_sin_dueno_legible() {
        let t = arbol("model-sin-dueno", TCP, None);
        con_node(&t);
        let snap = collect(t.path(), PASSWD);
        let ssh = snap.by_port(22)[0];
        assert!(ssh.owner.is_none());
        assert_eq!(ssh.user.as_deref(), Some("root"));
        assert_eq!(ssh.service, Some("SSH"));
        assert_eq!(ssh.scope, Scope::Network);
        assert!(snap.any_hidden());
    }

    #[test]
    fn collect_con_pid_desaparecido() {
        let t = arbol("model-desaparecido", TCP, None);
        con_node(&t);
        // El fd sigue apuntando al inodo, pero el proceso ya no tiene `stat`.
        fs::remove_file(t.path().join("4242/stat")).unwrap();
        let snap = collect(t.path(), PASSWD);
        assert!(snap.by_port(3000)[0].owner.is_none());
    }

    #[test]
    fn ports_of_deduplica() {
        let tcp6 = "   0: 00000000000000000000000000000000:0BB8 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 123458 1 0000000000000000 100 0 0 10 0\n";
        let t = arbol(
            "model-dedup",
            "   0: 00000000:0BB8 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 123456 1 0000000000000000 100 0 0 10 0\n",
            Some(tcp6),
        );
        fake_proc(&t, 4242, "node", b"node\0", 1000);
        symlink("socket:[123458]", t.path().join("4242/fd/4")).unwrap();
        let snap = collect(t.path(), PASSWD);
        assert_eq!(snap.ports_of(4242), vec![3000]);
        assert_eq!(snap.by_port(3000).len(), 2);
        assert!(snap.ports_of(1).is_empty());
        assert!(!snap.any_hidden());
    }

    #[test]
    fn listeners_ordenados_por_clave() {
        let t = arbol("model-orden", TCP, None);
        let snap = collect(t.path(), PASSWD);
        let claves: Vec<_> = snap.listeners.iter().map(Listener::key).collect();
        let mut ordenadas = claves.clone();
        ordenadas.sort();
        assert_eq!(claves, ordenadas);
        assert_eq!(claves[0].0, 22);
    }

    #[test]
    fn claves_unicas_con_sockets_que_comparten_direccion() {
        // SO_REUSEPORT: dos sockets en 0.0.0.0:5353 con distinto inodo.
        let dos = "   0: 00000000:14E9 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 501 1 0000000000000000 100 0 0 10 0\n   1: 00000000:14E9 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 502 1 0000000000000000 100 0 0 10 0\n";
        let t = arbol("model-reuseport", dos, None);
        let snap = collect(t.path(), PASSWD);
        let claves: Vec<_> = snap.listeners.iter().map(Listener::key).collect();
        assert_eq!(claves.len(), 2);
        assert_ne!(claves[0], claves[1]);
        assert!(claves[0] < claves[1]);
    }

    #[test]
    fn filtros_y_contadores() {
        let t = arbol("model-filtros", TCP, None);
        con_node(&t);
        let snap = collect(t.path(), PASSWD);
        // 22 (uid 0, red) y 3000 (uid 1000, local).
        assert_eq!(counts(&snap, 1000), [2, 1, 1, 1]);
        let ssh = snap.by_port(22)[0];
        let dev = snap.by_port(3000)[0];
        assert!(Filter::All.matches(ssh, 1000) && Filter::All.matches(dev, 1000));
        assert!(Filter::Mine.matches(dev, 1000) && !Filter::Mine.matches(ssh, 1000));
        assert!(Filter::System.matches(ssh, 1000) && !Filter::System.matches(dev, 1000));
        assert!(Filter::Exposed.matches(ssh, 1000) && !Filter::Exposed.matches(dev, 1000));
    }

    #[test]
    fn filtro_ciclo_y_etiquetas() {
        let mut f = Filter::All;
        let mut etiquetas = vec![];
        for _ in 0..4 {
            etiquetas.push(f.label());
            f = f.next();
        }
        assert_eq!(etiquetas, ["todos", "tuyos", "sistema", "expuestos"]);
        assert_eq!(f, Filter::All);
    }
}

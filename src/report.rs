//! Salida de texto del modo comando: línea de un puerto y JSON de todos.

use serde::Serialize;

use crate::{
    APP_NAME,
    model::{Listener, Snapshot},
    net::Scope,
    proc::Origin,
};

/// Una línea para `nobusy <puerto>` y si el puerto está ocupado.
pub fn port_line(snap: &Snapshot, port: u16) -> (String, bool) {
    let ls = snap.by_port(port);
    let Some(first) = ls.first() else {
        return (format!("{port} libre"), false);
    };

    let mut protos: Vec<&str> = Vec::new();
    for l in &ls {
        let p = l.proto.as_str();
        if !protos.contains(&p) {
            protos.push(p);
        }
    }
    let direcciones: Vec<String> = ls.iter().map(|l| l.addr.to_string()).collect();
    let alcance = if ls.iter().all(|l| l.scope == Scope::Local) {
        "local"
    } else {
        "red"
    };

    let dueno = ls.iter().find_map(|l| l.owner.as_ref());
    let quien = match dueno {
        Some(o) => match &o.info.origin {
            Some(origen) => format!(
                "{} (pid {}) · {}",
                sanea(&o.info.comm),
                o.info.pid,
                sanea(&origen.label())
            ),
            None => format!("{} (pid {})", sanea(&o.info.comm), o.info.pid),
        },
        None => match &first.user {
            Some(u) => format!("de sistema (usuario {})", sanea(u)),
            None => format!("de sistema (uid {})", first.uid),
        },
    };

    let mut linea = format!(
        "{port} ocupado · {quien} · {} {} · {alcance}",
        protos.join("/"),
        direcciones.join(", ")
    );
    if dueno.is_none() {
        linea.push_str(&format!(" · usa sudo {APP_NAME} para ver el proceso"));
    }
    (linea, true)
}

/// Sustituye los caracteres de control por `?`: el nombre de un proceso lo elige
/// quien lo lanza y no debe poder mover el cursor ni pintar en la terminal.
pub fn sanea(texto: &str) -> String {
    texto
        .chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

/// Fila del JSON: campos fijos; lo desconocido va como `null`.
#[derive(Serialize)]
struct Row<'a> {
    proto: &'static str,
    address: String,
    port: u16,
    scope: &'static str,
    service: Option<&'static str>,
    pid: Option<u32>,
    program: Option<&'a str>,
    command: Option<&'a str>,
    cwd: Option<String>,
    user: Option<&'a str>,
    uid: u32,
    origin: Option<serde_json::Value>,
}

/// `{"kind": "service", "unit": "nginx.service", "user": false}`,
/// `{"kind": "container", "engine": "docker", "id": "…"}` o
/// `{"kind": "published", "engine": "docker"}`.
fn origin_json(o: &Origin) -> serde_json::Value {
    use serde_json::json;
    match o {
        Origin::Service { unit, user } => json!({"kind": o.kind(), "unit": unit, "user": user}),
        Origin::Container { engine, id } => {
            json!({"kind": o.kind(), "engine": engine.cli(), "id": id})
        }
        Origin::Published { engine } => json!({"kind": o.kind(), "engine": engine.cli()}),
    }
}

impl<'a> From<&'a Listener> for Row<'a> {
    fn from(l: &'a Listener) -> Self {
        let info = l.owner.as_ref().map(|o| &o.info);
        Row {
            proto: l.proto.as_str(),
            address: l.addr.to_string(),
            port: l.port,
            scope: match l.scope {
                Scope::Local => "local",
                Scope::Network => "network",
            },
            service: l.service,
            pid: info.map(|i| i.pid),
            program: info.map(|i| i.comm.as_str()),
            command: info.map(|i| i.cmdline.as_str()),
            cwd: info
                .and_then(|i| i.cwd.as_ref())
                .map(|p| p.display().to_string()),
            user: l.user.as_deref(),
            uid: l.uid,
            origin: info.and_then(|i| i.origin.as_ref()).map(origin_json),
        }
    }
}

/// Todos los puertos en escucha como una lista JSON con sangría.
pub fn json(snap: &Snapshot) -> String {
    let filas: Vec<Row> = snap.listeners.iter().map(Row::from).collect();
    serde_json::to_string_pretty(&filas).expect("las filas siempre se serializan")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::Owner, net::Proto, proc::ProcInfo};
    use std::{net::IpAddr, path::PathBuf};

    fn dueno(pid: u32, comm: &str) -> Owner {
        Owner {
            info: ProcInfo {
                pid,
                comm: comm.into(),
                cmdline: format!("{comm} server.js"),
                cwd: Some(PathBuf::from("/home/anghelo/app")),
                uid: 1000,
                started: None,
                starttime: 1,
                origin: None,
            },
            conns: 0,
        }
    }

    fn listener(proto: Proto, addr: &str, port: u16, uid: u32, owner: Option<Owner>) -> Listener {
        let addr: IpAddr = addr.parse().unwrap();
        Listener {
            proto,
            addr,
            port,
            inode: u64::from(port),
            scope: crate::net::scope(addr),
            uid,
            user: match uid {
                0 => Some("root".into()),
                1000 => Some("anghelo".into()),
                _ => None,
            },
            service: None,
            owner,
        }
    }

    fn snap(listeners: Vec<Listener>) -> Snapshot {
        Snapshot { listeners }
    }

    #[test]
    fn linea_libre() {
        let s = snap(vec![listener(Proto::Tcp, "127.0.0.1", 3000, 1000, None)]);
        assert_eq!(port_line(&s, 3001), ("3001 libre".to_string(), false));
    }

    #[test]
    fn linea_ocupado() {
        let s = snap(vec![listener(
            Proto::Tcp,
            "127.0.0.1",
            3000,
            1000,
            Some(dueno(4242, "node")),
        )]);
        assert_eq!(
            port_line(&s, 3000),
            (
                "3000 ocupado · node (pid 4242) · tcp 127.0.0.1 · local".to_string(),
                true
            )
        );
    }

    #[test]
    fn linea_sanea_caracteres_de_control() {
        let s = snap(vec![listener(
            Proto::Tcp,
            "127.0.0.1",
            3000,
            1000,
            Some(dueno(4242, "a\x1b[31mb\n")),
        )]);
        let (linea, _) = port_line(&s, 3000);
        assert_eq!(
            linea,
            "3000 ocupado · a?[31mb? (pid 4242) · tcp 127.0.0.1 · local"
        );
        assert!(!linea.chars().any(char::is_control));
    }

    #[test]
    fn linea_puerto_dual_stack() {
        let s = snap(vec![
            listener(Proto::Tcp, "0.0.0.0", 3000, 1000, Some(dueno(4242, "node"))),
            listener(Proto::Tcp, "::", 3000, 1000, Some(dueno(4242, "node"))),
        ]);
        let (linea, ocupado) = port_line(&s, 3000);
        assert!(ocupado);
        assert_eq!(
            linea,
            "3000 ocupado · node (pid 4242) · tcp 0.0.0.0, :: · red"
        );
    }

    #[test]
    fn linea_tcp_y_udp() {
        let s = snap(vec![
            listener(Proto::Tcp, "127.0.0.1", 53, 0, Some(dueno(7, "dnsmasq"))),
            listener(Proto::Udp, "127.0.0.1", 53, 0, Some(dueno(7, "dnsmasq"))),
        ]);
        let (linea, _) = port_line(&s, 53);
        assert!(
            linea.contains("· tcp/udp 127.0.0.1, 127.0.0.1 ·"),
            "{linea}"
        );
    }

    #[test]
    fn linea_sin_permiso() {
        let s = snap(vec![listener(Proto::Tcp, "0.0.0.0", 22, 0, None)]);
        assert_eq!(
            port_line(&s, 22),
            (
                "22 ocupado · de sistema (usuario root) · tcp 0.0.0.0 · red · usa sudo nobusy para ver el proceso"
                    .to_string(),
                true
            )
        );
    }

    #[test]
    fn linea_sin_permiso_usuario_desconocido() {
        let s = snap(vec![listener(Proto::Tcp, "0.0.0.0", 99, 4321, None)]);
        let (linea, _) = port_line(&s, 99);
        assert!(linea.contains("de sistema (uid 4321)"), "{linea}");
    }

    #[test]
    fn json_campos() {
        let s = snap(vec![
            listener(
                Proto::Tcp,
                "127.0.0.1",
                3000,
                1000,
                Some(dueno(4242, "node")),
            ),
            listener(Proto::Tcp, "0.0.0.0", 22, 0, None),
        ]);
        let v: serde_json::Value = serde_json::from_str(&json(&s)).unwrap();
        let filas = v.as_array().unwrap();
        assert_eq!(filas.len(), 2);
        let claves = [
            "address", "command", "cwd", "origin", "pid", "port", "program", "proto", "scope",
            "service", "uid", "user",
        ];
        for f in filas {
            let mut k: Vec<&str> = f.as_object().unwrap().keys().map(String::as_str).collect();
            k.sort_unstable();
            assert_eq!(k, claves);
        }
        assert_eq!(filas[0]["scope"], "local");
        assert_eq!(filas[0]["proto"], "tcp");
        assert_eq!(filas[0]["address"], "127.0.0.1");
        assert_eq!(filas[0]["pid"], 4242);
        assert_eq!(filas[0]["program"], "node");
        assert_eq!(filas[0]["command"], "node server.js");
        assert_eq!(filas[0]["cwd"], "/home/anghelo/app");
        assert_eq!(filas[0]["user"], "anghelo");
        assert_eq!(filas[0]["uid"], 1000);
        assert_eq!(filas[1]["scope"], "network");
        assert!(filas[0]["origin"].is_null());
        for campo in ["service", "pid", "program", "command", "cwd", "origin"] {
            assert!(filas[1][campo].is_null(), "{campo}");
        }
        assert_eq!(filas[1]["user"], "root");
    }

    #[test]
    fn linea_y_json_con_origen() {
        let mut o = dueno(80, "nginx");
        o.info.origin = Some(Origin::Service {
            unit: "nginx.service".into(),
            user: false,
        });
        let s = snap(vec![listener(Proto::Tcp, "0.0.0.0", 80, 0, Some(o))]);
        assert_eq!(
            port_line(&s, 80).0,
            "80 ocupado · nginx (pid 80) · nginx.service · tcp 0.0.0.0 · red"
        );
        let v: serde_json::Value = serde_json::from_str(&json(&s)).unwrap();
        assert_eq!(
            v[0]["origin"],
            serde_json::json!({"kind": "service", "unit": "nginx.service", "user": false})
        );
        let c = Origin::Container {
            engine: crate::proc::origin::Engine::Docker,
            id: "3f2a1b9c0d4e".into(),
        };
        assert_eq!(
            origin_json(&c),
            serde_json::json!({"kind": "container", "engine": "docker", "id": "3f2a1b9c0d4e"})
        );
        let p = Origin::Published {
            engine: crate::proc::origin::Engine::Podman,
        };
        assert_eq!(
            origin_json(&p),
            serde_json::json!({"kind": "published", "engine": "podman"})
        );
    }

    #[test]
    fn json_vacio_es_lista_vacia() {
        assert_eq!(json(&Snapshot::default()), "[]");
    }
}

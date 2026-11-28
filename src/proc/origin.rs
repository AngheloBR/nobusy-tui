//! De dónde viene un proceso: servicio de systemd, contenedor o puerto publicado
//! por un motor de contenedores. Se deduce de `/proc/<pid>/cgroup` y del `comm`.

use std::{fs, path::Path};

/// Motor de contenedores.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Docker,
    Podman,
}

impl Engine {
    pub fn name(self) -> &'static str {
        match self {
            Engine::Docker => "Docker",
            Engine::Podman => "Podman",
        }
    }

    pub fn cli(self) -> &'static str {
        match self {
            Engine::Docker => "docker",
            Engine::Podman => "podman",
        }
    }
}

/// Origen de un proceso cuando cerrarlo a mano no es la mejor idea.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// Unidad `.service` de systemd; `user` si es del systemd del usuario.
    Service { unit: String, user: bool },
    /// Proceso dentro de un contenedor (id corto de 12 caracteres).
    Container { engine: Engine, id: String },
    /// Proxy que publica el puerto de un contenedor (`docker-proxy`, `rootlessport`).
    Published { engine: Engine },
}

impl Origin {
    /// Texto corto: `nginx.service`, `Docker 3f2a1b9c0d4e`, `publicado por Docker`.
    pub fn label(&self) -> String {
        match self {
            Origin::Service { unit, user: false } => unit.clone(),
            Origin::Service { unit, user: true } => format!("{unit} (usuario)"),
            Origin::Container { engine, id } => format!("{} {id}", engine.name()),
            Origin::Published { engine } => format!("publicado por {}", engine.name()),
        }
    }

    /// Por qué cerrar el proceso a mano puede no servir.
    pub fn warning(&self) -> String {
        match self {
            Origin::Service { unit, .. } => {
                format!("{unit} es un servicio de systemd: puede volver a arrancarlo")
            }
            Origin::Container { engine, .. } => {
                format!("está dentro de un contenedor de {}", engine.name())
            }
            Origin::Published { engine } => format!(
                "este proceso publica el puerto de un contenedor de {}",
                engine.name()
            ),
        }
    }

    /// Comando recomendado para liberar `port` de verdad.
    pub fn advice(&self, port: u16) -> String {
        match self {
            Origin::Service { unit, user: false } => format!("sudo systemctl stop {unit}"),
            Origin::Service { unit, user: true } => format!("systemctl --user stop {unit}"),
            Origin::Container { engine, id } => format!("{} stop {id}", engine.cli()),
            Origin::Published { engine } => {
                format!("{} ps --filter publish={port}", engine.cli())
            }
        }
    }

    /// Nombre de la clase para el JSON.
    pub fn kind(&self) -> &'static str {
        match self {
            Origin::Service { .. } => "service",
            Origin::Container { .. } => "container",
            Origin::Published { .. } => "published",
        }
    }
}

/// Origen del proceso `pid`; `None` si no hay nada especial o no se puede leer.
pub fn origin(proc_root: &Path, pid: u32, comm: &str) -> Option<Origin> {
    match comm {
        "docker-proxy" => {
            return Some(Origin::Published {
                engine: Engine::Docker,
            });
        }
        "rootlessport" | "rootlessport-ch" => {
            return Some(Origin::Published {
                engine: Engine::Podman,
            });
        }
        _ => {}
    }
    let cgroup = fs::read_to_string(proc_root.join(pid.to_string()).join("cgroup")).ok()?;
    from_cgroup(&cgroup)
}

/// Interpreta el contenido de `/proc/<pid>/cgroup` (v2 `0::<ruta>`; en v1 la
/// jerarquía `name=systemd`).
fn from_cgroup(cgroup: &str) -> Option<Origin> {
    let ruta = cgroup
        .lines()
        .find_map(|l| l.strip_prefix("0::"))
        .or_else(|| {
            cgroup
                .lines()
                .find_map(|l| l.split_once(":name=systemd:").map(|(_, r)| r))
        })?;
    let segmentos: Vec<&str> = ruta.trim().split('/').filter(|s| !s.is_empty()).collect();

    // cgroupfs de Docker: /docker/<id>
    if let Some(i) = segmentos.iter().position(|&s| s == "docker")
        && let Some(id) = segmentos.get(i + 1).and_then(|s| container_id(s))
    {
        return Some(Origin::Container {
            engine: Engine::Docker,
            id,
        });
    }

    let usuario = segmentos.iter().any(|s| is_user_manager(s));
    for seg in segmentos.iter().rev() {
        if let Some(scope) = seg.strip_suffix(".scope") {
            let contenedor = scope
                .strip_prefix("docker-")
                .map(|id| (Engine::Docker, id))
                .or_else(|| scope.strip_prefix("libpod-").map(|id| (Engine::Podman, id)));
            // Cualquier otro scope (terminal, sesión, conmon) no es un servicio.
            return contenedor.and_then(|(engine, id)| {
                container_id(id).map(|id| Origin::Container { engine, id })
            });
        }
        if seg.ends_with(".service") {
            if is_user_manager(seg) {
                return None;
            }
            return Some(Origin::Service {
                unit: (*seg).to_owned(),
                user: usuario,
            });
        }
    }
    None
}

/// `user@1000.service`: el systemd del usuario, no un servicio concreto.
fn is_user_manager(seg: &str) -> bool {
    seg.starts_with("user@") && seg.ends_with(".service")
}

/// Id de contenedor (hexadecimal largo) recortado a 12 caracteres.
fn container_id(s: &str) -> Option<String> {
    (s.len() >= 12 && s.bytes().all(|b| b.is_ascii_hexdigit())).then(|| s[..12].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testdir::TestDir;

    const ID: &str = "3f2a1b9c0d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8";

    fn svc(unit: &str, user: bool) -> Option<Origin> {
        Some(Origin::Service {
            unit: unit.into(),
            user,
        })
    }

    #[test]
    fn servicio_del_sistema() {
        assert_eq!(
            from_cgroup("0::/system.slice/nginx.service\n"),
            svc("nginx.service", false)
        );
    }

    #[test]
    fn servicio_del_usuario() {
        assert_eq!(
            from_cgroup(
                "0::/user.slice/user-1000.slice/user@1000.service/app.slice/vite.service\n"
            ),
            svc("vite.service", true)
        );
    }

    #[test]
    fn subgrupo_dentro_de_un_servicio() {
        assert_eq!(
            from_cgroup("0::/system.slice/postgresql.service/worker\n"),
            svc("postgresql.service", false)
        );
    }

    #[test]
    fn proceso_lanzado_desde_la_terminal_no_tiene_origen() {
        for c in [
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/kitty-2245403-0.scope\n",
            "0::/user.slice/user-1000.slice/session-2.scope\n",
            "0::/user.slice/user-1000.slice/user@1000.service/init.scope\n",
            "0::/\n",
            "",
        ] {
            assert_eq!(from_cgroup(c), None, "{c}");
        }
    }

    #[test]
    fn systemd_del_usuario_no_es_un_servicio() {
        assert_eq!(
            from_cgroup("0::/user.slice/user-1000.slice/user@1000.service\n"),
            None
        );
    }

    #[test]
    fn contenedor_docker() {
        let esperado = Some(Origin::Container {
            engine: Engine::Docker,
            id: "3f2a1b9c0d4e".into(),
        });
        assert_eq!(
            from_cgroup(&format!("0::/system.slice/docker-{ID}.scope\n")),
            esperado
        );
        assert_eq!(from_cgroup(&format!("0::/docker/{ID}\n")), esperado);
    }

    #[test]
    fn contenedor_podman_sin_root() {
        let c = format!(
            "0::/user.slice/user-1000.slice/user@1000.service/user.slice/libpod-{ID}.scope/container\n"
        );
        assert_eq!(
            from_cgroup(&c),
            Some(Origin::Container {
                engine: Engine::Podman,
                id: "3f2a1b9c0d4e".into(),
            })
        );
        // conmon vigila el contenedor pero no es el contenedor.
        let conmon = format!("0::/user.slice/libpod-conmon-{ID}.scope\n");
        assert_eq!(from_cgroup(&conmon), None);
    }

    #[test]
    fn cgroup_v1_usa_name_systemd() {
        let c = "12:cpu,cpuacct:/system.slice/sshd.service\n1:name=systemd:/system.slice/sshd.service\n";
        assert_eq!(from_cgroup(c), svc("sshd.service", false));
    }

    #[test]
    fn proxies_de_contenedores_por_comm() {
        let t = TestDir::new("origin-proxy");
        assert_eq!(
            origin(t.path(), 1, "docker-proxy"),
            Some(Origin::Published {
                engine: Engine::Docker
            })
        );
        assert_eq!(
            origin(t.path(), 1, "rootlessport"),
            Some(Origin::Published {
                engine: Engine::Podman
            })
        );
        // Sin cgroup legible y comm normal: nada.
        assert_eq!(origin(t.path(), 1, "node"), None);
    }

    #[test]
    fn origin_lee_el_cgroup() {
        let t = TestDir::new("origin-cgroup");
        std::fs::create_dir(t.path().join("80")).unwrap();
        std::fs::write(
            t.path().join("80/cgroup"),
            "0::/system.slice/nginx.service\n",
        )
        .unwrap();
        assert_eq!(origin(t.path(), 80, "nginx"), svc("nginx.service", false));
    }

    #[test]
    fn textos() {
        let s = Origin::Service {
            unit: "nginx.service".into(),
            user: false,
        };
        assert_eq!(s.label(), "nginx.service");
        assert_eq!(s.advice(80), "sudo systemctl stop nginx.service");
        assert_eq!(
            s.warning(),
            "nginx.service es un servicio de systemd: puede volver a arrancarlo"
        );
        let u = Origin::Service {
            unit: "vite.service".into(),
            user: true,
        };
        assert_eq!(u.label(), "vite.service (usuario)");
        assert_eq!(u.advice(5173), "systemctl --user stop vite.service");
        let c = Origin::Container {
            engine: Engine::Podman,
            id: "3f2a1b9c0d4e".into(),
        };
        assert_eq!(c.label(), "Podman 3f2a1b9c0d4e");
        assert_eq!(c.advice(8080), "podman stop 3f2a1b9c0d4e");
        let p = Origin::Published {
            engine: Engine::Docker,
        };
        assert_eq!(p.label(), "publicado por Docker");
        assert_eq!(p.advice(8080), "docker ps --filter publish=8080");
        assert_eq!(
            [s.kind(), c.kind(), p.kind()],
            ["service", "container", "published"]
        );
    }

    #[test]
    fn lee_proc_real() {
        // No debe fallar con el cgroup real del test (sea cual sea).
        let _ = origin(Path::new("/proc"), std::process::id(), "nobusy");
    }
}

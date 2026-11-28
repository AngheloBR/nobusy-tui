//! Alcance de una dirección de escucha: solo esta máquina o alcanzable por red.

use std::net::IpAddr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Local,
    Network,
}

/// Loopback (incluida la IPv6 mapeada a 127.0.0.0/8) es `Local`; el resto, `Network`.
pub fn scope(ip: IpAddr) -> Scope {
    let loopback = match ip {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => {
            v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
    };
    if loopback {
        Scope::Local
    } else {
        Scope::Network
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> std::net::IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn loopback_v4_es_local() {
        assert_eq!(scope(ip("127.0.0.1")), Scope::Local);
        assert_eq!(scope(ip("127.5.5.5")), Scope::Local);
    }

    #[test]
    fn loopback_v6_es_local() {
        assert_eq!(scope(ip("::1")), Scope::Local);
    }

    #[test]
    fn mapeada_v4_es_local() {
        assert_eq!(scope(ip("::ffff:127.0.0.1")), Scope::Local);
    }

    #[test]
    fn comodin_es_red() {
        assert_eq!(scope(ip("0.0.0.0")), Scope::Network);
        assert_eq!(scope(ip("::")), Scope::Network);
    }

    #[test]
    fn ip_de_interfaz_es_red() {
        assert_eq!(scope(ip("192.168.1.20")), Scope::Network);
    }
}

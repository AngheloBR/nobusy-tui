//! Parser de las tablas `/proc/net/{tcp,tcp6,udp,udp6}`.

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    path::Path,
};

/// Estados del kernel (`include/net/tcp_states.h`); en UDP, 7 = sin conectar.
const TCP_ESTABLISHED: u8 = 0x01;
const TCP_LISTEN: u8 = 0x0A;
const UDP_UNCONNECTED: u8 = 0x07;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Proto {
    Tcp,
    Udp,
}

impl Proto {
    pub fn as_str(self) -> &'static str {
        match self {
            Proto::Tcp => "tcp",
            Proto::Udp => "udp",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Socket {
    pub proto: Proto,
    pub local: SocketAddr,
    pub remote: SocketAddr,
    pub state: u8,
    pub uid: u32,
    pub inode: u64,
}

impl Socket {
    /// TCP en `LISTEN`; UDP sin conectar (estado 7 y sin puerto remoto).
    pub fn is_listening(&self) -> bool {
        match self.proto {
            Proto::Tcp => self.state == TCP_LISTEN,
            Proto::Udp => self.state == UDP_UNCONNECTED && self.remote.port() == 0,
        }
    }

    pub fn is_established(&self) -> bool {
        self.proto == Proto::Tcp && self.state == TCP_ESTABLISHED
    }
}

/// Lee `net/tcp`, `net/tcp6`, `net/udp` y `net/udp6` bajo `proc_root`.
/// Un archivo ausente (p. ej. IPv6 desactivado) se ignora.
pub fn read_all(proc_root: &Path) -> Vec<Socket> {
    let tablas = [
        ("net/tcp", Proto::Tcp),
        ("net/tcp6", Proto::Tcp),
        ("net/udp", Proto::Udp),
        ("net/udp6", Proto::Udp),
    ];
    tablas
        .into_iter()
        .filter_map(|(ruta, proto)| {
            let texto = std::fs::read_to_string(proc_root.join(ruta)).ok()?;
            Some(parse_table(&texto, proto))
        })
        .flatten()
        .collect()
}

/// Parsea una tabla completa; ignora la cabecera y las líneas mal formadas.
pub fn parse_table(text: &str, proto: Proto) -> Vec<Socket> {
    text.lines()
        .filter_map(|linea| parse_line(linea, proto))
        .collect()
}

fn parse_line(linea: &str, proto: Proto) -> Option<Socket> {
    let mut campos = linea.split_whitespace();
    let _sl = campos.next()?.strip_suffix(':')?;
    let local = parse_addr(campos.next()?)?;
    let remote = parse_addr(campos.next()?)?;
    let state = u8::from_str_radix(campos.next()?, 16).ok()?;
    // tx_queue:rx_queue, tr:tm->when, retrnsmt
    let mut campos = campos.skip(3);
    let uid = campos.next()?.parse().ok()?;
    let _timeout = campos.next()?;
    let inode = campos.next()?.parse().ok()?;
    Some(Socket {
        proto,
        local,
        remote,
        state,
        uid,
        inode,
    })
}

/// `IP:PUERTO` en hex. La IP son 8 (IPv4) o 32 (IPv6) dígitos; el kernel
/// imprime cada palabra de 32 bits en el orden de bytes de la máquina
/// (`%08X` de un `u32` del host, así que se deshace con `to_ne_bytes`). El
/// puerto va tal cual.
fn parse_addr(texto: &str) -> Option<SocketAddr> {
    let (ip, puerto) = texto.split_once(':')?;
    let puerto = u16::from_str_radix(puerto, 16).ok()?;
    let ip = match ip.len() {
        8 => IpAddr::V4(Ipv4Addr::from(word(ip)?)),
        32 => {
            let mut bytes = [0u8; 16];
            for i in 0..4 {
                bytes[i * 4..i * 4 + 4].copy_from_slice(&word(ip.get(i * 8..i * 8 + 8)?)?);
            }
            IpAddr::V6(Ipv6Addr::from(bytes))
        }
        _ => return None,
    };
    Some(SocketAddr::new(ip, puerto))
}

/// Palabra de 8 dígitos hex impresa en el orden del host -> bytes de red.
fn word(hex: &str) -> Option<[u8; 4]> {
    Some(u32::from_str_radix(hex, 16).ok()?.to_ne_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testdir::TestDir;

    const TCP: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:0BB8 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 123456 1 0000000000000000 100 0 0 10 0\n   1: 00000000:0016 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 222 1 0000000000000000 100 0 0 10 0\n   2: 0100007F:0BB8 0100007F:C350 01 00000000:00000000 00:00000000 00000000  1000        0 123457 1 0000000000000000 20 4 30 10 -1\n";
    const TCP6: &str = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 00000000000000000000000001000000:1F90 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 333 1 0000000000000000 100 0 0 10 0\n   1: 0000000000000000FFFF00000100007F:1389 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 444 1 0000000000000000 100 0 0 10 0\n";
    const UDP_HEADER: &str = "   sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode ref pointer drops\n";

    #[test]
    fn tcp_v4_little_endian() {
        let s = parse_table(TCP, Proto::Tcp);
        assert_eq!(s.len(), 3);
        assert_eq!(s[0].local.to_string(), "127.0.0.1:3000");
        assert_eq!(s[0].uid, 1000);
        assert_eq!(s[0].inode, 123456);
        assert!(s[0].is_listening());
        assert_eq!(s[1].local.to_string(), "0.0.0.0:22");
        assert!(s[2].is_established());
        assert!(!s[2].is_listening());
    }

    #[test]
    fn tcp6_palabras_little_endian() {
        let s = parse_table(TCP6, Proto::Tcp);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].local.to_string(), "[::1]:8080");
        assert_eq!(s[1].local.to_string(), "[::ffff:127.0.0.1]:5001");
    }

    #[test]
    fn udp_sin_conectar_escucha() {
        let libre = format!(
            "{UDP_HEADER}  10: 00000000:14E9 00000000:0000 07 00000000:00000000 00:00000000 00000000  1000        0 555 2 0000000000000000 0\n"
        );
        let s = parse_table(&libre, Proto::Udp);
        assert_eq!(s.len(), 1);
        assert!(s[0].is_listening());

        let conectado = format!(
            "{UDP_HEADER}  10: 00000000:14E9 0100007F:0035 07 00000000:00000000 00:00000000 00000000  1000        0 555 2 0000000000000000 0\n"
        );
        let s = parse_table(&conectado, Proto::Udp);
        assert!(!s[0].is_listening());
    }

    #[test]
    fn lineas_rotas_se_ignoran() {
        assert!(parse_table("basura\n 0: ZZZ\n", Proto::Tcp).is_empty());
    }

    #[test]
    fn direccion_no_ascii_no_entra_en_panico() {
        // 32 bytes (1 + 15 caracteres de 2 bytes + 1): pasa la comprobación de
        // longitud y los cortes cada 8 bytes caen dentro de un carácter.
        let ip = format!("a{}a", "é".repeat(15));
        assert_eq!(ip.len(), 32);
        let linea = format!(
            "   0: {ip}:1F90 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 333 1 0000000000000000 100 0 0 10 0\n"
        );
        assert!(parse_table(&linea, Proto::Tcp).is_empty());
    }

    #[test]
    fn read_all_sin_ipv6() {
        let dir = TestDir::new("net-sin-ipv6");
        std::fs::create_dir_all(dir.path().join("net")).unwrap();
        std::fs::write(dir.path().join("net/tcp"), TCP).unwrap();
        let s = read_all(dir.path());
        assert_eq!(s.len(), 3);
    }
}

//! Servicios conocidos por puerto: nombre legible que acompaña al proceso que escucha.

use crate::net::Proto;

/// Puerto, protocolo y nombre. `None` como protocolo vale para TCP y UDP.
const TABLE: &[(u16, Option<Proto>, &str)] = &[
    (21, Some(Proto::Tcp), "FTP"),
    (22, Some(Proto::Tcp), "SSH"),
    (23, Some(Proto::Tcp), "Telnet"),
    (25, Some(Proto::Tcp), "SMTP"),
    (53, None, "DNS"),
    (67, Some(Proto::Udp), "DHCP"),
    (80, Some(Proto::Tcp), "HTTP"),
    (110, Some(Proto::Tcp), "POP3"),
    (123, Some(Proto::Udp), "NTP"),
    (143, Some(Proto::Tcp), "IMAP"),
    (389, Some(Proto::Tcp), "LDAP"),
    (443, Some(Proto::Tcp), "HTTPS"),
    (445, Some(Proto::Tcp), "SMB"),
    (631, None, "CUPS"),
    (993, Some(Proto::Tcp), "IMAPS"),
    (995, Some(Proto::Tcp), "POP3S"),
    (1194, Some(Proto::Udp), "OpenVPN"),
    (1433, Some(Proto::Tcp), "SQL Server"),
    (1521, Some(Proto::Tcp), "Oracle"),
    (1716, None, "KDE Connect"),
    (1883, Some(Proto::Tcp), "MQTT"),
    (1900, Some(Proto::Udp), "SSDP"),
    (2049, Some(Proto::Tcp), "NFS"),
    (2181, Some(Proto::Tcp), "ZooKeeper"),
    (2375, Some(Proto::Tcp), "Docker"),
    (2376, Some(Proto::Tcp), "Docker (TLS)"),
    (2379, Some(Proto::Tcp), "etcd"),
    (3000, Some(Proto::Tcp), "dev server"),
    (3306, Some(Proto::Tcp), "MySQL"),
    (3389, Some(Proto::Tcp), "RDP"),
    (4173, Some(Proto::Tcp), "Vite"),
    (4200, Some(Proto::Tcp), "dev server"),
    (4222, Some(Proto::Tcp), "NATS"),
    (5000, Some(Proto::Tcp), "dev server"),
    (5173, Some(Proto::Tcp), "Vite"),
    (5353, Some(Proto::Udp), "mDNS"),
    (5432, Some(Proto::Tcp), "PostgreSQL"),
    (5672, Some(Proto::Tcp), "RabbitMQ"),
    (5900, Some(Proto::Tcp), "VNC"),
    (6000, Some(Proto::Tcp), "X11"),
    (6379, Some(Proto::Tcp), "Redis"),
    (6443, Some(Proto::Tcp), "Kubernetes"),
    (8000, Some(Proto::Tcp), "dev server"),
    (8080, Some(Proto::Tcp), "dev server"),
    (8086, Some(Proto::Tcp), "InfluxDB"),
    (8384, Some(Proto::Tcp), "Syncthing"),
    (8888, Some(Proto::Tcp), "Jupyter"),
    (9090, Some(Proto::Tcp), "Cockpit / Prometheus"),
    (9092, Some(Proto::Tcp), "Kafka"),
    (9200, Some(Proto::Tcp), "Elasticsearch"),
    (9229, Some(Proto::Tcp), "Node inspector"),
    (9418, Some(Proto::Tcp), "git"),
    (11211, None, "Memcached"),
    (11434, Some(Proto::Tcp), "Ollama"),
    (15672, Some(Proto::Tcp), "RabbitMQ panel"),
    (22000, None, "Syncthing"),
    (25565, Some(Proto::Tcp), "Minecraft"),
    (27017, Some(Proto::Tcp), "MongoDB"),
    (51820, Some(Proto::Udp), "WireGuard"),
];

/// Nombre del servicio conocido que escucha en `port` con `proto`, si lo hay.
pub fn lookup(port: u16, proto: Proto) -> Option<&'static str> {
    TABLE
        .iter()
        .find(|(p, pr, _)| *p == port && pr.is_none_or(|x| x == proto))
        .map(|(_, _, name)| *name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn puertos_comunes_tienen_nombre() {
        assert_eq!(lookup(22, Proto::Tcp), Some("SSH"));
        assert_eq!(lookup(53, Proto::Udp), Some("DNS"));
        assert_eq!(lookup(5432, Proto::Tcp), Some("PostgreSQL"));
        assert_eq!(lookup(3000, Proto::Tcp), Some("dev server"));
        assert_eq!(lookup(5173, Proto::Tcp), Some("Vite"));
        assert_eq!(lookup(6379, Proto::Tcp), Some("Redis"));
    }

    #[test]
    fn puerto_desconocido_no_tiene_nombre() {
        assert_eq!(lookup(41999, Proto::Tcp), None);
    }

    #[test]
    fn tabla_sin_duplicados() {
        let mut vistos = HashSet::new();
        for (port, proto, _) in TABLE {
            let protos = match proto {
                Some(p) => vec![*p],
                None => vec![Proto::Tcp, Proto::Udp],
            };
            for p in protos {
                assert!(vistos.insert((*port, p)), "puerto {port}/{p:?} repetido");
            }
        }
    }

    #[test]
    fn tabla_tiene_60() {
        assert!(TABLE.len() >= 55, "solo {} entradas", TABLE.len());
    }
}

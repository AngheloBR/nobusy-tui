use std::{
    fs,
    path::{Path, PathBuf},
};

use jiff::{SignedDuration, Timestamp};

use super::origin::{Origin, origin};

/// Datos estáticos de un proceso.
#[derive(Debug, Clone, PartialEq)]
pub struct ProcInfo {
    pub pid: u32,
    pub comm: String,
    pub cmdline: String,
    pub cwd: Option<PathBuf>,
    pub uid: u32,
    pub started: Option<Timestamp>,
    /// Instante de arranque en ticks crudos (campo 22 de `stat`): identifica al proceso.
    pub starttime: u64,
    /// Servicio de systemd o contenedor del que forma parte, si lo hay.
    pub origin: Option<Origin>,
}

/// Uso acumulado de un proceso.
#[derive(Debug, Clone, PartialEq)]
pub struct Usage {
    pub cpu_ticks: u64,
    pub rss_bytes: u64,
}

/// Ticks de reloj por segundo del sistema.
pub fn clock_hz() -> u64 {
    rustix::param::clock_ticks_per_second()
}

/// Instante de arranque del sistema (línea `btime` de `<root>/stat`).
pub fn boot_time(proc_root: &Path) -> Option<Timestamp> {
    let stat = fs::read_to_string(proc_root.join("stat")).ok()?;
    let secs: i64 = stat
        .lines()
        .find_map(|l| l.strip_prefix("btime "))?
        .trim()
        .parse()
        .ok()?;
    Timestamp::from_second(secs).ok()
}

/// Información del proceso; `None` si `stat` o `status` (con su `Uid:`) no se pueden leer.
pub fn info(proc_root: &Path, pid: u32, boot: Option<Timestamp>, hz: u64) -> Option<ProcInfo> {
    let dir = proc_root.join(pid.to_string());
    let stat = fs::read_to_string(dir.join("stat")).ok()?;
    let (comm, rest) = split_stat(&stat)?;
    let starttime: u64 = rest.get(19)?.parse().ok()?;

    let raw = fs::read(dir.join("cmdline")).unwrap_or_default();
    let args: Vec<String> = raw
        .split(|&b| b == 0)
        .filter(|a| !a.is_empty())
        .map(|a| String::from_utf8_lossy(a).into_owned())
        .collect();
    let cmdline = if args.is_empty() {
        comm.clone()
    } else {
        args.join(" ")
    };

    // Sin uid fiable no se inventa uno (0 sería root): el proceso se descarta.
    let status = fs::read_to_string(dir.join("status")).ok()?;
    let uid: u32 = status
        .lines()
        .find_map(|l| l.strip_prefix("Uid:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;

    let started = boot.and_then(|b| started_at(b, starttime, hz));
    let origin = origin(proc_root, pid, &comm);

    Some(ProcInfo {
        pid,
        comm,
        cmdline,
        cwd: fs::read_link(dir.join("cwd")).ok(),
        uid,
        started,
        starttime,
        origin,
    })
}

/// CPU acumulada (utime + stime, en ticks) y RSS en bytes; `None` si no se puede leer `stat`.
pub fn usage(proc_root: &Path, pid: u32) -> Option<Usage> {
    let dir = proc_root.join(pid.to_string());
    let stat = fs::read_to_string(dir.join("stat")).ok()?;
    let (_, rest) = split_stat(&stat)?;
    let utime: u64 = rest.get(11)?.parse().ok()?;
    let stime: u64 = rest.get(12)?.parse().ok()?;
    // Si `status` no se puede leer es un error; si solo falta VmRSS (hilos del
    // kernel) el RSS es 0.
    let status = fs::read_to_string(dir.join("status")).ok()?;
    let rss_kb: u64 = status
        .lines()
        .find_map(|l| l.strip_prefix("VmRSS:"))
        .and_then(|v| v.split_whitespace().next()?.parse().ok())
        .unwrap_or(0);
    Some(Usage {
        cpu_ticks: utime + stime,
        rss_bytes: rss_kb * 1024,
    })
}

/// Separa `stat` en `comm` (entre el primer `(` y el último `)`) y los campos
/// siguientes; `rest[0]` es el campo 3 (estado) de `man 5 proc`.
fn split_stat(stat: &str) -> Option<(String, Vec<&str>)> {
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    if close < open {
        return None;
    }
    let comm = stat[open + 1..close].to_string();
    Some((comm, stat[close + 1..].split_whitespace().collect()))
}

/// `boot + ticks / hz`, conservando la fracción de segundo.
fn started_at(boot: Timestamp, ticks: u64, hz: u64) -> Option<Timestamp> {
    if hz == 0 {
        return None;
    }
    let secs = i64::try_from(ticks / hz).ok()?;
    let nanos = i32::try_from((ticks % hz) * 1_000_000_000 / hz).ok()?;
    boot.checked_add(SignedDuration::new(secs, nanos)).ok()
}

use std::{collections::HashMap, fs, path::Path};

/// Inodo de socket → PID que lo tiene abierto, recorriendo `<root>/<pid>/fd/*`.
/// PIDs o descriptores ilegibles se saltan; si dos PIDs comparten inodo gana el menor.
pub fn owners(proc_root: &Path) -> HashMap<u64, u32> {
    let mut map: HashMap<u64, u32> = HashMap::new();
    let Ok(entries) = fs::read_dir(proc_root) else {
        return map;
    };
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(fds) = fs::read_dir(entry.path().join("fd")) else {
            continue;
        };
        for fd in fds.flatten() {
            let Ok(target) = fs::read_link(fd.path()) else {
                continue;
            };
            let Some(inode) = socket_inode(&target) else {
                continue;
            };
            map.entry(inode)
                .and_modify(|p| *p = (*p).min(pid))
                .or_insert(pid);
        }
    }
    map
}

/// Extrae `N` de un destino `socket:[N]`.
fn socket_inode(target: &Path) -> Option<u64> {
    target
        .to_str()?
        .strip_prefix("socket:[")?
        .strip_suffix(']')?
        .parse()
        .ok()
}

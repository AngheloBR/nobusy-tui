//! Lectura de procesos desde `/proc`: dueños de sockets, información y uso.

mod info;
pub mod kill;
pub mod origin;
mod owners;
mod users;

pub use info::{ProcInfo, Usage, boot_time, clock_hz, info, usage};
pub use kill::{
    CloseState, Closer, KILL_WAIT, KillError, Killer, Sig, SysKiller, TERM_WAIT, guard,
};
pub use origin::Origin;
pub use owners::owners;
pub use users::user_name;

/// Utilidades de prueba compartidas con otros módulos.
#[cfg(test)]
pub mod fixtures {
    use crate::testdir::TestDir;
    use std::{fs, os::unix::fs::symlink};

    /// Crea `<root>/<pid>/{stat,status,cmdline,cwd,fd/3}` como lo haría el kernel.
    pub fn fake_proc(t: &TestDir, pid: u32, comm: &str, cmdline: &[u8], uid: u32) {
        let dir = t.path().join(pid.to_string());
        fs::create_dir_all(dir.join("fd")).unwrap();
        // Campos tras `)`: estado(3) ... utime(14)=120 stime(15)=30 ... starttime(22)=250050
        let stat = format!(
            "{pid} ({comm}) S 1 {pid} {pid} 0 -1 4194560 100 0 0 0 120 30 0 0 20 0 1 0 250050 1000000 100 18446744073709551615\n"
        );
        fs::write(dir.join("stat"), stat).unwrap();
        fs::write(
            dir.join("status"),
            format!("Name:\t{comm}\nUid:\t{uid}\t{uid}\t{uid}\t{uid}\nVmRSS:\t   186368 kB\n"),
        )
        .unwrap();
        fs::write(dir.join("cmdline"), cmdline).unwrap();
        symlink("/home/u/app", dir.join("cwd")).unwrap();
        symlink("socket:[123456]", dir.join("fd/3")).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::fake_proc;
    use super::*;
    use crate::testdir::TestDir;
    use std::{fs, os::unix::fs::symlink, path::Path};

    const BOOT: i64 = 1_700_000_000;

    fn write_boot(t: &TestDir) {
        fs::write(
            t.path().join("stat"),
            format!("cpu  1 2 3\nbtime {BOOT}\nprocesses 99\n"),
        )
        .unwrap();
    }

    #[test]
    fn owners_mapea_inodo() {
        let t = TestDir::new("owners");
        fake_proc(&t, 4242, "node", b"node\0", 1000);
        symlink("/dev/null", t.path().join("4242/fd/4")).unwrap();
        let m = owners(t.path());
        assert_eq!(m[&123456], 4242);
        assert_eq!(m.len(), 1);
    }

    #[test]
    fn owners_pid_ilegible_se_salta() {
        let t = TestDir::new("owners-ileg");
        fs::create_dir(t.path().join("9999")).unwrap();
        fs::create_dir(t.path().join("self-no-num")).unwrap();
        let m = owners(t.path());
        assert!(m.is_empty());
    }

    #[test]
    fn owners_gana_el_menor_pid() {
        let t = TestDir::new("owners-fork");
        fake_proc(&t, 500, "a", b"a\0", 1000);
        fake_proc(&t, 300, "a", b"a\0", 1000);
        assert_eq!(owners(t.path())[&123456], 300);
    }

    #[test]
    fn info_lee_campos() {
        let t = TestDir::new("info");
        write_boot(&t);
        // El comm contiene ") (" para forzar el parseo tras el último ')'.
        fake_proc(
            &t,
            4242,
            "no) (de",
            b"node\0server.js\0--port\x003000\0",
            1000,
        );
        let boot = boot_time(t.path());
        assert_eq!(boot, Some(jiff::Timestamp::from_second(BOOT).unwrap()));
        let i = info(t.path(), 4242, boot, 100).unwrap();
        assert_eq!(i.pid, 4242);
        assert_eq!(i.comm, "no) (de");
        assert_eq!(i.cmdline, "node server.js --port 3000");
        assert_eq!(i.cwd.as_deref(), Some(Path::new("/home/u/app")));
        assert_eq!(i.uid, 1000);
        assert_eq!(i.starttime, 250_050);
        // 250050 ticks a 100 Hz = 2500,5 s
        let esperado = jiff::Timestamp::new(BOOT + 2500, 500_000_000).unwrap();
        assert_eq!(i.started, Some(esperado));
    }

    #[test]
    fn info_sin_boot_no_tiene_started() {
        let t = TestDir::new("info-noboot");
        fake_proc(&t, 7, "x", b"x\0", 0);
        assert_eq!(info(t.path(), 7, None, 100).unwrap().started, None);
    }

    #[test]
    fn cmdline_vacia_usa_comm() {
        let t = TestDir::new("info-kthread");
        fake_proc(&t, 2, "kthreadd", b"", 0);
        assert_eq!(info(t.path(), 2, None, 100).unwrap().cmdline, "kthreadd");
    }

    #[test]
    fn cmdline_no_utf8_es_lossy() {
        let t = TestDir::new("info-lossy");
        fake_proc(&t, 8, "x", b"x\0\xff\xfe\0", 0);
        let c = info(t.path(), 8, None, 100).unwrap().cmdline;
        assert!(c.starts_with("x "));
        assert!(c.contains('\u{fffd}'));
    }

    #[test]
    fn info_de_pid_inexistente_es_none() {
        let t = TestDir::new("info-none");
        assert!(info(t.path(), 31337, None, 100).is_none());
    }

    #[test]
    fn info_sin_status_es_none() {
        let t = TestDir::new("info-nostatus");
        fake_proc(&t, 7, "x", b"x\0", 1000);
        fs::remove_file(t.path().join("7/status")).unwrap();
        assert!(info(t.path(), 7, None, 100).is_none());
    }

    #[test]
    fn info_sin_linea_uid_es_none() {
        let t = TestDir::new("info-nouid");
        fake_proc(&t, 7, "x", b"x\0", 1000);
        fs::write(t.path().join("7/status"), "Name:\tx\nVmRSS:\t 10 kB\n").unwrap();
        assert!(info(t.path(), 7, None, 100).is_none());
    }

    #[test]
    fn usage_sin_status_es_none() {
        let t = TestDir::new("usage-nostatus");
        fake_proc(&t, 7, "x", b"x\0", 1000);
        fs::remove_file(t.path().join("7/status")).unwrap();
        assert!(usage(t.path(), 7).is_none());
    }

    #[test]
    fn usage_sin_vmrss_es_cero() {
        let t = TestDir::new("usage-kthread");
        fake_proc(&t, 2, "kthreadd", b"", 0);
        fs::write(
            t.path().join("2/status"),
            "Name:\tkthreadd\nUid:\t0\t0\t0\t0\n",
        )
        .unwrap();
        let u = usage(t.path(), 2).unwrap();
        assert_eq!((u.cpu_ticks, u.rss_bytes), (150, 0));
    }

    #[test]
    fn usage_suma_utime_stime() {
        let t = TestDir::new("usage");
        fake_proc(&t, 4242, "node", b"node\0", 1000);
        let u = usage(t.path(), 4242).unwrap();
        assert_eq!(u.cpu_ticks, 150);
        assert_eq!(u.rss_bytes, 190_840_832);
        assert!(usage(t.path(), 1).is_none());
    }

    #[test]
    fn user_name_de_passwd() {
        let passwd = "root:x:0:0::/root:/bin/bash\nanghelo:x:1000:1000::/home/anghelo:/bin/bash\n";
        assert_eq!(user_name(passwd, 1000).as_deref(), Some("anghelo"));
        assert_eq!(user_name(passwd, 0).as_deref(), Some("root"));
        assert_eq!(user_name(passwd, 5), None);
    }

    #[test]
    fn lee_proc_real() {
        let boot = boot_time(Path::new("/proc"));
        let i = info(Path::new("/proc"), std::process::id(), boot, clock_hz()).unwrap();
        assert_eq!(i.uid, rustix::process::getuid().as_raw());
        assert!(!i.cmdline.is_empty());
    }
}

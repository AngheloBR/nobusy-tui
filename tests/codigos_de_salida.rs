//! Códigos de salida del binario: 0 libre, 1 ocupado, 2 uso incorrecto, 3 error.

use std::process::{Command, Stdio};

fn nobusy() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_nobusy"));
    c.stdin(Stdio::null());
    c
}

#[test]
fn error_interno_sale_con_3_y_lo_explica() {
    // Sin terminal interactiva el modo TUI falla: no debe parecerse a "puerto ocupado" (1).
    let out = nobusy().output().unwrap();
    assert_eq!(out.status.code(), Some(3));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.starts_with("nobusy: "), "{err}");
    assert!(err.contains("terminal interactiva"), "{err}");
}

#[test]
fn uso_incorrecto_sale_con_2() {
    for args in [&["3000", "--json"][..], &["0"], &["--no-existe"]] {
        let out = nobusy().args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn json_sale_con_0() {
    let out = nobusy().arg("--json").output().unwrap();
    assert_eq!(out.status.code(), Some(0));
}

/// Hijo que escucha en un puerto libre de 127.0.0.1; devuelve el hijo y el puerto.
fn ocupa_un_puerto() -> (std::process::Child, u16) {
    use std::io::{BufRead, BufReader};
    let mut hijo = Command::new("python3")
        .args([
            "-c",
            "import socket,time\ns=socket.socket()\ns.bind(('127.0.0.1',0))\ns.listen()\nprint(s.getsockname()[1],flush=True)\ntime.sleep(60)",
        ])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut linea = String::new();
    BufReader::new(hijo.stdout.take().unwrap())
        .read_line(&mut linea)
        .unwrap();
    (hijo, linea.trim().parse().unwrap())
}

#[test]
fn kill_sin_terminal_pide_yes_y_no_toca_nada() {
    let (mut hijo, puerto) = ocupa_un_puerto();
    let out = nobusy()
        .args(["kill", &puerto.to_string()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stdout).contains("--yes"));
    assert!(
        hijo.try_wait().unwrap().is_none(),
        "el hijo debía seguir vivo"
    );
    hijo.kill().unwrap();
    hijo.wait().unwrap();
}

#[test]
fn kill_yes_libera_el_puerto() {
    let (mut hijo, puerto) = ocupa_un_puerto();
    let out = nobusy()
        .args(["kill", "--yes", &puerto.to_string()])
        .output()
        .unwrap();
    let texto = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{texto}");
    assert!(texto.ends_with(&format!("✓ {puerto} libre\n")), "{texto}");
    assert!(hijo.wait().unwrap().code().is_none(), "terminado por señal");
    // Y la consulta de siempre lo confirma.
    let out = nobusy().arg(puerto.to_string()).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
}

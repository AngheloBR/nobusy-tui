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

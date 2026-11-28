mod cli;
#[allow(dead_code)] // Filter, counts, ports_of y any_hidden los usa la TUI (Task 11)
mod model;
#[allow(unused_imports)] // Socket y parse_table: reexportados para la TUI
mod net;
#[allow(dead_code)] // se usa a partir de la Task 11
mod notify;
#[allow(dead_code, unused_imports)] // cierre y uso (kill, usage): Task 9 y siguientes
mod proc;
mod report;
#[allow(dead_code)] // se usa a partir de la Task 9
mod sampler;
mod services;
#[cfg(test)]
mod testdir;
#[allow(dead_code)] // se usa a partir de la Task 11
mod tui;

use std::{io::IsTerminal, path::Path, process::ExitCode};

use anyhow::bail;
use clap::Parser;
use cli::Cli;

/// Nombre único del programa: rutas, título y textos derivan de aquí.
/// Debe coincidir con `[[bin]] name` en `Cargo.toml` (lo comprueba un test).
pub const APP_NAME: &str = "nobusy";

fn main() -> anyhow::Result<ExitCode> {
    let cli = Cli::parse();

    if cli.json || cli.port.is_some() {
        // Sin /etc/passwd legible, los usuarios salen como uid.
        let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
        let snap = model::collect(Path::new("/proc"), &passwd);
        if cli.json {
            println!("{}", report::json(&snap));
            return Ok(ExitCode::SUCCESS);
        }
        if let Some(port) = cli.port {
            let (linea, ocupado) = report::port_line(&snap, port);
            println!("{linea}");
            return Ok(ExitCode::from(u8::from(ocupado)));
        }
    }

    require_tty()?;
    // La interfaz interactiva llega en una tarea posterior.
    bail!("la interfaz llega pronto: usa {APP_NAME} <puerto> o --json")
}

fn require_tty() -> anyhow::Result<()> {
    if !(std::io::stdin().is_terminal() && std::io::stdout().is_terminal()) {
        bail!("{APP_NAME} necesita una terminal interactiva (usa --help o `{APP_NAME} <puerto>`)");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn app_name_coincide_con_binario() {
        assert_eq!(super::APP_NAME, env!("CARGO_BIN_NAME"));
    }
}

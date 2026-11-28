mod cli;
mod killcmd;
mod model;
mod net;
mod notify;
mod proc;
mod report;
mod sampler;
mod services;
#[cfg(test)]
mod testdir;
mod tui;

use std::{
    io::{self, IsTerminal, Write},
    path::Path,
    process::ExitCode,
};

use anyhow::bail;
use clap::Parser;
use cli::{Cli, Cmd};

/// Nombre único del programa: rutas, título y textos derivan de aquí.
/// Debe coincidir con `[[bin]] name` en `Cargo.toml` (lo comprueba un test).
pub const APP_NAME: &str = "nobusy";

/// Códigos de salida: 0 libre (o todo bien), 1 puerto ocupado, 2 uso incorrecto
/// (lo decide clap) y 3 error interno. El 1 solo significa "ocupado" para que
/// `nobusy 3000 && …` no confunda un fallo con un puerto en uso.
const EXIT_ERROR: u8 = 3;

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("{APP_NAME}: {e:#}");
            ExitCode::from(EXIT_ERROR)
        }
    }
}

fn run() -> anyhow::Result<ExitCode> {
    let cli = Cli::parse();

    if let Some(Cmd::Kill(k)) = cli.cmd {
        return kill(&k);
    }

    if cli.json || cli.port.is_some() {
        // Sin /etc/passwd legible, los usuarios salen como uid.
        let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
        let snap = model::collect(Path::new("/proc"), &passwd);
        if cli.json {
            write_line(&mut io::stdout().lock(), &report::json(&snap))?;
            return Ok(ExitCode::SUCCESS);
        }
        if let Some(port) = cli.port {
            let (linea, ocupado) = report::port_line(&snap, port);
            write_line(&mut io::stdout().lock(), &linea)?;
            return Ok(ExitCode::from(u8::from(ocupado)));
        }
    }

    require_tty()?;
    tui::run()?;
    Ok(ExitCode::SUCCESS)
}

/// `nobusy kill <puerto>`.
fn kill(k: &cli::KillArgs) -> anyhow::Result<ExitCode> {
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let mut collect = || model::collect(Path::new("/proc"), &passwd);
    let interactiva = io::stdin().is_terminal();
    let mut ask = |pregunta: &str| -> Option<bool> {
        if !interactiva {
            return None;
        }
        let mut out = io::stdout().lock();
        let _ = write!(out, "{pregunta}");
        let _ = out.flush();
        let mut linea = String::new();
        // Ctrl+D o un error de lectura cuentan como «no».
        Some(
            io::stdin()
                .read_line(&mut linea)
                .is_ok_and(|_| killcmd::es_si(&linea)),
        )
    };
    let opts = killcmd::Opts {
        port: k.port,
        yes: k.yes,
        force: k.force,
        term_wait: proc::TERM_WAIT,
        kill_wait: proc::KILL_WAIT,
    };
    let mut env = killcmd::Env {
        collect: &mut collect,
        killer: &proc::SysKiller,
        ask: &mut ask,
    };
    let code = match killcmd::run(&opts, &mut env, &mut io::stdout().lock()) {
        Ok(code) => code,
        // Tubería cerrada (`| head -1`): el resultado ya no le importa a nadie.
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => killcmd::OCUPADO,
        Err(e) => return Err(e.into()),
    };
    Ok(ExitCode::from(code))
}

/// Escribe una línea; si el otro extremo de la tubería se cerró (`| head -1`) no es un error.
fn write_line(out: &mut impl Write, text: &str) -> anyhow::Result<()> {
    match writeln!(out, "{text}") {
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        res => Ok(res?),
    }
}

fn require_tty() -> anyhow::Result<()> {
    if !(std::io::stdin().is_terminal() && std::io::stdout().is_terminal()) {
        bail!("{APP_NAME} necesita una terminal interactiva (usa --help o `{APP_NAME} <puerto>`)");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::{self, Write};

    struct Roto(io::ErrorKind);

    impl Write for Roto {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::from(self.0))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn tuberia_cerrada_no_es_error() {
        assert!(super::write_line(&mut Roto(io::ErrorKind::BrokenPipe), "x").is_ok());
    }

    #[test]
    fn otros_errores_de_escritura_se_propagan() {
        assert!(super::write_line(&mut Roto(io::ErrorKind::PermissionDenied), "x").is_err());
    }

    #[test]
    fn escribe_la_linea() {
        let mut v = Vec::new();
        super::write_line(&mut v, "hola").unwrap();
        assert_eq!(v, b"hola\n");
    }

    #[test]
    fn app_name_coincide_con_binario() {
        assert_eq!(super::APP_NAME, env!("CARGO_BIN_NAME"));
    }
}

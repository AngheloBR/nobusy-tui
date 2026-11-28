//! Argumentos de línea de comandos.

use clap::{Args, Parser, Subcommand};

use crate::APP_NAME;

#[derive(Parser, Debug)]
#[command(
    name = APP_NAME,
    version,
    about = "Ve qué proceso tiene cada puerto en escucha y ciérralo con seguridad",
    args_conflicts_with_subcommands = true,
    after_help = "Ejemplos:\n  nobusy                       abre la interfaz interactiva\n  nobusy 3000                  dice si el puerto 3000 está libre (sale 0) u ocupado (sale 1)\n  nobusy 3000 && npm run dev   arranca solo si el puerto está libre\n  nobusy kill 3000             cierra lo que ocupa el puerto 3000 (pregunta antes)\n  nobusy --json | jq           lista todos los puertos en JSON"
)]
pub struct Cli {
    #[command(subcommand)]
    pub cmd: Option<Cmd>,
    /// Puerto a consultar (1-65535)
    #[arg(value_parser = clap::value_parser!(u16).range(1..=65535))]
    pub port: Option<u16>,
    /// Imprime todos los puertos en escucha como JSON y sale
    #[arg(long, conflicts_with = "port")]
    pub json: bool,
}

#[derive(Subcommand, Debug)]
pub enum Cmd {
    /// Cierra el proceso que ocupa un puerto: SIGTERM y espera a que lo libere
    #[command(
        after_help = "Salida: 0 el puerto queda libre · 1 sigue ocupado, sin permiso o cancelado · 2 uso incorrecto · 3 error interno"
    )]
    Kill(KillArgs),
}

#[derive(Args, Debug)]
pub struct KillArgs {
    /// Puerto a liberar (1-65535)
    #[arg(value_parser = clap::value_parser!(u16).range(1..=65535))]
    pub port: u16,
    /// No pregunta antes de cerrar (para scripts)
    #[arg(short, long)]
    pub yes: bool,
    /// Si no responde a SIGTERM en 5 s, lo termina con SIGKILL
    #[arg(short, long)]
    pub force: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_rechaza_puerto_0() {
        assert!(Cli::try_parse_from(["nobusy", "0"]).is_err());
    }

    #[test]
    fn cli_acepta_puerto_o_json() {
        let c = Cli::try_parse_from(["nobusy", "3000"]).unwrap();
        assert_eq!(c.port, Some(3000));
        assert!(!c.json);
        let c = Cli::try_parse_from(["nobusy", "--json"]).unwrap();
        assert_eq!(c.port, None);
        assert!(c.json);
        assert!(Cli::try_parse_from(["nobusy", "65536"]).is_err());
    }

    #[test]
    fn cli_kill() {
        let c = Cli::try_parse_from(["nobusy", "kill", "3000"]).unwrap();
        let Some(Cmd::Kill(k)) = c.cmd else {
            panic!("debía ser kill");
        };
        assert_eq!((k.port, k.yes, k.force), (3000, false, false));
        let c = Cli::try_parse_from(["nobusy", "kill", "-y", "--force", "8080"]).unwrap();
        let Some(Cmd::Kill(k)) = c.cmd else {
            panic!("debía ser kill");
        };
        assert_eq!((k.port, k.yes, k.force), (8080, true, true));
        // `nobusy 3000` sigue siendo la consulta de siempre.
        let c = Cli::try_parse_from(["nobusy", "3000"]).unwrap();
        assert!(c.cmd.is_none());
        assert_eq!(c.port, Some(3000));
        for args in [
            &["nobusy", "kill"][..],
            &["nobusy", "kill", "0"],
            &["nobusy", "kill", "3000", "--json"],
            &["nobusy", "--json", "kill", "3000"],
        ] {
            assert!(Cli::try_parse_from(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn cli_rechaza_puerto_y_json() {
        for args in [["nobusy", "3000", "--json"], ["nobusy", "--json", "3000"]] {
            assert!(Cli::try_parse_from(args).is_err(), "{args:?}");
        }
    }
}

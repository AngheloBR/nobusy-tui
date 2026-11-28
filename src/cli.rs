//! Argumentos de línea de comandos.

use clap::Parser;

use crate::APP_NAME;

#[derive(Parser, Debug)]
#[command(
    name = APP_NAME,
    version,
    about = "Ve qué proceso tiene cada puerto en escucha y ciérralo con seguridad",
    after_help = "Ejemplos:\n  nobusy                       abre la interfaz interactiva\n  nobusy 3000                  dice si el puerto 3000 está libre (sale 0) u ocupado (sale 1)\n  nobusy 3000 && npm run dev   arranca solo si el puerto está libre\n  nobusy --json | jq           lista todos los puertos en JSON"
)]
pub struct Cli {
    /// Puerto a consultar (1-65535)
    #[arg(value_parser = clap::value_parser!(u16).range(1..=65535))]
    pub port: Option<u16>,
    /// Imprime todos los puertos en escucha como JSON y sale
    #[arg(long, conflicts_with = "port")]
    pub json: bool,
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
    fn cli_rechaza_puerto_y_json() {
        for args in [["nobusy", "3000", "--json"], ["nobusy", "--json", "3000"]] {
            assert!(Cli::try_parse_from(args).is_err(), "{args:?}");
        }
    }
}

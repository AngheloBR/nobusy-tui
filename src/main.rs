#[allow(dead_code)] // se usa a partir de la Task 7
mod model;
#[allow(dead_code, unused_imports)] // se usa a partir de la Task 7
mod net;
#[allow(dead_code, unused_imports)] // se usa a partir de la Task 7
mod proc;
#[allow(dead_code)] // se usa a partir de la Task 7
mod services;
#[cfg(test)]
mod testdir;

/// Nombre único del programa: rutas, título y textos derivan de aquí.
/// Debe coincidir con `[[bin]] name` en `Cargo.toml` (lo comprueba un test).
pub const APP_NAME: &str = "nobusy";

fn main() {
    println!("{APP_NAME}");
}

#[cfg(test)]
mod tests {
    #[test]
    fn app_name_coincide_con_binario() {
        assert_eq!(super::APP_NAME, env!("CARGO_BIN_NAME"));
    }
}

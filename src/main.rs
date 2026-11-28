// `allow(dead_code)`: TestDir aún no lo usa ningún test; se quita al primer uso.
#[cfg(test)]
#[allow(dead_code)]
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

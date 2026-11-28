//! Lectura de los sockets del kernel desde `/proc/net/*` y su alcance.

mod parse;
mod scope;

pub use parse::{Proto, Socket, parse_table, read_all};
pub use scope::{Scope, scope};

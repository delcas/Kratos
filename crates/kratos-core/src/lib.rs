//! Núcleo de Kratos: todo lo que lee o cambia en Windows vive aquí.
//! La ventana y el servicio usan esta misma biblioteca.

pub mod conocidos;
pub mod db;
pub mod etw;
pub mod firma;
pub mod ia;
pub mod inicio;
pub mod motor;
pub mod procesos;
pub mod puertos;
pub mod reglas;
pub mod servicios;
pub mod util;

pub const NOMBRE_SERVICIO: &str = "KratosServicio";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

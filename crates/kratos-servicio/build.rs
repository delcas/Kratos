fn main() {
    println!("cargo:rerun-if-changed=../../recursos/kratos.ico");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("../../recursos/kratos.ico").set("ProductName", "Kratos").set("FileDescription", "Servicio de Kratos").set_language(0x240A);
    if let Err(e) = r.compile() {
        // Sin esto el programa saldría sin ícono ni permisos correctos. Desde Linux solo se avisa.
        if cfg!(windows) {
            panic!("No se pudieron incrustar los recursos: {e}");
        }
        println!("cargo:warning=No se pudieron incrustar los recursos: {e}");
    }
}

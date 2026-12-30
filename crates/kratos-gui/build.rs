fn main() {
    println!("cargo:rerun-if-changed=../../recursos/kratos.ico");
    println!("cargo:rerun-if-changed=kratos.manifest");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("../../recursos/kratos.ico").set("ProductName", "Kratos").set("FileDescription", "Kratos").set_language(0x240A);
    r.set_manifest_file("kratos.manifest");
    if let Err(e) = r.compile() {
        // Sin esto el programa saldría sin ícono ni permisos correctos. Desde Linux solo se avisa.
        if cfg!(windows) {
            panic!("No se pudieron incrustar los recursos: {e}");
        }
        println!("cargo:warning=No se pudieron incrustar los recursos: {e}");
    }
}

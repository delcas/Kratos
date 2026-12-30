use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, LUID};
use windows::Win32::Security::*;
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// HANDLE que se cierra solo.
pub struct Asa(pub HANDLE);
impl Drop for Asa {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

pub fn desde_ancho(b: &[u16]) -> String {
    let n = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    String::from_utf16_lossy(&b[..n])
}

pub fn desde_pcwstr(p: PCWSTR) -> String {
    if p.is_null() {
        String::new()
    } else {
        unsafe { p.to_string().unwrap_or_default() }
    }
}

/// FILETIME (100 ns desde 1601) a milisegundos Unix. Cero si no hay fecha.
pub fn filetime_ms(f: FILETIME) -> i64 {
    let t = ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
    if t == 0 {
        0
    } else {
        (t / 10_000) as i64 - 11_644_473_600_000
    }
}

pub fn ahora_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn fecha_local(ms: i64) -> String {
    match chrono::DateTime::from_timestamp_millis(ms) {
        Some(d) if ms > 0 => d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string(),
        _ => "—".into(),
    }
}

pub fn bytes(n: u64) -> String {
    let u = ["B", "KB", "MB", "GB", "TB"];
    let (mut v, mut i) = (n as f64, 0);
    while v >= 1024.0 && i < 4 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", u[i])
    }
}

pub fn expandir(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let h = HSTRING::from(s);
    unsafe {
        let n = ExpandEnvironmentStringsW(&h, None);
        if n == 0 {
            return s.to_string();
        }
        let mut b = vec![0u16; n as usize];
        ExpandEnvironmentStringsW(&h, Some(&mut b));
        desde_ancho(&b)
    }
}

pub fn dir_windows() -> String {
    let mut b = [0u16; 260];
    let n = unsafe { windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW(Some(&mut b)) };
    if n == 0 {
        r"C:\Windows".into()
    } else {
        desde_ancho(&b)
    }
}

/// Ruta absoluta de una herramienta de System32, para no depender del PATH.
pub fn system32(exe: &str) -> PathBuf {
    Path::new(&dir_windows()).join("System32").join(exe)
}

pub fn esta_en_windows(ruta: &str) -> bool {
    let base = format!("{}\\", dir_windows().to_lowercase());
    ruta.to_lowercase().starts_with(&base)
}

/// Saca la ruta del ejecutable de una línea de comando del registro o de un servicio.
pub fn exe_de_comando(cmd: &str) -> String {
    let mut c = expandir(cmd.trim());
    if let Some(r) = c.strip_prefix(r"\??\") {
        c = r.to_string();
    }
    let min = c.to_lowercase();
    if min.starts_with(r"\systemroot\") {
        c = format!("{}{}", dir_windows(), &c[r"\SystemRoot".len()..]);
    } else if min.starts_with(r"system32\") {
        c = format!(r"{}\{}", dir_windows(), c);
    }
    if let Some(r) = c.strip_prefix('"') {
        return r.split('"').next().unwrap_or("").to_string();
    }
    // Sin comillas: hasta la primera extensión ejecutable seguida de espacio o fin.
    let min = c.to_ascii_lowercase();
    for ext in [".exe", ".sys", ".dll", ".cmd", ".bat", ".vbs", ".lnk", ".com"] {
        let mut desde = 0;
        while let Some(i) = min[desde..].find(ext) {
            let fin = desde + i + ext.len();
            if matches!(min.as_bytes().get(fin), None | Some(b' ') | Some(b',') | Some(b'\t')) {
                return c[..fin].to_string();
            }
            desde = fin;
        }
    }
    c.split_whitespace().next().unwrap_or("").to_string()
}

pub fn nombre_archivo(ruta: &str) -> String {
    ruta.rsplit(['\\', '/']).next().unwrap_or(ruta).to_string()
}

/// Quita el nombre del usuario de una ruta antes de mandarla a cualquier parte.
pub fn sin_usuario(ruta: &str) -> String {
    let min = ruta.to_ascii_lowercase();
    if let Some(i) = min.find(r"\users\") {
        let ini = i + r"\users\".len();
        let resto = &ruta[ini..];
        let fin = resto.find('\\').unwrap_or(resto.len());
        if !resto[..fin].eq_ignore_ascii_case("public") {
            return format!("{}<usuario>{}", &ruta[..ini], &resto[fin..]);
        }
    }
    ruta.to_string()
}

/// Limpia un texto antes de mandarlo a una IA: sin usuario en las rutas y sin SID,
/// el identificador de la cuenta que algunas tareas llevan en el nombre.
pub fn para_ia(t: &str) -> String {
    let mut r = String::new();
    for l in t.lines() {
        let l = sin_usuario(l);
        let mut resto = l.as_str();
        while let Some(i) = [resto.find("S-1-5-21-"), resto.find("S-1-12-1-")].into_iter().flatten().min() {
            r += &resto[..i];
            r += "<SID>";
            let cola = &resto[i + 1..];
            resto = &cola[cola.find(|c: char| !c.is_ascii_digit() && c != '-').unwrap_or(cola.len())..];
        }
        r += resto;
        r.push('\n');
    }
    r
}

/// Carpeta Documentos real, que OneDrive suele mover de lugar.
pub fn dir_documentos() -> Result<PathBuf> {
    let clave = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders";
    if let Some(d) = crate::inicio::leer_texto(windows::Win32::System::Registry::HKEY_CURRENT_USER, clave, "Personal") {
        let d = PathBuf::from(expandir(&d));
        if d.is_dir() {
            return Ok(d);
        }
    }
    let d = PathBuf::from(std::env::var("USERPROFILE")?).join("Documents");
    std::fs::create_dir_all(&d)?;
    Ok(d)
}

/// Permiso que Windows da a los administradores para ver procesos de otros usuarios.
pub fn activar_privilegio_debug() -> bool {
    unsafe {
        let mut t = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut t).is_err() {
            return false;
        }
        let t = Asa(t);
        let mut luid = LUID::default();
        if LookupPrivilegeValueW(None, SE_DEBUG_NAME, &mut luid).is_err() {
            return false;
        }
        let tp = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }] };
        AdjustTokenPrivileges(t.0, false, Some(&tp), 0, None, None).is_ok() && windows::Win32::Foundation::GetLastError().is_ok()
    }
}

pub fn ejecutar_oculto(exe: &Path, args: &[&str]) -> Result<String> {
    use std::os::windows::process::CommandExt;
    let mut c = Command::new(exe);
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    for a in args {
        c.raw_arg(a);
    }
    let s = c.output().with_context(|| format!("No se pudo ejecutar {}", exe.display()))?;
    let txt = format!("{}{}", String::from_utf8_lossy(&s.stdout), String::from_utf8_lossy(&s.stderr));
    if !s.status.success() {
        bail!("{} respondió: {}", nombre_archivo(&exe.to_string_lossy()), txt.trim());
    }
    Ok(txt)
}

pub fn dir_datos() -> PathBuf {
    PathBuf::from(std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into())).join("Kratos")
}

/// Crea la carpeta de datos y deja entrar solo a SYSTEM y a los administradores:
/// el historial de red es privado y las reglas las obedece un servicio con permisos altos.
pub fn preparar_dir_datos() -> Result<PathBuf> {
    use std::os::windows::fs::MetadataExt;
    let d = dir_datos();
    if let Ok(m) = std::fs::symlink_metadata(&d) {
        if m.file_attributes() & 0x400 != 0 {
            bail!("{} es un enlace a otra carpeta. Bórralo antes de usar Kratos.", d.display());
        }
    }
    std::fs::create_dir_all(&d)?;
    let q = format!("\"{}\"", d.display());
    let ic = system32("icacls.exe");
    // SID en vez de nombres: funcionan en Windows en cualquier idioma.
    ejecutar_oculto(&ic, &[&q, "/setowner", "*S-1-5-32-544", "/T", "/C", "/Q"])?;
    ejecutar_oculto(&ic, &[&q, "/inheritance:r", "/grant:r", "*S-1-5-18:(OI)(CI)F", "*S-1-5-32-544:(OI)(CI)F", "/Q"])?;
    // Lo que ya hubiera adentro pasa a heredar esos mismos permisos. Con la carpeta vacía falla, y no importa.
    let _ = ejecutar_oculto(&ic, &[&format!("\"{}\\*\"", d.display()), "/reset", "/T", "/C", "/Q"]);
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extrae_ejecutable() {
        assert_eq!(exe_de_comando(r#""C:\Program Files\Adobe\Acrotray.exe" -x"#), r"C:\Program Files\Adobe\Acrotray.exe");
        assert_eq!(exe_de_comando(r"C:\Program Files\A B\c.exe /s"), r"C:\Program Files\A B\c.exe");
        assert_eq!(exe_de_comando(r"C:\mi.exe.d\real.exe -k"), r"C:\mi.exe.d\real.exe");
        assert!(exe_de_comando(r"\SystemRoot\System32\drivers\tcpip.sys").to_lowercase().ends_with(r"windows\system32\drivers\tcpip.sys"));
        assert!(exe_de_comando(r"system32\drivers\a.sys").contains(":\\"));
    }
    #[test]
    fn oculta_usuario() {
        assert_eq!(sin_usuario(r"C:\Users\Pepe\AppData\x.exe"), r"C:\Users\<usuario>\AppData\x.exe");
        assert_eq!(sin_usuario(r"C:\Windows\x.exe"), r"C:\Windows\x.exe");
    }
    #[test]
    fn limpia_para_ia() {
        let t = "Nombre: OneDrive Task-S-1-5-21-111-222-333-1001 x\nArchivo: C:\\Users\\Pepe\\a.exe";
        assert_eq!(para_ia(t), "Nombre: OneDrive Task-<SID> x\nArchivo: C:\\Users\\<usuario>\\a.exe\n");
    }
    #[test]
    fn formatos() {
        assert_eq!(bytes(1536), "1.5 KB");
        assert_eq!(filetime_ms(FILETIME { dwLowDateTime: 0xD53E8000, dwHighDateTime: 0x019DB1DE }), 0);
    }
}

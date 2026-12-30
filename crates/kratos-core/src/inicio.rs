//! Todo lo que se abre solo: registro, carpeta Inicio y tareas programadas.
use crate::util::*;
use anyhow::{bail, Context, Result};
use windows::core::{Interface, BSTR, HSTRING, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Variant::VARIANT;

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Origen {
    Registro,
    RegistroUnaVez,
    Carpeta,
    Tarea,
}
impl Origen {
    pub fn texto(self) -> &'static str {
        match self {
            Self::Registro => "Registro",
            Self::RegistroUnaVez => "Registro (una sola vez)",
            Self::Carpeta => "Carpeta Inicio",
            Self::Tarea => "Tarea programada",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entrada {
    pub origen: Origen,
    pub nombre: String,
    pub comando: String,
    pub archivo: String,
    pub activa: bool,
    pub cuando: String,
    /// Identificador para las reglas: "HKLM|clave|nombre", "HKU\SID|clave|nombre" o ruta de la tarea.
    pub id: String,
    pub de_microsoft: bool,
}

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const APROB: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

struct Clave(HKEY);
impl Drop for Clave {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn abrir(raiz: HKEY, sub: &str, acc: REG_SAM_FLAGS) -> Option<Clave> {
    let mut h = HKEY::default();
    unsafe { RegOpenKeyExW(raiz, &HSTRING::from(sub), None, acc | KEY_WOW64_64KEY, &mut h) }.is_ok().then(|| Clave(h))
}

fn valores(raiz: HKEY, sub: &str) -> Vec<(String, u32, Vec<u8>)> {
    let Some(k) = abrir(raiz, sub, KEY_READ) else { return vec![] };
    let mut v = vec![];
    for i in 0.. {
        let mut nom = vec![0u16; 16384];
        let mut n = nom.len() as u32;
        let mut dat = vec![0u8; 65536];
        let mut m = dat.len() as u32;
        let mut tipo = 0u32;
        let r = unsafe {
            RegEnumValueW(k.0, i, Some(PWSTR(nom.as_mut_ptr())), &mut n, None, Some(&mut tipo), Some(dat.as_mut_ptr()), Some(&mut m))
        };
        if r == ERROR_MORE_DATA {
            continue;
        }
        if r.is_err() {
            break;
        }
        dat.truncate(m as usize);
        v.push((String::from_utf16_lossy(&nom[..n as usize]), tipo, dat));
    }
    v
}

fn texto(d: &[u8]) -> String {
    desde_ancho(&d.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
}

pub fn leer_bytes(raiz: HKEY, sub: &str, nombre: &str) -> Option<Vec<u8>> {
    let k = abrir(raiz, sub, KEY_READ)?;
    let h = HSTRING::from(nombre);
    let mut n = 0u32;
    unsafe {
        RegQueryValueExW(k.0, &h, None, None, None, Some(&mut n)).ok().ok()?;
        let mut b = vec![0u8; n as usize + 2];
        RegQueryValueExW(k.0, &h, None, None, Some(b.as_mut_ptr()), Some(&mut n)).ok().ok()?;
        b.truncate(n as usize);
        Some(b)
    }
}
pub fn leer_texto(raiz: HKEY, sub: &str, nombre: &str) -> Option<String> {
    leer_bytes(raiz, sub, nombre).map(|b| texto(&b))
}

/// Usuarios con sesión abierta (SID de cuentas reales, sin las ramas _Classes).
fn sids() -> Vec<String> {
    let mut v = vec![];
    for i in 0.. {
        let mut b = [0u16; 256];
        let mut n = 256;
        if unsafe { RegEnumKeyExW(HKEY_USERS, i, Some(PWSTR(b.as_mut_ptr())), &mut n, None, None, None, None) }.is_err() {
            break;
        }
        let s = desde_ancho(&b);
        if (s.starts_with("S-1-5-21-") || s.starts_with("S-1-12-1-")) && !s.ends_with("_Classes") {
            v.push(s);
        }
    }
    v
}

/// (raíz, prefijo de la subclave) a partir de "HKLM" o "HKU\SID".
fn raiz_de(r: &str) -> Result<(HKEY, String)> {
    if r == "HKLM" {
        return Ok((HKEY_LOCAL_MACHINE, String::new()));
    }
    if let Some(s) = r.strip_prefix(r"HKU\") {
        if s.starts_with("S-1-") && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Ok((HKEY_USERS, format!(r"{s}\")));
        }
    }
    bail!("Ubicación del registro no reconocida")
}

/// Windows guarda en StartupApproved si una entrada está permitida: número par, sí; impar, no.
/// Es el mismo mecanismo del Administrador de tareas, así que el cambio se ve también allá.
fn aprobada(b: Option<&Vec<u8>>) -> bool {
    b.and_then(|b| b.first()).is_none_or(|x| x & 1 == 0)
}

pub fn listar() -> Result<Vec<Entrada>> {
    let mut v = vec![];
    let mut raices = vec![("HKLM".to_string(), "Todos los usuarios")];
    raices.extend(sids().into_iter().map(|s| (format!(r"HKU\{s}"), "Tu usuario")));
    for (r, quien) in &raices {
        let (h, pre) = raiz_de(r)?;
        for (sub, apr) in [(RUN, "Run"), (RUN32, "Run32")] {
            for (nombre, _, d) in valores(h, &format!("{pre}{sub}")) {
                let cmd = texto(&d);
                if nombre.is_empty() && cmd.is_empty() {
                    continue;
                }
                let a = leer_bytes(h, &format!(r"{pre}{APROB}\{apr}"), &nombre);
                v.push(Entrada {
                    origen: Origen::Registro,
                    archivo: exe_de_comando(&cmd),
                    comando: cmd,
                    activa: aprobada(a.as_ref()),
                    cuando: format!("Al iniciar sesión, {}", quien.to_lowercase()),
                    id: format!("{r}|{apr}|{nombre}"),
                    nombre,
                    de_microsoft: false,
                });
            }
        }
        for sub in [r"Software\Microsoft\Windows\CurrentVersion\RunOnce", r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\RunOnce"]
        {
            for (nombre, _, d) in valores(h, &format!("{pre}{sub}")) {
                let cmd = texto(&d);
                v.push(Entrada {
                    origen: Origen::RegistroUnaVez,
                    archivo: exe_de_comando(&cmd),
                    comando: cmd,
                    activa: true,
                    cuando: "Solo la próxima vez".into(),
                    id: String::new(),
                    nombre,
                    de_microsoft: false,
                });
            }
        }
        let carpeta = if r == "HKLM" {
            leer_texto(HKEY_LOCAL_MACHINE, r"Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders", "Common Startup")
        } else {
            leer_texto(h, &format!(r"{pre}Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders"), "Startup")
        };
        for e in carpeta.and_then(|c| std::fs::read_dir(c).ok()).into_iter().flatten().flatten() {
            let nombre = e.file_name().to_string_lossy().into_owned();
            if nombre.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let ruta = e.path().to_string_lossy().into_owned();
            let a = leer_bytes(h, &format!(r"{pre}{APROB}\StartupFolder"), &nombre);
            v.push(Entrada {
                origen: Origen::Carpeta,
                archivo: ruta.clone(),
                comando: ruta,
                activa: aprobada(a.as_ref()),
                cuando: format!("Al iniciar sesión, {}", quien.to_lowercase()),
                id: format!("{r}|StartupFolder|{nombre}"),
                nombre,
                de_microsoft: false,
            });
        }
    }
    if let Ok(mut t) = tareas() {
        v.append(&mut t);
    }
    Ok(v)
}

fn partes(id: &str) -> Result<(HKEY, String, String)> {
    let mut p = id.splitn(3, '|');
    let (Some(r), Some(a), Some(n)) = (p.next(), p.next(), p.next()) else { bail!("Entrada de inicio no válida") };
    if !["Run", "Run32", "StartupFolder"].contains(&a) {
        bail!("Entrada de inicio no válida");
    }
    let (h, pre) = raiz_de(r)?;
    Ok((h, format!(r"{pre}{APROB}\{a}"), n.to_string()))
}

pub fn aprobacion(id: &str) -> Result<Option<Vec<u8>>> {
    let (h, sub, n) = partes(id)?;
    Ok(leer_bytes(h, &sub, &n))
}
pub fn esta_permitida(id: &str) -> Result<bool> {
    Ok(aprobada(aprobacion(id)?.as_ref()))
}

pub fn poner_aprobacion(id: &str, valor: Option<&[u8]>) -> Result<()> {
    let (h, sub, n) = partes(id)?;
    let nombre = HSTRING::from(n);
    unsafe {
        let mut k = HKEY::default();
        RegCreateKeyExW(h, &HSTRING::from(sub), None, None, REG_OPTION_NON_VOLATILE, KEY_SET_VALUE | KEY_WOW64_64KEY, None, &mut k, None)
            .ok()
            .context("No se pudo abrir la lista de inicio de Windows")?;
        let k = Clave(k);
        match valor {
            Some(b) => RegSetValueExW(k.0, &nombre, None, REG_BINARY, Some(b)).ok()?,
            None => {
                let r = RegDeleteValueW(k.0, &nombre);
                if r != ERROR_FILE_NOT_FOUND {
                    r.ok()?;
                }
            }
        }
    }
    Ok(())
}
pub fn negar(id: &str) -> Result<()> {
    poner_aprobacion(id, Some(&[3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]))
}

// ---- Tareas programadas ----

pub fn iniciar_com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

fn servicio_tareas() -> Result<ITaskService> {
    iniciar_com();
    unsafe {
        let s: ITaskService =
            CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER).context("No se pudo abrir el programador de tareas")?;
        let v = VARIANT::default();
        s.Connect(&v, &v, &v, &v)?;
        Ok(s)
    }
}

pub fn tareas() -> Result<Vec<Entrada>> {
    let s = servicio_tareas()?;
    let mut v = vec![];
    unsafe {
        recorrer(&s.GetFolder(&BSTR::from("\\"))?, &mut v, 0);
    }
    Ok(v)
}

unsafe fn recorrer(f: &ITaskFolder, v: &mut Vec<Entrada>, nivel: u32) {
    if nivel > 12 {
        return;
    }
    if let Ok(l) = f.GetTasks(TASK_ENUM_HIDDEN.0) {
        for i in 1..=l.Count().unwrap_or(0) {
            if let Some(e) = l.get_Item(&VARIANT::from(i)).ok().and_then(|t| tarea(&t)) {
                v.push(e);
            }
        }
    }
    if let Ok(l) = f.GetFolders(0) {
        for i in 1..=l.Count().unwrap_or(0) {
            if let Ok(h) = l.get_Item(&VARIANT::from(i)) {
                recorrer(&h, v, nivel + 1);
            }
        }
    }
}

unsafe fn tarea(t: &IRegisteredTask) -> Option<Entrada> {
    let ruta = t.Path().ok()?.to_string();
    let mut cmd = String::new();
    let mut cuando = vec![];
    if let Ok(d) = t.Definition() {
        if let Ok(ac) = d.Actions() {
            let mut n = 0;
            let _ = ac.Count(&mut n);
            for i in 1..=n {
                let Ok(a) = ac.get_Item(i) else { continue };
                if let Ok(x) = a.cast::<IExecAction>() {
                    let (mut p, mut g) = (BSTR::new(), BSTR::new());
                    let _ = x.Path(&mut p);
                    let _ = x.Arguments(&mut g);
                    let p = p.to_string();
                    let p = if p.contains(' ') && !p.starts_with('"') { format!("\"{p}\"") } else { p };
                    if !cmd.is_empty() {
                        cmd.push_str("  +  ");
                    }
                    cmd.push_str(format!("{p} {g}").trim());
                } else if cmd.is_empty() {
                    cmd = "Componente interno (COM)".into();
                }
            }
        }
        if let Ok(tr) = d.Triggers() {
            let mut n = 0;
            let _ = tr.Count(&mut n);
            for i in 1..=n {
                let Ok(x) = tr.get_Item(i) else { continue };
                let mut ty = TASK_TRIGGER_TYPE2::default();
                if x.Type(&mut ty).is_err() {
                    continue;
                }
                let s = match ty {
                    TASK_TRIGGER_LOGON => "al iniciar sesión",
                    TASK_TRIGGER_BOOT => "al encender",
                    TASK_TRIGGER_DAILY => "cada día",
                    TASK_TRIGGER_WEEKLY => "cada semana",
                    TASK_TRIGGER_TIME => "a una hora fija",
                    TASK_TRIGGER_IDLE => "cuando no usas el PC",
                    TASK_TRIGGER_EVENT => "cuando ocurre un evento",
                    TASK_TRIGGER_MONTHLY | TASK_TRIGGER_MONTHLYDOW => "cada mes",
                    _ => "otro disparador",
                };
                if !cuando.contains(&s) {
                    cuando.push(s);
                }
            }
        }
    }
    let archivo = if cmd.starts_with("Componente") { String::new() } else { exe_de_comando(&cmd) };
    let mut c = if cuando.is_empty() { "a pedido".to_string() } else { cuando.join(", ") };
    c[..1].make_ascii_uppercase();
    Some(Entrada {
        origen: Origen::Tarea,
        nombre: t.Name().ok()?.to_string(),
        archivo,
        comando: cmd,
        activa: t.Enabled().ok()?.as_bool(),
        cuando: c,
        de_microsoft: ruta.to_lowercase().starts_with(r"\microsoft\"),
        id: ruta,
    })
}

pub fn tarea_activa(ruta: &str) -> Result<bool> {
    unsafe { Ok(servicio_tareas()?.GetFolder(&BSTR::from("\\"))?.GetTask(&BSTR::from(ruta))?.Enabled()?.as_bool()) }
}
pub fn cambiar_tarea(ruta: &str, activa: bool) -> Result<()> {
    if !activa && ruta.to_lowercase().starts_with(r"\microsoft\windows\") {
        bail!("Es una tarea de Windows. Kratos la muestra, pero no la desactiva.");
    }
    unsafe {
        servicio_tareas()?
            .GetFolder(&BSTR::from("\\"))?
            .GetTask(&BSTR::from(ruta))?
            .SetEnabled(if activa { VARIANT_TRUE } else { VARIANT_FALSE })
            .context("Windows no permitió cambiar la tarea")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn negar_y_restaurar() {
        let id = "HKLM|Run|KratosPrueba";
        assert!(esta_permitida(id).unwrap());
        negar(id).unwrap();
        assert!(!esta_permitida(id).unwrap());
        poner_aprobacion(id, None).unwrap();
        assert!(esta_permitida(id).unwrap());
        assert!(partes("HKLM|Otro|x").is_err());
        assert!(partes(r"HKU\..\x|Run|x").is_err());
        assert!(cambiar_tarea(r"\Microsoft\Windows\Defrag\ScheduledDefrag", false).is_err());
    }
}

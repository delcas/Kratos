use crate::firma::{EstadoFirma, Firma};
use crate::util::*;
use anyhow::{bail, Context, Result};
use std::collections::{HashMap, HashSet};
use windows::core::PWSTR;
use windows::Wdk::System::Threading::{NtQueryInformationProcess, PROCESSINFOCLASS};
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::*;

#[derive(Clone, Debug, Default)]
pub struct Proceso {
    pub pid: u32,
    pub padre: u32,
    pub nombre: String,
    /// La da el kernel, no el propio proceso: un programa no puede falsearla cambiando su memoria.
    pub ruta: Option<String>,
    pub comando: String,
    pub usuario: String,
    pub creado_ms: i64,
    pub memoria: u64,
    pub hilos: u32,
    pub cpu: f32,
    pub critico: bool,
    pub protegido: Option<&'static str>,
    pub servicios: Vec<String>,
}

fn abrir(pid: u32) -> Option<Asa> {
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok().map(Asa) }
}

fn ruta_de(h: HANDLE) -> Option<String> {
    let mut b = vec![0u16; 32768];
    let mut n = b.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).ok()?;
    }
    Some(String::from_utf16_lossy(&b[..n as usize]))
}

/// (creación en ms, tiempo de CPU en unidades de 100 ns, ya terminó)
fn tiempos(h: HANDLE) -> Option<(i64, u64, bool)> {
    let (mut c, mut e, mut k, mut u) = Default::default();
    unsafe {
        GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u).ok()?;
    }
    let q = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
    Some((filetime_ms(c), q(k) + q(u), q(e) != 0))
}

pub fn identidad(pid: u32) -> Option<(String, i64)> {
    let h = abrir(pid)?;
    Some((ruta_de(h.0)?, tiempos(h.0)?.0))
}

fn usuario_de(h: HANDLE, cache: &mut HashMap<Vec<u8>, String>) -> Option<String> {
    unsafe {
        let mut t = HANDLE::default();
        OpenProcessToken(h, TOKEN_QUERY, &mut t).ok()?;
        let t = Asa(t);
        let mut n = 0;
        let _ = GetTokenInformation(t.0, TokenUser, None, 0, &mut n);
        if n == 0 {
            return None;
        }
        let mut b = vec![0u64; (n as usize).div_ceil(8)];
        GetTokenInformation(t.0, TokenUser, Some(b.as_mut_ptr().cast()), n, &mut n).ok()?;
        let sid = (*(b.as_ptr() as *const TOKEN_USER)).User.Sid;
        let clave = std::slice::from_raw_parts(sid.0 as *const u8, GetLengthSid(sid) as usize).to_vec();
        if let Some(u) = cache.get(&clave) {
            return Some(u.clone());
        }
        let (mut nom, mut dom) = ([0u16; 256], [0u16; 256]);
        let (mut a, mut d, mut uso) = (256u32, 256u32, SID_NAME_USE::default());
        LookupAccountSidW(None, sid, Some(PWSTR(nom.as_mut_ptr())), &mut a, Some(PWSTR(dom.as_mut_ptr())), &mut d, &mut uso).ok()?;
        let u = format!("{}\\{}", desde_ancho(&dom), desde_ancho(&nom));
        cache.insert(clave, u.clone());
        Some(u)
    }
}

fn comando_de(h: HANDLE) -> Option<String> {
    unsafe {
        let mut n = 0u32;
        let clase = PROCESSINFOCLASS(60); // ProcessCommandLineInformation
        let _ = NtQueryInformationProcess(h, clase, std::ptr::null_mut(), 0, &mut n);
        if !(16..=1 << 20).contains(&n) {
            return None;
        }
        let mut b = vec![0u64; (n as usize).div_ceil(8)];
        if NtQueryInformationProcess(h, clase, b.as_mut_ptr().cast(), n, &mut n).is_err() {
            return None;
        }
        let us = &*(b.as_ptr() as *const UNICODE_STRING);
        if us.Buffer.is_null() {
            return None;
        }
        // El texto debe quedar dentro del búfer que pedimos.
        let (ini, fin) = (b.as_ptr() as usize, b.as_ptr() as usize + b.len() * 8);
        let p = us.Buffer.0 as usize;
        if p < ini || p + us.Length as usize > fin {
            return None;
        }
        Some(String::from_utf16_lossy(std::slice::from_raw_parts(us.Buffer.0, us.Length as usize / 2)))
    }
}

/// Windows marca así los procesos que causan pantallazo azul al cerrarse.
fn critico(h: HANDLE) -> Option<bool> {
    let (mut v, mut n) = (0u32, 0u32);
    let r = unsafe { NtQueryInformationProcess(h, PROCESSINFOCLASS(29), (&mut v as *mut u32).cast(), 4, &mut n) };
    // Solo el emulador de pruebas desconoce esta pregunta; en Windows siempre existe.
    if r == STATUS_INVALID_INFO_CLASS || r == STATUS_NOT_IMPLEMENTED {
        return Some(false);
    }
    r.is_ok().then_some(v != 0)
}

fn proteccion_de(h: HANDLE) -> Option<&'static str> {
    let mut v = 0u8;
    let mut n = 0u32;
    let r = unsafe { NtQueryInformationProcess(h, PROCESSINFOCLASS(61), (&mut v as *mut u8).cast(), 1, &mut n) };
    if r.is_err() {
        return None;
    }
    match (v & 7, v >> 4) {
        (0, _) => None,
        (_, 3) => Some("Antivirus"),
        (_, 4) => Some("Credenciales de Windows"),
        (_, 5..=7) => Some("Sistema Windows"),
        _ => Some("Protegido"),
    }
}

#[derive(Default)]
pub struct Lector {
    cpu_prev: HashMap<(u32, i64), u64>,
    cuando: Option<std::time::Instant>,
    usuarios: HashMap<Vec<u8>, String>,
}

impl Lector {
    pub fn leer(&mut self, servicios_por_pid: &HashMap<u32, Vec<String>>) -> Result<Vec<Proceso>> {
        let nucleos = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64;
        let ahora = std::time::Instant::now();
        let paso = self.cuando.map(|c| ahora.duration_since(c).as_secs_f64()).unwrap_or(0.0);
        self.cuando = Some(ahora);
        let mut cpu_nueva = HashMap::new();
        let mut v = Vec::with_capacity(300);
        for (pid, padre, hilos, nombre) in lista_toolhelp()? {
            let mut p = Proceso { pid, padre, hilos, nombre, ..Default::default() };
            if let Some(s) = servicios_por_pid.get(&pid) {
                p.servicios = s.clone();
            }
            if pid == 0 {
                p.nombre = "Tiempo libre del procesador".into();
                p.critico = true;
                v.push(p);
                continue;
            }
            if pid == 4 {
                p.critico = true;
            }
            if let Some(h) = abrir(pid) {
                p.ruta = ruta_de(h.0);
                p.usuario = usuario_de(h.0, &mut self.usuarios).unwrap_or_default();
                p.comando = comando_de(h.0).unwrap_or_default();
                p.protegido = proteccion_de(h.0);
                if critico(h.0) == Some(true) {
                    p.critico = true;
                }
                let mut m = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
                if unsafe { GetProcessMemoryInfo(h.0, &mut m, m.cb) }.is_ok() {
                    p.memoria = m.WorkingSetSize as u64;
                }
                if let Some((creado, cpu, _)) = tiempos(h.0) {
                    p.creado_ms = creado;
                    if let (Some(antes), true) = (self.cpu_prev.get(&(pid, creado)), paso > 0.2) {
                        p.cpu = (cpu.saturating_sub(*antes) as f64 / 1e7 / paso / nucleos * 100.0) as f32;
                    }
                    cpu_nueva.insert((pid, creado), cpu);
                }
            }
            v.push(p);
        }
        self.cpu_prev = cpu_nueva;
        Ok(v)
    }
}

pub fn lista_toolhelp() -> Result<Vec<(u32, u32, u32, String)>> {
    unsafe {
        let s = Asa(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?);
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut v = vec![];
        let mut ok = Process32FirstW(s.0, &mut e).is_ok();
        while ok {
            v.push((e.th32ProcessID, e.th32ParentProcessID, e.cntThreads, desde_ancho(&e.szExeFile)));
            ok = Process32NextW(s.0, &mut e).is_ok();
        }
        Ok(v)
    }
}

#[derive(Clone, Debug)]
pub struct Oculto {
    pub pid: u32,
    pub ruta: Option<String>,
}

/// Compara la lista oficial con una pregunta directa al kernel, PID por PID.
/// Un proceso que responde pero no sale en la lista es sospechoso.
pub fn buscar_ocultos() -> Result<Vec<Oculto>> {
    let lista = || -> Result<HashSet<u32>> { Ok(lista_toolhelp()?.into_iter().map(|p| p.0).collect()) };
    let antes = lista()?;
    let mut cand = vec![];
    for pid in (8..=131_072u32).step_by(4) {
        if antes.contains(&pid) {
            continue;
        }
        let existe = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
            Ok(h) => {
                let h = Asa(h);
                tiempos(h.0).map(|t| !t.2).unwrap_or(true)
            }
            Err(e) => e.code() == ERROR_ACCESS_DENIED.to_hresult(),
        };
        if existe {
            cand.push(pid);
        }
    }
    // Los que acaban de nacer o morir no cuentan: se revisa otra vez.
    std::thread::sleep(std::time::Duration::from_millis(700));
    let despues = lista()?;
    Ok(cand
        .into_iter()
        .filter(|p| !despues.contains(p))
        .filter_map(|pid| match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
            Ok(h) => {
                let h = Asa(h);
                (!tiempos(h.0)?.2).then(|| Oculto { pid, ruta: ruta_de(h.0) })
            }
            Err(e) => (e.code() == ERROR_ACCESS_DENIED.to_hresult()).then_some(Oculto { pid, ruta: None }),
        })
        .collect())
}

/// Detiene un proceso solo si sigue siendo el mismo que se vio en pantalla.
pub fn detener(pid: u32, creado_ms: i64) -> Result<()> {
    if pid <= 4 {
        bail!("Ese proceso es Windows mismo. No se puede detener.");
    }
    if pid == std::process::id() {
        bail!("Ese proceso es Kratos.");
    }
    unsafe {
        let h = Asa(OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid)
            .context("Windows no dio permiso. Puede estar protegido o ya haberse cerrado")?);
        let (c, _, fin) = tiempos(h.0).context("No se pudo identificar el proceso")?;
        if fin {
            bail!("El proceso ya se había cerrado.");
        }
        if c != creado_ms {
            bail!("El número de proceso ahora lo usa otro programa. Actualiza la lista.");
        }
        if critico(h.0).context("No se pudo confirmar si es crítico, así que no se detuvo")? {
            bail!("Es un proceso crítico: si se detiene, Windows muestra pantallazo azul.");
        }
        TerminateProcess(h.0, 1).context("Windows no permitió detenerlo")?;
        if WaitForSingleObject(h.0, 3000) != WAIT_OBJECT_0 {
            bail!("Se pidió detenerlo, pero sigue cerrándose.");
        }
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Nivel {
    Normal,
    Revisar,
    Alerta,
}

/// Nombres que el malware suele imitar. Los verdaderos viven en la carpeta de Windows.
const IMITADOS: &[&str] = &[
    "svchost.exe",
    "csrss.exe",
    "lsass.exe",
    "services.exe",
    "smss.exe",
    "wininit.exe",
    "winlogon.exe",
    "spoolsv.exe",
    "taskhostw.exe",
    "dwm.exe",
    "conhost.exe",
    "explorer.exe",
    "runtimebroker.exe",
    "sihost.exe",
    "fontdrvhost.exe",
    "dllhost.exe",
    "ctfmon.exe",
    "rundll32.exe",
];

pub fn evaluar(nombre: &str, ruta: Option<&str>, firma: Option<&Firma>) -> (Nivel, Vec<String>) {
    let mut n = Nivel::Normal;
    let mut notas = vec![];
    let mut nota = |niv: Nivel, t: &str| {
        if niv > n {
            n = niv;
        }
        notas.push(t.to_string());
    };
    if let Some(r) = ruta {
        let min = r.to_lowercase();
        if IMITADOS.contains(&nombre.to_lowercase().as_str()) && !esta_en_windows(r) {
            nota(Nivel::Alerta, "Usa el nombre de un proceso de Windows, pero no está en la carpeta de Windows.");
        }
        if min.contains(r"\temp\") || min.contains(r"\downloads\") || min.contains(r"\$recycle.bin\") {
            nota(Nivel::Revisar, "Se ejecuta desde una carpeta temporal o de descargas.");
        }
        match firma.map(|f| f.estado) {
            Some(EstadoFirma::Alterada) => {
                nota(Nivel::Alerta, "La firma digital no coincide: el archivo fue modificado después de firmarse.")
            }
            Some(EstadoFirma::SinFirma) => nota(Nivel::Revisar, "No tiene firma digital, así que no se puede confirmar quién lo hizo."),
            Some(EstadoFirma::NoConfiable) => nota(Nivel::Revisar, "Está firmado, pero Windows no confía en esa firma."),
            _ => {}
        }
    }
    (n, notas)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detecta_imitador() {
        assert_eq!(evaluar("svchost.exe", Some(r"C:\Users\a\svchost.exe"), None).0, Nivel::Alerta);
        let real = format!(r"{}\System32\svchost.exe", dir_windows());
        assert_eq!(evaluar("svchost.exe", Some(&real), None).0, Nivel::Normal);
    }
    #[test]
    fn lee_este_proceso() {
        let v = Lector::default().leer(&HashMap::new()).unwrap();
        let yo = v.iter().find(|p| p.pid == std::process::id()).unwrap();
        assert!(yo.ruta.as_ref().unwrap().to_lowercase().ends_with(".exe"));
        assert!(yo.creado_ms > 1_600_000_000_000);
    }
    #[test]
    fn no_detiene_si_cambio_o_es_kratos() {
        assert!(detener(std::process::id(), 0).is_err());
        assert!(detener(4, 0).is_err());
        let mut h = std::process::Command::new(system32("cmd.exe"))
            .arg("/k")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let (_, creado) = identidad(h.id()).unwrap();
        assert!(detener(h.id(), creado + 5).unwrap_err().to_string().contains("otro programa"));
        assert!(h.try_wait().unwrap().is_none());
        let _ = h.kill();
    }
}

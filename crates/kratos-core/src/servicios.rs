use crate::util::*;
use anyhow::{bail, Context, Result};
use std::collections::HashMap;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Services::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Arranque {
    Automatico,
    AutomaticoRetrasado,
    Manual,
    Deshabilitado,
    Sistema,
    Desconocido,
}
impl Arranque {
    pub fn texto(self) -> &'static str {
        match self {
            Self::Automatico => "Automático",
            Self::AutomaticoRetrasado => "Automático retrasado",
            Self::Manual => "Manual",
            Self::Deshabilitado => "Deshabilitado",
            Self::Sistema => "Con el sistema",
            Self::Desconocido => "Desconocido",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Servicio {
    pub nombre: String,
    pub titulo: String,
    pub descripcion: String,
    pub corriendo: bool,
    pub pid: u32,
    pub arranque: Arranque,
    pub cuenta: String,
    pub comando: String,
    /// Archivo que hace el trabajo. En los servicios de svchost es una DLL.
    pub archivo: String,
    pub es_driver: bool,
    pub esencial: bool,
}

/// Sin estos, Windows no arranca, se queda sin red o pierde protección.
const ESENCIALES: &[&str] = &[
    "rpcss",
    "dcomlaunch",
    "rpceptmapper",
    "lsm",
    "samss",
    "plugplay",
    "power",
    "brokerinfrastructure",
    "systemeventsbroker",
    "coremessagingregistrar",
    "eventlog",
    "profsvc",
    "usermanager",
    "gpsvc",
    "winmgmt",
    "bfe",
    "mpssvc",
    "windefend",
    "wdnissvc",
    "sense",
    "mdcoresvc",
    "wscsvc",
    "securityhealthservice",
    "cryptsvc",
    "trustedinstaller",
    "schedule",
    "dhcp",
    "dnscache",
    "nsi",
    "netman",
    "nlasvc",
    "netprofm",
    "staterepository",
    "appxsvc",
    "clipsvc",
    "keyiso",
    "vaultsvc",
    "themes",
    "audiosrv",
    "audioendpointbuilder",
    "wcmsvc",
    "wlansvc",
    "sppsvc",
    "msiserver",
    "lanmanworkstation",
    "timebrokersvc",
    "textinputmanagementservice",
    "displayenhancementservice",
    "kratosservicio",
];

pub fn es_esencial(nombre: &str) -> bool {
    let n = nombre.to_lowercase();
    let base = n.rsplit_once('_').filter(|(_, s)| s.len() >= 4 && s.bytes().all(|b| b.is_ascii_hexdigit())).map(|x| x.0).unwrap_or(&n);
    ESENCIALES.contains(&base)
}

struct Sc(SC_HANDLE);
impl Drop for Sc {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseServiceHandle(self.0);
        }
    }
}

fn gestor(acceso: u32) -> Result<Sc> {
    Ok(Sc(unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), acceso) }.context("No se pudo abrir el administrador de servicios")?))
}

fn enumerar(m: &Sc, tipo: ENUM_SERVICE_TYPE) -> Result<Vec<(String, String, SERVICE_STATUS_PROCESS)>> {
    let mut v = vec![];
    let mut buf = vec![0u64; 32768];
    let mut sigue = 0u32;
    loop {
        let (mut falta, mut n) = (0u32, 0u32);
        let bytes = unsafe { std::slice::from_raw_parts_mut(buf.as_mut_ptr() as *mut u8, buf.len() * 8) };
        let r = unsafe {
            EnumServicesStatusExW(
                m.0,
                SC_ENUM_PROCESS_INFO,
                tipo,
                SERVICE_STATE_ALL,
                Some(bytes),
                &mut falta,
                &mut n,
                Some(&mut sigue),
                PCWSTR::null(),
            )
        };
        let mas = match &r {
            Ok(_) => false,
            Err(e) if e.code() == ERROR_MORE_DATA.to_hresult() => true,
            Err(e) => bail!("No se pudieron listar los servicios: {e}"),
        };
        let lista = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW, n as usize) };
        for s in lista {
            v.push((desde_pcwstr(PCWSTR(s.lpServiceName.0)), desde_pcwstr(PCWSTR(s.lpDisplayName.0)), s.ServiceStatusProcess));
        }
        if !mas {
            return Ok(v);
        }
        if n == 0 {
            buf = vec![0u64; falta as usize / 8 + 1024];
        }
    }
}

pub fn por_pid() -> HashMap<u32, Vec<String>> {
    let mut m: HashMap<u32, Vec<String>> = HashMap::new();
    if let Ok(g) = gestor(SC_MANAGER_ENUMERATE_SERVICE) {
        for (n, _, s) in enumerar(&g, SERVICE_WIN32).unwrap_or_default() {
            if s.dwProcessId != 0 {
                m.entry(s.dwProcessId).or_default().push(n);
            }
        }
    }
    m
}

pub fn listar() -> Result<Vec<Servicio>> {
    let g = gestor(SC_MANAGER_ENUMERATE_SERVICE)?;
    let mut v = vec![];
    for (tipo, es_driver) in [(SERVICE_WIN32, false), (SERVICE_DRIVER, true)] {
        for (nombre, titulo, st) in enumerar(&g, tipo)? {
            let mut s = Servicio {
                esencial: es_esencial(&nombre),
                titulo,
                descripcion: String::new(),
                corriendo: st.dwCurrentState == SERVICE_RUNNING,
                pid: st.dwProcessId,
                arranque: Arranque::Desconocido,
                cuenta: String::new(),
                comando: String::new(),
                archivo: String::new(),
                es_driver,
                nombre,
            };
            if let Ok(h) = unsafe { OpenServiceW(g.0, &HSTRING::from(&s.nombre), SERVICE_QUERY_CONFIG) } {
                let h = Sc(h);
                if let Some((arr, cuenta, cmd)) = config(&h) {
                    s.arranque = arr;
                    s.cuenta = cuenta;
                    s.comando = cmd;
                }
                s.descripcion = descripcion(&h).unwrap_or_default();
            }
            s.archivo = exe_de_comando(&s.comando);
            if nombre_archivo(&s.archivo).eq_ignore_ascii_case("svchost.exe") {
                if let Some(d) = dll_de(&s.nombre) {
                    s.archivo = d;
                }
            }
            v.push(s);
        }
    }
    Ok(v)
}

fn dll_de(nombre: &str) -> Option<String> {
    let base = nombre.rsplit_once('_').map(|x| x.0);
    for n in std::iter::once(nombre).chain(base) {
        for sub in [r"\Parameters", ""] {
            let k = format!(r"SYSTEM\CurrentControlSet\Services\{n}{sub}");
            if let Some(d) = crate::inicio::leer_texto(windows::Win32::System::Registry::HKEY_LOCAL_MACHINE, &k, "ServiceDll") {
                return Some(expandir(&d));
            }
        }
    }
    None
}

fn config(h: &Sc) -> Option<(Arranque, String, String)> {
    unsafe {
        let mut n = 0;
        let _ = QueryServiceConfigW(h.0, None, 0, &mut n);
        if n == 0 {
            return None;
        }
        let mut b = vec![0u64; (n as usize).div_ceil(8)];
        let p = b.as_mut_ptr() as *mut QUERY_SERVICE_CONFIGW;
        QueryServiceConfigW(h.0, Some(p), n, &mut n).ok()?;
        let c = &*p;
        let a = match c.dwStartType {
            SERVICE_AUTO_START => {
                let mut d = [0u8; 4];
                let mut m = 0;
                let r = QueryServiceConfig2W(h.0, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, Some(&mut d), &mut m);
                if r.is_ok() && d[0] != 0 {
                    Arranque::AutomaticoRetrasado
                } else {
                    Arranque::Automatico
                }
            }
            SERVICE_DEMAND_START => Arranque::Manual,
            SERVICE_DISABLED => Arranque::Deshabilitado,
            SERVICE_BOOT_START | SERVICE_SYSTEM_START => Arranque::Sistema,
            _ => Arranque::Desconocido,
        };
        Some((a, desde_pcwstr(PCWSTR(c.lpServiceStartName.0)), desde_pcwstr(PCWSTR(c.lpBinaryPathName.0))))
    }
}

fn descripcion(h: &Sc) -> Option<String> {
    unsafe {
        let mut n = 0;
        let _ = QueryServiceConfig2W(h.0, SERVICE_CONFIG_DESCRIPTION, None, &mut n);
        if n == 0 {
            return None;
        }
        let mut b = vec![0u64; (n as usize).div_ceil(8)];
        let s = std::slice::from_raw_parts_mut(b.as_mut_ptr() as *mut u8, b.len() * 8);
        QueryServiceConfig2W(h.0, SERVICE_CONFIG_DESCRIPTION, Some(s), &mut n).ok()?;
        Some(desde_pcwstr(PCWSTR((*(b.as_ptr() as *const SERVICE_DESCRIPTIONW)).lpDescription.0)))
    }
}

fn abrir(nombre: &str, acceso: u32) -> Result<Sc> {
    let g = gestor(SC_MANAGER_CONNECT)?;
    Ok(Sc(unsafe { OpenServiceW(g.0, &HSTRING::from(nombre), acceso) }.with_context(|| format!("No se pudo abrir el servicio {nombre}"))?))
}

pub fn estado(nombre: &str) -> Result<(Arranque, bool)> {
    let h = abrir(nombre, SERVICE_QUERY_CONFIG | SERVICE_QUERY_STATUS)?;
    let mut st = SERVICE_STATUS::default();
    unsafe {
        QueryServiceStatus(h.0, &mut st)?;
    }
    Ok((config(&h).context("No se pudo leer el servicio")?.0, st.dwCurrentState != SERVICE_STOPPED))
}

fn negar_esencial(nombre: &str) -> Result<()> {
    if es_esencial(nombre) {
        bail!("{nombre} es esencial para Windows o para tu protección. Kratos no lo toca.");
    }
    let h = abrir(nombre, SERVICE_QUERY_STATUS)?;
    let mut st = SERVICE_STATUS::default();
    unsafe {
        QueryServiceStatus(h.0, &mut st)?;
    }
    if st.dwServiceType.0 & SERVICE_DRIVER.0 != 0 {
        bail!("{nombre} es un driver. Desactivarlo puede impedir que Windows arranque.");
    }
    Ok(())
}

pub fn detener(nombre: &str) -> Result<()> {
    negar_esencial(nombre)?;
    let h = abrir(nombre, SERVICE_STOP | SERVICE_QUERY_STATUS)?;
    let mut st = SERVICE_STATUS::default();
    unsafe {
        QueryServiceStatus(h.0, &mut st)?;
        if st.dwCurrentState == SERVICE_STOPPED {
            return Ok(());
        }
        ControlService(h.0, SERVICE_CONTROL_STOP, &mut st)
            .context("El servicio no aceptó detenerse. Puede tener otros que dependen de él")?;
        for _ in 0..40 {
            QueryServiceStatus(h.0, &mut st)?;
            if st.dwCurrentState == SERVICE_STOPPED {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    }
    bail!("Se pidió detener {nombre}, pero no terminó en 10 segundos.")
}

pub fn iniciar(nombre: &str) -> Result<()> {
    let h = abrir(nombre, SERVICE_START)?;
    unsafe { StartServiceW(h.0, None).context("El servicio no quiso iniciar") }
}

pub fn cambiar_arranque(nombre: &str, a: Arranque) -> Result<()> {
    if a == Arranque::Deshabilitado {
        negar_esencial(nombre)?;
    }
    let t = match a {
        Arranque::Automatico | Arranque::AutomaticoRetrasado => SERVICE_AUTO_START,
        Arranque::Manual => SERVICE_DEMAND_START,
        Arranque::Deshabilitado => SERVICE_DISABLED,
        _ => bail!("Kratos no usa ese tipo de arranque"),
    };
    let h = abrir(nombre, SERVICE_CHANGE_CONFIG)?;
    unsafe {
        ChangeServiceConfigW(
            h.0,
            ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
            t,
            SERVICE_ERROR(SERVICE_NO_CHANGE),
            PCWSTR::null(),
            PCWSTR::null(),
            None,
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
        )
        .context("Windows no permitió cambiar el servicio")?;
        if a == Arranque::AutomaticoRetrasado {
            let i = SERVICE_DELAYED_AUTO_START_INFO { fDelayedAutostart: true.into() };
            ChangeServiceConfig2W(h.0, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, Some(&i as *const _ as *const _))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn esenciales() {
        assert!(es_esencial("RpcSs"));
        assert!(es_esencial("WinDefend"));
        assert!(es_esencial("TextInputManagementService_1a2b3c"));
        assert!(!es_esencial("AdobeARMservice"));
        assert!(detener("RpcSs").is_err());
    }
}

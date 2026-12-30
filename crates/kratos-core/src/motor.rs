//! Lo que corre de fondo: anota la red y mantiene los bloqueos.
//! Lo usa el servicio; si no está instalado, lo usa la ventana mientras esté abierta.
use crate::db::{ClaveFlujo, Cuenta, Db};
use crate::etw::{Evento, Sesion};
use crate::{procesos, reglas, servicios, util::*};
use anyhow::Result;
use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Networking::WinSock::*;

pub const DIAS_HISTORIAL: i64 = 30;

pub fn ips_locales() -> HashSet<IpAddr> {
    let mut v = HashSet::new();
    let mut n = 32768u32;
    for _ in 0..4 {
        let mut b = vec![0u64; (n as usize).div_ceil(8)];
        let p = b.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
        let r = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC.0 as u32,
                GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER,
                None,
                Some(p),
                &mut n,
            )
        };
        if r == 111 {
            continue;
        }
        if r != 0 {
            break;
        }
        let mut a = p;
        while let Some(x) = unsafe { a.as_ref() } {
            let mut u = x.FirstUnicastAddress;
            while let Some(y) = unsafe { u.as_ref() } {
                let s = y.Address.lpSockaddr;
                unsafe {
                    match (*s).sa_family {
                        AF_INET => {
                            v.insert(IpAddr::V4((*(s as *const SOCKADDR_IN)).sin_addr.S_un.S_addr.to_ne_bytes().into()));
                        }
                        AF_INET6 => {
                            v.insert(IpAddr::V6((*(s as *const SOCKADDR_IN6)).sin6_addr.u.Byte.into()));
                        }
                        _ => {}
                    }
                }
                u = y.Next;
            }
            a = x.Next;
        }
        break;
    }
    v
}

/// Decide cuál extremo es el otro equipo, sin confiar en el orden en que lo reporte Windows.
fn remoto(a: (IpAddr, u16), b: (IpAddr, u16), locales: &HashSet<IpAddr>) -> (IpAddr, u16) {
    let mio = |x: &IpAddr| x.is_loopback() || x.is_unspecified() || locales.contains(x);
    if mio(&a.0) && !mio(&b.0) {
        b
    } else {
        a
    }
}

struct Quien {
    app: String,
    creado: i64,
    visto: Instant,
}

#[derive(Default)]
struct Identificador {
    pids: HashMap<u32, Quien>,
    servicios: HashMap<u32, Vec<String>>,
}
impl Identificador {
    fn de(&mut self, pid: u32) -> (String, String) {
        let app = match self.pids.get(&pid) {
            Some(q) if q.visto.elapsed() < Duration::from_secs(10) => q.app.clone(),
            previo => {
                // Un PID puede pasar a otro programa: se confirma cada 10 segundos.
                let (app, creado) = match procesos::identidad(pid) {
                    Some((r, c)) => (r, c),
                    None if pid == 0 || pid == 4 => ("Sistema (kernel de Windows)".to_string(), 0),
                    None => match previo {
                        Some(q) => (q.app.clone(), q.creado),
                        None => ("Programa que ya se cerró".to_string(), 0),
                    },
                };
                self.pids.insert(pid, Quien { app: app.clone(), creado, visto: Instant::now() });
                app
            }
        };
        let serv = if nombre_archivo(&app).eq_ignore_ascii_case("svchost.exe") {
            self.servicios.get(&pid).map(|v| v.join(", ")).unwrap_or_default()
        } else {
            String::new()
        };
        (app, serv)
    }
}

/// Corre hasta que `parar` sea verdadero.
pub fn correr(parar: Arc<AtomicBool>, quien: &str) -> Result<()> {
    activar_privilegio_debug();
    let mut db = Db::abrir()?;
    db.depurar(DIAS_HISTORIAL)?;
    db.anotar(&format!("Kratos empezó a vigilar ({quien})"));

    let p2 = parar.clone();
    let guardian = std::thread::spawn(move || {
        let Ok(db) = Db::abrir_rapido() else { return };
        let mut i = 0u32;
        while !p2.load(Ordering::Relaxed) {
            let _ = reglas::vigilar(&db, i.is_multiple_of(20));
            i = i.wrapping_add(1);
            for _ in 0..6 {
                if p2.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    });

    let mut sesion = None;
    let mut acum: HashMap<ClaveFlujo, Cuenta> = HashMap::new();
    let mut nombres: HashMap<IpAddr, String> = HashMap::new();
    let mut id = Identificador { servicios: servicios::por_pid(), ..Default::default() };
    let mut locales = ips_locales();
    let (mut t_guardar, mut t_info, mut t_dia) = (Instant::now(), Instant::now(), Instant::now());
    let mut t_intento: Option<Instant> = None;

    while !parar.load(Ordering::Relaxed) {
        if sesion.is_none() && t_intento.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) {
            t_intento = Some(Instant::now());
            match Sesion::iniciar() {
                Ok(s) => {
                    db.poner("red_error", "");
                    sesion = Some(s);
                }
                Err(e) => db.poner("red_error", &e.to_string()),
            }
        }
        match sesion.as_ref().map(|s| s.1.recv_timeout(Duration::from_millis(500))) {
            Some(Ok(Evento::Dns { nombre, ips })) => {
                if nombres.len() > 50_000 {
                    nombres.clear();
                }
                for i in ips {
                    nombres.insert(i, nombre.clone());
                }
            }
            Some(Ok(Evento::Datos { pid, bytes, a, b, udp, enviado })) => {
                let (ip, puerto) = remoto(a, b, &locales);
                let (app, servicio) = id.de(pid);
                let t = ahora_ms();
                let local = ip.is_loopback() || locales.contains(&ip);
                let k = ClaveFlujo { minuto: t / 60_000, app, servicio, udp, ip: ip.to_string(), puerto: if local { 0 } else { puerto } };
                let c = acum.entry(k).or_insert_with(|| Cuenta {
                    primero: t,
                    host: if local { "Este equipo".into() } else { nombres.get(&ip).cloned().unwrap_or_default() },
                    ..Default::default()
                });
                if enviado {
                    c.enviado += bytes as u64
                } else {
                    c.recibido += bytes as u64
                }
                c.ultimo = t;
            }
            Some(Err(RecvTimeoutError::Disconnected)) => sesion = None,
            Some(Err(RecvTimeoutError::Timeout)) => {}
            None => std::thread::sleep(Duration::from_millis(500)),
        }
        if t_guardar.elapsed() > Duration::from_secs(3) {
            t_guardar = Instant::now();
            guardar(&mut db, &mut acum);
            db.poner("latido", &ahora_ms().to_string());
        }
        if t_info.elapsed() > Duration::from_secs(20) {
            t_info = Instant::now();
            locales = ips_locales();
            id.servicios = servicios::por_pid();
            id.pids.retain(|_, q| q.visto.elapsed() < Duration::from_secs(300));
        }
        if t_dia.elapsed() > Duration::from_secs(21_600) {
            t_dia = Instant::now();
            let _ = db.depurar(DIAS_HISTORIAL);
        }
    }
    guardar(&mut db, &mut acum);
    drop(sesion);
    let _ = guardian.join();
    Ok(())
}

fn guardar(db: &mut Db, acum: &mut HashMap<ClaveFlujo, Cuenta>) {
    if acum.is_empty() {
        return;
    }
    let v: Vec<_> = acum.drain().collect();
    if db.sumar(&v).is_err() {
        // Base ocupada: se reintenta en la próxima vuelta, con un tope para no llenar la memoria.
        if v.len() < 100_000 {
            acum.extend(v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn elige_remoto() {
        let l: HashSet<IpAddr> = ["192.168.1.5".parse().unwrap()].into();
        let (yo, el) = (("192.168.1.5".parse().unwrap(), 5000), ("8.8.8.8".parse().unwrap(), 443));
        assert_eq!(remoto(yo, el, &l), el);
        assert_eq!(remoto(el, yo, &l), el);
    }
    #[test]
    fn hay_ips() {
        assert!(ips_locales().iter().any(|i| i.is_loopback()));
    }
}

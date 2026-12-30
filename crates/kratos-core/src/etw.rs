//! Tráfico de red por proceso, tal como lo reporta el kernel de Windows (ETW).
//! No necesita driver: Windows ya mide esto y lo entrega a un administrador.
use anyhow::{bail, Result};
use std::ffi::c_void;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use windows::core::{GUID, HSTRING, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Diagnostics::Etw::*;

const RED_KERNEL: GUID = GUID::from_u128(0x7dd42a49_5329_4832_8dfd_43d979153a88);
const DNS_CLIENTE: GUID = GUID::from_u128(0x1c95126e_7eea_49a9_a3fe_a378b03ddb4d);
const SESION: &str = "KratosRed";

#[derive(Clone, Debug, PartialEq)]
pub enum Evento {
    Datos { pid: u32, bytes: u32, a: (IpAddr, u16), b: (IpAddr, u16), udp: bool, enviado: bool },
    Dns { nombre: String, ips: Vec<IpAddr> },
}

/// Los datos vienen así: pid, tamaño, destino, origen, puerto destino, puerto origen (puertos en orden de red).
pub fn leer_red(id: u16, d: &[u8]) -> Option<Evento> {
    let (v6, udp, enviado) = match id {
        10 => (false, false, true),
        11 => (false, false, false),
        26 => (true, false, true),
        27 => (true, false, false),
        42 => (false, true, true),
        43 => (false, true, false),
        58 => (true, true, true),
        59 => (true, true, false),
        _ => return None,
    };
    let u32a = |i: usize| Some(u32::from_le_bytes(d.get(i..i + 4)?.try_into().ok()?));
    let n = if v6 { 16 } else { 4 };
    let ip = |i: usize| -> Option<IpAddr> {
        let s = d.get(i..i + n)?;
        Some(if v6 {
            let x = Ipv6Addr::from(<[u8; 16]>::try_from(s).ok()?);
            x.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(IpAddr::V6(x))
        } else {
            IpAddr::V4(Ipv4Addr::from(<[u8; 4]>::try_from(s).ok()?))
        })
    };
    let p = |i: usize| Some(u16::from_be_bytes(d.get(i..i + 2)?.try_into().ok()?));
    let pp = 8 + 2 * n;
    Some(Evento::Datos { pid: u32a(0)?, bytes: u32a(4)?, a: (ip(8)?, p(pp)?), b: (ip(8 + n)?, p(pp + 2)?), udp, enviado })
}

/// Evento 3008 del cliente DNS: nombre, tipo, opciones, estado y resultados separados por punto y coma.
pub fn leer_dns(id: u16, d: &[u8]) -> Option<Evento> {
    if id != 3008 {
        return None;
    }
    let texto = |i: usize| -> Option<(String, usize)> {
        let mut v = vec![];
        let mut i = i;
        loop {
            let c = u16::from_le_bytes(d.get(i..i + 2)?.try_into().ok()?);
            i += 2;
            if c == 0 {
                return Some((String::from_utf16_lossy(&v), i));
            }
            v.push(c);
        }
    };
    let (nombre, i) = texto(0)?;
    let (res, _) = texto(i + 4 + 8 + 4)?;
    let ips: Vec<IpAddr> = res
        .split(';')
        .filter_map(|s| s.trim().parse::<IpAddr>().ok())
        .map(|x| match x {
            IpAddr::V6(y) => y.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(x),
            _ => x,
        })
        .collect();
    (!ips.is_empty() && !nombre.is_empty()).then_some(Evento::Dns { nombre, ips })
}

struct Ctx {
    tx: SyncSender<Evento>,
}

unsafe extern "system" fn al_llegar(r: *mut EVENT_RECORD) {
    let r = &*r;
    if r.UserContext.is_null() || r.UserData.is_null() {
        return;
    }
    let ctx = &*(r.UserContext as *const Ctx);
    let d = std::slice::from_raw_parts(r.UserData as *const u8, r.UserDataLength as usize);
    let id = r.EventHeader.EventDescriptor.Id;
    let e = match r.EventHeader.ProviderId {
        RED_KERNEL => leer_red(id, d),
        DNS_CLIENTE => leer_dns(id, d),
        _ => None,
    };
    if let Some(e) = e {
        let _ = ctx.tx.try_send(e);
    }
}

/// Propiedades de sesión con el espacio para el nombre justo detrás, como exige la API.
#[repr(C)]
struct Props {
    p: EVENT_TRACE_PROPERTIES,
    nombre: [u16; 128],
}
fn props() -> Box<Props> {
    let mut b: Box<Props> = Box::new(unsafe { std::mem::zeroed() });
    b.p.Wnode.BufferSize = size_of::<Props>() as u32;
    b.p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    b.p.Wnode.ClientContext = 1;
    b.p.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    b.p.BufferSize = 128;
    b.p.MinimumBuffers = 16;
    b.p.MaximumBuffers = 128;
    b.p.FlushTimer = 1;
    b.p.LoggerNameOffset = std::mem::offset_of!(Props, nombre) as u32;
    b
}

pub struct Sesion {
    control: CONTROLTRACE_HANDLE,
    lectura: PROCESSTRACE_HANDLE,
    hilo: Option<std::thread::JoinHandle<()>>,
}

fn parar_por_nombre() {
    let mut p = props();
    unsafe {
        let _ = ControlTraceW(CONTROLTRACE_HANDLE::default(), &HSTRING::from(SESION), &mut p.p, EVENT_TRACE_CONTROL_STOP);
    }
}

impl Sesion {
    pub fn iniciar() -> Result<(Self, Receiver<Evento>)> {
        parar_por_nombre(); // por si quedó abierta de un cierre brusco
        let (tx, rx) = sync_channel(65_536);
        unsafe {
            let mut p = props();
            let mut control = CONTROLTRACE_HANDLE::default();
            let r = StartTraceW(&mut control, &HSTRING::from(SESION), &mut p.p);
            if r == ERROR_ACCESS_DENIED {
                bail!("Para ver la red por proceso hay que abrir Kratos como administrador.");
            }
            if r.is_err() {
                bail!("Windows no dejó iniciar el registro de red (código {})", r.0);
            }
            for (g, claves, obligatorio) in [(RED_KERNEL, 0x30u64, true), (DNS_CLIENTE, 0, false)] {
                let r =
                    EnableTraceEx2(control, &g, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, TRACE_LEVEL_INFORMATION as u8, claves, 0, 0, None);
                if r.is_err() && obligatorio {
                    parar_por_nombre();
                    bail!("Windows no dejó leer la red (código {})", r.0);
                }
            }
            let ctx = Box::into_raw(Box::new(Ctx { tx }));
            let mut nombre: Vec<u16> = SESION.encode_utf16().chain([0]).collect();
            let mut l = EVENT_TRACE_LOGFILEW { LoggerName: PWSTR(nombre.as_mut_ptr()), Context: ctx as *mut c_void, ..Default::default() };
            l.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
            l.Anonymous2.EventRecordCallback = Some(al_llegar);
            let lectura = OpenTraceW(&mut l);
            if lectura.Value == u64::MAX {
                drop(Box::from_raw(ctx));
                parar_por_nombre();
                bail!("Windows no dejó abrir el registro de red");
            }
            let ctx = ctx as usize;
            let hilo = std::thread::spawn(move || {
                let _ = ProcessTrace(&[lectura], None, None);
                drop(Box::from_raw(ctx as *mut Ctx)); // ya nadie llama a al_llegar; cierra el canal
            });
            Ok((Self { control, lectura, hilo: Some(hilo) }, rx))
        }
    }
}

impl Drop for Sesion {
    fn drop(&mut self) {
        unsafe {
            let mut p = props();
            let _ = ControlTraceW(self.control, None, &mut p.p, EVENT_TRACE_CONTROL_STOP);
            let _ = CloseTrace(self.lectura);
        }
        if let Some(h) = self.hilo.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tcp4() {
        let mut d = vec![];
        d.extend(1234u32.to_le_bytes());
        d.extend(500u32.to_le_bytes());
        d.extend([8, 8, 8, 8]);
        d.extend([192, 168, 1, 5]);
        d.extend(443u16.to_be_bytes());
        d.extend(50000u16.to_be_bytes());
        d.extend([0u8; 16]);
        assert_eq!(
            leer_red(10, &d),
            Some(Evento::Datos {
                pid: 1234,
                bytes: 500,
                a: ("8.8.8.8".parse().unwrap(), 443),
                b: ("192.168.1.5".parse().unwrap(), 50000),
                udp: false,
                enviado: true
            })
        );
        assert_eq!(leer_red(10, &d[..15]), None);
        assert_eq!(leer_red(12, &d), None);
    }
    #[test]
    fn udp6() {
        let mut d = vec![];
        d.extend(7u32.to_le_bytes());
        d.extend(60u32.to_le_bytes());
        d.extend("2001:db8::1".parse::<Ipv6Addr>().unwrap().octets());
        d.extend(Ipv6Addr::LOCALHOST.octets());
        d.extend(53u16.to_be_bytes());
        d.extend(9u16.to_be_bytes());
        let Some(Evento::Datos { a, udp, enviado, .. }) = leer_red(59, &d) else { panic!() };
        assert_eq!((a.1, udp, enviado), (53, true, false));
    }
    #[test]
    fn dns() {
        let w = |s: &str| s.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()).collect::<Vec<u8>>();
        let mut d = w("ejemplo.com");
        d.extend([0u8; 16]);
        d.extend(w("type:  5 x.net;::ffff:1.2.3.4;2001:db8::9;"));
        assert_eq!(
            leer_dns(3008, &d),
            Some(Evento::Dns { nombre: "ejemplo.com".into(), ips: vec!["1.2.3.4".parse().unwrap(), "2001:db8::9".parse().unwrap()] })
        );
        assert_eq!(leer_dns(3008, &d[..20]), None);
    }
}

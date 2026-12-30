use anyhow::{bail, Result};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord, Hash)]
pub enum Proto {
    Tcp,
    Udp,
}
impl Proto {
    pub fn texto(self) -> &'static str {
        if self == Self::Tcp {
            "TCP"
        } else {
            "UDP"
        }
    }
}

#[derive(Clone, Debug)]
pub struct Puerto {
    pub proto: Proto,
    pub ip: IpAddr,
    pub puerto: u16,
    pub pid: u32,
}

#[derive(Clone, Debug)]
pub struct Conexion {
    pub local: (IpAddr, u16),
    pub remoto: (IpAddr, u16),
    pub pid: u32,
    pub estado: &'static str,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Riesgo {
    Bajo,
    Medio,
    Alto,
}
impl Riesgo {
    pub fn texto(self) -> &'static str {
        match self {
            Self::Bajo => "Bajo",
            Self::Medio => "Medio",
            Self::Alto => "Alto",
        }
    }
}

/// Puertos que más se atacan cuando quedan expuestos.
fn delicado(p: u16, t: Proto) -> Option<&'static str> {
    use Proto::*;
    Some(match (p, t) {
        (21, Tcp) => "FTP: transfiere archivos sin cifrar.",
        (22, Tcp) => "SSH: control remoto por consola.",
        (23, Tcp) => "Telnet: control remoto sin cifrar. Casi nunca se necesita.",
        (69, Udp) => "TFTP: transfiere archivos sin contraseña.",
        (135, Tcp) => "RPC: Windows lo usa por dentro. No debe verse desde internet.",
        (137, Udp) | (138, Udp) | (139, Tcp) => "NetBIOS: compartir archivos antiguo.",
        (161, Udp) => "SNMP: administración de equipos de red.",
        (445, Tcp) => "SMB: compartir archivos e impresoras. WannaCry entró por aquí.",
        (1433, Tcp) => "Base de datos SQL Server.",
        (1900, Udp) => "UPnP: descubre equipos y puede abrir puertos en el router.",
        (3306, Tcp) => "Base de datos MySQL.",
        (3389, Tcp) | (3389, Udp) => "Escritorio remoto: muy atacado con contraseñas robadas.",
        (5432, Tcp) => "Base de datos PostgreSQL.",
        (5555, Tcp) => "ADB de Android: control total del emulador o teléfono.",
        (5800, Tcp) | (5900, Tcp) => "VNC: control remoto de pantalla.",
        (5985, Tcp) | (5986, Tcp) => "WinRM: administración remota de Windows.",
        (6379, Tcp) => "Base de datos Redis: suele venir sin contraseña.",
        (9200, Tcp) => "Elasticsearch: suele venir sin contraseña.",
        (11211, _) => "Memcached: sin contraseña.",
        (27017, Tcp) => "Base de datos MongoDB.",
        _ => return None,
    })
}

pub fn alcance(ip: IpAddr) -> &'static str {
    if ip.is_loopback() {
        "Solo este equipo"
    } else if ip.is_unspecified() {
        "Toda la red"
    } else {
        "Una red concreta"
    }
}

/// Mide exposición, no culpa: un puerto en alto riesgo puede ser legítimo y estar frenado por el firewall.
pub fn riesgo(p: &Puerto) -> (Riesgo, String) {
    if p.ip.is_loopback() {
        return (Riesgo::Bajo, "Solo acepta conexiones de este mismo equipo.".into());
    }
    match delicado(p.puerto, p.proto) {
        Some(t) => (Riesgo::Alto, t.into()),
        None if p.proto == Proto::Udp => (Riesgo::Bajo, "UDP abierto, normal en programas que usan la red.".into()),
        None if p.puerto >= 49152 => (Riesgo::Bajo, "Puerto temporal que Windows asigna solo.".into()),
        None => (Riesgo::Medio, "Escucha a otros equipos de la red. Confirma que conoces el programa.".into()),
    }
}

fn tabla(f: impl Fn(Option<*mut core::ffi::c_void>, *mut u32) -> u32) -> Result<Vec<u64>> {
    let mut n = 65536u32;
    for _ in 0..6 {
        let mut b = vec![0u64; (n as usize).div_ceil(8) + 512];
        n = (b.len() * 8) as u32;
        match f(Some(b.as_mut_ptr().cast()), &mut n) {
            0 => return Ok(b),
            x if x == ERROR_INSUFFICIENT_BUFFER.0 => continue,
            x => bail!("Windows no entregó la tabla de red (código {x})"),
        }
    }
    bail!("La tabla de red cambia demasiado rápido")
}

unsafe fn filas<T, R>(b: &[u64]) -> &[R] {
    // Todas estas tablas empiezan con un u32 de cantidad y luego las filas alineadas.
    let n = *(b.as_ptr() as *const u32) as usize;
    let ini = size_of::<T>() - size_of::<R>();
    let max = (b.len() * 8 - ini) / size_of::<R>();
    std::slice::from_raw_parts((b.as_ptr() as *const u8).add(ini) as *const R, n.min(max))
}

fn v4(a: u32) -> IpAddr {
    IpAddr::V4(Ipv4Addr::from(a.to_ne_bytes()))
}
fn v6(a: [u8; 16]) -> IpAddr {
    IpAddr::V6(Ipv6Addr::from(a))
}
fn pt(p: u32) -> u16 {
    u16::from_be(p as u16)
}

fn estado(e: u32) -> &'static str {
    match e {
        2 => "Escuchando",
        3 | 4 => "Conectando",
        5 => "Conectado",
        6..=12 => "Cerrando",
        _ => "Cerrada",
    }
}

pub fn leer() -> Result<(Vec<Puerto>, Vec<Conexion>)> {
    let (mut p, mut c) = (vec![], vec![]);
    unsafe {
        let b = tabla(|d, n| GetExtendedTcpTable(d, n, false, AF_INET.0 as u32, TCP_TABLE_OWNER_PID_ALL, 0))?;
        for r in filas::<MIB_TCPTABLE_OWNER_PID, MIB_TCPROW_OWNER_PID>(&b) {
            if r.dwState == 2 {
                p.push(Puerto { proto: Proto::Tcp, ip: v4(r.dwLocalAddr), puerto: pt(r.dwLocalPort), pid: r.dwOwningPid });
            } else {
                c.push(Conexion {
                    local: (v4(r.dwLocalAddr), pt(r.dwLocalPort)),
                    remoto: (v4(r.dwRemoteAddr), pt(r.dwRemotePort)),
                    pid: r.dwOwningPid,
                    estado: estado(r.dwState),
                });
            }
        }
        if let Ok(b) = tabla(|d, n| GetExtendedTcpTable(d, n, false, AF_INET6.0 as u32, TCP_TABLE_OWNER_PID_ALL, 0)) {
            for r in filas::<MIB_TCP6TABLE_OWNER_PID, MIB_TCP6ROW_OWNER_PID>(&b) {
                if r.dwState == 2 {
                    p.push(Puerto { proto: Proto::Tcp, ip: v6(r.ucLocalAddr), puerto: pt(r.dwLocalPort), pid: r.dwOwningPid });
                } else {
                    c.push(Conexion {
                        local: (v6(r.ucLocalAddr), pt(r.dwLocalPort)),
                        remoto: (v6(r.ucRemoteAddr), pt(r.dwRemotePort)),
                        pid: r.dwOwningPid,
                        estado: estado(r.dwState),
                    });
                }
            }
        }
        let b = tabla(|d, n| GetExtendedUdpTable(d, n, false, AF_INET.0 as u32, UDP_TABLE_OWNER_PID, 0))?;
        for r in filas::<MIB_UDPTABLE_OWNER_PID, MIB_UDPROW_OWNER_PID>(&b) {
            p.push(Puerto { proto: Proto::Udp, ip: v4(r.dwLocalAddr), puerto: pt(r.dwLocalPort), pid: r.dwOwningPid });
        }
        if let Ok(b) = tabla(|d, n| GetExtendedUdpTable(d, n, false, AF_INET6.0 as u32, UDP_TABLE_OWNER_PID, 0)) {
            for r in filas::<MIB_UDP6TABLE_OWNER_PID, MIB_UDP6ROW_OWNER_PID>(&b) {
                p.push(Puerto { proto: Proto::Udp, ip: v6(r.ucLocalAddr), puerto: pt(r.dwLocalPort), pid: r.dwOwningPid });
            }
        }
    }
    p.sort_by_key(|x| (x.puerto, x.proto, x.ip, x.pid));
    p.dedup_by_key(|x| (x.puerto, x.proto, x.ip, x.pid));
    Ok((p, c))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ve_un_puerto_propio() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let n = l.local_addr().unwrap().port();
        let cli = std::net::TcpStream::connect(("127.0.0.1", n)).unwrap();
        let (p, c) = leer().unwrap();
        let x = p.iter().find(|x| x.puerto == n && x.proto == Proto::Tcp).expect("puerto");
        // El emulador Wine no informa el dueño; Windows sí.
        assert!(x.pid == std::process::id() || x.pid == 0);
        assert_eq!(riesgo(x).0, Riesgo::Bajo);
        assert!(c.iter().any(|x| x.remoto.1 == n && x.estado == "Conectado"));
        drop(cli);
    }
    #[test]
    fn riesgo_smb() {
        let p = Puerto { proto: Proto::Tcp, ip: "0.0.0.0".parse().unwrap(), puerto: 445, pid: 4 };
        assert_eq!(riesgo(&p).0, Riesgo::Alto);
    }
}

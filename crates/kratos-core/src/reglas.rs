//! Bloqueos que pone la persona. Cada uno guarda cómo estaba antes para poder deshacerlo.
use crate::db::{Db, Regla};
use crate::procesos;
use crate::servicios::{self, Arranque};
use crate::{inicio, util::*};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};

pub const TIPOS: &[(&str, &str)] = &[
    ("servicio", "Servicio deshabilitado"),
    ("inicio", "No se abre al encender"),
    ("tarea", "Tarea desactivada"),
    ("programa", "No puede abrirse"),
    ("red", "Sin salida a la red"),
    ("puerto", "Puerto cerrado a la red"),
];
pub fn titulo(tipo: &str) -> &'static str {
    TIPOS.iter().find(|t| t.0 == tipo).map(|t| t.1).unwrap_or("Bloqueo")
}

fn arr(a: Arranque) -> &'static str {
    match a {
        Arranque::Automatico => "auto",
        Arranque::AutomaticoRetrasado => "retrasado",
        Arranque::Deshabilitado => "no",
        _ => "manual",
    }
}

fn regla_firewall(tipo: &str, objetivo: &str) -> String {
    // El nombre lleva el objetivo para borrar solo la regla de Kratos.
    format!("Kratos {tipo} {}", objetivo.replace(['"', '%'], ""))
}
fn netsh(args: &[&str]) -> Result<String> {
    ejecutar_oculto(&system32("netsh.exe"), &[&["advfirewall", "firewall"], args].concat())
}

fn ruta_segura(r: &str) -> Result<()> {
    if r.len() < 4 || r.as_bytes()[1] != b':' || r.contains(['"', '\n', '\r', '%']) {
        bail!("La ruta no es válida para una regla: {r}");
    }
    Ok(())
}

fn negar_programa_sistema(ruta: &str) -> Result<()> {
    ruta_segura(ruta)?;
    if esta_en_windows(ruta) {
        bail!("Está en la carpeta de Windows. Bloquearlo puede dejar el equipo sin arrancar.");
    }
    if ruta.to_lowercase().contains(r"\windows defender\") || ruta.to_lowercase().contains(r"\microsoft\windows defender\") {
        bail!("Es parte de la protección de Windows.");
    }
    if let Ok(yo) = std::env::current_exe() {
        if yo.parent().is_some_and(|p| {
            ruta.to_lowercase().starts_with(&p.to_string_lossy().to_lowercase())
                && nombre_archivo(ruta).to_lowercase().starts_with("kratos")
        }) {
            bail!("Ese programa es Kratos.");
        }
    }
    Ok(())
}

/// Aplica un bloqueo nuevo. Primero guarda el estado original y después cambia Windows.
pub fn aplicar(db: &Db, tipo: &str, objetivo: &str, etiqueta: &str) -> Result<()> {
    let existia = db.reglas()?.iter().any(|r| r.tipo == tipo && r.objetivo == objetivo);
    let original = match tipo {
        "servicio" => {
            if servicios::es_esencial(objetivo) {
                bail!("{objetivo} es esencial para Windows o para tu protección. Kratos no lo toca.");
            }
            let (a, c) = servicios::estado(objetivo)?;
            json!({ "arranque": arr(a), "corriendo": c })
        }
        "inicio" => json!({ "aprobacion": inicio::aprobacion(objetivo)? }),
        "tarea" => json!({ "activa": inicio::tarea_activa(objetivo)? }),
        "programa" => {
            negar_programa_sistema(objetivo)?;
            json!({})
        }
        "red" => {
            ruta_segura(objetivo)?;
            json!({})
        }
        "puerto" => {
            puerto(objetivo)?;
            json!({})
        }
        _ => bail!("Tipo de bloqueo desconocido"),
    };
    db.guardar_regla(tipo, objetivo, etiqueta, &original.to_string())?;
    if let Err(e) = poner(tipo, objetivo) {
        // Si no quedó nada cambiado, no se deja una regla que el guardián repetiría sin fin.
        if !existia {
            if let Some(r) = db.reglas()?.into_iter().find(|r| r.tipo == tipo && r.objetivo == objetivo) {
                let _ = quitar(&r);
                db.borrar_regla(r.id)?;
            }
        }
        return Err(e);
    }
    db.anotar(&format!("{}: {etiqueta}", titulo(tipo)));
    Ok(())
}

fn puerto(o: &str) -> Result<(&str, u16)> {
    let (p, n) = o.split_once(' ').context("Puerto no válido")?;
    if p != "TCP" && p != "UDP" {
        bail!("Protocolo no válido");
    }
    Ok((p, n.parse()?))
}

fn poner(tipo: &str, objetivo: &str) -> Result<()> {
    match tipo {
        "servicio" => {
            servicios::cambiar_arranque(objetivo, Arranque::Deshabilitado)?;
            // Deshabilitado ya no vuelve al reiniciar, aunque ahora no acepte detenerse.
            let _ = servicios::detener(objetivo);
        }
        "inicio" => inicio::negar(objetivo)?,
        "tarea" => inicio::cambiar_tarea(objetivo, false)?,
        "programa" => {
            cerrar_programa(objetivo)?;
        }
        "red" => {
            let n = format!("name=\"{}\"", regla_firewall(tipo, objetivo));
            let _ = netsh(&["delete", "rule", &n]);
            netsh(&["add", "rule", &n, "dir=out", "action=block", "enable=yes", "profile=any", &format!("program=\"{objetivo}\"")])?;
        }
        "puerto" => {
            let (p, num) = puerto(objetivo)?;
            let n = format!("name=\"{}\"", regla_firewall(tipo, objetivo));
            let _ = netsh(&["delete", "rule", &n]);
            netsh(&[
                "add",
                "rule",
                &n,
                "dir=in",
                "action=block",
                "enable=yes",
                "profile=any",
                &format!("protocol={p}"),
                &format!("localport={num}"),
            ])?;
        }
        _ => {}
    }
    Ok(())
}

/// Cierra todas las copias abiertas de un programa. Devuelve cuántas cerró.
pub fn cerrar_programa(ruta: &str) -> Result<u32> {
    negar_programa_sistema(ruta)?;
    let nombre = nombre_archivo(ruta);
    let mut n = 0;
    for (pid, _, _, nom) in procesos::lista_toolhelp()? {
        if !nom.eq_ignore_ascii_case(&nombre) {
            continue;
        }
        if let Some((r, c)) = procesos::identidad(pid) {
            if r.eq_ignore_ascii_case(ruta) && procesos::detener(pid, c).is_ok() {
                n += 1;
            }
        }
    }
    Ok(n)
}

fn quitar(r: &Regla) -> Result<()> {
    let o: Value = serde_json::from_str(&r.original).unwrap_or_default();
    match r.tipo.as_str() {
        "servicio" => {
            let a = match o["arranque"].as_str() {
                Some("auto") => Arranque::Automatico,
                Some("retrasado") => Arranque::AutomaticoRetrasado,
                Some("no") => Arranque::Deshabilitado,
                _ => Arranque::Manual,
            };
            servicios::cambiar_arranque(&r.objetivo, a)?;
            if o["corriendo"] == true {
                let _ = servicios::iniciar(&r.objetivo);
            }
        }
        "inicio" => {
            let b: Option<Vec<u8>> = serde_json::from_value(o["aprobacion"].clone()).unwrap_or(None);
            inicio::poner_aprobacion(&r.objetivo, b.as_deref())?;
        }
        "tarea" => {
            if o["activa"] == true {
                inicio::cambiar_tarea(&r.objetivo, true)?;
            }
        }
        "red" | "puerto" => {
            let _ = netsh(&["delete", "rule", &format!("name=\"{}\"", regla_firewall(&r.tipo, &r.objetivo))]);
        }
        _ => {}
    }
    Ok(())
}

pub fn deshacer(db: &Db, r: &Regla) -> Result<()> {
    // Se borra antes para que el guardián no la vuelva a aplicar a mitad de camino.
    db.borrar_regla(r.id)?;
    if let Err(e) = quitar(r) {
        db.guardar_regla(&r.tipo, &r.objetivo, &r.etiqueta, &r.original)?;
        return Err(e);
    }
    db.anotar(&format!("Deshecho. {}: {}", titulo(&r.tipo), r.etiqueta));
    Ok(())
}

/// Quita un bloqueo cuyo programa ya no existe (por ejemplo, porque se desinstaló).
pub fn olvidar(db: &Db, r: &Regla) -> Result<()> {
    db.borrar_regla(r.id)?;
    db.anotar(&format!("Olvidado. {}: {}", titulo(&r.tipo), r.etiqueta));
    Ok(())
}

/// Revisa que lo bloqueado siga bloqueado. `todo` incluye servicios, inicio y tareas; si no, solo programas.
pub fn vigilar(db: &Db, todo: bool) -> Result<()> {
    for r in db.reglas()? {
        let volvio = match r.tipo.as_str() {
            "programa" => cerrar_programa(&r.objetivo).unwrap_or(0) > 0,
            "servicio" if todo => matches!(servicios::estado(&r.objetivo), Ok((a, c)) if a != Arranque::Deshabilitado || c),
            "inicio" if todo => inicio::esta_permitida(&r.objetivo).unwrap_or(false),
            "tarea" if todo => inicio::tarea_activa(&r.objetivo).unwrap_or(false),
            _ => false,
        };
        if volvio && (r.tipo == "programa" || poner(&r.tipo, &r.objetivo).is_ok()) {
            // Se anota la primera vez y luego como máximo una vez por hora, para no llenar el registro.
            if ahora_ms() - r.ultima > 3_600_000 {
                db.anotar(&format!("Volvió a activarse y se bloqueó otra vez: {}", r.etiqueta));
            }
            db.contar_regla(r.id);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    #[test]
    fn inicio_vuelve_y_se_deshace() {
        let db = Db::en(Path::new(":memory:")).unwrap();
        let id = "HKLM|Run|KratosPrueba2";
        inicio::poner_aprobacion(id, Some(&[2, 0, 0, 0])).unwrap();
        aplicar(&db, "inicio", id, "Prueba").unwrap();
        assert!(!inicio::esta_permitida(id).unwrap());
        inicio::poner_aprobacion(id, Some(&[2, 0, 0, 0])).unwrap(); // un programa se reactiva solo
        vigilar(&db, true).unwrap();
        assert!(!inicio::esta_permitida(id).unwrap());
        let r = db.reglas().unwrap().remove(0);
        assert_eq!(r.veces, 1);
        deshacer(&db, &r).unwrap();
        assert_eq!(inicio::aprobacion(id).unwrap().unwrap(), vec![2, 0, 0, 0]);
        assert!(db.reglas().unwrap().is_empty());
        inicio::poner_aprobacion(id, None).unwrap();
    }
    #[test]
    fn programa_se_cierra() {
        let dir = std::env::temp_dir().join("kratos_prueba");
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("intruso.exe");
        // Una copia de esta misma prueba, dormida, hace de programa ajeno.
        std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        let lanzar =
            || std::process::Command::new(&exe).args(["dormir_ayudante", "--ignored"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let mut h = lanzar();
        std::thread::sleep(std::time::Duration::from_millis(500));
        let ruta = procesos::identidad(h.id()).unwrap().0;
        let db = Db::en(Path::new(":memory:")).unwrap();
        aplicar(&db, "programa", &ruta, "intruso").unwrap();
        assert!(h.try_wait().unwrap().is_some());
        let mut h = lanzar();
        std::thread::sleep(std::time::Duration::from_millis(500));
        vigilar(&db, false).unwrap();
        assert!(h.try_wait().unwrap().is_some());
        assert_eq!(db.reglas().unwrap()[0].veces, 1);
    }
    #[test]
    #[ignore]
    fn dormir_ayudante() {
        std::thread::sleep(std::time::Duration::from_secs(30));
    }
    #[test]
    fn rechaza_lo_peligroso() {
        let db = Db::en(Path::new(":memory:")).unwrap();
        let sis = system32("svchost.exe").to_string_lossy().into_owned();
        assert!(aplicar(&db, "programa", &sis, "x").is_err());
        assert!(aplicar(&db, "servicio", "RpcSs", "x").is_err());
        assert!(aplicar(&db, "red", "C:\\a\" dir=in", "x").is_err());
        assert!(aplicar(&db, "puerto", "ICMP 1", "x").is_err());
        assert!(db.reglas().unwrap().is_empty());
    }
}

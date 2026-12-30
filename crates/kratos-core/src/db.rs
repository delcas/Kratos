//! Historial de red, bloqueos y registro de acciones, en un solo archivo SQLite local.
use crate::util::{ahora_ms, nombre_archivo, preparar_dir_datos};
use anyhow::Result;
use rusqlite::{params, Connection};
use std::path::Path;

pub struct Db(pub Connection);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ClaveFlujo {
    pub minuto: i64,
    pub app: String,
    pub servicio: String,
    pub udp: bool,
    pub ip: String,
    pub puerto: u16,
}
#[derive(Clone, Debug, Default)]
pub struct Cuenta {
    pub enviado: u64,
    pub recibido: u64,
    pub primero: i64,
    pub ultimo: i64,
    pub host: String,
}

#[derive(Clone, Debug)]
pub struct TotalApp {
    pub app: String,
    pub servicio: String,
    pub nombre: String,
    pub enviado: u64,
    pub recibido: u64,
    pub destinos: u32,
    pub ultimo: i64,
}
#[derive(Clone, Debug)]
pub struct Destino {
    pub ip: String,
    pub host: String,
    pub puerto: u16,
    pub udp: bool,
    pub enviado: u64,
    pub recibido: u64,
    pub primero: i64,
    pub ultimo: i64,
}

#[derive(Clone, Debug)]
pub struct Regla {
    pub id: i64,
    pub tipo: String,
    pub objetivo: String,
    pub etiqueta: String,
    pub original: String,
    pub creada: i64,
    pub veces: i64,
    pub ultima: i64,
}

impl Db {
    pub fn abrir() -> Result<Self> {
        let d = preparar_dir_datos()?;
        Self::en(&d.join("kratos.db"))
    }
    /// Para hilos que abren la base cuando la carpeta ya quedó protegida.
    pub fn abrir_rapido() -> Result<Self> {
        Self::en(&crate::util::dir_datos().join("kratos.db"))
    }

    pub fn en(p: &Path) -> Result<Self> {
        let c = Connection::open(p)?;
        c.busy_timeout(std::time::Duration::from_secs(5))?;
        c.pragma_update(None, "journal_mode", "WAL")?;
        c.pragma_update(None, "synchronous", "NORMAL")?;
        c.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS flujos(
              minuto INTEGER, app TEXT, servicio TEXT, udp INTEGER, ip TEXT, puerto INTEGER,
              host TEXT, enviado INTEGER, recibido INTEGER, primero INTEGER, ultimo INTEGER,
              PRIMARY KEY(minuto, app, servicio, udp, ip, puerto)) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS reglas(
              id INTEGER PRIMARY KEY, tipo TEXT NOT NULL, objetivo TEXT NOT NULL, etiqueta TEXT, original TEXT,
              creada INTEGER, veces INTEGER DEFAULT 0, ultima INTEGER DEFAULT 0, UNIQUE(tipo, objetivo));
            CREATE TABLE IF NOT EXISTS registro(ts INTEGER, texto TEXT);
            CREATE TABLE IF NOT EXISTS estado(clave TEXT PRIMARY KEY, valor TEXT);",
        )?;
        Ok(Self(c))
    }

    pub fn sumar(&mut self, v: &[(ClaveFlujo, Cuenta)]) -> Result<()> {
        let t = self.0.transaction()?;
        {
            let mut q = t.prepare_cached(
                "INSERT INTO flujos VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
                ON CONFLICT DO UPDATE SET enviado=enviado+excluded.enviado, recibido=recibido+excluded.recibido,
                ultimo=max(ultimo,excluded.ultimo), primero=min(primero,excluded.primero),
                host=CASE WHEN excluded.host='' THEN host ELSE excluded.host END",
            )?;
            for (k, c) in v {
                q.execute(params![
                    k.minuto,
                    k.app,
                    k.servicio,
                    k.udp,
                    k.ip,
                    k.puerto,
                    c.host,
                    c.enviado as i64,
                    c.recibido as i64,
                    c.primero,
                    c.ultimo
                ])?;
            }
        }
        t.commit()?;
        Ok(())
    }

    pub fn depurar(&self, dias: i64) -> Result<()> {
        let lim = ahora_ms() - dias * 86_400_000;
        self.0.execute("DELETE FROM flujos WHERE minuto < ?1", [lim / 60_000])?;
        self.0.execute("DELETE FROM registro WHERE ts < ?1", [lim])?;
        Ok(())
    }

    pub fn totales(&self, desde: i64) -> Result<Vec<TotalApp>> {
        let mut q = self.0.prepare("SELECT app, servicio, sum(enviado), sum(recibido), count(DISTINCT ip), max(ultimo) FROM flujos WHERE minuto>=?1 GROUP BY app, servicio ORDER BY 3 DESC")?;
        let r = q
            .query_map([desde / 60_000], |r| {
                let app: String = r.get(0)?;
                Ok(TotalApp {
                    nombre: nombre_archivo(&app),
                    app,
                    servicio: r.get(1)?,
                    enviado: r.get::<_, i64>(2)? as u64,
                    recibido: r.get::<_, i64>(3)? as u64,
                    destinos: r.get(4)?,
                    ultimo: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(r)
    }

    pub fn destinos(&self, app: &str, serv: &str, desde: i64) -> Result<Vec<Destino>> {
        let mut q = self.0.prepare("SELECT ip, max(host), puerto, udp, sum(enviado), sum(recibido), min(primero), max(ultimo) FROM flujos WHERE minuto>=?1 AND app=?2 AND servicio=?3 GROUP BY ip, puerto, udp ORDER BY 8 DESC LIMIT 5000")?;
        let r = q
            .query_map(params![desde / 60_000, app, serv], |r| {
                Ok(Destino {
                    ip: r.get(0)?,
                    host: r.get(1)?,
                    puerto: r.get(2)?,
                    udp: r.get(3)?,
                    enviado: r.get::<_, i64>(4)? as u64,
                    recibido: r.get::<_, i64>(5)? as u64,
                    primero: r.get(6)?,
                    ultimo: r.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(r)
    }

    /// Enviado y recibido repartidos en `n` tramos iguales desde `desde` hasta `hasta`.
    pub fn serie(&self, app: Option<(&str, &str)>, desde: i64, hasta: i64, n: usize) -> Result<Vec<(u64, u64)>> {
        let mut v = vec![(0, 0); n];
        let (a, z) = (desde / 60_000, hasta / 60_000 + 1);
        let (f, x, s) = match app {
            Some((x, s)) => (1, x, s),
            None => (0, "", ""),
        };
        let mut q = self.0.prepare("SELECT minuto, sum(enviado), sum(recibido) FROM flujos WHERE minuto>=?1 AND minuto<?2 AND (?3=0 OR (app=?4 AND servicio=?5)) GROUP BY minuto")?;
        let mut r = q.query(params![a, z, f, x, s])?;
        while let Some(r) = r.next()? {
            let i = (((r.get::<_, i64>(0)? - a) as f64 / (z - a) as f64) * n as f64) as usize;
            if let Some(c) = v.get_mut(i) {
                c.0 += r.get::<_, i64>(1)? as u64;
                c.1 += r.get::<_, i64>(2)? as u64;
            }
        }
        Ok(v)
    }

    pub fn exportar_csv(&self, app: Option<(&str, &str)>, desde: i64, destino: &Path) -> Result<usize> {
        use std::io::Write;
        let mut f = std::io::BufWriter::new(std::fs::File::create(destino)?);
        f.write_all(
            "\u{feff}Primera vez;Última vez;Programa;Ruta;Servicio;Protocolo;IP;Nombre probable;Puerto;Bytes enviados;Bytes recibidos\r\n"
                .as_bytes(),
        )?;
        let (k, x, s) = match app {
            Some((x, s)) => (1, x, s),
            None => (0, "", ""),
        };
        let mut q = self.0.prepare("SELECT primero, ultimo, app, servicio, udp, ip, host, puerto, enviado, recibido FROM flujos WHERE minuto>=?1 AND (?2=0 OR (app=?3 AND servicio=?4)) ORDER BY primero")?;
        let mut r = q.query(params![desde / 60_000, k, x, s])?;
        let mut n = 0;
        while let Some(r) = r.next()? {
            let app: String = r.get(2)?;
            let col = [
                crate::util::fecha_local(r.get(0)?),
                crate::util::fecha_local(r.get(1)?),
                nombre_archivo(&app),
                app,
                r.get(3)?,
                if r.get::<_, bool>(4)? { "UDP".into() } else { "TCP".into() },
                r.get(5)?,
                r.get(6)?,
                r.get::<_, i64>(7)?.to_string(),
                r.get::<_, i64>(8)?.to_string(),
                r.get::<_, i64>(9)?.to_string(),
            ];
            writeln!(f, "{}\r", col.iter().map(|c| celda(c)).collect::<Vec<_>>().join(";"))?;
            n += 1;
        }
        Ok(n)
    }

    pub fn anotar(&self, t: &str) {
        let _ = self.0.execute("INSERT INTO registro VALUES(?1,?2)", params![ahora_ms(), t]);
    }
    pub fn registro(&self) -> Result<Vec<(i64, String)>> {
        let mut q = self.0.prepare("SELECT ts, texto FROM registro ORDER BY ts DESC LIMIT 500")?;
        let r = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(r)
    }

    pub fn reglas(&self) -> Result<Vec<Regla>> {
        let mut q = self.0.prepare("SELECT id,tipo,objetivo,etiqueta,original,creada,veces,ultima FROM reglas ORDER BY creada DESC")?;
        let r = q
            .query_map([], |r| {
                Ok(Regla {
                    id: r.get(0)?,
                    tipo: r.get(1)?,
                    objetivo: r.get(2)?,
                    etiqueta: r.get(3)?,
                    original: r.get(4)?,
                    creada: r.get(5)?,
                    veces: r.get(6)?,
                    ultima: r.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(r)
    }
    /// Si ya existe, conserva el estado original que se guardó la primera vez.
    pub fn guardar_regla(&self, tipo: &str, objetivo: &str, etiqueta: &str, original: &str) -> Result<()> {
        self.0.execute(
            "INSERT INTO reglas(tipo,objetivo,etiqueta,original,creada) VALUES(?1,?2,?3,?4,?5) ON CONFLICT DO NOTHING",
            params![tipo, objetivo, etiqueta, original, ahora_ms()],
        )?;
        Ok(())
    }
    pub fn borrar_regla(&self, id: i64) -> Result<()> {
        self.0.execute("DELETE FROM reglas WHERE id=?1", [id])?;
        Ok(())
    }
    pub fn contar_regla(&self, id: i64) {
        let _ = self.0.execute("UPDATE reglas SET veces=veces+1, ultima=?2 WHERE id=?1", params![id, ahora_ms()]);
    }

    pub fn poner(&self, k: &str, v: &str) {
        let _ = self.0.execute("INSERT INTO estado VALUES(?1,?2) ON CONFLICT DO UPDATE SET valor=excluded.valor", params![k, v]);
    }
    pub fn leer(&self, k: &str) -> Option<String> {
        self.0.query_row("SELECT valor FROM estado WHERE clave=?1", [k], |r| r.get(0)).ok()
    }
}

/// Excel ejecuta celdas que empiezan con = + - @. Se neutralizan porque los nombres vienen de afuera.
fn celda(c: &str) -> String {
    let c = if c.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{c}") } else { c.to_string() };
    if c.contains([';', '"', '\n', '\r']) {
        format!("\"{}\"", c.replace('"', "\"\""))
    } else {
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn historial() {
        let mut d = Db::en(Path::new(":memory:")).unwrap();
        let k = ClaveFlujo { minuto: 100, app: r"C:\a.exe".into(), servicio: "".into(), udp: false, ip: "1.1.1.1".into(), puerto: 443 };
        let c = |e, h: &str| Cuenta { enviado: e, recibido: 5, primero: 6_000_000, ultimo: 6_000_000 + e as i64, host: h.into() };
        d.sumar(&[(k.clone(), c(10, "uno.com"))]).unwrap();
        d.sumar(&[(k.clone(), c(7, "")), (ClaveFlujo { minuto: 101, ..k }, c(1, ""))]).unwrap();
        let t = d.totales(0).unwrap();
        assert_eq!((t[0].enviado, t[0].recibido, t[0].destinos), (18, 15, 1));
        let x = d.destinos(r"C:\a.exe", "", 0).unwrap();
        assert_eq!((x.len(), x[0].host.as_str(), x[0].enviado), (1, "uno.com", 18));
        let s = d.serie(None, 100 * 60_000, 101 * 60_000, 2).unwrap();
        assert_eq!(s, vec![(17, 10), (1, 5)]);
    }
    #[test]
    fn regla_conserva_original() {
        let d = Db::en(Path::new(":memory:")).unwrap();
        d.guardar_regla("servicio", "X", "X", "auto").unwrap();
        d.guardar_regla("servicio", "X", "X", "deshabilitado").unwrap();
        assert_eq!(d.reglas().unwrap()[0].original, "auto");
    }
    #[test]
    fn csv_seguro() {
        assert_eq!(celda("=1+1"), "'=1+1");
        assert_eq!(celda("a;b"), "\"a;b\"");
    }
}

//! Hilos que leen Windows sin congelar la ventana.
use kratos_core::db::{Db, Destino, Regla, TotalApp};
use kratos_core::firma::{self, Firma};
use kratos_core::inicio::{self, Entrada};
use kratos_core::procesos::{Lector, Oculto, Proceso};
use kratos_core::puertos::{self, Conexion, Puerto};
use kratos_core::servicios::{self, Servicio};
use kratos_core::util::*;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Default)]
pub struct Red {
    pub totales: Vec<TotalApp>,
    pub serie: Vec<(u64, u64)>,
    pub serie_app: Vec<(u64, u64)>,
    pub destinos: Vec<Destino>,
    pub desde: i64,
    pub hasta: i64,
    pub de: Option<(String, String)>,
}

#[derive(Default)]
pub struct Datos {
    pub procesos: Arc<Vec<Proceso>>,
    pub servicios: Arc<Vec<Servicio>>,
    pub inicio: Arc<Vec<Entrada>>,
    pub puertos: Arc<Vec<Puerto>>,
    pub conexiones: Arc<Vec<Conexion>>,
    pub red: Arc<Red>,
    pub reglas: Arc<Vec<Regla>>,
    pub registro: Arc<Vec<(i64, String)>>,
    pub red_error: String,
    pub servicio_activo: bool,
    pub ocultos: Option<Result<Vec<Oculto>, String>>,
    pub buscando_ocultos: bool,
    pub aviso: Option<(bool, String)>,
    pub ocupado: u32,
    pub ia: HashMap<String, Result<kratos_core::ia::Respuesta, String>>,
    pub ia_pensando: HashSet<String>,
    pub huellas: HashMap<String, String>,
}

#[derive(Default)]
pub struct Firmas {
    listas: HashMap<String, Firma>,
    cola: VecDeque<String>,
    pedidas: HashSet<String>,
}

#[derive(Clone)]
pub struct Estado {
    pub d: Arc<Mutex<Datos>>,
    pub firmas: Arc<(Mutex<Firmas>, Condvar)>,
    pub horas: Arc<AtomicI64>,
    pub app_red: Arc<Mutex<Option<(String, String)>>>,
    pub refrescar: Arc<AtomicBool>,
    pub refrescar_red: Arc<AtomicBool>,
    pub ctx: eframe::egui::Context,
}

fn servicio_corriendo() -> bool {
    servicios::estado(kratos_core::NOMBRE_SERVICIO).is_ok_and(|e| e.1)
}

impl Estado {
    pub fn nuevo(ctx: eframe::egui::Context) -> Self {
        let e = Self {
            d: Default::default(),
            firmas: Default::default(),
            horas: Arc::new(AtomicI64::new(24)),
            app_red: Default::default(),
            refrescar: Default::default(),
            refrescar_red: Arc::new(AtomicBool::new(true)),
            ctx,
        };
        activar_privilegio_debug();
        e.hilo_procesos();
        e.hilo_lento();
        for _ in 0..2 {
            e.hilo_firmas();
        }
        e.hilo_red();
        e
    }

    pub fn firma(&self, ruta: &str) -> Option<Firma> {
        let mut f = self.firmas.0.lock().unwrap();
        let k = ruta.to_lowercase();
        if let Some(x) = f.listas.get(&k) {
            return Some(x.clone());
        }
        if !ruta.is_empty() && f.pedidas.insert(k) {
            f.cola.push_back(ruta.to_string());
            self.firmas.1.notify_one();
        }
        None
    }

    fn hilo_firmas(&self) {
        let e = self.clone();
        std::thread::spawn(move || loop {
            let r = {
                let mut f = e.firmas.0.lock().unwrap();
                while f.cola.is_empty() {
                    f = e.firmas.1.wait(f).unwrap();
                }
                f.cola.pop_front().unwrap()
            };
            let x = firma::revisar(&r);
            e.firmas.0.lock().unwrap().listas.insert(r.to_lowercase(), x);
            e.ctx.request_repaint_after(Duration::from_millis(200));
        });
    }

    fn hilo_procesos(&self) {
        let e = self.clone();
        std::thread::spawn(move || {
            let mut l = Lector::default();
            loop {
                let m = servicios::por_pid();
                if let Ok(v) = l.leer(&m) {
                    e.d.lock().unwrap().procesos = Arc::new(v);
                }
                if let Ok((p, c)) = puertos::leer() {
                    let mut d = e.d.lock().unwrap();
                    d.puertos = Arc::new(p);
                    d.conexiones = Arc::new(c);
                }
                e.ctx.request_repaint();
                std::thread::sleep(Duration::from_secs(2));
            }
        });
    }

    fn hilo_lento(&self) {
        let e = self.clone();
        std::thread::spawn(move || loop {
            if let Ok(v) = servicios::listar() {
                e.d.lock().unwrap().servicios = Arc::new(v);
            }
            if let Ok(v) = inicio::listar() {
                e.d.lock().unwrap().inicio = Arc::new(v);
            }
            e.ctx.request_repaint();
            for _ in 0..60 {
                if e.refrescar.swap(false, Ordering::Relaxed) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        });
    }

    fn hilo_red(&self) {
        let e = self.clone();
        std::thread::spawn(move || {
            // Sin servicio, la ventana hace su trabajo mientras esté abierta.
            let mut propio: Option<Arc<AtomicBool>> = None;
            let db = loop {
                match Db::abrir() {
                    Ok(d) => break d,
                    Err(x) => {
                        e.d.lock().unwrap().red_error = format!("No se pudo abrir el historial: {x:#}");
                        std::thread::sleep(Duration::from_secs(10));
                    }
                }
            };
            let mut vuelta = 0u32;
            loop {
                if vuelta.is_multiple_of(5) {
                    let s = servicio_corriendo();
                    if s {
                        if let Some(p) = propio.take() {
                            p.store(true, Ordering::Relaxed);
                        }
                    } else if propio.is_none() {
                        let p = Arc::new(AtomicBool::new(false));
                        propio = Some(p.clone());
                        let e2 = e.clone();
                        std::thread::spawn(move || {
                            if let Err(x) = kratos_core::motor::correr(p, "ventana abierta") {
                                e2.d.lock().unwrap().red_error = format!("{x:#}");
                            }
                        });
                    }
                    e.d.lock().unwrap().servicio_activo = s;
                }
                vuelta = vuelta.wrapping_add(1);
                let (hasta, h) = (ahora_ms(), e.horas.load(Ordering::Relaxed));
                let desde = hasta - h * 3_600_000;
                let sel = e.app_red.lock().unwrap().clone();
                let s = sel.as_ref().map(|x| (x.0.as_str(), x.1.as_str()));
                let r = Red {
                    totales: db.totales(desde).unwrap_or_default(),
                    serie: db.serie(None, desde, hasta, 120).unwrap_or_default(),
                    serie_app: if s.is_some() { db.serie(s, desde, hasta, 120).unwrap_or_default() } else { vec![] },
                    destinos: s.map(|x| db.destinos(x.0, x.1, desde).unwrap_or_default()).unwrap_or_default(),
                    desde,
                    hasta,
                    de: sel,
                };
                let (rg, rr, er) =
                    (db.reglas().unwrap_or_default(), db.registro().unwrap_or_default(), db.leer("red_error").unwrap_or_default());
                {
                    let mut d = e.d.lock().unwrap();
                    d.red = Arc::new(r);
                    d.reglas = Arc::new(rg);
                    d.registro = Arc::new(rr);
                    d.red_error = er;
                }
                e.ctx.request_repaint();
                for _ in 0..30 {
                    if e.refrescar_red.swap(false, Ordering::Relaxed) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        });
    }

    pub fn actualizar(&self) {
        self.refrescar.store(true, Ordering::Relaxed);
        self.refrescar_red.store(true, Ordering::Relaxed);
    }

    /// Ejecuta una acción sin congelar la ventana y muestra cómo terminó.
    pub fn hacer(&self, f: impl FnOnce(&Db) -> anyhow::Result<String> + Send + 'static) {
        let e = self.clone();
        e.d.lock().unwrap().ocupado += 1;
        std::thread::spawn(move || {
            let r = Db::abrir_rapido().and_then(|db| f(&db));
            {
                let mut d = e.d.lock().unwrap();
                d.ocupado -= 1;
                d.aviso = Some(match r {
                    Ok(t) => (true, t),
                    Err(x) => (false, format!("{x:#}")),
                });
            }
            e.actualizar();
            e.ctx.request_repaint();
        });
    }

    pub fn buscar_ocultos(&self) {
        let e = self.clone();
        e.d.lock().unwrap().buscando_ocultos = true;
        std::thread::spawn(move || {
            let r = kratos_core::procesos::buscar_ocultos().map_err(|x| x.to_string());
            let mut d = e.d.lock().unwrap();
            d.ocultos = Some(r);
            d.buscando_ocultos = false;
            e.ctx.request_repaint();
        });
    }

    pub fn preguntar_ia(&self, cfg: kratos_core::ia::Config, clave: String, datos: String, obligar: bool) {
        let e = self.clone();
        {
            let mut d = e.d.lock().unwrap();
            d.ia.remove(&clave);
            d.ia_pensando.insert(clave.clone());
        }
        std::thread::spawn(move || {
            let r = kratos_core::ia::preguntar(&cfg, &datos, obligar).map_err(|x| format!("{x:#}"));
            let mut d = e.d.lock().unwrap();
            d.ia_pensando.remove(&clave);
            d.ia.insert(clave, r);
            e.ctx.request_repaint();
        });
    }

    pub fn calcular_huella(&self, ruta: String) {
        let e = self.clone();
        std::thread::spawn(move || {
            let r = firma::sha256(&ruta).unwrap_or_else(|x| x.to_string());
            e.d.lock().unwrap().huellas.insert(ruta, r);
            e.ctx.request_repaint();
        });
    }
}

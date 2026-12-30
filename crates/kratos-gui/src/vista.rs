use crate::datos::{Datos, Estado, Red};
use crate::tema::*;
use eframe::egui::{self, Align, Color32, Layout, RichText, Sense, Ui};
use egui_extras::{Column, TableBuilder};
use kratos_core::conocidos;
use kratos_core::db::{Regla, TotalApp};
use kratos_core::ia::{self, Proveedor};
use kratos_core::inicio::{Entrada, Origen};
use kratos_core::procesos::{self, Nivel, Proceso};
use kratos_core::puertos::{self, Conexion, Puerto, Riesgo};
use kratos_core::reglas;
use kratos_core::servicios::{self, Arranque, Servicio};
use kratos_core::util::*;
use std::cmp::Ordering as Ord_;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Sec {
    Procesos,
    Red,
    Puertos,
    Servicios,
    Inicio,
    Bloqueos,
    Ajustes,
}
const SECCIONES: [(Sec, &str); 7] = [
    (Sec::Procesos, "Procesos"),
    (Sec::Red, "Red"),
    (Sec::Puertos, "Puertos"),
    (Sec::Servicios, "Servicios"),
    (Sec::Inicio, "Inicio automático"),
    (Sec::Bloqueos, "Bloqueos"),
    (Sec::Ajustes, "Ajustes"),
];

type Accion = Box<dyn FnOnce(&Estado)>;
struct Confirmar {
    titulo: String,
    texto: String,
    boton: String,
    peligro: bool,
    accion: Option<Accion>,
}

/// Copia barata de lo que se muestra en este cuadro.
struct Foto {
    procesos: Arc<Vec<Proceso>>,
    servicios: Arc<Vec<Servicio>>,
    inicio: Arc<Vec<Entrada>>,
    puertos: Arc<Vec<Puerto>>,
    conexiones: Arc<Vec<Conexion>>,
    red: Arc<Red>,
    reglas: Arc<Vec<Regla>>,
    registro: Arc<Vec<(i64, String)>>,
    red_error: String,
    servicio_activo: bool,
    ocupado: bool,
}
impl Foto {
    fn de(d: &Datos) -> Self {
        Self {
            procesos: d.procesos.clone(),
            servicios: d.servicios.clone(),
            inicio: d.inicio.clone(),
            puertos: d.puertos.clone(),
            conexiones: d.conexiones.clone(),
            red: d.red.clone(),
            reglas: d.reglas.clone(),
            registro: d.registro.clone(),
            red_error: d.red_error.clone(),
            servicio_activo: d.servicio_activo,
            ocupado: d.ocupado > 0,
        }
    }
    fn regla(&self, tipo: &str, obj: &str) -> Option<&Regla> {
        self.reglas.iter().find(|r| r.tipo == tipo && r.objetivo.eq_ignore_ascii_case(obj))
    }
    fn proceso(&self, pid: u32) -> Option<&Proceso> {
        self.procesos.iter().find(|p| p.pid == pid)
    }
}

pub struct App {
    e: Estado,
    sec: Sec,
    buscar: String,
    orden: HashMap<Sec, (usize, bool)>,
    sel_proc: Option<(u32, i64)>,
    sel_serv: Option<String>,
    sel_ini: Option<String>,
    sel_puerto: Option<(u16, puertos::Proto, std::net::IpAddr, u32)>,
    quieto: HashMap<Sec, (String, HashMap<String, usize>)>,
    solo_revisar: bool,
    ver_microsoft: bool,
    ver_drivers: bool,
    ver_locales: bool,
    confirmar: Option<Confirmar>,
    ver_envio: Option<(String, String, bool)>,
    /// Lo que se está editando en Ajustes, y lo último guardado, que es lo que se usa.
    ia: ia::Config,
    ia_lista: ia::Config,
    clave: String,
    aviso_desde: f64,
    aviso_texto: String,
}

fn cmp(a: &str, b: &str) -> Ord_ {
    a.to_lowercase().cmp(&b.to_lowercase())
}
fn color(n: Nivel) -> Color32 {
    match n {
        Nivel::Alerta => VINO,
        Nivel::Revisar => OCRE,
        Nivel::Normal => TINTA,
    }
}

fn celda(ui: &mut Ui, t: impl Into<RichText>) {
    ui.add(egui::Label::new(t.into()).truncate().selectable(false));
}
fn derecha(ui: &mut Ui, t: impl Into<RichText>) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| celda(ui, t));
}

fn dato(ui: &mut Ui, k: &str, v: &str) {
    if v.is_empty() {
        return;
    }
    ui.label(tenue(k).small());
    ui.add(egui::Label::new(v).wrap().selectable(true));
    ui.add_space(3.0);
}

impl App {
    pub fn nueva(ctx: egui::Context) -> Self {
        Self {
            e: Estado::nuevo(ctx),
            sec: Sec::Procesos,
            buscar: String::new(),
            orden: HashMap::new(),
            sel_proc: None,
            sel_serv: None,
            sel_ini: None,
            sel_puerto: None,
            quieto: HashMap::new(),
            solo_revisar: false,
            ver_microsoft: false,
            ver_drivers: false,
            ver_locales: false,
            confirmar: None,
            ver_envio: None,
            ia: ia::Config::cargar(),
            ia_lista: ia::Config::cargar(),
            clave: String::new(),
            aviso_desde: 0.0,
            aviso_texto: String::new(),
        }
    }

    fn cab(&mut self, ui: &mut Ui, i: usize, t: &str) {
        let s = self.sec;
        let act = self.orden.get(&s).copied();
        let marca = match act {
            Some((c, true)) if c == i => " ⏶",
            Some((c, false)) if c == i => " ⏷",
            _ => "",
        };
        let r = ui
            .add(
                egui::Label::new(RichText::new(format!("{t}{marca}")).family(egui::FontFamily::Name("fuerte".into())).size(13.0))
                    .truncate()
                    .sense(Sense::click()),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if r.clicked() {
            self.orden.insert(
                s,
                match act {
                    Some((c, a)) if c == i => (i, !a),
                    _ => (i, true),
                },
            );
        }
    }
    fn orden(&self, def: (usize, bool)) -> (usize, bool) {
        self.orden.get(&self.sec).copied().unwrap_or(def)
    }
    fn coincide(&self, campos: &[&str]) -> bool {
        let b = self.buscar.trim().to_lowercase();
        b.is_empty() || campos.iter().any(|c| c.to_lowercase().contains(&b))
    }

    /// Con el mouse sobre la lista las filas no cambian de lugar, aunque sus números sí. Al salir se reordena.
    fn aquietar<T>(&mut self, ui: &Ui, v: &mut [T], clave: impl Fn(&T) -> String) {
        let firma = format!("{:?}{}", self.orden.get(&self.sec), self.buscar);
        let encima = ui.data(|d| d.get_temp::<bool>(egui::Id::new("mouse_antes"))).unwrap_or(false);
        if let (true, Some((f, viejo))) = (encima, self.quieto.get(&self.sec)) {
            if *f == firma {
                v.sort_by_cached_key(|x| viejo.get(&clave(x)).copied().unwrap_or(usize::MAX));
            }
        }
        self.quieto.insert(self.sec, (firma, v.iter().enumerate().map(|(i, x)| (clave(x), i)).collect()));
    }

    fn pedir(
        &mut self,
        titulo: impl Into<String>,
        texto: impl Into<String>,
        boton: &str,
        peligro: bool,
        a: impl FnOnce(&Estado) + 'static,
    ) {
        self.confirmar =
            Some(Confirmar { titulo: titulo.into(), texto: texto.into(), boton: boton.into(), peligro, accion: Some(Box::new(a)) });
    }

    fn pedir_bloqueo(&mut self, tipo: &'static str, objetivo: String, etiqueta: String, texto: &str, boton: &str) {
        self.pedir(
            format!("{boton}: {etiqueta}"),
            format!("{texto}\n\nQueda guardado en Bloqueos y se puede deshacer."),
            boton,
            true,
            move |e| {
                e.hacer(move |db| {
                    reglas::aplicar(db, tipo, &objetivo, &etiqueta)?;
                    Ok(format!("{}: {etiqueta}", reglas::titulo(tipo)))
                })
            },
        );
    }

    /// Botón de bloqueo, o de deshacer si ya está puesto.
    #[allow(clippy::too_many_arguments)]
    fn boton_bloqueo(&mut self, ui: &mut Ui, f: &Foto, tipo: &'static str, objetivo: &str, etiqueta: &str, boton: &str, texto: &str) {
        if let Some(r) = f.regla(tipo, objetivo) {
            let r = r.clone();
            if ui.button(format!("Deshacer: {}", reglas::titulo(tipo).to_lowercase())).clicked() {
                self.e.hacer(move |db| {
                    reglas::deshacer(db, &r)?;
                    Ok(format!("Quedó como estaba: {}", r.etiqueta))
                });
            }
        } else if ui.button(boton).clicked() {
            self.pedir_bloqueo(tipo, objetivo.to_string(), etiqueta.to_string(), texto, boton);
        }
    }

    fn archivo(&mut self, ui: &mut Ui, ruta: &str) {
        if ruta.is_empty() {
            return;
        }
        dato(ui, "Ruta", ruta);
        match self.e.firma(ruta) {
            Some(x) => dato(ui, "Firma digital", &x.texto()),
            None => dato(ui, "Firma digital", "Revisando…"),
        }
        let h = self.e.d.lock().unwrap().huellas.get(ruta).cloned();
        if let Some(h) = &h {
            dato(ui, "Huella SHA-256", h);
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Abrir carpeta").clicked() {
                use std::os::windows::process::CommandExt;
                if !ruta.contains('"') {
                    let _ = std::process::Command::new(std::path::Path::new(&dir_windows()).join("explorer.exe"))
                        .raw_arg(format!("/select,\"{ruta}\""))
                        .spawn();
                }
            }
            if h.is_none()
                && ui.button("Calcular huella").on_hover_text("Un código único del archivo. Puedes buscarlo tú en VirusTotal.").clicked()
            {
                self.e.calcular_huella(ruta.to_string());
            }
            if let Some(h) = h {
                if ui.button("Copiar huella").clicked() {
                    ui.ctx().copy_text(h);
                }
            }
        });
    }

    fn seccion_ia(&mut self, ui: &mut Ui, clave: &str, datos: String) {
        let datos = para_ia(&datos);
        ui.add_space(8.0);
        ui.separator();
        ui.label(sub("Explicación con IA"));
        let (r, pensando) = {
            let d = self.e.d.lock().unwrap();
            (d.ia.get(clave).cloned(), d.ia_pensando.contains(clave))
        };
        if pensando {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                ui.label("Preguntando. Con búsqueda o mucho razonamiento puede tardar un par de minutos.");
            });
            return;
        }
        let puede_buscar = ia::busca(self.ia_lista.proveedor);
        match &r {
            Some(Ok(t)) => {
                respuesta(ui, t);
                ui.add_space(4.0);
                let como = if t.busco {
                    "Buscó en internet."
                } else if puede_buscar {
                    "Respondió sin buscar en internet."
                } else {
                    "Esta IA respondió de memoria."
                };
                ui.label(tenue(format!("{como} Puede equivocarse: confirma la ruta y la firma antes de quitar algo.")).small());
            }
            Some(Err(t)) => {
                ui.colored_label(VINO, t);
            }
            None => {}
        }
        if self.ia_lista.listo() {
            ui.horizontal_wrapped(|ui| {
                if ui.button(if r.is_some() { "Preguntar otra vez" } else { "Preguntar a la IA" }).clicked() {
                    self.ver_envio = Some((clave.to_string(), datos.clone(), false));
                }
                if puede_buscar
                    && ui.button("Buscar en internet").on_hover_text("Obliga a la IA a consultar la web antes de responder.").clicked()
                {
                    self.ver_envio = Some((clave.to_string(), datos, true));
                }
            });
        } else {
            ui.label(tenue("Para usarla, elige una IA y guarda su clave en Ajustes."));
            if ui.button("Ir a Ajustes").clicked() {
                self.sec = Sec::Ajustes;
            }
        }
    }

    // ---------------- Procesos ----------------
    fn procesos(&mut self, ui: &mut Ui, f: &Foto) {
        let (cab, mut filas) = (["Proceso", "PID", "CPU", "Memoria", "Firmado por", "Usuario"], vec![]);
        for p in f.procesos.iter() {
            let firma = p.ruta.as_deref().and_then(|r| self.e.firma(r));
            let (niv, _) = procesos::evaluar(&p.nombre, p.ruta.as_deref(), firma.as_ref());
            if self.solo_revisar && niv == Nivel::Normal {
                continue;
            }
            let fir = match (&firma, &p.ruta) {
                (Some(x), _) => x.texto(),
                (None, Some(_)) => "…".into(),
                _ => "".into(),
            };
            if self.coincide(&[&p.nombre, &p.pid.to_string(), p.ruta.as_deref().unwrap_or(""), &fir, &p.servicios.join(" "), &p.usuario]) {
                filas.push((p, niv, fir));
            }
        }
        let (c, asc) = self.orden((3, false));
        filas.sort_by(|a, b| {
            let o = match c {
                0 => cmp(&a.0.nombre, &b.0.nombre),
                1 => a.0.pid.cmp(&b.0.pid),
                2 => a.0.cpu.total_cmp(&b.0.cpu),
                4 => cmp(&a.2, &b.2),
                5 => cmp(&a.0.usuario, &b.0.usuario),
                _ => a.0.memoria.cmp(&b.0.memoria),
            };
            (if asc { o } else { o.reverse() }).then(a.0.pid.cmp(&b.0.pid))
        });
        self.aquietar(ui, &mut filas, |x| format!("{} {}", x.0.pid, x.0.creado_ms));
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.solo_revisar, "Solo los que conviene revisar");
            let (b, o) = {
                let d = self.e.d.lock().unwrap();
                (d.buscando_ocultos, d.ocultos.clone())
            };
            if b {
                ui.spinner();
                ui.label("Comparando con el kernel…");
            } else if ui
                .button("Buscar procesos ocultos")
                .on_hover_text("Compara la lista oficial de Windows con una pregunta directa al kernel, número por número.")
                .clicked()
            {
                self.e.buscar_ocultos();
            }
            match o {
                Some(Ok(v)) if v.is_empty() => {
                    ui.label(tenue("Ninguno encontrado con este método."));
                }
                Some(Ok(v)) => {
                    ui.colored_label(
                        VINO,
                        format!(
                            "{} no aparecen en la lista: {}",
                            v.len(),
                            v.iter()
                                .map(|x| format!("{} {}", x.pid, x.ruta.as_deref().map(nombre_archivo).unwrap_or_default()))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    );
                }
                Some(Err(t)) => {
                    ui.colored_label(VINO, t);
                }
                None => {}
            }
        });
        let sel = self.sel_proc;
        let clic = tabla(
            ui,
            "procesos",
            &[186.0, 54.0, 60.0, 84.0, 156.0],
            |h| {
                for (i, t) in cab.iter().enumerate() {
                    h.col(|ui| self.cab(ui, i, t));
                }
            },
            filas.len(),
            |r| {
                let (p, niv, fir) = &filas[r.index()];
                r.set_selected(sel == Some((p.pid, p.creado_ms)));
                r.col(|ui| {
                    celda(
                        ui,
                        RichText::new(match (niv, p.nombre.as_str()) {
                            (Nivel::Normal, n) => n.to_string(),
                            (_, n) => format!("⚠ {n}"),
                        })
                        .color(color(*niv)),
                    )
                });
                r.col(|ui| derecha(ui, tenue(p.pid.to_string())));
                r.col(|ui| derecha(ui, if p.pid == 0 || p.cpu < 0.05 { String::new() } else { format!("{:.1} %", p.cpu) }));
                r.col(|ui| derecha(ui, if p.memoria == 0 { String::new() } else { bytes(p.memoria) }));
                r.col(|ui| celda(ui, fir.clone()));
                r.col(|ui| celda(ui, tenue(p.usuario.rsplit('\\').next().unwrap_or("").to_string())));
            },
        );
        let nuevo = clic.map(|i| (filas[i].0.pid, filas[i].0.creado_ms));
        if nuevo.is_some() {
            self.sel_proc = nuevo;
        }
    }

    fn detalle_proceso(&mut self, ui: &mut Ui, f: &Foto) {
        let Some((pid, cr)) = self.sel_proc else {
            vacio(ui, "Elige un proceso para ver qué es, de dónde sale y quién lo abre.");
            return;
        };
        let Some(p) = f.procesos.iter().find(|p| p.pid == pid && p.creado_ms == cr).cloned() else {
            vacio(ui, "Ese proceso ya se cerró.");
            return;
        };
        ui.label(RichText::new(&p.nombre).heading());
        let ruta = p.ruta.clone().unwrap_or_default();
        let firma = p.ruta.as_deref().and_then(|r| self.e.firma(r));
        let (niv, notas) = procesos::evaluar(&p.nombre, p.ruta.as_deref(), firma.as_ref());
        if let Some((h, t)) = conocidos::buscar(&p.nombre) {
            if niv != Nivel::Alerta {
                ui.label(t);
                ui.colored_label(COBRE, h.texto());
            }
        } else {
            ui.label(tenue("Kratos no tiene una ficha de este programa."));
        }
        for n in &notas {
            ui.colored_label(color(niv), n);
        }
        if p.critico {
            ui.colored_label(OCRE, "Crítico: si se cierra, Windows se cae.");
        }
        if let Some(x) = p.protegido {
            ui.colored_label(OCRE, format!("Protegido por Windows: {x}."));
        }
        ui.add_space(6.0);

        let puede = !p.critico && p.protegido.is_none() && p.pid > 4;
        let en_win = esta_en_windows(&ruta);
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(puede, egui::Button::new("Detener ahora")).clicked() {
                let extra = if en_win { "\n\nEs parte de Windows. Puede volver solo o dejar algo sin funcionar hasta reiniciar." } else { "\n\nPuede volver a abrirse. Para evitarlo, usa «Impedir que se abra» o quita lo que lo inicia." };
                let n = p.nombre.clone();
                self.pedir(format!("Detener {n}"), format!("Se cerrará de inmediato y se pierde lo que no se haya guardado.{extra}"), "Detener ahora", true, move |e| {
                    e.hacer(move |db| { procesos::detener(pid, cr)?; db.anotar(&format!("Detenido: {n}")); Ok(format!("Detenido: {n}")) })
                });
            }
            if puede && !en_win && !ruta.is_empty() {
                self.boton_bloqueo(ui, f, "programa", &ruta, &p.nombre, "Impedir que se abra", "Kratos lo cerrará cada vez que aparezca, en unos 3 segundos. No borra el programa.");
            }
            if !ruta.is_empty() && p.pid > 4 {
                let t = if en_win { "Windows usa este archivo para muchas cosas: cortar su red puede dejarte sin internet o sin actualizaciones de seguridad." } else { "El programa seguirá abierto, pero sin poder salir a la red. Si se actualiza y cambia de carpeta, habrá que bloquear la ruta nueva." };
                self.boton_bloqueo(ui, f, "red", &ruta, &p.nombre, "Cortar su red", t);
            }
        });
        ui.separator();
        self.quien_lo_abre(ui, f, &p, &ruta);
        self.archivo(ui, &ruta);
        dato(ui, "Comando", &p.comando);
        dato(ui, "Usuario", &p.usuario);
        dato(ui, "Abierto desde", &fecha_local(p.creado_ms));
        if !ruta.is_empty() && ui.button("Ver su historial de red").clicked() {
            let s = if p.nombre.eq_ignore_ascii_case("svchost.exe") { p.servicios.join(", ") } else { String::new() };
            *self.e.app_red.lock().unwrap() = Some((ruta.clone(), s));
            self.e.refrescar_red.store(true, Ordering::Relaxed);
            self.sec = Sec::Red;
            self.buscar.clear();
        }
        let mut d = format!(
            "Tipo: proceso\nNombre: {}\nRuta: {}\nFirma digital: {}\n",
            p.nombre,
            sin_usuario(&ruta),
            firma.map(|x| x.texto()).unwrap_or("desconocida".into())
        );
        if !p.servicios.is_empty() {
            d += &format!("Servicios que aloja: {}\n", p.servicios.join(", "));
        }
        if let Some(x) = f.proceso(p.padre) {
            d += &format!("Lo abrió: {}\n", x.nombre);
        }
        self.seccion_ia(ui, &format!("p:{}:{}", ruta, p.servicios.join(",")), d);
        ui.add_space(8.0);
        let cx: Vec<_> = f.conexiones.iter().filter(|c| c.pid == pid && c.estado == "Conectado").collect();
        if !cx.is_empty() {
            ui.label(tenue(format!("Conectado ahora a {} destinos", cx.len())).small());
            for c in cx.iter().take(12) {
                ui.add(egui::Label::new(format!("{} puerto {}", c.remoto.0, c.remoto.1)).selectable(true));
            }
        }
    }

    /// Responde la pregunta de fondo: por qué un programa vuelve aunque lo cierres.
    fn quien_lo_abre(&mut self, ui: &mut Ui, f: &Foto, p: &Proceso, ruta: &str) {
        ui.label(sub("Por qué se abre"));
        let mut hay = false;
        if let Some(x) = f.proceso(p.padre).filter(|x| x.creado_ms <= p.creado_ms && x.pid != 0) {
            ui.label(format!("Lo abrió {}.", x.nombre));
            hay = true;
        }
        for s in &p.servicios {
            hay = true;
            let t = f.servicios.iter().find(|x| &x.nombre == s);
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Servicio «{}».", t.map(|x| x.titulo.as_str()).unwrap_or(s)));
                if ui.link("Ver servicio").clicked() {
                    self.sel_serv = Some(s.clone());
                    self.sec = Sec::Servicios;
                    self.buscar.clear();
                }
            });
        }
        if !ruta.is_empty() && !p.nombre.eq_ignore_ascii_case("svchost.exe") {
            for i in f.inicio.iter().filter(|i| i.archivo.eq_ignore_ascii_case(ruta)) {
                hay = true;
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("{} «{}»{}.", i.origen.texto(), i.nombre, if i.activa { "" } else { ", ya desactivado" }));
                    if ui.link("Ver en Inicio automático").clicked() {
                        self.sel_ini = Some(clave_ini(i));
                        self.sec = Sec::Inicio;
                        self.buscar.clear();
                        self.ver_microsoft |= i.de_microsoft;
                    }
                });
            }
        }
        if !hay {
            ui.label(tenue("Quien lo abrió ya se cerró, y no está en el inicio automático."));
        }
        ui.add_space(6.0);
    }

    // ---------------- Red ----------------
    fn red(&mut self, ui: &mut Ui, f: &Foto) {
        if !f.red_error.is_empty() {
            ui.colored_label(VINO, &f.red_error);
        }
        ui.horizontal(|ui| {
            let h = self.e.horas.load(Ordering::Relaxed);
            for (n, t) in [(1, "Última hora"), (24, "24 horas"), (168, "7 días"), (720, "30 días")] {
                if ui.selectable_label(h == n, t).clicked() {
                    self.e.horas.store(n, Ordering::Relaxed);
                    self.e.refrescar_red.store(true, Ordering::Relaxed);
                }
            }
            ui.separator();
            if ui.button("Exportar a CSV").clicked() {
                let (desde, app) = (f.red.desde, f.red.de.clone());
                self.e.hacer(move |db| {
                    let dir = dir_documentos()?;
                    let a = dir.join(format!("kratos_red_{}.csv", fecha_local(ahora_ms()).replace([' ', ':'], "-")));
                    let n = db.exportar_csv(app.as_ref().map(|x| (x.0.as_str(), x.1.as_str())), desde, &a)?;
                    Ok(format!("{n} filas guardadas en {}", a.display()))
                });
            }
        });
        let sel = self.e.app_red.lock().unwrap().clone();
        let propia = sel.is_some() && f.red.de == sel;
        grafica(ui, if propia { &f.red.serie_app } else { &f.red.serie }, f.red.desde, f.red.hasta);
        let mut v: Vec<&TotalApp> = f.red.totales.iter().filter(|t| self.coincide(&[&t.app, &t.servicio])).collect();
        let (c, asc) = self.orden((1, false));
        v.sort_by(|a, b| {
            let o = match c {
                0 => cmp(&a.nombre, &b.nombre),
                2 => a.recibido.cmp(&b.recibido),
                3 => a.destinos.cmp(&b.destinos),
                4 => a.ultimo.cmp(&b.ultimo),
                _ => a.enviado.cmp(&b.enviado),
            };
            if asc {
                o
            } else {
                o.reverse()
            }
        });
        self.aquietar(ui, &mut v, |x| format!("{}|{}", x.app, x.servicio));
        if v.is_empty() {
            vacio(ui, "Todavía no hay tráfico anotado en este periodo. Kratos empieza a contar desde que lo abres o lo instalas.");
            return;
        }
        let clic = tabla(
            ui,
            "red",
            &[210.0, 84.0, 84.0, 78.0],
            |h| {
                for (i, t) in ["Programa", "Enviado", "Recibido", "Destinos", "Última vez"].iter().enumerate() {
                    h.col(|ui| self.cab(ui, i, t));
                }
            },
            v.len(),
            |r| {
                let t = v[r.index()];
                r.set_selected(sel.as_ref().is_some_and(|s| s.0 == t.app && s.1 == t.servicio));
                r.col(|ui| celda(ui, if t.servicio.is_empty() { t.nombre.clone() } else { format!("{} ({})", t.nombre, t.servicio) }));
                r.col(|ui| derecha(ui, bytes(t.enviado)));
                r.col(|ui| derecha(ui, bytes(t.recibido)));
                r.col(|ui| derecha(ui, t.destinos.to_string()));
                r.col(|ui| celda(ui, tenue(fecha_local(t.ultimo))));
            },
        );
        let nuevo = clic.map(|i| (v[i].app.clone(), v[i].servicio.clone()));
        if let Some(n) = nuevo {
            let mut a = self.e.app_red.lock().unwrap();
            *a = if a.as_ref() == Some(&n) { None } else { Some(n) };
            drop(a);
            self.e.refrescar_red.store(true, Ordering::Relaxed);
        }
    }

    fn detalle_red(&mut self, ui: &mut Ui, f: &Foto) {
        let Some((app, serv)) = self.e.app_red.lock().unwrap().clone() else {
            vacio(ui, "Elige un programa para ver a dónde se conecta, a qué hora y cuánto envía.");
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(nombre_archivo(&app)).heading());
            if ui.link("Ver todos").clicked() {
                *self.e.app_red.lock().unwrap() = None;
                self.e.refrescar_red.store(true, Ordering::Relaxed);
            }
        });
        dato(ui, "Ruta", &app);
        dato(ui, "Servicio", &serv);
        if app.contains(":\\") {
            let t = if esta_en_windows(&app) {
                "Windows usa este archivo para muchas cosas: cortar su red puede dejarte sin internet o sin actualizaciones de seguridad."
            } else {
                "El programa seguirá abierto, pero sin poder salir a la red."
            };
            self.boton_bloqueo(ui, f, "red", &app, &nombre_archivo(&app), "Cortar su red", t);
        }
        ui.checkbox(&mut self.ver_locales, "Mostrar tráfico dentro de este equipo");
        if f.red.de.as_ref() != Some(&(app, serv)) {
            ui.spinner();
            return;
        }
        let v: Vec<_> = f.red.destinos.iter().filter(|d| self.ver_locales || d.host != "Este equipo").collect();
        if v.is_empty() {
            ui.label(tenue("Sin conexiones hacia afuera en este periodo."));
            return;
        }
        ui.label(tenue("El nombre sale de las consultas DNS del equipo, así que es probable, no seguro. El contenido va cifrado y no se puede ver.").small());
        tabla(
            ui,
            "destinos",
            &[175.0, 74.0, 74.0],
            |h| {
                for t in ["Destino", "Enviado", "Recibido", "Última vez"] {
                    h.col(|ui| {
                        ui.label(RichText::new(t).family(egui::FontFamily::Name("fuerte".into())).size(13.0));
                    });
                }
            },
            v.len(),
            |r| {
                let d = v[r.index()];
                r.col(|ui| celda(ui, if d.host.is_empty() { d.ip.clone() } else { d.host.clone() }));
                r.col(|ui| derecha(ui, bytes(d.enviado)));
                r.col(|ui| derecha(ui, bytes(d.recibido)));
                r.col(|ui| celda(ui, tenue(fecha_local(d.ultimo).get(5..16).unwrap_or("").to_string())));
                r.response().on_hover_text(format!(
                    "{} {}\nIP {} puerto {}\nPrimera vez: {}\nÚltima vez: {}",
                    if d.udp { "UDP" } else { "TCP" },
                    d.host,
                    d.ip,
                    d.puerto,
                    fecha_local(d.primero),
                    fecha_local(d.ultimo)
                ));
            },
        );
    }

    // ---------------- Puertos ----------------
    fn puertos(&mut self, ui: &mut Ui, f: &Foto) {
        ui.label(tenue(
            "El riesgo mide qué tan expuesto queda el puerto. El firewall de Windows puede estar frenándolo aunque aparezca aquí.",
        ));
        let mut v: Vec<_> = f
            .puertos
            .iter()
            .filter_map(|p| {
                let n = f.proceso(p.pid).map(|x| x.nombre.clone()).unwrap_or_else(|| format!("PID {}", p.pid));
                self.coincide(&[&p.puerto.to_string(), &n, &p.ip.to_string()]).then(|| (p, n, puertos::riesgo(p)))
            })
            .collect();
        let (c, asc) = self.orden((0, false));
        v.sort_by(|a, b| {
            let o = match c {
                1 => a.0.puerto.cmp(&b.0.puerto),
                2 => a.0.proto.cmp(&b.0.proto),
                3 => puertos::alcance(a.0.ip).cmp(puertos::alcance(b.0.ip)),
                4 => cmp(&a.1, &b.1),
                _ => a.2 .0.cmp(&b.2 .0),
            };
            (if asc { o } else { o.reverse() }).then(a.0.puerto.cmp(&b.0.puerto))
        });
        let sel = self.sel_puerto;
        let clic = tabla(
            ui,
            "puertos",
            &[90.0, 80.0, 90.0, 150.0],
            |h| {
                for (i, t) in ["Riesgo", "Puerto", "Protocolo", "Quién puede entrar", "Programa"].iter().enumerate() {
                    h.col(|ui| self.cab(ui, i, t));
                }
            },
            v.len(),
            |r| {
                let (p, n, (ri, _)) = &v[r.index()];
                let k = (p.puerto, p.proto, p.ip, p.pid);
                r.set_selected(sel == Some(k));
                r.col(|ui| {
                    celda(
                        ui,
                        RichText::new(ri.texto()).color(match ri {
                            Riesgo::Alto => VINO,
                            Riesgo::Medio => OCRE,
                            _ => TENUE,
                        }),
                    )
                });
                r.col(|ui| derecha(ui, p.puerto.to_string()));
                r.col(|ui| celda(ui, p.proto.texto()));
                r.col(|ui| celda(ui, puertos::alcance(p.ip)));
                r.col(|ui| celda(ui, n.clone()));
            },
        );
        let nuevo = clic.map(|i| {
            let p = v[i].0;
            (p.puerto, p.proto, p.ip, p.pid)
        });
        if nuevo.is_some() {
            self.sel_puerto = nuevo;
        }
    }

    fn detalle_puerto(&mut self, ui: &mut Ui, f: &Foto) {
        let Some(k) = self.sel_puerto else {
            vacio(ui, "Elige un puerto para ver quién lo abrió y cómo cerrarlo.");
            return;
        };
        let Some(p) = f.puertos.iter().find(|p| (p.puerto, p.proto, p.ip, p.pid) == k) else {
            vacio(ui, "Ese puerto ya está cerrado.");
            return;
        };
        let (r, t) = puertos::riesgo(p);
        ui.label(RichText::new(format!("Puerto {} {}", p.puerto, p.proto.texto())).heading());
        ui.label(&t);
        ui.colored_label(
            match r {
                Riesgo::Alto => VINO,
                Riesgo::Medio => OCRE,
                _ => COBRE,
            },
            format!("Riesgo {}", r.texto().to_lowercase()),
        );
        dato(ui, "Escucha en", &p.ip.to_string());
        let pr = f.proceso(p.pid);
        dato(ui, "Programa", &pr.map(|x| x.nombre.clone()).unwrap_or_default());
        dato(ui, "Servicios", &pr.map(|x| x.servicios.join(", ")).unwrap_or_default());
        ui.horizontal_wrapped(|ui| {
            if !p.ip.is_loopback() {
                let o = format!("{} {}", p.proto.texto(), p.puerto);
                self.boton_bloqueo(ui, f, "puerto", &o, &format!("Puerto {o}"), "Cerrar a la red", "El firewall de Windows rechazará a otros equipos que intenten entrar por este puerto. El programa sigue abierto. Si compartes archivos, impresora o pantalla por aquí, dejará de funcionar.");
            }
            if let Some(x) = pr { if ui.button("Ver el programa").clicked() { self.sel_proc = Some((x.pid, x.creado_ms)); self.sec = Sec::Procesos; self.buscar.clear(); } }
        });
        let d = format!(
            "Tipo: puerto abierto\nPuerto: {} {}\nQuién puede entrar: {}\nPrograma: {}\nRuta: {}\nServicios: {}\n",
            p.puerto,
            p.proto.texto(),
            puertos::alcance(p.ip),
            pr.map(|x| x.nombre.as_str()).unwrap_or("desconocido"),
            pr.and_then(|x| x.ruta.as_deref()).map(sin_usuario).unwrap_or_default(),
            pr.map(|x| x.servicios.join(", ")).unwrap_or_default()
        );
        self.seccion_ia(ui, &format!("u:{}:{}:{}", p.puerto, p.proto.texto(), pr.map(|x| x.nombre.as_str()).unwrap_or("")), d);
    }

    // ---------------- Servicios ----------------
    fn servicios(&mut self, ui: &mut Ui, f: &Foto) {
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.ver_microsoft, "Mostrar los de Microsoft");
            ui.checkbox(&mut self.ver_drivers, "Mostrar drivers del kernel (capa 0)");
        });
        let mut v = vec![];
        for s in f.servicios.iter() {
            if s.es_driver && !self.ver_drivers {
                continue;
            }
            let fir = self.e.firma(&s.archivo);
            let t = if s.archivo.is_empty() { String::new() } else { fir.map(|x| x.texto()).unwrap_or("…".into()) };
            if !self.ver_microsoft && t.starts_with("Microsoft") {
                continue;
            }
            if self.coincide(&[&s.nombre, &s.titulo, &s.archivo, &t]) {
                v.push((s, t));
            }
        }
        let (c, asc) = self.orden((1, false));
        v.sort_by(|a, b| {
            let o = match c {
                0 => cmp(&a.0.titulo, &b.0.titulo),
                2 => a.0.arranque.cmp(&b.0.arranque),
                3 => cmp(&a.1, &b.1),
                _ => a.0.corriendo.cmp(&b.0.corriendo),
            };
            (if asc { o } else { o.reverse() }).then(cmp(&a.0.titulo, &b.0.titulo))
        });
        let sel = self.sel_serv.clone();
        let clic = tabla(
            ui,
            "servicios",
            &[240.0, 78.0, 140.0],
            |h| {
                for (i, t) in ["Servicio", "Estado", "Arranque", "Firmado por"].iter().enumerate() {
                    h.col(|ui| self.cab(ui, i, t));
                }
            },
            v.len(),
            |r| {
                let (s, t) = &v[r.index()];
                r.set_selected(sel.as_ref() == Some(&s.nombre));
                r.col(|ui| celda(ui, s.titulo.clone()));
                r.col(|ui| celda(ui, if s.corriendo { RichText::new("Activo").color(COBRE) } else { tenue("Detenido") }));
                r.col(|ui| celda(ui, s.arranque.texto()));
                r.col(|ui| celda(ui, t.clone()));
            },
        );
        let nuevo = clic.map(|i| v[i].0.nombre.clone());
        if nuevo.is_some() {
            self.sel_serv = nuevo;
        }
    }

    fn detalle_servicio(&mut self, ui: &mut Ui, f: &Foto) {
        let Some(s) = self.sel_serv.as_ref().and_then(|n| f.servicios.iter().find(|s| &s.nombre == n)).cloned() else {
            vacio(ui, "Elige un servicio para ver qué hace, dónde está y si lo necesitas.");
            return;
        };
        ui.label(RichText::new(&s.titulo).heading());
        if !s.descripcion.is_empty() && !s.descripcion.starts_with('@') {
            ui.label(&s.descripcion);
        }
        if let Some((h, t)) =
            conocidos::buscar(&nombre_archivo(&s.archivo)).filter(|_| !nombre_archivo(&s.archivo).eq_ignore_ascii_case("svchost.exe"))
        {
            ui.label(t);
            ui.colored_label(COBRE, h.texto());
        }
        if s.esencial {
            ui.colored_label(OCRE, "Esencial para Windows o para tu protección. Kratos no lo toca.");
        } else if s.es_driver {
            ui.colored_label(
                OCRE,
                "Driver: corre dentro del kernel. Kratos solo lo muestra, porque quitar el equivocado puede impedir que Windows arranque.",
            );
        }
        if !s.esencial && !s.es_driver {
            let n = s.nombre.clone();
            ui.horizontal_wrapped(|ui| {
                if s.corriendo && ui.button("Detener ahora").clicked() {
                    let t = s.titulo.clone();
                    let n = n.clone();
                    self.pedir(
                        format!("Detener {t}"),
                        "Se detiene por ahora. Puede volver al reiniciar o cuando otro programa lo pida.",
                        "Detener ahora",
                        true,
                        move |e| {
                            e.hacer(move |db| {
                                servicios::detener(&n)?;
                                db.anotar(&format!("Servicio detenido: {t}"));
                                Ok(format!("Detenido: {t}"))
                            })
                        },
                    );
                }
                if !s.corriendo && s.arranque != Arranque::Deshabilitado && ui.button("Iniciar").clicked() {
                    let n = n.clone();
                    self.e.hacer(move |_| {
                        servicios::iniciar(&n)?;
                        Ok(format!("Iniciado: {n}"))
                    });
                }
                if s.arranque != Arranque::Deshabilitado || f.regla("servicio", &n).is_some() {
                    self.boton_bloqueo(
                        ui,
                        f,
                        "servicio",
                        &n,
                        &s.titulo,
                        "Deshabilitar siempre",
                        &match conocidos::buscar(&nombre_archivo(&s.archivo)) {
                            Some((conocidos::Hace::Actualizador, t)) => format!(
                                "{t}\n\nSe detiene y no vuelve a iniciar. Si su programa lo reactiva, Kratos lo deshabilita otra vez."
                            ),
                            _ => {
                                "Se detiene y no vuelve a iniciar. Si su programa lo reactiva, Kratos lo deshabilita otra vez.".to_string()
                            }
                        },
                    );
                }
            });
        }
        ui.separator();
        dato(ui, "Nombre interno", &s.nombre);
        dato(ui, "Arranque", s.arranque.texto());
        dato(ui, "Cuenta con la que corre", &s.cuenta);
        self.archivo(ui, &s.archivo);
        dato(ui, "Comando", &s.comando);
        if s.pid != 0 {
            if let Some(p) = f.proceso(s.pid) {
                let k = (p.pid, p.creado_ms);
                if ui.button(format!("Ver su proceso ({})", p.nombre)).clicked() {
                    self.sel_proc = Some(k);
                    self.sec = Sec::Procesos;
                    self.buscar.clear();
                }
            }
        }
        let fir = self.e.firma(&s.archivo).map(|x| x.texto()).unwrap_or("desconocida".into());
        self.seccion_ia(
            ui,
            &format!("s:{}", s.nombre),
            format!(
                "Tipo: {}\nNombre: {} ({})\nDescripción: {}\nArchivo: {}\nFirma digital: {fir}\nArranque: {}\n",
                if s.es_driver { "driver" } else { "servicio" },
                s.titulo,
                s.nombre,
                s.descripcion,
                sin_usuario(&s.archivo),
                s.arranque.texto()
            ),
        );
    }

    // ---------------- Inicio ----------------
    fn inicio(&mut self, ui: &mut Ui, f: &Foto) {
        ui.checkbox(&mut self.ver_microsoft, "Mostrar las tareas de Microsoft");
        let mut v: Vec<_> =
            f.inicio.iter().filter(|i| (self.ver_microsoft || !i.de_microsoft) && self.coincide(&[&i.nombre, &i.comando])).collect();
        let (c, asc) = self.orden((1, false));
        v.sort_by(|a, b| {
            let o = match c {
                0 => cmp(&a.nombre, &b.nombre),
                2 => a.origen.cmp(&b.origen),
                3 => cmp(&a.cuando, &b.cuando),
                _ => a.activa.cmp(&b.activa),
            };
            (if asc { o } else { o.reverse() }).then(a.origen.cmp(&b.origen)).then(cmp(&a.nombre, &b.nombre))
        });
        let sel = self.sel_ini.clone();
        let clic = tabla(
            ui,
            "inicio",
            &[210.0, 90.0, 136.0],
            |h| {
                for (i, t) in ["Nombre", "Estado", "Origen", "Cuándo"].iter().enumerate() {
                    h.col(|ui| self.cab(ui, i, t));
                }
            },
            v.len(),
            |r| {
                let i = v[r.index()];
                r.set_selected(sel.as_ref() == Some(&clave_ini(i)));
                r.col(|ui| celda(ui, i.nombre.clone()));
                r.col(|ui| celda(ui, if i.activa { RichText::new("Activo").color(COBRE) } else { tenue("Desactivado") }));
                r.col(|ui| celda(ui, i.origen.texto()));
                r.col(|ui| celda(ui, tenue(i.cuando.clone())));
            },
        );
        let nuevo = clic.map(|i| clave_ini(v[i]));
        if nuevo.is_some() {
            self.sel_ini = nuevo;
        }
    }

    fn detalle_inicio(&mut self, ui: &mut Ui, f: &Foto) {
        let Some(i) = self.sel_ini.as_ref().and_then(|k| f.inicio.iter().find(|i| &clave_ini(i) == k)).cloned() else {
            vacio(ui, "Elige una entrada para ver qué abre y evitar que arranque sola.");
            return;
        };
        ui.label(RichText::new(&i.nombre).heading());
        if let Some((h, t)) = conocidos::buscar(&nombre_archivo(&i.archivo)) {
            ui.label(t);
            ui.colored_label(COBRE, h.texto());
        }
        let tipo = match i.origen {
            Origen::Tarea => "tarea",
            _ => "inicio",
        };
        let win = i.id.to_lowercase().starts_with(r"\microsoft\windows\");
        if i.origen == Origen::RegistroUnaVez {
            ui.label(tenue("Se ejecuta una sola vez y Windows la borra. No hace falta bloquearla."));
        } else if win {
            ui.colored_label(OCRE, "Es una tarea de Windows. Kratos la muestra, pero no la desactiva.");
        } else if i.activa || f.regla(tipo, &i.id).is_some() {
            self.boton_bloqueo(ui, f, tipo, &i.id, &i.nombre, "Que no se abra sola", "No volverá a abrirse por su cuenta. Podrás seguir abriendo el programa tú. Si el programa la reactiva, Kratos la desactiva otra vez.");
        } else {
            ui.label(tenue("Ya está desactivada, pero no por Kratos: si el programa la reactiva, volverá."));
        }
        ui.separator();
        dato(ui, "Cuándo", &i.cuando);
        dato(ui, "Origen", i.origen.texto());
        if i.origen == Origen::Tarea {
            dato(ui, "Ubicación de la tarea", &i.id);
        }
        self.archivo(ui, &i.archivo);
        dato(ui, "Comando", &i.comando);
        let fir = self.e.firma(&i.archivo).map(|x| x.texto()).unwrap_or("desconocida".into());
        self.seccion_ia(
            ui,
            &format!("i:{}", clave_ini(&i)),
            format!(
                "Tipo: inicio automático ({})\nNombre: {}\nArchivo: {}\nFirma digital: {fir}\nCuándo: {}\n",
                i.origen.texto(),
                i.nombre,
                sin_usuario(&i.archivo),
                i.cuando
            ),
        );
    }

    // ---------------- Bloqueos y ajustes ----------------
    fn bloqueos(&mut self, ui: &mut Ui, f: &Foto) {
        if f.reglas.is_empty() {
            ui.label("No has bloqueado nada. Lo que bloquees desde las otras secciones aparece aquí, con su botón para deshacerlo.");
        }
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for r in f.reglas.iter() {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 230.0).max(200.0));
                        ui.label(sub(&r.etiqueta));
                        let mut t = format!("{}, desde {}", reglas::titulo(&r.tipo), fecha_local(r.creada));
                        if r.veces > 0 {
                            t += &if r.veces == 1 {
                                format!(". Intentó volver una vez, el {}", fecha_local(r.ultima))
                            } else {
                                format!(". Intentó volver {} veces, la última el {}", r.veces, fecha_local(r.ultima))
                            };
                        }
                        ui.label(tenue(t));
                        if !r.objetivo.eq(&r.etiqueta) {
                            ui.label(tenue(r.objetivo.split('|').next_back().unwrap_or("").to_string()).small());
                        }
                    });
                    if ui.button("Deshacer").clicked() {
                        let r = r.clone();
                        self.e.hacer(move |db| {
                            reglas::deshacer(db, &r)?;
                            Ok(format!("Quedó como estaba: {}", r.etiqueta))
                        });
                    }
                    if ["servicio", "tarea", "inicio"].contains(&r.tipo.as_str())
                        && ui
                            .button("Olvidar")
                            .on_hover_text("Quita el bloqueo de la lista sin cambiar Windows. Úsalo si ya desinstalaste el programa.")
                            .clicked()
                    {
                        let r = r.clone();
                        self.e.hacer(move |db| {
                            reglas::olvidar(db, &r)?;
                            Ok(format!("Olvidado: {}", r.etiqueta))
                        });
                    }
                });
                ui.separator();
            }
            ui.add_space(14.0);
            ui.label(sub("Lo que ha pasado"));
            for (t, x) in f.registro.iter() {
                ui.horizontal(|ui| {
                    ui.label(tenue(fecha_local(*t)));
                    ui.label(x);
                });
            }
        });
    }

    fn ajustes(&mut self, ui: &mut Ui, f: &Foto) {
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(640.0);
            ui.label(sub("Vigilancia de fondo"));
            if f.servicio_activo { ui.colored_label(COBRE, "El servicio está activo: anota la red y mantiene los bloqueos aunque cierres esta ventana."); }
            else { ui.colored_label(OCRE, "El servicio no está activo. Kratos anota la red y mantiene los bloqueos solo mientras esta ventana esté abierta. Usa el instalador para dejarlo fijo."); }
            ui.label(tenue(format!("El historial guarda {} días y vive en {}. No sale de tu equipo.", kratos_core::motor::DIAS_HISTORIAL, dir_datos().display())));
            ui.add_space(16.0);
            ui.label(sub("IA para explicar"));
            ui.label("La IA explica y da los pasos. No puede detener ni cambiar nada.");
            let antes = self.ia.proveedor;
            for (p, t, d) in [(Proveedor::Ninguno, "Sin IA", "Kratos no se conecta a internet."),
                (Proveedor::OpenAI, "OpenAI", "GPT-6.1 Terra. Puede buscar en internet."),
                (Proveedor::DeepSeek, "DeepSeek", "Flash o Pro. Puede buscar en internet."),
                (Proveedor::Claude, "Claude", "De Anthropic. Aquí responde de memoria."),
                (Proveedor::Local, "En este equipo", "Con Ollama o LM Studio. Nada sale de tu computador."),
                (Proveedor::Otro, "Otra", "Cualquier servicio compatible con la API de OpenAI.")] {
                ui.horizontal(|ui| { ui.radio_value(&mut self.ia.proveedor, p, t); ui.label(tenue(d)); });
            }
            if self.ia.proveedor != antes { self.clave.clear(); }
            let prov = self.ia.proveedor;
            if prov != Proveedor::Ninguno {
                ui.add_space(6.0);
                let (lista, niveles) = (ia::modelos(prov), ia::razonamientos(prov));
                let x = self.ia.perfil_mut();
                let clave = &mut self.clave;
                egui::Grid::new(("ia", prov)).num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                    if lista.is_empty() {
                        ui.label("Dirección"); ui.add(egui::TextEdit::singleline(&mut x.url).desired_width(380.0)); ui.end_row();
                        ui.label("Modelo"); ui.add(egui::TextEdit::singleline(&mut x.modelo).desired_width(380.0).hint_text("El nombre exacto del modelo")); ui.end_row();
                    } else {
                        ui.label("Modelo");
                        let act = lista.iter().find(|m| m.1 == x.modelo);
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt("modelo").width(170.0).selected_text(act.map(|m| m.0).unwrap_or(&x.modelo).to_string()).show_ui(ui, |ui| {
                                for m in lista { ui.selectable_value(&mut x.modelo, m.1.to_string(), m.0); }
                            });
                            if let Some(m) = act { ui.label(tenue(m.2)); }
                        });
                        ui.end_row();
                    }
                    if !niveles.is_empty() {
                        ui.label("Razonamiento");
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt("razonamiento").width(170.0).selected_text(niveles.iter().find(|n| n.0 == x.razonamiento).map(|n| n.1).unwrap_or("Bajo")).show_ui(ui, |ui| {
                                for n in niveles { ui.selectable_value(&mut x.razonamiento, n.0.to_string(), n.1); }
                            });
                            ui.label(tenue("Más alto: piensa mejor, tarda y cuesta más."));
                        });
                        ui.end_row();
                    }
                    if ia::busca(prov) {
                        ui.label("Internet"); ui.checkbox(&mut x.buscar, "Buscar en la web si no reconoce el programa"); ui.end_row();
                    }
                    if prov != Proveedor::Local {
                        ui.label("Clave de API"); ui.add(egui::TextEdit::singleline(clave).password(true).desired_width(380.0).hint_text(if x.clave_cifrada.is_empty() { "Pégala aquí" } else { "Guardada. Escribe otra para cambiarla" })); ui.end_row();
                    }
                });
                let web = match prov { Proveedor::OpenAI => "https://platform.openai.com/api-keys", Proveedor::DeepSeek => "https://platform.deepseek.com/api_keys", _ => "" };
                if !web.is_empty() && ui.link("Conseguir una clave").on_hover_text(web).clicked() { abrir_web(web); }
                ui.label(tenue("La clave se guarda cifrada con tu usuario de Windows. El proveedor cobra cada pregunta y cada búsqueda a tu cuenta.").small());
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let guardar = ui.button("Guardar").clicked();
                let probar = prov != Proveedor::Ninguno && ui.button("Guardar y probar").on_hover_text("Hace una pregunta mínima para confirmar que la clave sirve.").clicked();
                if self.ia != self.ia_lista || !self.clave.trim().is_empty() { ui.colored_label(OCRE, "Hay cambios sin guardar"); }
                if !guardar && !probar { return; }
                let r = (|| -> anyhow::Result<()> {
                    if prov != Proveedor::Ninguno { ia::validar_url(self.ia.perfil().url.trim())?; }
                    if !self.clave.trim().is_empty() { let c = std::mem::take(&mut self.clave); self.ia.perfil_mut().poner_clave(&c)?; }
                    self.ia.guardar()
                })();
                match r {
                    Err(x) => self.e.d.lock().unwrap().aviso = Some((false, x.to_string())),
                    Ok(()) => {
                        self.ia_lista = self.ia.clone();
                        if probar { let c = self.ia.clone(); self.e.hacer(move |_| { ia::probar(&c)?; Ok("La IA respondió bien. Ya puedes usarla.".into()) }); }
                        else { self.e.d.lock().unwrap().aviso = Some((true, "Guardado".into())); }
                    }
                }
            });
            ui.add_space(16.0);
            ui.label(sub("Modo avanzado (driver)"));
            ui.label("Todavía no existe. Kratos no tiene nada propio dentro del kernel.");
            ui.add_space(16.0);
            ui.label(tenue(format!("Kratos {}. No se actualiza solo ni busca versiones nuevas.", kratos_core::VERSION)));
        });
    }

    fn dialogos(&mut self, ctx: &egui::Context) {
        // Mismo margen por los cuatro lados.
        let marco = || egui::Frame::popup(&ctx.style()).inner_margin(20.0);
        let principal =
            |ui: &mut Ui, t: &str, c: Color32| ui.add(egui::Button::new(RichText::new(t).color(Color32::WHITE)).fill(c)).clicked();
        if let Some(mut c) = self.confirmar.take() {
            let mut sigue = true;
            let m = egui::Modal::new("confirmar".into()).frame(marco()).show(ctx, |ui| {
                ui.set_width(420.0);
                ui.label(RichText::new(&c.titulo).heading());
                ui.label(&c.texto);
                ui.add_space(10.0);
                egui::Sides::new().show(
                    ui,
                    |_| {},
                    |ui| {
                        if principal(ui, &c.boton, if c.peligro { VINO } else { COBRE }) {
                            if let Some(a) = c.accion.take() {
                                a(&self.e);
                            }
                            sigue = false;
                        }
                        if ui.button("Cancelar").clicked() {
                            sigue = false;
                        }
                    },
                );
            });
            if sigue && !m.should_close() {
                self.confirmar = Some(c);
            }
        }
        if let Some((k, d, web)) = self.ver_envio.take() {
            let mut sigue = true;
            let x = self.ia_lista.perfil();
            let m = egui::Modal::new("envio".into()).frame(marco()).show(ctx, |ui| {
                ui.set_width(460.0);
                ui.label(RichText::new("Esto es lo que se envía").heading());
                ui.label(if self.ia_lista.proveedor == Proveedor::Local {
                    "Va a la IA de este equipo.".to_string()
                } else {
                    format!("Va a {} ({}). Tu nombre de usuario se quita de las rutas.", x.url, x.modelo)
                });
                if web {
                    ui.label("La IA buscará en internet con estos datos.");
                } else if x.buscar && ia::busca(self.ia_lista.proveedor) {
                    ui.label("Si no lo reconoce, la IA lo buscará en internet.");
                }
                ui.add_space(4.0);
                egui::Frame::new().fill(PIEDRA).inner_margin(10.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(d.trim_end());
                });
                ui.add_space(10.0);
                egui::Sides::new().show(
                    ui,
                    |_| {},
                    |ui| {
                        if principal(ui, "Enviar", COBRE) {
                            self.e.preguntar_ia(self.ia_lista.clone(), k.clone(), d.clone(), web);
                            sigue = false;
                        }
                        if ui.button("Cancelar").clicked() {
                            sigue = false;
                        }
                    },
                );
            });
            if sigue && !m.should_close() {
                self.ver_envio = Some((k, d, web));
            }
        }
    }
}

/// Abre un enlace con el navegador de siempre. Pasa por el Explorador para que el navegador
/// no herede los permisos de administrador de Kratos.
fn abrir_web(url: &str) {
    use std::os::windows::process::CommandExt;
    let limpio = url.starts_with("https://") || url.starts_with("http://");
    if limpio && url.chars().all(|c| c.is_ascii_graphic() && !matches!(c, '"' | '<' | '>' | '^' | '`')) {
        let _ = std::process::Command::new(std::path::Path::new(&dir_windows()).join("explorer.exe")).raw_arg(format!("\"{url}\"")).spawn();
    }
}

/// Texto de la IA con las citas [n] como enlaces, y las fuentes al final.
fn respuesta(ui: &mut Ui, r: &ia::Respuesta) {
    for l in r.texto.lines() {
        let c = l.trim().trim_end_matches(':');
        let titulo = c.starts_with('#')
            || (c.len() > 4 && c.starts_with("**") && c.ends_with("**"))
            || [
                "Qué es",
                "¿Es necesario?",
                "Qué pasa si lo quitas",
                "Cómo detenerlo",
                "Cómo evitar que vuelva",
                "Cómo saber si es legítimo",
            ]
            .contains(&c);
        let l = l.replace("**", "").replace('`', "");
        let l = l.trim_start_matches('#').trim();
        if l.is_empty() {
            continue;
        }
        if titulo {
            ui.add_space(4.0);
            ui.label(sub(l));
            continue;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let mut resto = l;
            while let Some((a, n, z)) = marca(resto, r.fuentes.len()) {
                if a > 0 {
                    ui.add(egui::Label::new(&resto[..a]).selectable(true));
                }
                let (t, u) = &r.fuentes[n - 1];
                if ui.link(format!("[{n}]")).on_hover_text(format!("{t}\n{u}")).clicked() {
                    abrir_web(u);
                }
                resto = &resto[z..];
            }
            if !resto.is_empty() {
                ui.add(egui::Label::new(resto).selectable(true));
            }
        });
    }
    if !r.fuentes.is_empty() {
        ui.add_space(4.0);
        ui.label(tenue("Fuentes").small());
        for (i, (t, u)) in r.fuentes.iter().enumerate() {
            if ui
                .add(egui::Label::new(RichText::new(format!("[{}] {t}", i + 1)).color(COBRE).underline()).wrap().sense(Sense::click()))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(u)
                .clicked()
            {
                abrir_web(u);
            }
        }
    }
}

/// Primera marca [n] válida: (inicio, n, fin).
fn marca(t: &str, max: usize) -> Option<(usize, usize, usize)> {
    t.match_indices('[').find_map(|(a, _)| {
        let z = a + t[a..].find(']')?;
        let n: usize = t[a + 1..z].parse().ok()?;
        (1..=max).contains(&n).then_some((a, n, z + 1))
    })
}

fn clave_ini(i: &Entrada) -> String {
    format!("{:?}|{}|{}", i.origen, i.id, i.nombre)
}

fn vacio(ui: &mut Ui, t: &str) {
    ui.add_space(24.0);
    ui.label(tenue(t));
}

/// Altura de cada fila. Van pegadas, sin huecos donde se pierda el mouse.
const FILA: f32 = 30.0;

/// La fila bajo el mouse se calcula por posición y no celda por celda. Así el resaltado no
/// parpadea al cruzar bordes de columna y el clic cuenta en toda la fila. Devuelve la fila con clic.
fn tabla(
    ui: &mut Ui,
    id: &str,
    anchos: &[f32],
    cab: impl FnOnce(&mut egui_extras::TableRow<'_, '_>),
    n: usize,
    mut fila: impl FnMut(&mut egui_extras::TableRow<'_, '_>),
) -> Option<usize> {
    ui.push_id(id, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let zona = ui.available_rect_before_wrap();
        let cuerpo = egui::Rect::from_min_max(egui::pos2(zona.left(), zona.top() + FILA), zona.max);
        let mem = ui.id().with("origen");
        let origen: Option<f32> = ui.data(|d| d.get_temp(mem));
        let mouse = ui.ctx().pointer_hover_pos().filter(|p| cuerpo.contains(*p) && ui.ctx().layer_id_at(*p) == Some(ui.layer_id()));
        let encima =
            mouse.zip(origen).map(|(p, o)| ((p.y - o) / FILA).floor()).filter(|i| *i >= 0.0 && (*i as usize) < n).map(|i| i as usize);
        if mouse.is_some() {
            ui.data_mut(|d| d.insert_temp(egui::Id::new("mouse_en_tabla"), true));
        }
        let mut visto = None;
        let mut t =
            TableBuilder::new(ui).striped(true).sense(Sense::click()).cell_layout(Layout::left_to_right(Align::Center)).auto_shrink(false);
        for a in anchos {
            t = t.column(Column::initial(*a).at_least(44.0).clip(true).resizable(true));
        }
        t.column(Column::remainder().at_least(80.0).clip(true)).header(FILA, |mut h| cab(&mut h)).body(|b| {
            b.rows(FILA, n, |mut r| {
                let i = r.index();
                r.set_hovered(encima == Some(i));
                fila(&mut r);
                visto = Some(r.response().rect.center().y - (i as f32 + 0.5) * FILA);
            })
        });
        if let Some(v) = visto {
            ui.data_mut(|d| d.insert_temp(mem, v));
        }
        // Un arrastre para ajustar una columna no cuenta como clic.
        encima.filter(|_| ui.input(|i| i.pointer.primary_clicked()))
    })
    .inner
}

/// Enviado hacia arriba, recibido hacia abajo: se ve de un vistazo si algo habla estando quieto.
fn grafica(ui: &mut Ui, s: &[(u64, u64)], desde: i64, hasta: i64) {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 104.0), Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 3.0, PIEDRA);
    let (medio, alto) = (r.center().y, r.height() / 2.0 - 16.0);
    // Cada mitad con su propia escala: lo enviado suele ser mucho menor que lo recibido.
    let (me, mr) = (s.iter().map(|x| x.0).max().unwrap_or(0).max(1), s.iter().map(|x| x.1).max().unwrap_or(0).max(1));
    let w = r.width() / s.len().max(1) as f32;
    let h = |v: u64, m: u64| if v == 0 { 0.0 } else { ((v as f32 / m as f32).sqrt() * alto).max(1.5) };
    for (i, (e, rc)) in s.iter().enumerate() {
        let x = r.left() + i as f32 * w;
        let b = |a: f32, z: f32| egui::Rect::from_min_max(egui::pos2(x + 0.5, a), egui::pos2(x + w - 0.5, z));
        p.rect_filled(b(medio - h(*e, me), medio), 0.0, OCRE);
        p.rect_filled(b(medio, medio + h(*rc, mr)), 0.0, COBRE);
    }
    p.hline(r.x_range(), medio, egui::Stroke::new(1.0_f32, LINEA));
    let fu = egui::FontId::proportional(12.0);
    let (te, tr) = s.iter().fold((0, 0), |a, x| (a.0 + x.0, a.1 + x.1));
    p.text(r.left_top() + egui::vec2(8.0, 4.0), egui::Align2::LEFT_TOP, format!("Enviado {}", bytes(te)), fu.clone(), OCRE);
    p.text(r.left_bottom() + egui::vec2(8.0, -4.0), egui::Align2::LEFT_BOTTOM, format!("Recibido {}", bytes(tr)), fu.clone(), COBRE);
    if let (Some(q), false) = (resp.hover_pos(), s.is_empty()) {
        let i = (((q.x - r.left()) / w) as usize).min(s.len() - 1);
        let t = desde + (hasta - desde) * i as i64 / s.len() as i64;
        resp.on_hover_text_at_pointer(format!("{}\nEnviado {}\nRecibido {}", fecha_local(t), bytes(s[i].0), bytes(s[i].1)));
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        ctx.data_mut(|d| {
            let e = d.remove_temp::<bool>(egui::Id::new("mouse_en_tabla")).unwrap_or(false);
            d.insert_temp(egui::Id::new("mouse_antes"), e);
        });
        let (f, aviso) = {
            let d = self.e.d.lock().unwrap();
            (Foto::de(&d), d.aviso.clone())
        };
        egui::SidePanel::left("menu")
            .exact_width(176.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(MAR).inner_margin(egui::Margin::symmetric(10, 16)))
            .show(ctx, |ui| {
                ui.label(RichText::new("Kratos").size(26.0).family(egui::FontFamily::Name("fuerte".into())).color(Color32::WHITE));
                ui.add_space(18.0);
                for (s, t) in SECCIONES {
                    let act = self.sec == s;
                    let n = match s {
                        Sec::Bloqueos if !f.reglas.is_empty() => format!("{t} ({})", f.reglas.len()),
                        _ => t.to_string(),
                    };
                    let b = egui::Button::new(RichText::new(n).color(if act { MAR } else { Color32::WHITE }))
                        .fill(if act { MARCA } else { MAR })
                        .stroke(egui::Stroke::NONE)
                        .min_size(egui::vec2(156.0, 32.0));
                    let r = ui
                        .with_layout(Layout::top_down_justified(Align::LEFT), |ui| {
                            ui.scope(|ui| {
                                ui.visuals_mut().override_text_color = None;
                                ui.add(b)
                            })
                            .inner
                        })
                        .inner;
                    if r.clicked() {
                        self.sec = s;
                        self.buscar.clear();
                    }
                }
                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    let t = if f.servicio_activo { "Vigilando siempre" } else { "Vigilando mientras esté abierto" };
                    ui.add(egui::Label::new(RichText::new(t).small().color(MARCA)).wrap());
                    if f.ocupado {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(RichText::new("Trabajando…").color(Color32::WHITE));
                        });
                    }
                });
            });
        if let Some((ok, t)) = aviso {
            let ahora = ctx.input(|i| i.time);
            if self.aviso_texto != t {
                self.aviso_desde = ahora;
                self.aviso_texto = t.clone();
            }
            let mut cerrar = ok && ahora - self.aviso_desde > 6.0;
            egui::TopBottomPanel::bottom("aviso").frame(egui::Frame::new().fill(if ok { COBRE } else { VINO }).inner_margin(10.0)).show(
                ctx,
                |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(t).color(Color32::WHITE));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Cerrar").clicked() {
                                cerrar = true;
                            }
                        });
                    });
                },
            );
            if cerrar {
                self.e.d.lock().unwrap().aviso = None;
                self.aviso_texto.clear();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs(1));
            }
        }
        if !matches!(self.sec, Sec::Bloqueos | Sec::Ajustes) {
            egui::SidePanel::right("detalle")
                .default_width(390.0)
                .width_range(300.0..=620.0)
                .frame(egui::Frame::new().fill(Color32::WHITE).inner_margin(16.0))
                .show(ctx, |ui| {
                    if self.sec == Sec::Red {
                        self.detalle_red(ui, &f);
                        return;
                    }
                    egui::ScrollArea::vertical().id_salt(self.sec).auto_shrink(false).show(ui, |ui| match self.sec {
                        Sec::Procesos => self.detalle_proceso(ui, &f),
                        Sec::Puertos => self.detalle_puerto(ui, &f),
                        Sec::Servicios => self.detalle_servicio(ui, &f),
                        _ => self.detalle_inicio(ui, &f),
                    });
                });
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(HOJA).inner_margin(16.0)).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(SECCIONES.iter().find(|x| x.0 == self.sec).unwrap().1).heading());
                if !matches!(self.sec, Sec::Bloqueos | Sec::Ajustes) {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Actualizar").clicked() {
                            self.e.actualizar();
                        }
                        ui.add(egui::TextEdit::singleline(&mut self.buscar).hint_text("Buscar").desired_width(200.0));
                    });
                }
            });
            ui.add_space(4.0);
            match self.sec {
                Sec::Procesos => self.procesos(ui, &f),
                Sec::Red => self.red(ui, &f),
                Sec::Puertos => self.puertos(ui, &f),
                Sec::Servicios => self.servicios(ui, &f),
                Sec::Inicio => self.inicio(ui, &f),
                Sec::Bloqueos => self.bloqueos(ui, &f),
                Sec::Ajustes => self.ajustes(ui, &f),
            }
        });
        self.dialogos(ctx);
    }
}

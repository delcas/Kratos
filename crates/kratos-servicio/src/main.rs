//! Servicio de Kratos. Anota la red y mantiene los bloqueos aunque la ventana esté cerrada.
//! No abre puertos ni recibe órdenes de otros programas: solo lee sus reglas de una
//! base de datos que únicamente pueden escribir los administradores.
use anyhow::{Context, Result};
use kratos_core::{db::Db, motor, reglas, NOMBRE_SERVICIO};
use std::ffi::{OsStr, OsString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use windows_service::service::*;
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_service::{define_windows_service, service_dispatcher};

define_windows_service!(entrada, principal);

fn main() -> Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("instalar") => instalar(),
        Some("desinstalar") => desinstalar(),
        Some("restaurar") => restaurar(),
        Some(_) => {
            println!("Uso: kratos-servicio [instalar | desinstalar | restaurar]");
            Ok(())
        }
        None => service_dispatcher::start(NOMBRE_SERVICIO, entrada)
            .context("Este programa lo inicia Windows. Para instalarlo: kratos-servicio instalar"),
    }
}

fn estado(e: ServiceState, codigo: u32) -> ServiceStatus {
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: e,
        controls_accepted: if e == ServiceState::Running {
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
        } else {
            ServiceControlAccept::empty()
        },
        exit_code: ServiceExitCode::Win32(codigo),
        checkpoint: 0,
        wait_hint: Duration::from_secs(15),
        process_id: None,
    }
}

fn principal(_: Vec<OsString>) {
    let parar = Arc::new(AtomicBool::new(false));
    let p = parar.clone();
    let Ok(h) = service_control_handler::register(NOMBRE_SERVICIO, move |c| match c {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            p.store(true, Ordering::Relaxed);
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    }) else {
        return;
    };
    let _ = h.set_service_status(estado(ServiceState::Running, 0));
    let r = motor::correr(parar, "servicio");
    let _ = h.set_service_status(estado(ServiceState::Stopped, if r.is_ok() { 0 } else { 1 }));
}

fn instalar() -> Result<()> {
    kratos_core::util::preparar_dir_datos()?;
    let m = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE)
        .context("Hace falta abrirlo como administrador")?;
    let info = ServiceInfo {
        name: NOMBRE_SERVICIO.into(),
        display_name: "Kratos".into(),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: std::env::current_exe()?,
        launch_arguments: vec![],
        dependencies: vec![],
        account_name: None,
        account_password: None,
    };
    let acc = ServiceAccess::CHANGE_CONFIG | ServiceAccess::START | ServiceAccess::QUERY_STATUS;
    let s = match m.open_service(NOMBRE_SERVICIO, acc) {
        Ok(s) => {
            s.change_config(&info)?;
            s
        }
        Err(_) => m.create_service(&info, acc)?,
    };
    s.set_description("Guarda en este equipo el historial de red por programa y mantiene los bloqueos que pusiste en Kratos.")?;
    let otra_vez = |n| ServiceAction { action_type: ServiceActionType::Restart, delay: Duration::from_secs(n) };
    s.update_failure_actions(ServiceFailureActions {
        reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(86400)),
        reboot_msg: None,
        command: None,
        actions: Some(vec![otra_vez(5), otra_vez(30), otra_vez(120)]),
    })?;
    if s.query_status()?.current_state == ServiceState::Stopped {
        s.start::<&OsStr>(&[])?;
    }
    println!("Servicio instalado.");
    Ok(())
}

fn desinstalar() -> Result<()> {
    let m = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    let Ok(s) = m.open_service(NOMBRE_SERVICIO, ServiceAccess::STOP | ServiceAccess::DELETE | ServiceAccess::QUERY_STATUS) else {
        return Ok(());
    };
    if s.query_status()?.current_state != ServiceState::Stopped {
        let _ = s.stop();
        for _ in 0..60 {
            if s.query_status()?.current_state == ServiceState::Stopped {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    s.delete()?;
    println!("Servicio quitado.");
    Ok(())
}

/// Devuelve Windows a como estaba antes de los bloqueos de Kratos.
fn restaurar() -> Result<()> {
    let db = Db::abrir()?;
    let mut fallas = 0;
    for r in db.reglas()? {
        match reglas::deshacer(&db, &r) {
            Ok(_) => println!("Restaurado: {}", r.etiqueta),
            Err(e) => {
                fallas += 1;
                println!("No se pudo restaurar {}: {e}", r.etiqueta)
            }
        }
    }
    if fallas > 0 {
        std::process::exit(2);
    }
    Ok(())
}

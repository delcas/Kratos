//! Firma digital Authenticode, incluida la de catálogo que usan muchos archivos de Windows.
use crate::util::*;
use std::ffi::c_void;
use windows::core::{GUID, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Cryptography::Catalog::*;
use windows::Win32::Security::Cryptography::{CertGetNameStringW, CERT_NAME_SIMPLE_DISPLAY_TYPE};
use windows::Win32::Security::WinTrust::*;
use windows::Win32::Storage::FileSystem::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EstadoFirma {
    Valida,
    SinFirma,
    Alterada,
    NoConfiable,
    NoSePudo,
}

#[derive(Clone, Debug)]
pub struct Firma {
    pub estado: EstadoFirma,
    pub firmante: String,
}

impl Firma {
    pub fn texto(&self) -> String {
        match self.estado {
            EstadoFirma::Valida if self.firmante.is_empty() => "Válida".into(),
            EstadoFirma::Valida => self.firmante.clone(),
            EstadoFirma::SinFirma => "Sin firma".into(),
            EstadoFirma::Alterada => "Archivo alterado".into(),
            EstadoFirma::NoConfiable => "Firma no confiable".into(),
            EstadoFirma::NoSePudo => "No se pudo revisar".into(),
        }
    }
}

unsafe fn confiar(d: &mut WINTRUST_DATA) -> (i32, String) {
    let mut accion: GUID = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let ventana = HWND(-1isize as *mut c_void);
    d.dwStateAction = WTD_STATEACTION_VERIFY;
    let r = WinVerifyTrust(ventana, &mut accion, d as *mut _ as *mut c_void);
    let mut quien = String::new();
    let prov = WTHelperProvDataFromStateData(d.hWVTStateData);
    if !prov.is_null() {
        let f = WTHelperGetProvSignerFromChain(prov, 0, false, 0);
        if !f.is_null() && (*f).csCertChain > 0 {
            let c = WTHelperGetProvCertFromChain(f, 0);
            if !c.is_null() && !(*c).pCert.is_null() {
                let mut b = [0u16; 256];
                CertGetNameStringW((*c).pCert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, Some(&mut b));
                quien = desde_ancho(&b);
            }
        }
    }
    d.dwStateAction = WTD_STATEACTION_CLOSE;
    WinVerifyTrust(ventana, &mut accion, d as *mut _ as *mut c_void);
    (r, quien)
}

fn base() -> WINTRUST_DATA {
    WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        // Sin consultas a internet: Kratos no genera tráfico por revisar firmas.
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    }
}

pub fn revisar(ruta: &str) -> Firma {
    unsafe {
        let r = HSTRING::from(ruta);
        let mut fi = WINTRUST_FILE_INFO {
            cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
            pcwszFilePath: PCWSTR(r.as_ptr()),
            ..Default::default()
        };
        let mut d = base();
        d.dwUnionChoice = WTD_CHOICE_FILE;
        d.Anonymous.pFile = &mut fi;
        let (cod, quien) = confiar(&mut d);
        let f = |estado| Firma { estado, firmante: quien.clone() };
        if cod == 0 {
            return f(EstadoFirma::Valida);
        }
        if cod == TRUST_E_BAD_DIGEST.0 {
            return f(EstadoFirma::Alterada);
        }
        if cod == TRUST_E_NOSIGNATURE.0 || cod == TRUST_E_SUBJECT_FORM_UNKNOWN.0 || cod == TRUST_E_PROVIDER_UNKNOWN.0 {
            return por_catalogo(&r).unwrap_or(Firma { estado: EstadoFirma::NoSePudo, firmante: String::new() });
        }
        if cod == CRYPT_E_FILE_ERROR.0 || cod == ERROR_ACCESS_DENIED.to_hresult().0 || cod == ERROR_FILE_NOT_FOUND.to_hresult().0 {
            return f(EstadoFirma::NoSePudo);
        }
        f(EstadoFirma::NoConfiable)
    }
}

unsafe fn por_catalogo(ruta: &HSTRING) -> Option<Firma> {
    let h = Asa(CreateFileW(
        ruta,
        FILE_GENERIC_READ.0,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        None,
        OPEN_EXISTING,
        FILE_ATTRIBUTE_NORMAL,
        None,
    )
    .ok()?);
    let mut adm = 0isize;
    let sha = HSTRING::from("SHA256");
    CryptCATAdminAcquireContext2(&mut adm, None, &sha, None, None).ok()?;
    let res = (|| {
        let mut n = 0u32;
        let _ = CryptCATAdminCalcHashFromFileHandle2(adm, h.0, &mut n, None, None);
        if n == 0 || n > 64 {
            return None;
        }
        let mut hash = vec![0u8; n as usize];
        CryptCATAdminCalcHashFromFileHandle2(adm, h.0, &mut n, Some(hash.as_mut_ptr()), None).ok()?;
        let cat = CryptCATAdminEnumCatalogFromHash(adm, &hash, None, None);
        if cat == 0 {
            return Some(Firma { estado: EstadoFirma::SinFirma, firmante: String::new() });
        }
        let mut info = CATALOG_INFO { cbStruct: size_of::<CATALOG_INFO>() as u32, ..Default::default() };
        let ok = CryptCATCatalogInfoFromContext(cat, &mut info, 0).is_ok();
        let salida = if ok {
            let etiqueta = HSTRING::from(hash.iter().map(|b| format!("{b:02X}")).collect::<String>());
            let mut ci = WINTRUST_CATALOG_INFO {
                cbStruct: size_of::<WINTRUST_CATALOG_INFO>() as u32,
                pcwszCatalogFilePath: PCWSTR(info.wszCatalogFile.as_ptr()),
                pcwszMemberTag: PCWSTR(etiqueta.as_ptr()),
                pcwszMemberFilePath: PCWSTR(ruta.as_ptr()),
                hMemberFile: h.0,
                pbCalculatedFileHash: hash.as_mut_ptr(),
                cbCalculatedFileHash: n,
                hCatAdmin: adm,
                ..Default::default()
            };
            let mut d = base();
            d.dwUnionChoice = WTD_CHOICE_CATALOG;
            d.Anonymous.pCatalog = &mut ci;
            let (cod, quien) = confiar(&mut d);
            Some(Firma { estado: if cod == 0 { EstadoFirma::Valida } else { EstadoFirma::NoConfiable }, firmante: quien })
        } else {
            None
        };
        let _ = CryptCATAdminReleaseCatalogContext(adm, cat, 0);
        salida
    })();
    let _ = CryptCATAdminReleaseContext(adm, 0);
    res
}

pub fn sha256(ruta: &str) -> anyhow::Result<String> {
    // certutil ya viene con Windows; así no se agrega otra dependencia de cifrado.
    if ruta.contains('"') {
        anyhow::bail!("Ruta no válida");
    }
    let s = ejecutar_oculto(&system32("certutil.exe"), &["-hashfile", &format!("\"{ruta}\""), "SHA256"])?;
    s.lines()
        .map(|l| l.replace(' ', ""))
        .find(|l| l.len() == 64 && l.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| anyhow::anyhow!("No se pudo calcular la huella"))
}

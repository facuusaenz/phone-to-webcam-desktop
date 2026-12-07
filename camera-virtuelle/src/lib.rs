//! Webcam virtuelle Windows de Phone to Webcam.
//!
//! Cette DLL COM est une source Media Foundation. Windows 11 la charge dans le service
//! « Frame Server » quand une application (Zoom, Teams, Caméra Windows...) ouvre la webcam
//! « Phone to Webcam », créée par le récepteur avec `MFCreateVirtualCamera`.
//!
//! La source lit les images écrites par le récepteur dans la mémoire partagée
//! (voir le crate `ptw_image_partagee`) et les fournit en NV12.
//!
//! Structure inspirée de l'exemple VCamSample de Simon Mourier (licence MIT).

#![cfg(windows)]
#![allow(non_snake_case)]

mod activateur;
mod commun;
mod flux;
mod generateur;
mod source;

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_POINTER, ERROR_SUCCESS, HINSTANCE, HMODULE, MAX_PATH,
    S_FALSE, S_OK, WIN32_ERROR,
};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey, RegCreateKeyExW,
    RegDeleteTreeW, RegSetValueExW,
};
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows::core::{BOOL, GUID, HRESULT, HSTRING, IUnknown, Interface, PCWSTR, Ref, implement};

pub use commun::CLSID_CAMERA;

static MODULE: AtomicIsize = AtomicIsize::new(0);

#[unsafe(no_mangle)]
extern "system" fn DllMain(module: HINSTANCE, raison: u32, _reserve: *mut c_void) -> BOOL {
    if raison == DLL_PROCESS_ATTACH {
        MODULE.store(module.0 as isize, Ordering::Relaxed);
    }
    true.into()
}

#[unsafe(no_mangle)]
unsafe extern "system" fn DllGetClassObject(clsid: *const GUID, iid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    if clsid.is_null() || iid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    unsafe {
        *ppv = std::ptr::null_mut();
        if *clsid != CLSID_CAMERA {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let fabrique: IClassFactory = Fabrique.into();
        fabrique.query(iid, ppv)
    }
}

#[unsafe(no_mangle)]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    // Le Frame Server garde la DLL chargée tant qu'il en a besoin ; on ne se décharge jamais
    // de nous-mêmes, ce qui évite tout risque avec des objets encore vivants.
    S_FALSE
}

fn cle_clsid() -> String {
    format!("Software\\Classes\\CLSID\\{{{:?}}}", CLSID_CAMERA)
}

/// Enregistre la DLL dans HKEY_LOCAL_MACHINE (obligatoire pour une webcam virtuelle).
/// Appelé par `regsvr32`, qui doit être lancé en administrateur.
#[unsafe(no_mangle)]
extern "system" fn DllRegisterServer() -> HRESULT {
    match enregistrer() {
        Ok(()) => S_OK,
        Err(e) => e.code(),
    }
}

#[unsafe(no_mangle)]
extern "system" fn DllUnregisterServer() -> HRESULT {
    let cle = HSTRING::from(cle_clsid());
    let r = unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, &cle) };
    if r == ERROR_SUCCESS || r == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND { S_OK } else { r.to_hresult() }
}

fn enregistrer() -> windows::core::Result<()> {
    let mut chemin = [0u16; MAX_PATH as usize * 4];
    let module = HMODULE(MODULE.load(Ordering::Relaxed) as *mut c_void);
    let n = unsafe { GetModuleFileNameW(Some(module), &mut chemin) } as usize;
    if n == 0 {
        return Err(windows::core::Error::from_thread());
    }
    let chemin = String::from_utf16_lossy(&chemin[..n]);
    let cle = format!("{}\\InprocServer32", cle_clsid());
    ecrire_valeur(&cle, None, &chemin)?;
    ecrire_valeur(&cle, Some("ThreadingModel"), "Both")?;
    ecrire_valeur(&cle_clsid(), None, "Phone to Webcam")?;
    Ok(())
}

fn ecrire_valeur(cle: &str, nom: Option<&str>, valeur: &str) -> windows::core::Result<()> {
    unsafe {
        let mut h = HKEY::default();
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(cle),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut h,
            None,
        )
        .ok()?;
        let donnees: Vec<u16> = valeur.encode_utf16().chain(std::iter::once(0)).collect();
        let octets = std::slice::from_raw_parts(donnees.as_ptr() as *const u8, donnees.len() * 2);
        let nom_h = nom.map(HSTRING::from);
        let r: WIN32_ERROR = match &nom_h {
            Some(n) => RegSetValueExW(h, n, None, REG_SZ, Some(octets)),
            None => RegSetValueExW(h, PCWSTR::null(), None, REG_SZ, Some(octets)),
        };
        let _ = RegCloseKey(h);
        r.ok()
    }
}

#[implement(IClassFactory)]
struct Fabrique;

impl IClassFactory_Impl for Fabrique_Impl {
    fn CreateInstance(&self, exterieur: Ref<IUnknown>, iid: *const GUID, ppv: *mut *mut c_void) -> windows::core::Result<()> {
        if ppv.is_null() || iid.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *ppv = std::ptr::null_mut() };
        if exterieur.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let activateur = activateur::Activateur::creer()?;
        unsafe { activateur.query(iid, ppv).ok() }
    }

    fn LockServer(&self, _verrou: BOOL) -> windows::core::Result<()> {
        Ok(())
    }
}

//! Webcam virtuelle DirectShow de Phone to Webcam, pour Windows 10.
//!
//! Windows 10 n'a pas `MFCreateVirtualCamera` (voir le crate `camera-virtuelle`). Cette DLL COM est
//! un filtre source DirectShow : chaque application qui ouvre la webcam « Phone to Webcam » la
//! charge dans son propre processus. Elle existe donc en 64 et en 32 bits.
//!
//! Les images viennent de la même mémoire partagée que la webcam Windows 11
//! (voir le crate `ptw_image_partagee`).

#![cfg(windows)]
#![allow(non_snake_case)]

mod broche;
mod diffusion;
mod enregistrement;
mod filtre;
mod format;
#[cfg(test)]
mod tests;

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};

use ptw_image_partagee::CLSID_CAMERA_DSHOW;
use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_INVALIDARG, E_POINTER, HINSTANCE, S_FALSE, S_OK,
};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows::Win32::System::Diagnostics::Debug::OutputDebugStringW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows::core::{BOOL, GUID, HRESULT, HSTRING, IUnknown, Interface, PCWSTR, Ref, implement};

static MODULE: AtomicIsize = AtomicIsize::new(0);

/// Journal visible avec DebugView (Sysinternals).
fn journal(message: &str) {
    unsafe { OutputDebugStringW(&HSTRING::from(format!("[Phone to Webcam] {message}\n"))) };
}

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
        if *clsid != GUID::from_u128(CLSID_CAMERA_DSHOW) {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let fabrique: IClassFactory = Fabrique.into();
        fabrique.query(iid, ppv)
    }
}

/// La DLL reste chargée jusqu'à la fin de l'application : aucun risque avec des objets encore vivants.
#[unsafe(no_mangle)]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}

fn code(resultat: windows::core::Result<()>) -> HRESULT {
    resultat.map_or_else(|e| e.code(), |_| S_OK)
}

/// Installe la webcam pour tous les utilisateurs (`regsvr32`, en administrateur).
#[unsafe(no_mangle)]
extern "system" fn DllRegisterServer() -> HRESULT {
    code(enregistrement::enregistrer(HKEY_LOCAL_MACHINE))
}

#[unsafe(no_mangle)]
extern "system" fn DllUnregisterServer() -> HRESULT {
    code(enregistrement::retirer(HKEY_LOCAL_MACHINE))
}

/// Installe la webcam pour l'utilisateur actuel seulement, sans droits administrateur :
/// `regsvr32 /n /i:user ptw_camera_dshow.dll` (et `/u` pour la retirer).
#[unsafe(no_mangle)]
unsafe extern "system" fn DllInstall(installer: BOOL, commande: PCWSTR) -> HRESULT {
    if commande.is_null() || !unsafe { commande.to_string() }.is_ok_and(|c| c.eq_ignore_ascii_case("user")) {
        return E_INVALIDARG;
    }
    code(if installer.as_bool() {
        enregistrement::enregistrer(HKEY_CURRENT_USER)
    } else {
        enregistrement::retirer(HKEY_CURRENT_USER)
    })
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
        let filtre = filtre::Filtre::creer()?;
        unsafe { filtre.query(iid, ppv).ok() }
    }

    fn LockServer(&self, _verrou: BOOL) -> windows::core::Result<()> {
        Ok(())
    }
}

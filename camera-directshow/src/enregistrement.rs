//! Inscription de la webcam dans le registre : la classe COM, puis son entrée dans la liste des
//! caméras (catégorie « Video Capture Sources » de DirectShow).

use std::ffi::c_void;
use std::sync::atomic::Ordering;

use ptw_image_partagee::CLSID_CAMERA_DSHOW;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HMODULE, MAX_PATH};
use windows::Win32::Media::MediaFoundation::CLSID_VideoInputDeviceCategory;
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Registry::{
    HKEY, KEY_WRITE, REG_BINARY, REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW,
    RegDeleteTreeW, RegSetValueExW,
};
use windows::core::{GUID, HSTRING, PCWSTR};

const NOM: &str = "Phone to Webcam";

fn cle_classe() -> String {
    format!("Software\\Classes\\CLSID\\{{{:?}}}", GUID::from_u128(CLSID_CAMERA_DSHOW))
}

fn cle_categorie() -> String {
    let (categorie, camera) = (CLSID_VideoInputDeviceCategory, GUID::from_u128(CLSID_CAMERA_DSHOW));
    format!("Software\\Classes\\CLSID\\{{{categorie:?}}}\\Instance\\{{{camera:?}}}")
}

pub fn enregistrer(racine: HKEY) -> windows::core::Result<()> {
    let mut chemin = [0u16; MAX_PATH as usize * 4];
    let module = HMODULE(crate::MODULE.load(Ordering::Relaxed) as *mut c_void);
    let n = unsafe { GetModuleFileNameW(Some(module), &mut chemin) } as usize;
    if n == 0 {
        return Err(windows::core::Error::from_thread());
    }
    let chemin = String::from_utf16_lossy(&chemin[..n]);
    let classe = cle_classe();
    ecrire_texte(racine, &classe, None, NOM)?;
    ecrire_texte(racine, &format!("{classe}\\InprocServer32"), None, &chemin)?;
    ecrire_texte(racine, &format!("{classe}\\InprocServer32"), Some("ThreadingModel"), "Both")?;

    let categorie = cle_categorie();
    ecrire_texte(racine, &categorie, Some("FriendlyName"), NOM)?;
    ecrire_texte(racine, &categorie, Some("CLSID"), &format!("{{{:?}}}", GUID::from_u128(CLSID_CAMERA_DSHOW)))?;
    ecrire(racine, &categorie, Some("FilterData"), REG_BINARY, &donnees_filtre())
}

pub fn retirer(racine: HKEY) -> windows::core::Result<()> {
    for cle in [cle_categorie(), cle_classe()] {
        let r = unsafe { RegDeleteTreeW(racine, &HSTRING::from(cle)) };
        if r != ERROR_SUCCESS && r != ERROR_FILE_NOT_FOUND {
            return Err(r.to_hresult().into());
        }
    }
    Ok(())
}

/// Description lue par le gestionnaire de filtres : version 2, priorité « ne pas utiliser
/// d'office » (`MERIT_DO_NOT_USE`), aucune sortie décrite. Les applications passent par la liste
/// des caméras, pas par cette description.
fn donnees_filtre() -> Vec<u8> {
    [2u32, 0x0020_0000, 0, 0].iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn ecrire_texte(racine: HKEY, cle: &str, nom: Option<&str>, valeur: &str) -> windows::core::Result<()> {
    let octets: Vec<u8> = valeur.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()).collect();
    ecrire(racine, cle, nom, REG_SZ, &octets)
}

fn ecrire(racine: HKEY, cle: &str, nom: Option<&str>, genre: REG_VALUE_TYPE, valeur: &[u8]) -> windows::core::Result<()> {
    unsafe {
        let mut h = HKEY::default();
        RegCreateKeyExW(
            racine,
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
        let nom = nom.map(HSTRING::from);
        let nom = nom.as_ref().map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr()));
        let r = RegSetValueExW(h, nom, None, genre, Some(valeur));
        let _ = RegCloseKey(h);
        r.ok()
    }
}

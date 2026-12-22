//! Ouverture de la mémoire partagée sous Windows.

use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, INVALID_HANDLE_VALUE, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_ALL_ACCESS, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
    OpenFileMappingW, PAGE_READWRITE, UnmapViewOfFile,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::core::{HSTRING, w};

use crate::{NOM, NOM_SESSION, TAILLE_TOTALE, Zone};

/// Millisecondes depuis le démarrage de Windows : même horloge dans tous les processus.
pub fn maintenant_ms() -> u64 {
    unsafe { GetTickCount64() }
}

/// Zone de mémoire partagée nommée [`NOM`] ou [`NOM_SESSION`].
pub struct MemoirePartagee {
    handle: HANDLE,
    vue: MEMORY_MAPPED_VIEW_ADDRESS,
    zone: Zone,
}

unsafe impl Send for MemoirePartagee {}
unsafe impl Sync for MemoirePartagee {}

impl MemoirePartagee {
    /// Crée la zone (ou ouvre celle qui existe déjà). Appelé par la webcam virtuelle,
    /// qui tourne dans le service Frame Server (session 0, compte LocalService).
    /// Tout le monde reçoit le droit de lecture et d'écriture, pour que le récepteur,
    /// lancé par l'utilisateur, puisse y écrire.
    pub fn creer() -> windows::core::Result<Self> {
        Self::creer_nommee(NOM)
    }

    /// Comme [`Self::creer`], pour la webcam DirectShow chargée dans l'application elle-même.
    pub fn creer_session() -> windows::core::Result<Self> {
        Self::creer_nommee(NOM_SESSION)
    }

    fn creer_nommee(nom: &str) -> windows::core::Result<Self> {
        unsafe {
            // Contrôle d'accès : tout le monde, le système et LocalService ; niveau d'intégrité bas
            // accepté pour que même un processus restreint puisse écrire.
            let mut sd = PSECURITY_DESCRIPTOR::default();
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                w!("D:(A;;GA;;;WD)(A;;GA;;;SY)(A;;GA;;;LS)S:(ML;;NW;;;LW)"),
                SDDL_REVISION_1,
                &mut sd,
                None,
            )?;
            let attributs = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd.0,
                bInheritHandle: false.into(),
            };
            let resultat = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                Some(&attributs),
                PAGE_READWRITE,
                0,
                TAILLE_TOTALE as u32,
                &HSTRING::from(nom),
            );
            let _ = LocalFree(Some(HLOCAL(sd.0)));
            let handle = resultat?;
            let deja_la = windows::Win32::Foundation::GetLastError()
                == windows::Win32::Foundation::ERROR_ALREADY_EXISTS;
            let m = Self::projeter(handle, FILE_MAP_ALL_ACCESS)?;
            if !deja_la || !m.zone.est_valide() {
                m.zone.initialiser();
            }
            Ok(m)
        }
    }

    /// Ouvre la zone créée par la webcam virtuelle (côté récepteur).
    /// Échoue tant qu'aucune application n'a ouvert la webcam virtuelle.
    pub fn ouvrir() -> windows::core::Result<Self> {
        unsafe {
            let handle = OpenFileMappingW(FILE_MAP_WRITE.0, false, &HSTRING::from(NOM))
                .or_else(|_| OpenFileMappingW(FILE_MAP_WRITE.0, false, &HSTRING::from(NOM_SESSION)))?;
            Self::projeter(handle, FILE_MAP_WRITE)
        }
    }

    unsafe fn projeter(
        handle: HANDLE,
        acces: windows::Win32::System::Memory::FILE_MAP,
    ) -> windows::core::Result<Self> {
        unsafe {
            let vue = MapViewOfFile(handle, acces, 0, 0, TAILLE_TOTALE);
            if vue.Value.is_null() {
                let e = windows::core::Error::from_thread();
                let _ = CloseHandle(handle);
                return Err(e);
            }
            let zone = Zone::depuis_pointeur(vue.Value as *mut u8);
            Ok(Self { handle, vue, zone })
        }
    }

    pub fn zone(&self) -> &Zone {
        &self.zone
    }
}

impl Drop for MemoirePartagee {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(self.vue);
            let _ = CloseHandle(self.handle);
        }
    }
}

//! Outils partagés : identifiant COM, journal, délégation d'IMFAttributes.

use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Diagnostics::Debug::OutputDebugStringW;
use windows::Win32::System::Variant::VT_I8;
use windows::core::{GUID, HSTRING};

/// Identifiant COM de la webcam virtuelle. Il ne doit plus changer une fois publié :
/// c'est lui que le récepteur passe à `MFCreateVirtualCamera`.
pub const CLSID_CAMERA: GUID = GUID::from_u128(ptw_image_partagee::CLSID_CAMERA);

/// Journal visible avec DebugView (Sysinternals) : la DLL tourne dans un service
/// sans console.
pub fn journal(message: &str) {
    unsafe { OutputDebugStringW(&HSTRING::from(format!("[Phone to Webcam] {message}\n"))) };
}

/// Rend partageable entre fils d'exécution un pointeur COM. Les objets Media Foundation
/// utilisés ici (files d'événements, descripteurs, attributs) sont libres de threads.
#[derive(Clone)]
pub struct Partage<T>(pub T);
unsafe impl<T> Send for Partage<T> {}
unsafe impl<T> Sync for Partage<T> {}

impl<T> std::ops::Deref for Partage<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

pub fn propvariant_i64(valeur: i64) -> PROPVARIANT {
    let mut pv = PROPVARIANT::default();
    unsafe {
        let interne = &mut *pv.Anonymous.Anonymous;
        interne.vt = VT_I8;
        interne.Anonymous.hVal = valeur;
    }
    pv
}

/// Taille d'image codée comme Media Foundation l'attend (MFSetAttributeSize).
pub fn paire(haut: u32, bas: u32) -> u64 {
    ((haut as u64) << 32) | bas as u64
}

/// Implémente IMFAttributes pour `$type_Impl` en déléguant au champ `attributs`
/// (un `Partage<IMFAttributes>` créé par MFCreateAttributes).
macro_rules! deleguer_attributs {
    ($impl:ty) => {
        impl windows::Win32::Media::MediaFoundation::IMFAttributes_Impl for $impl {
            fn GetItem(&self, cle: *const windows::core::GUID, valeur: *mut windows::Win32::System::Com::StructuredStorage::PROPVARIANT) -> windows::core::Result<()> {
                unsafe { self.attributs.GetItem(cle, if valeur.is_null() { None } else { Some(valeur) }) }
            }
            fn GetItemType(&self, cle: *const windows::core::GUID) -> windows::core::Result<windows::Win32::Media::MediaFoundation::MF_ATTRIBUTE_TYPE> {
                unsafe { self.attributs.GetItemType(cle) }
            }
            fn CompareItem(&self, cle: *const windows::core::GUID, valeur: *const windows::Win32::System::Com::StructuredStorage::PROPVARIANT) -> windows::core::Result<windows::core::BOOL> {
                unsafe { self.attributs.CompareItem(cle, valeur) }
            }
            fn Compare(&self, autres: windows::core::Ref<windows::Win32::Media::MediaFoundation::IMFAttributes>, mode: windows::Win32::Media::MediaFoundation::MF_ATTRIBUTES_MATCH_TYPE) -> windows::core::Result<windows::core::BOOL> {
                unsafe { self.attributs.Compare(autres.as_ref(), mode) }
            }
            fn GetUINT32(&self, cle: *const windows::core::GUID) -> windows::core::Result<u32> {
                unsafe { self.attributs.GetUINT32(cle) }
            }
            fn GetUINT64(&self, cle: *const windows::core::GUID) -> windows::core::Result<u64> {
                unsafe { self.attributs.GetUINT64(cle) }
            }
            fn GetDouble(&self, cle: *const windows::core::GUID) -> windows::core::Result<f64> {
                unsafe { self.attributs.GetDouble(cle) }
            }
            fn GetGUID(&self, cle: *const windows::core::GUID) -> windows::core::Result<windows::core::GUID> {
                unsafe { self.attributs.GetGUID(cle) }
            }
            fn GetStringLength(&self, cle: *const windows::core::GUID) -> windows::core::Result<u32> {
                unsafe { self.attributs.GetStringLength(cle) }
            }
            fn GetString(&self, cle: *const windows::core::GUID, texte: windows::core::PWSTR, taille: u32, longueur: *mut u32) -> windows::core::Result<()> {
                unsafe {
                    let tampon = std::slice::from_raw_parts_mut(texte.0, taille as usize);
                    self.attributs.GetString(cle, tampon, if longueur.is_null() { None } else { Some(longueur) })
                }
            }
            fn GetAllocatedString(&self, cle: *const windows::core::GUID, texte: *mut windows::core::PWSTR, longueur: *mut u32) -> windows::core::Result<()> {
                unsafe { self.attributs.GetAllocatedString(cle, texte, longueur) }
            }
            fn GetBlobSize(&self, cle: *const windows::core::GUID) -> windows::core::Result<u32> {
                unsafe { self.attributs.GetBlobSize(cle) }
            }
            fn GetBlob(&self, cle: *const windows::core::GUID, tampon: *mut u8, taille: u32, taille_blob: *mut u32) -> windows::core::Result<()> {
                unsafe {
                    let t = std::slice::from_raw_parts_mut(tampon, taille as usize);
                    self.attributs.GetBlob(cle, t, if taille_blob.is_null() { None } else { Some(taille_blob) })
                }
            }
            fn GetAllocatedBlob(&self, cle: *const windows::core::GUID, tampon: *mut *mut u8, taille: *mut u32) -> windows::core::Result<()> {
                unsafe { self.attributs.GetAllocatedBlob(cle, tampon, taille) }
            }
            fn GetUnknown(&self, cle: *const windows::core::GUID, iid: *const windows::core::GUID, ppv: *mut *mut core::ffi::c_void) -> windows::core::Result<()> {
                unsafe {
                    let a: &windows::Win32::Media::MediaFoundation::IMFAttributes = &self.attributs;
                    (windows::core::Interface::vtable(a).GetUnknown)(windows::core::Interface::as_raw(a), cle, iid, ppv).ok()
                }
            }
            fn SetItem(&self, cle: *const windows::core::GUID, valeur: *const windows::Win32::System::Com::StructuredStorage::PROPVARIANT) -> windows::core::Result<()> {
                unsafe { self.attributs.SetItem(cle, valeur) }
            }
            fn DeleteItem(&self, cle: *const windows::core::GUID) -> windows::core::Result<()> {
                unsafe { self.attributs.DeleteItem(cle) }
            }
            fn DeleteAllItems(&self) -> windows::core::Result<()> {
                unsafe { self.attributs.DeleteAllItems() }
            }
            fn SetUINT32(&self, cle: *const windows::core::GUID, valeur: u32) -> windows::core::Result<()> {
                unsafe { self.attributs.SetUINT32(cle, valeur) }
            }
            fn SetUINT64(&self, cle: *const windows::core::GUID, valeur: u64) -> windows::core::Result<()> {
                unsafe { self.attributs.SetUINT64(cle, valeur) }
            }
            fn SetDouble(&self, cle: *const windows::core::GUID, valeur: f64) -> windows::core::Result<()> {
                unsafe { self.attributs.SetDouble(cle, valeur) }
            }
            fn SetGUID(&self, cle: *const windows::core::GUID, valeur: *const windows::core::GUID) -> windows::core::Result<()> {
                unsafe { self.attributs.SetGUID(cle, valeur) }
            }
            fn SetString(&self, cle: *const windows::core::GUID, valeur: &windows::core::PCWSTR) -> windows::core::Result<()> {
                unsafe { self.attributs.SetString(cle, *valeur) }
            }
            fn SetBlob(&self, cle: *const windows::core::GUID, tampon: *const u8, taille: u32) -> windows::core::Result<()> {
                unsafe { self.attributs.SetBlob(cle, std::slice::from_raw_parts(tampon, taille as usize)) }
            }
            fn SetUnknown(&self, cle: *const windows::core::GUID, objet: windows::core::Ref<windows::core::IUnknown>) -> windows::core::Result<()> {
                unsafe { self.attributs.SetUnknown(cle, objet.as_ref()) }
            }
            fn LockStore(&self) -> windows::core::Result<()> {
                unsafe { self.attributs.LockStore() }
            }
            fn UnlockStore(&self) -> windows::core::Result<()> {
                unsafe { self.attributs.UnlockStore() }
            }
            fn GetCount(&self) -> windows::core::Result<u32> {
                unsafe { self.attributs.GetCount() }
            }
            fn GetItemByIndex(&self, index: u32, cle: *mut windows::core::GUID, valeur: *mut windows::Win32::System::Com::StructuredStorage::PROPVARIANT) -> windows::core::Result<()> {
                unsafe {
                    let a: &windows::Win32::Media::MediaFoundation::IMFAttributes = &self.attributs;
                    (windows::core::Interface::vtable(a).GetItemByIndex)(windows::core::Interface::as_raw(a), index, cle, valeur).ok()
                }
            }
            fn CopyAllItems(&self, destination: windows::core::Ref<windows::Win32::Media::MediaFoundation::IMFAttributes>) -> windows::core::Result<()> {
                unsafe { self.attributs.CopyAllItems(destination.as_ref()) }
            }
        }
    };
}
pub(crate) use deleguer_attributs;

/// Implémente IKsControl en refusant toutes les propriétés (aucun réglage matériel pour l'instant).
macro_rules! refuser_ks {
    ($impl:ty) => {
        impl windows::Win32::Media::KernelStreaming::IKsControl_Impl for $impl {
            fn KsProperty(&self, _p: *const windows::Win32::Media::KernelStreaming::KSIDENTIFIER, _pl: u32, _d: *mut core::ffi::c_void, _dl: u32, _r: *mut u32) -> windows::core::Result<()> {
                Err(windows::Win32::Foundation::ERROR_SET_NOT_FOUND.to_hresult().into())
            }
            fn KsMethod(&self, _p: *const windows::Win32::Media::KernelStreaming::KSIDENTIFIER, _pl: u32, _d: *mut core::ffi::c_void, _dl: u32, _r: *mut u32) -> windows::core::Result<()> {
                Err(windows::Win32::Foundation::ERROR_SET_NOT_FOUND.to_hresult().into())
            }
            fn KsEvent(&self, _p: *const windows::Win32::Media::KernelStreaming::KSIDENTIFIER, _pl: u32, _d: *mut core::ffi::c_void, _dl: u32, _r: *mut u32) -> windows::core::Result<()> {
                Err(windows::Win32::Foundation::ERROR_SET_NOT_FOUND.to_hresult().into())
            }
        }
    };
}
pub(crate) use refuser_ks;

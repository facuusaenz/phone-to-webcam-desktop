//! Objet créé par la fabrique COM : le Frame Server lui demande la source média.

use std::ffi::c_void;
use std::sync::Mutex;

use windows::Win32::Media::MediaFoundation::{
    IMFActivate, IMFActivate_Impl, IMFAttributes, MF_VIRTUALCAMERA_PROVIDE_ASSOCIATED_CAMERA_SOURCES,
    MFCreateAttributes, MFT_TRANSFORM_CLSID_Attribute,
};
use windows::Win32::Foundation::E_POINTER;
use windows::core::{ComObject, GUID, Interface, implement};

use crate::commun::{CLSID_CAMERA, Partage, deleguer_attributs, journal};
use crate::source::Source;

#[implement(IMFActivate, IMFAttributes)]
pub struct Activateur {
    attributs: Partage<IMFAttributes>,
    source: Mutex<Option<Partage<ComObject<Source>>>>,
}

impl Activateur {
    pub fn creer() -> windows::core::Result<IMFActivate> {
        journal("création de l'activateur");
        let mut attributs = None;
        unsafe { MFCreateAttributes(&mut attributs, 2)? };
        let attributs = attributs.ok_or_else(|| windows::core::Error::from(E_POINTER))?;
        unsafe {
            attributs.SetUINT32(&MF_VIRTUALCAMERA_PROVIDE_ASSOCIATED_CAMERA_SOURCES, 1)?;
            attributs.SetGUID(&MFT_TRANSFORM_CLSID_Attribute, &CLSID_CAMERA)?;
        }
        let objet = ComObject::new(Activateur { attributs: Partage(attributs), source: Mutex::new(None) });
        Ok(objet.to_interface())
    }
}

deleguer_attributs!(Activateur_Impl);

impl IMFActivate_Impl for Activateur_Impl {
    fn ActivateObject(&self, iid: *const GUID, ppv: *mut *mut c_void) -> windows::core::Result<()> {
        if ppv.is_null() || iid.is_null() {
            return Err(E_POINTER.into());
        }
        let mut source = self.source.lock().unwrap();
        if source.is_none() {
            *source = Some(Partage(Source::creer(&self.attributs)?));
        }
        let s = source.as_ref().unwrap();
        let inconnu: windows::core::IUnknown = s.to_interface();
        unsafe { inconnu.query(iid, ppv).ok() }
    }

    fn ShutdownObject(&self) -> windows::core::Result<()> {
        Ok(())
    }

    fn DetachObject(&self) -> windows::core::Result<()> {
        *self.source.lock().unwrap() = None;
        Ok(())
    }
}

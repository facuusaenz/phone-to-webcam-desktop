//! Source média : ce que voit le Frame Server. Un seul flux vidéo.

use std::ffi::c_void;
use std::sync::Mutex;

use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, E_POINTER};
use windows::Win32::Media::KernelStreaming::{IKsControl, KSCAMERAPROFILE_Legacy};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::core::{BOOL, ComObject, GUID, HRESULT, IUnknown, IUnknownImpl, Interface, Ref, implement, w};

use crate::commun::{Partage, deleguer_attributs, journal, propvariant_i64, refuser_ks};
use crate::flux::Flux;

#[implement(IMFMediaSourceEx, IMFAttributes, IMFGetService, IKsControl, IMFSampleAllocatorControl)]
pub struct Source {
    pub(crate) attributs: Partage<IMFAttributes>,
    etat: Mutex<EtatSource>,
}

#[derive(Default)]
struct EtatSource {
    file: Option<Partage<IMFMediaEventQueue>>,
    descripteur: Option<Partage<IMFPresentationDescriptor>>,
    flux: Option<Partage<ComObject<Flux>>>,
}

fn arrete() -> windows::core::Error {
    MF_E_SHUTDOWN.into()
}

impl Source {
    pub fn creer(attributs_activateur: &IMFAttributes) -> windows::core::Result<ComObject<Source>> {
        journal("création de la source");
        let mut attributs = None;
        unsafe { MFCreateAttributes(&mut attributs, 4)? };
        let attributs = attributs.ok_or_else(|| windows::core::Error::from(E_POINTER))?;
        unsafe { attributs_activateur.CopyAllItems(&attributs)? };

        // Profils de caméra (exigés par certaines applications, dont Caméra Windows).
        unsafe {
            let collection = MFCreateSensorProfileCollection()?;
            let profil = MFCreateSensorProfile(&KSCAMERAPROFILE_Legacy, 0, w!(""))?;
            profil.AddProfileFilter(0, w!("((RES==;FRT<=30,1;SUT==))"))?;
            collection.AddProfile(&profil)?;
            attributs.SetUnknown(&MF_DEVICEMFT_SENSORPROFILE_COLLECTION, &collection)?;
        }

        let source = ComObject::new(Source { attributs: Partage(attributs), etat: Mutex::new(EtatSource::default()) });
        let flux = Flux::creer(source.to_interface::<IMFMediaSourceEx>().cast()?, 0)?;
        let descripteur_flux = flux.descripteur()?;
        let descripteur = unsafe { MFCreatePresentationDescriptor(Some(&[Some(descripteur_flux)]))? };
        let file = unsafe { MFCreateEventQueue()? };
        {
            let mut e = source.etat.lock().unwrap();
            e.flux = Some(Partage(flux));
            e.descripteur = Some(Partage(descripteur));
            e.file = Some(Partage(file));
        }
        Ok(source)
    }

    fn file(&self) -> windows::core::Result<IMFMediaEventQueue> {
        self.etat.lock().unwrap().file.as_ref().map(|f| f.0.clone()).ok_or_else(arrete)
    }
}

deleguer_attributs!(Source_Impl);
refuser_ks!(Source_Impl);

impl IMFMediaEventGenerator_Impl for Source_Impl {
    fn GetEvent(&self, drapeaux: MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS) -> windows::core::Result<IMFMediaEvent> {
        // Pas de verrou pendant l'attente : GetEvent peut bloquer.
        let file = self.file()?;
        unsafe { file.GetEvent(drapeaux.0) }
    }

    fn BeginGetEvent(&self, rappel: Ref<IMFAsyncCallback>, etat: Ref<IUnknown>) -> windows::core::Result<()> {
        unsafe { self.file()?.BeginGetEvent(rappel.as_ref(), etat.as_ref()) }
    }

    fn EndGetEvent(&self, resultat: Ref<IMFAsyncResult>) -> windows::core::Result<IMFMediaEvent> {
        unsafe { self.file()?.EndGetEvent(resultat.as_ref()) }
    }

    fn QueueEvent(&self, type_evenement: u32, etendu: *const GUID, statut: HRESULT, valeur: *const PROPVARIANT) -> windows::core::Result<()> {
        unsafe { self.file()?.QueueEventParamVar(type_evenement, etendu, statut, valeur) }
    }
}

impl IMFMediaSource_Impl for Source_Impl {
    fn GetCharacteristics(&self) -> windows::core::Result<u32> {
        Ok(MFMEDIASOURCE_IS_LIVE.0 as u32)
    }

    fn CreatePresentationDescriptor(&self) -> windows::core::Result<IMFPresentationDescriptor> {
        let e = self.etat.lock().unwrap();
        let d = e.descripteur.as_ref().ok_or_else(arrete)?;
        unsafe { d.Clone() }
    }

    fn Start(&self, descripteur: Ref<IMFPresentationDescriptor>, format_temps: *const GUID, _position: *const PROPVARIANT) -> windows::core::Result<()> {
        let descripteur = descripteur.as_ref().ok_or_else(|| windows::core::Error::from(E_POINTER))?;
        if !format_temps.is_null() && unsafe { *format_temps } != GUID::zeroed() {
            return Err(E_INVALIDARG.into());
        }
        let e = self.etat.lock().unwrap();
        let (file, notre, flux) = match (&e.file, &e.descripteur, &e.flux) {
            (Some(f), Some(d), Some(s)) => (f, d, s),
            _ => return Err(arrete()),
        };
        unsafe {
            let nombre = descripteur.GetStreamDescriptorCount()?;
            if nombre != 1 {
                return Err(E_INVALIDARG.into());
            }
            let mut choisi = BOOL::default();
            let mut desc = None;
            descripteur.GetStreamDescriptorByIndex(0, &mut choisi, &mut desc)?;
            let desc = desc.ok_or_else(|| windows::core::Error::from(E_FAIL))?;
            // Comme l'exemple VirtualCamera de Microsoft : à chaque Start, un flux choisi reçoit
            // MENewStream (première fois) ou MEUpdatedStream, puis MEStreamStarted, même s'il
            // tournait déjà. Le Frame Server rappelle Start quand un autre client ouvre la caméra
            // en mode partagé : sans ces événements, ce client n'obtient aucun flux.
            let mut deja_choisi = BOOL::default();
            let mut _notre_desc = None;
            notre.GetStreamDescriptorByIndex(0, &mut deja_choisi, &mut _notre_desc)?;
            if choisi.as_bool() {
                notre.SelectStream(0)?;
                let inconnu: IUnknown = flux.to_interface();
                let evenement = if deja_choisi.as_bool() { MEUpdatedStream } else { MENewStream };
                file.QueueEventParamUnk(evenement.0 as u32, &GUID::zeroed(), HRESULT(0), &inconnu)?;
                let type_media = desc.GetMediaTypeHandler()?.GetCurrentMediaType()?;
                flux.demarrer(Some(&type_media))?;
            } else if deja_choisi.as_bool() || flux.est_demarre() {
                notre.DeselectStream(0)?;
                flux.arreter()?;
            }
            let temps = propvariant_i64(MFGetSystemTime());
            file.QueueEventParamVar(MESourceStarted.0 as u32, &GUID::zeroed(), HRESULT(0), &temps)?;
        }
        journal("source démarrée");
        Ok(())
    }

    fn Stop(&self) -> windows::core::Result<()> {
        let e = self.etat.lock().unwrap();
        let (file, notre, flux) = match (&e.file, &e.descripteur, &e.flux) {
            (Some(f), Some(d), Some(s)) => (f, d, s),
            _ => return Err(arrete()),
        };
        unsafe {
            if flux.est_demarre() {
                flux.arreter()?;
            }
            notre.DeselectStream(0)?;
            let temps = propvariant_i64(MFGetSystemTime());
            file.QueueEventParamVar(MESourceStopped.0 as u32, &GUID::zeroed(), HRESULT(0), &temps)?;
        }
        journal("source arrêtée");
        Ok(())
    }

    fn Pause(&self) -> windows::core::Result<()> {
        Err(MF_E_INVALID_STATE_TRANSITION.into())
    }

    fn Shutdown(&self) -> windows::core::Result<()> {
        let mut e = self.etat.lock().unwrap();
        let file = e.file.take().ok_or_else(arrete)?;
        unsafe {
            let _ = file.Shutdown();
        }
        if let Some(f) = e.flux.take() {
            f.fermer();
        }
        e.descripteur = None;
        journal("source fermée");
        Ok(())
    }
}

impl IMFMediaSourceEx_Impl for Source_Impl {
    fn GetSourceAttributes(&self) -> windows::core::Result<IMFAttributes> {
        Ok(self.to_object().to_interface())
    }

    fn GetStreamAttributes(&self, identifiant: u32) -> windows::core::Result<IMFAttributes> {
        let e = self.etat.lock().unwrap();
        match (&e.flux, identifiant) {
            (Some(f), 0) => Ok(f.to_interface()),
            _ => Err(E_FAIL.into()),
        }
    }

    fn SetD3DManager(&self, _gestionnaire: Ref<IUnknown>) -> windows::core::Result<()> {
        // Les images sont écrites en mémoire système : pas besoin de Direct3D.
        Ok(())
    }
}

impl IMFGetService_Impl for Source_Impl {
    fn GetService(&self, _service: *const GUID, _iid: *const GUID, _ppv: *mut *mut c_void) -> windows::core::Result<()> {
        Err(MF_E_UNSUPPORTED_SERVICE.into())
    }
}

impl IMFSampleAllocatorControl_Impl for Source_Impl {
    fn SetDefaultAllocator(&self, identifiant: u32, allocateur: Ref<IUnknown>) -> windows::core::Result<()> {
        let e = self.etat.lock().unwrap();
        match (&e.flux, identifiant) {
            (Some(f), 0) => f.definir_allocateur(allocateur.as_ref()),
            _ => Err(E_FAIL.into()),
        }
    }

    fn GetAllocatorUsage(&self, identifiant: u32, entree: *mut u32, usage: *mut MFSampleAllocatorUsage) -> windows::core::Result<()> {
        if entree.is_null() || usage.is_null() {
            return Err(E_POINTER.into());
        }
        if identifiant != 0 {
            return Err(E_FAIL.into());
        }
        unsafe {
            *entree = identifiant;
            *usage = MFSampleAllocatorUsage_UsesProvidedAllocator;
        }
        Ok(())
    }
}

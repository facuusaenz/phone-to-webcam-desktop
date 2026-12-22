//! Flux vidéo de la webcam virtuelle : fournit une image NV12 à chaque demande.

use std::sync::Mutex;

use windows::Win32::Foundation::{E_POINTER};
use windows::Win32::Media::KernelStreaming::{IKsControl, PINNAME_VIDEO_CAPTURE};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use ptw_image_partagee::{Generateur, MemoirePartagee};
use windows::core::{ComObject, GUID, HRESULT, IUnknown, Interface, Ref, implement};

use crate::commun::{Partage, deleguer_attributs, journal, paire, refuser_ks};

/// Résolutions proposées aux applications, la première étant celle par défaut.
pub const RESOLUTIONS: [(u32, u32); 3] = [(1280, 720), (1920, 1080), (640, 480)];
pub const IMAGES_PAR_SECONDE: u32 = 30;

#[implement(IMFMediaStream2, IMFAttributes, IKsControl)]
pub struct Flux {
    attributs: Partage<IMFAttributes>,
    etat: Mutex<EtatFlux>,
}

struct EtatFlux {
    source: Option<Partage<IMFMediaSource>>,
    file: Option<Partage<IMFMediaEventQueue>>,
    descripteur: Option<Partage<IMFStreamDescriptor>>,
    allocateur: Option<Partage<IMFVideoSampleAllocatorEx>>,
    etat: MF_STREAM_STATE,
    largeur: u32,
    hauteur: u32,
    generateur: Generateur,
}

fn arrete() -> windows::core::Error {
    MF_E_SHUTDOWN.into()
}

fn type_nv12(largeur: u32, hauteur: u32) -> windows::core::Result<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, paire(largeur, hauteur))?;
        t.SetUINT32(&MF_MT_DEFAULT_STRIDE, largeur)?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
        t.SetUINT64(&MF_MT_FRAME_RATE, paire(IMAGES_PAR_SECONDE, 1))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, paire(1, 1))?;
        t.SetUINT32(&MF_MT_AVG_BITRATE, largeur * hauteur * 12 * IMAGES_PAR_SECONDE)?;
        Ok(t)
    }
}

/// Attributs qui font du flux une caméra couleur partageable entre applications.
unsafe fn attributs_flux(attributs: &IMFAttributes, index: u32) -> windows::core::Result<()> {
    unsafe {
        attributs.SetGUID(&MF_DEVICESTREAM_STREAM_CATEGORY, &PINNAME_VIDEO_CAPTURE)?;
        attributs.SetUINT32(&MF_DEVICESTREAM_STREAM_ID, index)?;
        attributs.SetUINT32(&MF_DEVICESTREAM_FRAMESERVER_SHARED, 1)?;
        attributs.SetUINT32(&MF_DEVICESTREAM_ATTRIBUTE_FRAMESOURCE_TYPES, MFFrameSourceTypes_Color.0 as u32)
    }
}

impl Flux {
    pub fn creer(source: IMFMediaSource, index: u32) -> windows::core::Result<ComObject<Flux>> {
        unsafe {
            let mut attributs = None;
            MFCreateAttributes(&mut attributs, 4)?;
            let attributs = attributs.ok_or_else(|| windows::core::Error::from(E_POINTER))?;
            attributs_flux(&attributs, index)?;

            let types: Vec<Option<IMFMediaType>> =
                RESOLUTIONS.iter().map(|&(l, h)| type_nv12(l, h).map(Some)).collect::<Result<_, _>>()?;
            let descripteur = MFCreateStreamDescriptor(index, &types)?;
            descripteur.GetMediaTypeHandler()?.SetCurrentMediaType(types[0].as_ref())?;
            // Le Frame Server lit aussi ces attributs sur le descripteur de flux : sans eux,
            // il refuse d'ouvrir la caméra en mode partagé (MF_E_INVALIDREQUEST), qui est le
            // mode utilisé par l'application Caméra, les navigateurs, Teams...
            attributs_flux(&descripteur.cast()?, index)?;
            let file = MFCreateEventQueue()?;

            Ok(ComObject::new(Flux {
                attributs: Partage(attributs),
                etat: Mutex::new(EtatFlux {
                    source: Some(Partage(source)),
                    file: Some(Partage(file)),
                    descripteur: Some(Partage(descripteur)),
                    allocateur: None,
                    etat: MF_STREAM_STATE_STOPPED,
                    largeur: RESOLUTIONS[0].0,
                    hauteur: RESOLUTIONS[0].1,
                    generateur: Generateur::nouveau(MemoirePartagee::creer, journal),
                }),
            }))
        }
    }

    pub fn descripteur(&self) -> windows::core::Result<IMFStreamDescriptor> {
        self.etat.lock().unwrap().descripteur.as_ref().map(|d| d.0.clone()).ok_or_else(arrete)
    }

    pub fn est_demarre(&self) -> bool {
        self.etat.lock().unwrap().etat != MF_STREAM_STATE_STOPPED
    }

    pub fn definir_allocateur(&self, allocateur: Option<&IUnknown>) -> windows::core::Result<()> {
        let a = allocateur.ok_or_else(|| windows::core::Error::from(E_POINTER))?;
        let mut e = self.etat.lock().unwrap();
        // Comme l'exemple de Microsoft : on ne change pas d'allocateur en pleine diffusion,
        // le premier client s'en sert encore.
        if e.etat == MF_STREAM_STATE_RUNNING {
            return Err(MF_E_INVALIDREQUEST.into());
        }
        e.allocateur = Some(Partage(a.cast()?));
        Ok(())
    }

    pub fn demarrer(&self, type_media: Option<&IMFMediaType>) -> windows::core::Result<()> {
        let mut e = self.etat.lock().unwrap();
        demarrer_verrouille(&mut e, type_media)
    }

    pub fn arreter(&self) -> windows::core::Result<()> {
        let mut e = self.etat.lock().unwrap();
        arreter_verrouille(&mut e)
    }

    /// Coupe les références (dont celle vers la source, qui forme un cycle).
    pub fn fermer(&self) {
        let mut e = self.etat.lock().unwrap();
        if let Some(f) = e.file.take() {
            unsafe {
                let _ = f.Shutdown();
            }
        }
        e.source = None;
        e.descripteur = None;
        e.allocateur = None;
    }
}

/// Démarre le flux, ou le redémarre s'il tourne déjà (nouveau client, nouveau format).
/// L'événement MEStreamStarted est toujours envoyé : le pipeline l'attend à chaque Start.
fn demarrer_verrouille(e: &mut EtatFlux, type_media: Option<&IMFMediaType>) -> windows::core::Result<()> {
    let file = e.file.as_ref().ok_or_else(arrete)?.0.clone();
    unsafe {
        let type_courant = match type_media {
            Some(t) => Some(t.clone()),
            None => e.descripteur.as_ref().and_then(|d| d.GetMediaTypeHandler().ok()?.GetCurrentMediaType().ok()),
        };
        let mut taille = (e.largeur, e.hauteur);
        if let Some(t) = &type_courant
            && let Ok(t) = t.GetUINT64(&MF_MT_FRAME_SIZE) {
                taille = ((t >> 32) as u32, t as u32);
            }
        let change = taille != (e.largeur, e.hauteur);
        (e.largeur, e.hauteur) = taille;
        if e.etat != MF_STREAM_STATE_RUNNING || change {
            if let (Some(a), Some(t)) = (&e.allocateur, &type_courant) {
                if e.etat == MF_STREAM_STATE_RUNNING {
                    let _ = a.UninitializeSampleAllocator();
                }
                a.InitializeSampleAllocator(10, t)?;
            }
        }
        file.QueueEventParamVar(MEStreamStarted.0 as u32, &GUID::zeroed(), HRESULT(0), std::ptr::null())?;
    }
    e.etat = MF_STREAM_STATE_RUNNING;
    journal(&format!("flux démarré en {}x{}", e.largeur, e.hauteur));
    Ok(())
}

fn arreter_verrouille(e: &mut EtatFlux) -> windows::core::Result<()> {
    let file = e.file.as_ref().ok_or_else(arrete)?.0.clone();
    unsafe {
        if let Some(a) = &e.allocateur {
            let _ = a.UninitializeSampleAllocator();
        }
        file.QueueEventParamVar(MEStreamStopped.0 as u32, &GUID::zeroed(), HRESULT(0), std::ptr::null())?;
    }
    e.etat = MF_STREAM_STATE_STOPPED;
    journal("flux arrêté");
    Ok(())
}

deleguer_attributs!(Flux_Impl);
refuser_ks!(Flux_Impl);

impl Flux_Impl {
    fn file(&self) -> windows::core::Result<IMFMediaEventQueue> {
        self.etat.lock().unwrap().file.as_ref().map(|f| f.0.clone()).ok_or_else(arrete)
    }
}

impl IMFMediaEventGenerator_Impl for Flux_Impl {
    fn GetEvent(&self, drapeaux: MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS) -> windows::core::Result<IMFMediaEvent> {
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

impl IMFMediaStream_Impl for Flux_Impl {
    fn GetMediaSource(&self) -> windows::core::Result<IMFMediaSource> {
        self.etat.lock().unwrap().source.as_ref().map(|s| s.0.clone()).ok_or_else(arrete)
    }

    fn GetStreamDescriptor(&self) -> windows::core::Result<IMFStreamDescriptor> {
        self.descripteur()
    }

    fn RequestSample(&self, jeton: Ref<IUnknown>) -> windows::core::Result<()> {
        let mut e = self.etat.lock().unwrap();
        let file = e.file.as_ref().ok_or_else(arrete)?.0.clone();
        if e.etat != MF_STREAM_STATE_RUNNING {
            return Err(MF_E_INVALIDREQUEST.into());
        }
        let (largeur, hauteur) = (e.largeur as usize, e.hauteur as usize);
        unsafe {
            let echantillon = match &e.allocateur {
                Some(a) => a.AllocateSample()?,
                None => {
                    let s = MFCreateSample()?;
                    s.AddBuffer(&MFCreateMemoryBuffer((largeur * hauteur * 3 / 2) as u32)?)?;
                    s
                }
            };
            echantillon.SetSampleTime(MFGetSystemTime())?;
            echantillon.SetSampleDuration(10_000_000 / IMAGES_PAR_SECONDE as i64)?;
            let tampon = echantillon.GetBufferByIndex(0)?;
            remplir(&mut e.generateur, &tampon, largeur, hauteur)?;
            if let Some(j) = jeton.as_ref() {
                echantillon.SetUnknown(&MFSampleExtension_Token, j)?;
            }
            file.QueueEventParamUnk(MEMediaSample.0 as u32, &GUID::zeroed(), HRESULT(0), &echantillon)?;
        }
        Ok(())
    }
}

/// Écrit l'image NV12 dans le tampon, en tenant compte du pas de ligne si c'est un tampon 2D.
unsafe fn remplir(generateur: &mut Generateur, tampon: &IMFMediaBuffer, largeur: usize, hauteur: usize) -> windows::core::Result<()> {
    unsafe {
        if let Ok(t2d) = tampon.cast::<IMF2DBuffer2>() {
            let mut ligne0 = std::ptr::null_mut();
            let mut pas = 0i32;
            let mut debut = std::ptr::null_mut();
            let mut longueur = 0u32;
            t2d.Lock2DSize(MF2DBuffer_LockFlags_Write, &mut ligne0, &mut pas, &mut debut, &mut longueur)?;
            if pas > 0 && (pas as usize) >= largeur && longueur as usize >= pas as usize * hauteur * 3 / 2 {
                let tranche = std::slice::from_raw_parts_mut(ligne0, pas as usize * hauteur * 3 / 2);
                generateur.produire(tranche, largeur, hauteur, pas as usize);
            }
            t2d.Unlock2D()?;
            return Ok(());
        }
        let taille = largeur * hauteur * 3 / 2;
        let mut ptr = std::ptr::null_mut();
        let mut max = 0u32;
        tampon.Lock(&mut ptr, Some(&mut max), None)?;
        if max as usize >= taille {
            generateur.produire(std::slice::from_raw_parts_mut(ptr, taille), largeur, hauteur, largeur);
        }
        tampon.Unlock()?;
        tampon.SetCurrentLength(taille as u32)?;
        Ok(())
    }
}

impl IMFMediaStream2_Impl for Flux_Impl {
    fn SetStreamState(&self, valeur: MF_STREAM_STATE) -> windows::core::Result<()> {
        let mut e = self.etat.lock().unwrap();
        if e.etat == valeur {
            return Ok(());
        }
        match valeur {
            MF_STREAM_STATE_PAUSED => {
                if e.etat != MF_STREAM_STATE_RUNNING {
                    return Err(MF_E_INVALID_STATE_TRANSITION.into());
                }
                e.etat = valeur;
                Ok(())
            }
            MF_STREAM_STATE_RUNNING => demarrer_verrouille(&mut e, None),
            MF_STREAM_STATE_STOPPED => arreter_verrouille(&mut e),
            _ => Err(MF_E_INVALID_STATE_TRANSITION.into()),
        }
    }

    fn GetStreamState(&self) -> windows::core::Result<MF_STREAM_STATE> {
        Ok(self.etat.lock().unwrap().etat)
    }
}

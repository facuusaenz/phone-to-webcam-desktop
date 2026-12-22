//! Flux vidéo de la webcam virtuelle : fournit une image NV12 à chaque demande.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{E_OUTOFMEMORY, E_POINTER};
use windows::Win32::Media::KernelStreaming::{IKsControl, PINNAME_VIDEO_CAPTURE};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use ptw_image_partagee::{Generateur, MemoirePartagee};
use windows::core::{ComObject, GUID, HRESULT, IUnknown, Interface, Ref, implement};

use crate::commun::{Partage, deleguer_attributs, journal, paire, refuser_ks};

/// Résolutions proposées aux applications, la première étant celle par défaut.
pub const RESOLUTIONS: [(u32, u32); 3] = [(1280, 720), (1920, 1080), (640, 480)];
pub const IMAGES_PAR_SECONDE: u32 = 30;

#[implement(IMFMediaStream2, IMFAttributes, IKsControl)]
pub struct Flux {
    attributs: Partage<IMFAttributes>,
    etat: Arc<Mutex<EtatFlux>>,
    /// Vers le fil qui fournit les images. Absent une fois le flux fermé.
    demandes: Mutex<Option<Sender<Demande>>>,
}

struct EtatFlux {
    source: Option<Partage<IMFMediaSource>>,
    file: Option<Partage<IMFMediaEventQueue>>,
    descripteur: Option<Partage<IMFStreamDescriptor>>,
    allocateur: Option<Partage<IMFVideoSampleAllocatorEx>>,
    etat: MF_STREAM_STATE,
    /// Change à chaque démarrage après un arrêt, pour écarter les demandes d'avant.
    session: u64,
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

            let etat = Arc::new(Mutex::new(EtatFlux {
                source: Some(Partage(source)),
                file: Some(Partage(file)),
                descripteur: Some(Partage(descripteur)),
                allocateur: None,
                etat: MF_STREAM_STATE_STOPPED,
                session: 0,
                largeur: RESOLUTIONS[0].0,
                hauteur: RESOLUTIONS[0].1,
                generateur: Generateur::nouveau(MemoirePartagee::creer, journal),
            }));
            let (demandes, recues) = channel();
            let partage = etat.clone();
            std::thread::Builder::new()
                .name("Phone to Webcam".into())
                .spawn(move || {
                    let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
                    servir(&partage, recues);
                    drop(partage);
                    if com {
                        CoUninitialize();
                    }
                })
                .map_err(|_| windows::core::Error::from(E_OUTOFMEMORY))?;
            Ok(ComObject::new(Flux { attributs: Partage(attributs), etat, demandes: Mutex::new(Some(demandes)) }))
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
        self.demandes.lock().unwrap().take();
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
    if e.etat == MF_STREAM_STATE_STOPPED {
        e.session += 1;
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
        let session = {
            let e = self.etat.lock().unwrap();
            if e.file.is_none() {
                return Err(arrete());
            }
            if e.etat != MF_STREAM_STATE_RUNNING {
                return Err(MF_E_INVALIDREQUEST.into());
            }
            e.session
        };
        let demande = Demande { jeton: jeton.cloned().map(Partage), session };
        let envoyee = self.demandes.lock().unwrap().as_ref().is_some_and(|d| d.send(demande).is_ok());
        if envoyee { Ok(()) } else { Err(arrete()) }
    }
}

/// Image demandée par le Frame Server.
struct Demande {
    jeton: Option<Partage<IUnknown>>,
    session: u64,
}

/// Répond aux demandes d'images, à la cadence annoncée. Le Frame Server redemande une image dès
/// qu'il en reçoit une : répondre aussitôt lui ferait traiter des images en double.
/// S'arrête quand le flux est fermé ou détruit.
fn servir(etat: &Mutex<EtatFlux>, demandes: Receiver<Demande>) {
    let intervalle = Duration::from_secs(1) / IMAGES_PAR_SECONDE;
    let mut prochaine = Instant::now();
    for demande in demandes {
        let mut essais = 0;
        loop {
            let maintenant = Instant::now();
            std::thread::sleep(prochaine.saturating_duration_since(maintenant));
            // Après une pause ou un retard, on repart de maintenant au lieu de rattraper.
            prochaine = prochaine.max(maintenant) + intervalle;

            let mut e = etat.lock().unwrap();
            // Flux arrêté ou redémarré depuis : la demande n'est plus attendue.
            if e.etat == MF_STREAM_STATE_STOPPED || e.session != demande.session {
                break;
            }
            let Some(file) = e.file.as_ref().map(|f| f.0.clone()) else { return };
            let Err(erreur) = repondre(&mut e, &file, demande.jeton.as_deref()) else { break };
            // Souvent passager (tous les tampons sont pris) : on réessaie pendant une seconde.
            essais += 1;
            if essais == IMAGES_PAR_SECONDE {
                journal(&format!("image impossible : {erreur}"));
                unsafe {
                    let _ = file.QueueEventParamVar(MEError.0 as u32, &GUID::zeroed(), erreur.code(), std::ptr::null());
                }
                break;
            }
        }
    }
}

fn repondre(e: &mut EtatFlux, file: &IMFMediaEventQueue, jeton: Option<&IUnknown>) -> windows::core::Result<()> {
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
        if let Some(j) = jeton {
            echantillon.SetUnknown(&MFSampleExtension_Token, j)?;
        }
        file.QueueEventParamUnk(MEMediaSample.0 as u32, &GUID::zeroed(), HRESULT(0), &echantillon)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Lit la webcam comme une application, sans le Frame Server ni installation.
    #[test]
    fn respecte_la_cadence_annoncee() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL).unwrap();
            let activateur: IMFActivate = crate::activateur::Activateur::creer().unwrap().cast().unwrap();
            let source: IMFMediaSource = activateur.ActivateObject().unwrap();
            let lecteur = MFCreateSourceReaderFromMediaSource(&source, None).unwrap();
            let flux = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            lecteur.SetStreamSelection(flux, true).unwrap();
            let lire = |nombre: u32| {
                let debut = Instant::now();
                let mut recues = 0;
                while recues < nombre {
                    let (mut drapeaux, mut image) = (0, None);
                    lecteur.ReadSample(flux, 0, None, Some(&mut drapeaux), None, Some(&mut image)).unwrap();
                    assert_eq!(drapeaux & MF_SOURCE_READERF_ERROR.0 as u32, 0);
                    recues += image.is_some() as u32;
                }
                nombre as f64 / debut.elapsed().as_secs_f64()
            };
            lire(5);
            let ips = lire(45);
            assert!((27.0..31.5).contains(&ips), "{ips:.1} images/s");
            // Après une pause, pas de rafale pour rattraper le retard.
            std::thread::sleep(Duration::from_millis(500));
            let ips = lire(15);
            assert!(ips < 34.0, "{ips:.1} images/s après une pause");
            source.Shutdown().unwrap();
        }
    }
}

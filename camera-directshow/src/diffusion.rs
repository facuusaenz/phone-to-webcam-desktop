//! Fil d'exécution qui envoie les images à l'application, à la cadence demandée.

use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ptw_image_partagee::{Generateur, MemoirePartagee};
use windows::Win32::Media::DirectShow::{IMediaSample, IMemAllocator, IMemInputPin};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

use crate::filtre::{Commun, Partage};
use crate::format::{Format, Pixels, depuis_nv12, liberer};
use crate::journal;

/// Demande d'arrêt, qui interrompt aussi l'attente entre deux images.
#[derive(Default)]
struct Arret {
    demande: Mutex<bool>,
    reveil: Condvar,
}

impl Arret {
    /// Attend `instant`. Renvoie `true` si l'arrêt a été demandé.
    fn attendre(&self, instant: Instant) -> bool {
        let duree = instant.saturating_duration_since(Instant::now());
        let demande = self.demande.lock().unwrap();
        *self.reveil.wait_timeout_while(demande, duree, |d| !*d).unwrap().0
    }

    fn demander(&self) {
        *self.demande.lock().unwrap() = true;
        self.reveil.notify_all();
    }
}

pub struct Diffusion {
    arret: Arc<Arret>,
    allocateur: Partage<IMemAllocator>,
    fil: JoinHandle<()>,
}

impl Diffusion {
    pub fn demarrer(
        commun: Arc<Commun>,
        entree: IMemInputPin,
        allocateur: IMemAllocator,
        format: Format,
    ) -> windows::core::Result<Self> {
        unsafe { allocateur.Commit()? };
        let arret = Arc::new(Arret::default());
        let allocateur = Partage(allocateur);
        let (a, al, entree) = (arret.clone(), allocateur.clone(), Partage(entree));
        let fil = std::thread::Builder::new().name("Phone to Webcam".into()).spawn(move || {
            let (entree, al) = (entree, al);
            unsafe {
                let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
                diffuser(&commun, &a, &entree, &al, format);
                drop((entree, al));
                if com {
                    CoUninitialize();
                }
            }
        });
        match fil {
            Ok(fil) => Ok(Self { arret, allocateur, fil }),
            Err(_) => {
                unsafe { allocateur.Decommit().ok() };
                Err(windows::Win32::Foundation::E_OUTOFMEMORY.into())
            }
        }
    }

    /// Arrête l'envoi et attend la fin du fil. À appeler sans tenir de verrou : le fil peut
    /// être en train d'appeler l'application, qui nous rappelle.
    pub fn arreter(self) {
        self.arret.demander();
        // Débloque le fil s'il attend un tampon libre.
        unsafe { self.allocateur.Decommit().ok() };
        if self.fil.thread().id() != std::thread::current().id() {
            let _ = self.fil.join();
        }
    }
}

fn diffuser(commun: &Commun, arret: &Arret, entree: &IMemInputPin, allocateur: &IMemAllocator, mut format: Format) {
    journal(&format!("diffusion démarrée : {format:?}"));
    let mut generateur = Generateur::nouveau(MemoirePartagee::creer_session, journal);
    let mut nv12 = Vec::new();
    let origine = Instant::now();
    let mut prochaine = origine;
    let mut dernier_debut = -1i64;
    while !arret.attendre(prochaine) {
        prochaine += Duration::from_nanos(format.intervalle as u64 * 100);
        // En retard (PC chargé, application bloquée) : on saute des images au lieu de les rattraper.
        prochaine = prochaine.max(Instant::now());

        let mut echantillon: Option<IMediaSample> = None;
        if unsafe { allocateur.GetBuffer(&mut echantillon, None, None, 0) }.is_err() {
            continue;
        }
        let Some(echantillon) = echantillon else { continue };
        unsafe {
            // Un afficheur peut changer la longueur des lignes en cours de route.
            if let Ok(t) = echantillon.GetMediaType() {
                if let Some(f) = Format::lire(t) {
                    format = f;
                    commun.format_change(f);
                }
                liberer(t);
            }
            let taille = format.taille();
            let Ok(pointeur) = echantillon.GetPointer() else { continue };
            if pointeur.is_null() || (echantillon.GetSize() as usize) < taille {
                continue;
            }
            remplir(&mut generateur, &mut nv12, &format, std::slice::from_raw_parts_mut(pointeur, taille));

            // Une image par instant, toujours croissant, dans le temps du graphe.
            let debut = commun.temps(origine).max(dernier_debut + 1);
            let fin = debut + format.intervalle;
            let _ = echantillon.SetActualDataLength(taille as i32);
            let _ = echantillon.SetTime(Some(&debut), Some(&fin));
            let _ = echantillon.SetSyncPoint(true);
            let _ = echantillon.SetDiscontinuity(dernier_debut < 0);
            dernier_debut = debut;
            // Un refus est passager (l'application s'arrête ou se vide) : l'arrêt viendra de Stop.
            let _ = entree.Receive(&echantillon);
        }
    }
    journal("diffusion arrêtée");
}

pub fn remplir(generateur: &mut Generateur, nv12: &mut Vec<u8>, format: &Format, dest: &mut [u8]) {
    if format.pixels == Pixels::Nv12 {
        generateur.produire(dest, format.largeur, format.hauteur, format.pas);
        return;
    }
    nv12.resize(format.largeur * format.hauteur * 3 / 2, 0);
    generateur.produire(nv12, format.largeur, format.hauteur, format.largeur);
    depuis_nv12(nv12, format, dest);
}

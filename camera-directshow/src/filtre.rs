//! Filtre DirectShow de la webcam : une source avec une seule sortie, voir [`crate::broche`].

use std::ffi::c_void;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use ptw_image_partagee::CLSID_CAMERA_DSHOW;
use windows::Win32::Foundation::{E_NOTIMPL, E_POINTER, S_FALSE, S_OK};
use windows::Win32::Media::DirectShow::*;
use windows::Win32::Media::IReferenceClock;
use windows::Win32::System::Com::IPersist_Impl;
use windows::core::{ComObject, GUID, HRESULT, Interface, PCWSTR, PWSTR, Ref, implement};

use crate::broche::{Broche, NOM_BROCHE};
use crate::diffusion::Diffusion;
use crate::format::Format;
use crate::journal;

/// Rend partageable entre fils un pointeur COM : les objets d'un graphe DirectShow sont faits
/// pour être appelés depuis n'importe quel fil.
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

pub struct Connexion {
    pub pin: IPin,
    pub format: Format,
    /// Absent pendant la négociation.
    pub transport: Option<(IMemInputPin, IMemAllocator)>,
}

pub struct Etat {
    pub etat: FILTER_STATE,
    /// Heure de l'horloge du graphe au démarrage de la lecture.
    depart: i64,
    horloge: Option<IReferenceClock>,
    /// Graphe qui contient le filtre. Il nous possède : le retenir créerait un cycle.
    graphe: *mut c_void,
    nom: [u16; 128],
    /// Format choisi par l'application, qui devient alors le seul proposé.
    pub choisi: Option<Format>,
    pub connexion: Option<Connexion>,
    diffusion: Option<Diffusion>,
}

/// État partagé entre le filtre, sa sortie et le fil qui envoie les images.
pub struct Commun(Mutex<Partage<Etat>>);

impl Commun {
    /// Ne jamais appeler un autre objet du graphe en tenant ce verrou : il peut nous rappeler.
    pub fn etat(&self) -> MutexGuard<'_, Partage<Etat>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn graphe(&self) -> Option<IFilterGraph> {
        let e = self.etat();
        unsafe { IFilterGraph::from_raw_borrowed(&e.0.graphe).cloned() }
    }

    pub fn format_change(&self, format: Format) {
        if let Some(c) = &mut self.etat().0.connexion {
            c.format = format;
        }
    }

    /// Temps écoulé depuis le démarrage de la lecture, en unités de 100 ns.
    pub fn temps(&self, origine: Instant) -> i64 {
        let (etat, horloge, depart) = {
            let e = self.etat();
            (e.0.etat, e.0.horloge.clone(), e.0.depart)
        };
        if etat != State_Running {
            return 0;
        }
        match horloge.and_then(|h| unsafe { h.GetTime() }.ok()) {
            Some(t) => (t - depart).max(0),
            None => (origine.elapsed().as_nanos() / 100) as i64,
        }
    }

    /// Lance l'envoi des images si une application est connectée.
    fn lancer(self: &Arc<Self>) -> windows::core::Result<()> {
        let transport = {
            let e = self.etat();
            e.0.connexion.as_ref().and_then(|c| c.transport.clone().map(|t| (t, c.format)))
        };
        if let Some(((entree, allocateur), format)) = transport {
            let diffusion = Diffusion::demarrer(self.clone(), entree, allocateur, format)?;
            self.etat().0.diffusion = Some(diffusion);
        }
        Ok(())
    }

    fn arreter(&self) {
        let diffusion = {
            let mut e = self.etat();
            e.0.etat = State_Stopped;
            e.0.diffusion.take()
        };
        if let Some(d) = diffusion {
            d.arreter();
        }
    }
}

#[implement(IBaseFilter)]
pub struct Filtre {
    commun: Arc<Commun>,
    broche: ComObject<Broche>,
}

impl Filtre {
    pub fn creer() -> windows::core::Result<IBaseFilter> {
        let commun = Arc::new(Commun(Mutex::new(Partage(Etat {
            etat: State_Stopped,
            depart: 0,
            horloge: None,
            graphe: std::ptr::null_mut(),
            nom: [0; 128],
            choisi: None,
            connexion: None,
            diffusion: None,
        }))));
        let broche = ComObject::new(Broche::nouvelle(commun.clone()));
        let filtre: IBaseFilter = ComObject::new(Filtre { commun, broche: broche.clone() }).to_interface();
        broche.definir_filtre(filtre.downgrade()?);
        Ok(filtre)
    }
}

impl Drop for Filtre {
    fn drop(&mut self) {
        self.commun.arreter();
    }
}

impl IPersist_Impl for Filtre_Impl {
    fn GetClassID(&self) -> windows::core::Result<GUID> {
        Ok(GUID::from_u128(CLSID_CAMERA_DSHOW))
    }
}

impl IMediaFilter_Impl for Filtre_Impl {
    fn Stop(&self) -> windows::core::Result<()> {
        self.commun.arreter();
        Ok(())
    }

    /// Les images partent dès la pause : l'application en attend une avant de lire.
    fn Pause(&self) -> windows::core::Result<()> {
        let arrete = self.commun.etat().0.etat == State_Stopped;
        if arrete {
            self.commun.lancer()?;
        }
        self.commun.etat().0.etat = State_Paused;
        Ok(())
    }

    fn Run(&self, tstart: i64) -> windows::core::Result<()> {
        let arrete = {
            let mut e = self.commun.etat();
            e.0.depart = tstart;
            e.0.etat == State_Stopped
        };
        if arrete {
            self.commun.lancer()?;
        }
        self.commun.etat().0.etat = State_Running;
        Ok(())
    }

    fn GetState(&self, _attente_ms: u32) -> windows::core::Result<FILTER_STATE> {
        Ok(self.commun.etat().0.etat)
    }

    fn SetSyncSource(&self, horloge: Ref<IReferenceClock>) -> windows::core::Result<()> {
        // L'ancienne horloge est libérée hors du verrou.
        let _ancienne = std::mem::replace(&mut self.commun.etat().0.horloge, horloge.cloned());
        Ok(())
    }

    fn GetSyncSource(&self) -> windows::core::Result<IReferenceClock> {
        self.commun.etat().0.horloge.clone().ok_or_else(|| VFW_E_NO_CLOCK.into())
    }
}

impl IBaseFilter_Impl for Filtre_Impl {
    fn EnumPins(&self) -> windows::core::Result<IEnumPins> {
        Ok(EnumBroches { broche: Partage(self.broche.to_interface()), lue: Mutex::new(false) }.into())
    }

    fn FindPin(&self, id: &PCWSTR) -> windows::core::Result<IPin> {
        if !id.is_null() && unsafe { id.to_string() }.is_ok_and(|s| s == NOM_BROCHE) {
            Ok(self.broche.to_interface())
        } else {
            Err(VFW_E_NOT_FOUND.into())
        }
    }

    fn QueryFilterInfo(&self, info: *mut FILTER_INFO) -> windows::core::Result<()> {
        if info.is_null() {
            return Err(E_POINTER.into());
        }
        let graphe = self.commun.graphe();
        let nom = self.commun.etat().0.nom;
        unsafe { info.write(FILTER_INFO { achName: nom, pGraph: std::mem::ManuallyDrop::new(graphe) }) };
        Ok(())
    }

    fn JoinFilterGraph(&self, graphe: Ref<IFilterGraph>, nom: &PCWSTR) -> windows::core::Result<()> {
        let mut e = self.commun.etat();
        e.0.graphe = graphe.as_ref().map_or(std::ptr::null_mut(), |g| g.as_raw());
        e.0.nom = [0; 128];
        if !nom.is_null() {
            // Le dernier caractère reste nul.
            for (d, s) in e.0.nom[..127].iter_mut().zip(unsafe { nom.as_wide() }) {
                *d = *s;
            }
        }
        journal(if graphe.is_some() { "ajoutée à une application" } else { "retirée de l'application" });
        Ok(())
    }

    fn QueryVendorInfo(&self) -> windows::core::Result<PWSTR> {
        Err(E_NOTIMPL.into())
    }
}

/// Énumération des sorties : il n'y en a qu'une.
#[implement(IEnumPins)]
struct EnumBroches {
    broche: Partage<IPin>,
    lue: Mutex<bool>,
}

impl IEnumPins_Impl for EnumBroches_Impl {
    fn Next(&self, nombre: u32, pins: *mut Option<IPin>, lus: *mut u32) -> HRESULT {
        if pins.is_null() || (nombre != 1 && lus.is_null()) {
            return E_POINTER;
        }
        let mut lue = self.lue.lock().unwrap();
        let rendre = nombre > 0 && !*lue;
        unsafe {
            if rendre {
                pins.write(Some(self.broche.0.clone()));
                *lue = true;
            }
            if !lus.is_null() {
                lus.write(rendre as u32);
            }
        }
        if rendre as u32 == nombre { S_OK } else { S_FALSE }
    }

    fn Skip(&self, nombre: u32) -> windows::core::Result<()> {
        if nombre > 0 {
            *self.lue.lock().unwrap() = true;
        }
        Ok(())
    }

    fn Reset(&self) -> windows::core::Result<()> {
        *self.lue.lock().unwrap() = false;
        Ok(())
    }

    fn Clone(&self) -> windows::core::Result<IEnumPins> {
        Ok(EnumBroches { broche: self.broche.clone(), lue: Mutex::new(*self.lue.lock().unwrap()) }.into())
    }
}

//! Sortie vidéo de la webcam : négociation du format et connexion à l'application.

use std::ffi::c_void;
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, E_NOTIMPL, E_OUTOFMEMORY, E_POINTER, E_UNEXPECTED, S_FALSE, S_OK, SIZE};
use windows::Win32::Media::DirectShow::*;
use windows::Win32::Media::KernelStreaming::{IKsPropertySet, IKsPropertySet_Impl};
use windows::Win32::Media::MediaFoundation::{
    AM_MEDIA_TYPE, AMPROPSETID_Pin, CLSID_MemoryAllocator, FORMAT_VideoInfo, PIN_CATEGORY_CAPTURE,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemAlloc};
use windows::core::{GUID, HRESULT, IUnknownImpl, Interface, OutRef, PWSTR, Ref, Weak, implement};

use crate::filtre::{Commun, Connexion, Partage};
use crate::format::{Format, INTERVALLE, INTERVALLE_MAX, TypeMedia};

pub const NOM_BROCHE: &str = "Capture";

/// `E_PROP_SET_UNSUPPORTED` et `E_PROP_ID_UNSUPPORTED` de DirectShow.
const PROPRIETE_INCONNUE: HRESULT = HRESULT(0x80070492_u32 as i32);
const NUMERO_INCONNU: HRESULT = HRESULT(0x80070490_u32 as i32);
const KSPROPERTY_SUPPORT_GET: u32 = 1;

#[implement(IPin, IAMStreamConfig, IKsPropertySet)]
pub struct Broche {
    commun: Arc<Commun>,
    /// Lien faible : c'est le filtre qui possède sa sortie.
    filtre: OnceLock<Partage<Weak<IBaseFilter>>>,
}

impl Broche {
    pub fn nouvelle(commun: Arc<Commun>) -> Self {
        Self { commun, filtre: OnceLock::new() }
    }

    pub fn definir_filtre(&self, filtre: Weak<IBaseFilter>) {
        let _ = self.filtre.set(Partage(filtre));
    }

    /// Formats proposés : tous, ou seulement celui choisi par l'application.
    fn formats(&self) -> Vec<Format> {
        match self.commun.etat().0.choisi {
            Some(f) => vec![f],
            None => Format::tous(),
        }
    }

    fn deconnecter(&self) -> bool {
        // Libérée hors du verrou.
        let ancienne = self.commun.etat().0.connexion.take();
        ancienne.is_some()
    }
}

impl Broche_Impl {
    /// Essaie de se connecter avec ce format.
    fn essayer(&self, autre: &IPin, format: Format) -> windows::core::Result<()> {
        let t = TypeMedia::nouveau(&format)?;
        // L'autre côté peut nous interroger pendant qu'il accepte : la connexion existe déjà.
        self.commun.etat().0.connexion = Some(Connexion { pin: autre.clone(), format, transport: None });
        let resultat = unsafe {
            let moi: IPin = self.to_object().to_interface();
            autre.ReceiveConnection(&moi, t.pointeur()).and_then(|_| {
                let transport = choisir_allocateur(autre, &format).inspect_err(|_| {
                    let _ = autre.Disconnect();
                })?;
                if let Some(c) = &mut self.commun.etat().0.connexion {
                    c.transport = Some(transport);
                }
                Ok(())
            })
        };
        if resultat.is_err() {
            self.deconnecter();
        }
        resultat
    }
}

/// Convient des tampons avec l'autre côté : les siens de préférence, sinon ceux de Windows.
unsafe fn choisir_allocateur(autre: &IPin, format: &Format) -> windows::core::Result<(IMemInputPin, IMemAllocator)> {
    unsafe {
        let entree: IMemInputPin = autre.cast()?;
        let voulu = entree.GetAllocatorRequirements().unwrap_or_default();
        let demande = ALLOCATOR_PROPERTIES {
            cBuffers: voulu.cBuffers.max(3),
            cbBuffer: voulu.cbBuffer.max(format.taille() as i32),
            cbAlign: voulu.cbAlign.max(1),
            cbPrefix: voulu.cbPrefix.max(0),
        };
        let mut erreur = VFW_E_NO_ALLOCATOR.into();
        for sien in [true, false] {
            let allocateur = if sien {
                entree.GetAllocator()
            } else {
                CoCreateInstance(&CLSID_MemoryAllocator, None, CLSCTX_INPROC_SERVER)
            };
            let essai = allocateur.and_then(|a: IMemAllocator| {
                let obtenu = a.SetProperties(&demande)?;
                if obtenu.cBuffers < 1 || (obtenu.cbBuffer as usize) < format.taille() {
                    return Err(E_FAIL.into());
                }
                entree.NotifyAllocator(&a, false)?;
                Ok(a)
            });
            match essai {
                Ok(a) => return Ok((entree, a)),
                Err(e) => erreur = e,
            }
        }
        Err(erreur)
    }
}

impl IPin_Impl for Broche_Impl {
    fn Connect(&self, autre: Ref<IPin>, voulu: *const AM_MEDIA_TYPE) -> windows::core::Result<()> {
        let autre = autre.as_ref().ok_or(E_POINTER)?;
        {
            let e = self.commun.etat();
            if e.0.connexion.is_some() {
                return Err(VFW_E_ALREADY_CONNECTED.into());
            }
            if e.0.etat != State_Stopped {
                return Err(VFW_E_NOT_STOPPED.into());
            }
        }
        if unsafe { autre.QueryDirection()? } != PINDIR_INPUT {
            return Err(VFW_E_INVALID_DIRECTION.into());
        }
        unsafe {
            // Type complet : c'est lui ou rien.
            if voulu.as_ref().is_some_and(|t| t.formattype == FORMAT_VideoInfo && !t.pbFormat.is_null()) {
                let format = Format::lire(voulu).ok_or(VFW_E_TYPE_NOT_ACCEPTED)?;
                return self.essayer(autre, format);
            }
            for format in self.formats() {
                if format.convient(voulu) && self.essayer(autre, format).is_ok() {
                    return Ok(());
                }
            }
        }
        Err(VFW_E_NO_ACCEPTABLE_TYPES.into())
    }

    fn ReceiveConnection(&self, _autre: Ref<IPin>, _t: *const AM_MEDIA_TYPE) -> windows::core::Result<()> {
        Err(E_UNEXPECTED.into())
    }

    fn Disconnect(&self) -> windows::core::Result<()> {
        if self.commun.etat().0.etat != State_Stopped {
            return Err(VFW_E_NOT_STOPPED.into());
        }
        // S_FALSE quand il n'y avait rien à déconnecter.
        if self.deconnecter() { Ok(()) } else { Err(S_FALSE.into()) }
    }

    fn ConnectedTo(&self) -> windows::core::Result<IPin> {
        self.commun.etat().0.connexion.as_ref().map(|c| c.pin.clone()).ok_or_else(|| VFW_E_NOT_CONNECTED.into())
    }

    fn ConnectionMediaType(&self, t: *mut AM_MEDIA_TYPE) -> windows::core::Result<()> {
        if t.is_null() {
            return Err(E_POINTER.into());
        }
        let format = self.commun.etat().0.connexion.as_ref().map(|c| c.format);
        match format {
            Some(f) => unsafe { f.ecrire(t) },
            None => {
                unsafe { t.write(AM_MEDIA_TYPE::default()) };
                Err(VFW_E_NOT_CONNECTED.into())
            }
        }
    }

    fn QueryPinInfo(&self, info: *mut PIN_INFO) -> windows::core::Result<()> {
        if info.is_null() {
            return Err(E_POINTER.into());
        }
        let mut nom = [0u16; 128];
        for (d, s) in nom.iter_mut().zip(NOM_BROCHE.encode_utf16()) {
            *d = s;
        }
        let filtre = self.filtre.get().and_then(|f| f.upgrade());
        unsafe { info.write(PIN_INFO { pFilter: std::mem::ManuallyDrop::new(filtre), dir: PINDIR_OUTPUT, achName: nom }) };
        Ok(())
    }

    fn QueryDirection(&self) -> windows::core::Result<PIN_DIRECTION> {
        Ok(PINDIR_OUTPUT)
    }

    fn QueryId(&self) -> windows::core::Result<PWSTR> {
        let id: Vec<u16> = NOM_BROCHE.encode_utf16().chain([0]).collect();
        unsafe {
            let p = CoTaskMemAlloc(id.len() * 2) as *mut u16;
            if p.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            std::ptr::copy_nonoverlapping(id.as_ptr(), p, id.len());
            Ok(PWSTR(p))
        }
    }

    fn QueryAccept(&self, t: *const AM_MEDIA_TYPE) -> HRESULT {
        if unsafe { Format::lire(t) }.is_some() { S_OK } else { S_FALSE }
    }

    fn EnumMediaTypes(&self) -> windows::core::Result<IEnumMediaTypes> {
        Ok(EnumFormats { formats: self.formats(), position: Mutex::new(0) }.into())
    }

    fn QueryInternalConnections(&self, _pins: OutRef<IPin>, _nombre: *mut u32) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn EndOfStream(&self) -> windows::core::Result<()> {
        Err(E_UNEXPECTED.into())
    }

    fn BeginFlush(&self) -> windows::core::Result<()> {
        Err(E_UNEXPECTED.into())
    }

    fn EndFlush(&self) -> windows::core::Result<()> {
        Err(E_UNEXPECTED.into())
    }

    fn NewSegment(&self, _debut: i64, _fin: i64, _vitesse: f64) -> windows::core::Result<()> {
        Ok(())
    }
}

impl IAMStreamConfig_Impl for Broche_Impl {
    fn SetFormat(&self, t: *const AM_MEDIA_TYPE) -> windows::core::Result<()> {
        // Sans type, on revient au choix automatique.
        let choisi = if t.is_null() {
            None
        } else {
            Some(unsafe { Format::lire(t) }.ok_or(VFW_E_INVALIDMEDIATYPE)?)
        };
        let (ancien, connexion) = {
            let mut e = self.commun.etat();
            if e.0.etat != State_Stopped {
                return Err(VFW_E_NOT_STOPPED.into());
            }
            let ancien = std::mem::replace(&mut e.0.choisi, choisi);
            (ancien, e.0.connexion.as_ref().map(|c| (c.pin.clone(), c.format)))
        };
        // Déjà connectée avec un autre format : il faut refaire la connexion.
        let (Some(format), Some((autre, actuel))) = (choisi, connexion) else { return Ok(()) };
        if format == actuel {
            return Ok(());
        }
        let resultat = unsafe {
            let accepte = TypeMedia::nouveau(&format).is_ok_and(|t| autre.QueryAccept(t.pointeur()) == S_OK);
            match self.commun.graphe() {
                Some(g) if accepte => g.Reconnect(&self.to_object().to_interface::<IPin>()),
                _ => Err(VFW_E_INVALIDMEDIATYPE.into()),
            }
        };
        if resultat.is_err() {
            self.commun.etat().0.choisi = ancien;
        }
        resultat
    }

    fn GetFormat(&self) -> windows::core::Result<*mut AM_MEDIA_TYPE> {
        let format = {
            let e = self.commun.etat();
            e.0.connexion.as_ref().map(|c| c.format).or(e.0.choisi)
        };
        format.unwrap_or_else(|| Format::tous()[0]).allouer()
    }

    fn GetNumberOfCapabilities(&self, nombre: *mut i32, taille: *mut i32) -> windows::core::Result<()> {
        if nombre.is_null() || taille.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe {
            nombre.write(Format::tous().len() as i32);
            taille.write(size_of::<VIDEO_STREAM_CONFIG_CAPS>() as i32);
        }
        Ok(())
    }

    fn GetStreamCaps(&self, index: i32, t: *mut *mut AM_MEDIA_TYPE, capacites: *mut u8) -> windows::core::Result<()> {
        if t.is_null() || capacites.is_null() {
            return Err(E_POINTER.into());
        }
        let index = usize::try_from(index).map_err(|_| E_INVALIDARG)?;
        let Some(f) = Format::tous().get(index).copied() else { return Err(S_FALSE.into()) };
        let taille = SIZE { cx: f.largeur as i32, cy: f.hauteur as i32 };
        let debit = |intervalle: i64| (f.taille() as i64 * 8 * 10_000_000 / intervalle) as i32;
        unsafe {
            t.write(f.allouer()?);
            (capacites as *mut VIDEO_STREAM_CONFIG_CAPS).write_unaligned(VIDEO_STREAM_CONFIG_CAPS {
                guid: FORMAT_VideoInfo,
                InputSize: taille,
                MinCroppingSize: taille,
                MaxCroppingSize: taille,
                CropGranularityX: 1,
                CropGranularityY: 1,
                CropAlignX: 1,
                CropAlignY: 1,
                MinOutputSize: taille,
                MaxOutputSize: taille,
                OutputGranularityX: 1,
                OutputGranularityY: 1,
                MinFrameInterval: INTERVALLE,
                MaxFrameInterval: INTERVALLE_MAX,
                MinBitsPerSecond: debit(INTERVALLE_MAX),
                MaxBitsPerSecond: debit(INTERVALLE),
                ..Default::default()
            });
        }
        Ok(())
    }
}

/// Seule propriété : la catégorie de la sortie, qui dit aux applications que c'est une capture.
impl IKsPropertySet_Impl for Broche_Impl {
    fn Set(&self, _: *const GUID, _: u32, _: *const c_void, _: u32, _: *const c_void, _: u32) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Get(
        &self,
        jeu: *const GUID,
        numero: u32,
        _instance: *const c_void,
        _taille_instance: u32,
        donnees: *mut c_void,
        taille: u32,
        rendus: *mut u32,
    ) -> windows::core::Result<()> {
        self.QuerySupported(jeu, numero)?;
        if donnees.is_null() && rendus.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe {
            if !rendus.is_null() {
                rendus.write(size_of::<GUID>() as u32);
            }
            if donnees.is_null() {
                return Ok(());
            }
            if (taille as usize) < size_of::<GUID>() {
                return Err(E_UNEXPECTED.into());
            }
            (donnees as *mut GUID).write_unaligned(PIN_CATEGORY_CAPTURE);
        }
        Ok(())
    }

    fn QuerySupported(&self, jeu: *const GUID, numero: u32) -> windows::core::Result<u32> {
        if unsafe { jeu.as_ref() } != Some(&AMPROPSETID_Pin) {
            return Err(PROPRIETE_INCONNUE.into());
        }
        if numero != AMPROPERTY_PIN_CATEGORY.0 as u32 {
            return Err(NUMERO_INCONNU.into());
        }
        Ok(KSPROPERTY_SUPPORT_GET)
    }
}

#[implement(IEnumMediaTypes)]
struct EnumFormats {
    formats: Vec<Format>,
    position: Mutex<usize>,
}

impl IEnumMediaTypes_Impl for EnumFormats_Impl {
    fn Next(&self, nombre: u32, types: *mut *mut AM_MEDIA_TYPE, lus: *mut u32) -> HRESULT {
        if types.is_null() || (nombre != 1 && lus.is_null()) {
            return E_POINTER;
        }
        let mut position = self.position.lock().unwrap();
        let mut n = 0;
        while n < nombre
            && let Some(f) = self.formats.get(*position)
        {
            match f.allouer() {
                Ok(t) => unsafe { types.add(n as usize).write(t) },
                Err(_) => break,
            }
            *position += 1;
            n += 1;
        }
        if !lus.is_null() {
            unsafe { lus.write(n) };
        }
        if n == nombre { S_OK } else { S_FALSE }
    }

    fn Skip(&self, nombre: u32) -> windows::core::Result<()> {
        let mut position = self.position.lock().unwrap();
        *position = position.saturating_add(nombre as usize);
        if *position <= self.formats.len() { Ok(()) } else { Err(S_FALSE.into()) }
    }

    fn Reset(&self) -> windows::core::Result<()> {
        *self.position.lock().unwrap() = 0;
        Ok(())
    }

    fn Clone(&self) -> windows::core::Result<IEnumMediaTypes> {
        Ok(EnumFormats { formats: self.formats.clone(), position: Mutex::new(*self.position.lock().unwrap()) }.into())
    }
}

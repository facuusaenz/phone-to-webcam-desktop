//! Décodage H.264 par la carte graphique : décodeur de Windows (Media Foundation) relié à
//! Direct3D 11. L'image décodée est relue en mémoire, car la webcam virtuelle, la rotation
//! et l'aperçu travaillent sur le processeur.

use std::mem::ManuallyDrop;

use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::core::Interface;

use crate::orientation::ImageI420;

/// Media Foundation reste démarré tant que ce jeton existe.
struct MediaFoundation;

impl MediaFoundation {
    fn demarrer() -> Result<Self> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_LITE).context("démarrage de Media Foundation")?;
        }
        Ok(Self)
    }
}

impl Drop for MediaFoundation {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
        }
    }
}

/// Partie visible de l'image dans la texture (1080 lignes sur 1088, par exemple).
#[derive(Clone, Copy, Default)]
struct Cadre {
    x: usize,
    y: usize,
    largeur: usize,
    hauteur: usize,
}

pub struct DecodeurMf {
    mft: IMFTransform,
    cadre: Cadre,
    image: ImageI420,
    /// Horodatage factice : le décodeur veut des temps croissants.
    temps: i64,
    // L'ordre compte : libérés après le décodeur.
    _gestionnaire: IMFDXGIDeviceManager,
    _mf: MediaFoundation,
}

impl DecodeurMf {
    pub fn nouveau() -> Result<Self> {
        let mf = MediaFoundation::demarrer()?;
        unsafe {
            let mut carte: Option<ID3D11Device> = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut carte),
                None,
                None,
            )
            .context("pas de carte graphique utilisable")?;
            let carte = carte.context("pas de carte graphique")?;
            // Le décodeur utilise la carte depuis ses propres fils.
            let _ = carte.cast::<ID3D10Multithread>()?.SetMultithreadProtected(true);

            let mut jeton = 0;
            let mut gestionnaire = None;
            MFCreateDXGIDeviceManager(&mut jeton, &mut gestionnaire)?;
            let gestionnaire = gestionnaire.context("gestionnaire Direct3D")?;
            gestionnaire.ResetDevice(&carte, jeton)?;

            let mft: IMFTransform = CoCreateInstance(&CMSH264DecoderMFT, None, CLSCTX_INPROC_SERVER)
                .context("décodeur H.264 de Windows absent")?;
            let attributs = mft.GetAttributes()?;
            if attributs.GetUINT32(&MF_SA_D3D11_AWARE).unwrap_or(0) == 0 {
                bail!("le décodeur de Windows ne gère pas Direct3D 11");
            }
            // Sans cela, le décodeur garde plusieurs images d'avance.
            attributs.SetUINT32(&CODECAPI_AVLowLatencyMode, 1)?;
            mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, gestionnaire.as_raw() as usize)
                .context("décodage par la carte graphique refusé")?;

            let entree = MFCreateMediaType()?;
            entree.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            entree.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            mft.SetInputType(0, &entree, 0)?;
            let mut d = Self {
                mft,
                cadre: Cadre::default(),
                image: ImageI420::default(),
                temps: 0,
                _gestionnaire: gestionnaire,
                _mf: mf,
            };
            d.choisir_sortie()?;
            let fournit = d.mft.GetOutputStreamInfo(0)?.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0;
            if !fournit {
                bail!("la carte graphique ne décode pas le H.264");
            }
            d.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            d.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(d)
        }
    }

    /// Taille de l'image décodée.
    pub fn dimensions(&self) -> (usize, usize) {
        (self.cadre.largeur, self.cadre.hauteur)
    }

    /// Dernière image recopiée.
    pub fn image(&self) -> &ImageI420 {
        &self.image
    }

    /// Donne une image compressée au décodeur. `true` s'il a rendu une image ; elle n'est
    /// recopiée dans [`Self::image`] que si `lire`, car c'est l'étape la plus coûteuse.
    pub fn decoder(&mut self, donnees: &[u8], lire: bool) -> Result<bool> {
        let echantillon = self.emballer(donnees)?;
        let mut nouvelle = false;
        // Si le décodeur est plein, on le vide avant de réessayer, une seule fois.
        if let Err(e) = unsafe { self.mft.ProcessInput(0, &echantillon, 0) } {
            if e.code() != MF_E_NOTACCEPTING {
                return Err(e).context("envoi au décodeur");
            }
            nouvelle = self.vider(lire)?;
            unsafe { self.mft.ProcessInput(0, &echantillon, 0) }.context("envoi au décodeur")?;
        }
        Ok(self.vider(lire)? | nouvelle)
    }

    fn emballer(&mut self, donnees: &[u8]) -> Result<IMFSample> {
        unsafe {
            let tampon = MFCreateMemoryBuffer(donnees.len() as u32)?;
            let mut p = std::ptr::null_mut();
            tampon.Lock(&mut p, None, None)?;
            std::ptr::copy_nonoverlapping(donnees.as_ptr(), p, donnees.len());
            tampon.Unlock()?;
            tampon.SetCurrentLength(donnees.len() as u32)?;
            let echantillon = MFCreateSample()?;
            echantillon.AddBuffer(&tampon)?;
            echantillon.SetSampleTime(self.temps)?;
            self.temps += 333_333; // 1/30 s, en unités de 100 ns.
            Ok(echantillon)
        }
    }

    /// Récupère les images prêtes et garde la dernière.
    fn vider(&mut self, lire: bool) -> Result<bool> {
        let mut derniere: Option<IMFSample> = None;
        loop {
            let mut sorties = [MFT_OUTPUT_DATA_BUFFER::default()];
            let mut etat = 0;
            let r = unsafe { self.mft.ProcessOutput(0, &mut sorties, &mut etat) };
            let [sortie] = &mut sorties;
            // Les deux champs appartiennent à l'appelant, même en cas d'erreur.
            let echantillon = unsafe { ManuallyDrop::take(&mut sortie.pSample) };
            drop(unsafe { ManuallyDrop::take(&mut sortie.pEvents) });
            match r {
                Ok(()) => derniere = echantillon.or(derniere),
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => break,
                // Première image, ou nouvelle taille.
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => self.choisir_sortie()?,
                Err(e) => return Err(e).context("lecture du décodeur"),
            }
        }
        match derniere {
            Some(e) => {
                if lire {
                    self.relire(&e)?;
                }
                Ok(true)
            }
            None => Ok(false),
        }
    }

    fn choisir_sortie(&mut self) -> Result<()> {
        unsafe {
            for i in 0.. {
                let t = self.mft.GetOutputAvailableType(0, i).context("pas de sortie NV12")?;
                if t.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_NV12 {
                    continue;
                }
                self.mft.SetOutputType(0, &t, 0)?;
                self.cadre = lire_cadre(&t);
                break;
            }
        }
        Ok(())
    }

    /// Copie la texture NV12 décodée vers une image I420.
    fn relire(&mut self, echantillon: &IMFSample) -> Result<()> {
        unsafe {
            let tampon = echantillon.GetBufferByIndex(0)?;
            let tampon: IMF2DBuffer2 = tampon.cast()?;
            let (mut ligne0, mut debut) = (std::ptr::null_mut(), std::ptr::null_mut());
            let (mut pas, mut taille) = (0i32, 0u32);
            tampon
                .Lock2DSize(MF2DBuffer_LockFlags_Read, &mut ligne0, &mut pas, &mut debut, &mut taille)
                .context("lecture de l'image décodée")?;
            let r = if pas > 0 && ligne0 == debut {
                let nv12 = std::slice::from_raw_parts(ligne0 as *const u8, taille as usize);
                self.convertir(nv12, pas as usize)
            } else {
                Err(anyhow::anyhow!("disposition de l'image inattendue"))
            };
            tampon.Unlock2D()?;
            r
        }
    }

    fn convertir(&mut self, nv12: &[u8], pas: usize) -> Result<()> {
        let Cadre { x, y, largeur, hauteur } = self.cadre;
        // La chrominance suit les lignes de luminance, y compris celles qui sont cachées.
        let lignes = nv12.len() / pas * 2 / 3;
        if largeur == 0 || x + largeur > pas || y + hauteur > lignes {
            bail!("image décodée incohérente ({largeur}x{hauteur}, pas {pas}, {lignes} lignes)");
        }
        self.image.depuis_nv12(&nv12[y * pas + x..], &nv12[(lignes + y / 2) * pas + x..], pas, largeur, hauteur);
        Ok(())
    }
}

fn lire_cadre(t: &IMFMediaType) -> Cadre {
    let taille = unsafe { t.GetUINT64(&MF_MT_FRAME_SIZE) }.unwrap_or(0);
    let entier = Cadre { x: 0, y: 0, largeur: (taille >> 32) as usize, hauteur: (taille & 0xffff_ffff) as usize };
    let mut zone = MFVideoArea::default();
    let octets =
        unsafe { std::slice::from_raw_parts_mut(&mut zone as *mut _ as *mut u8, std::mem::size_of::<MFVideoArea>()) };
    if unsafe { t.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, octets, None) }.is_err() {
        return entier;
    }
    let c = Cadre {
        // Décalages pairs : un point de chrominance couvre 2x2 pixels.
        x: zone.OffsetX.value.max(0) as usize & !1,
        y: zone.OffsetY.value.max(0) as usize & !1,
        largeur: zone.Area.cx.max(0) as usize,
        hauteur: zone.Area.cy.max(0) as usize,
    };
    if c.largeur == 0 || c.hauteur == 0 { entier } else { c }
}

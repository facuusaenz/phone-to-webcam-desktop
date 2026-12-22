//! Webcam virtuelle : le moteur la crée et y envoie les images décodées.
//! Sous Linux, voir `webcam_linux.rs` (v4l2loopback). Ci-dessous, Windows.
//!
//! Windows 11 : la webcam elle-même est la DLL `ptw_camera.dll` (crate `camera-virtuelle`), qui doit être
//! installée une fois en administrateur (voir le README). Ici, on demande à Windows de créer
//! la webcam « Phone to Webcam » pour la durée du récepteur, puis on écrit chaque image dans
//! la mémoire partagée que la DLL lit.
//!
//! Windows 10 : la webcam est le filtre DirectShow `ptw_camera_dshow.dll` (crate
//! `camera-directshow`), visible en permanence une fois installé. Il lit la même mémoire partagée.

#[cfg(not(any(windows, target_os = "linux")))]
use openh264::formats::YUVSource;

#[cfg(windows)]
pub use windows_impl::Webcam;

#[cfg(target_os = "linux")]
pub use crate::webcam_linux::Webcam;

#[cfg(not(any(windows, target_os = "linux")))]
pub struct Webcam;

#[cfg(not(any(windows, target_os = "linux")))]
impl Webcam {
    pub fn demarrer() -> anyhow::Result<Self> {
        anyhow::bail!("la webcam virtuelle n'existe pas encore sur ce système (Windows et Linux seulement)")
    }

    pub fn envoyer(&mut self, _image: &impl YUVSource) {}

    pub fn est_utilisee(&self) -> bool {
        false
    }

    pub fn attend_image(&self) -> bool {
        false
    }
}

#[cfg(windows)]
mod windows_impl {
    use std::time::{Duration, Instant};

    use anyhow::{Context, Result};
    use openh264::formats::YUVSource;
    use ptw_image_partagee::{CLSID_CAMERA, CLSID_CAMERA_DSHOW, ImageI420, MemoirePartagee, maintenant_ms};
    use std::ffi::c_void;

    use windows::Win32::Media::MediaFoundation::{
        IMFVirtualCamera, MF_VERSION, MFSTARTUP_FULL, MFShutdown, MFStartup, MFVirtualCameraAccess,
        MFVirtualCameraAccess_CurrentUser, MFVirtualCameraLifetime, MFVirtualCameraLifetime_Session,
        MFVirtualCameraType, MFVirtualCameraType_SoftwareCameraSource,
    };
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::Win32::System::Registry::{HKEY_CLASSES_ROOT, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::{GUID, HRESULT, HSTRING, Interface, PCWSTR, s, w};

    type FnCreerCamera = unsafe extern "system" fn(
        MFVirtualCameraType,
        MFVirtualCameraLifetime,
        MFVirtualCameraAccess,
        PCWSTR,
        PCWSTR,
        *const GUID,
        u32,
        *mut *mut c_void,
    ) -> HRESULT;

    /// MFCreateVirtualCamera n'existe que sous Windows 11 : on la charge dynamiquement pour
    /// que le récepteur démarre quand même sous Windows 10, où elle est absente.
    fn fonction_creer() -> Option<FnCreerCamera> {
        // Pour essayer la webcam de Windows 10 sur un PC plus récent.
        if std::env::var_os("PTW_DIRECTSHOW").is_some() {
            return None;
        }
        unsafe {
            let module = LoadLibraryW(w!("mfsensorgroup.dll")).ok()?;
            let f = GetProcAddress(module, s!("MFCreateVirtualCamera"))?;
            Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, FnCreerCamera>(f))
        }
    }

    /// Indique si la webcam DirectShow est installée, pour tous ou pour cet utilisateur.
    fn directshow_installee() -> bool {
        let cle = format!("CLSID\\{{{:?}}}\\InprocServer32", GUID::from_u128(CLSID_CAMERA_DSHOW));
        let cle = HSTRING::from(cle);
        unsafe { RegGetValueW(HKEY_CLASSES_ROOT, &cle, PCWSTR::null(), RRF_RT_REG_SZ, None, None, None) }.is_ok()
    }

    unsafe fn creer_camera(creer: FnCreerCamera, nom: &HSTRING, clsid: &HSTRING) -> Result<IMFVirtualCamera> {
        unsafe {
            let mut brut = std::ptr::null_mut();
            creer(
                MFVirtualCameraType_SoftwareCameraSource,
                MFVirtualCameraLifetime_Session,
                MFVirtualCameraAccess_CurrentUser,
                PCWSTR(nom.as_ptr()),
                PCWSTR(clsid.as_ptr()),
                std::ptr::null(),
                0,
                &mut brut,
            )
            .ok()?;
            Ok(IMFVirtualCamera::from_raw(brut))
        }
    }

    pub struct Webcam {
        /// Absente avec la webcam DirectShow, qui n'a pas besoin d'être créée.
        camera: Option<IMFVirtualCamera>,
        memoire: Option<MemoirePartagee>,
        dernier_essai: Option<Instant>,
        avertie: bool,
    }

    // IMFVirtualCamera est un objet libre de threads : on peut le déplacer dans le fil du moteur.
    unsafe impl Send for Webcam {}

    impl Webcam {
        /// Indique si une application utilise la webcam (la mémoire partagée est ouverte).
        pub fn est_utilisee(&self) -> bool {
            self.memoire.is_some()
        }

        /// Indique si [`Self::envoyer`] servirait à quelque chose maintenant : une application
        /// utilise la webcam, ou il est temps de vérifier.
        pub fn attend_image(&self) -> bool {
            self.memoire.is_some() || self.dernier_essai.is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
        }

        /// Crée la webcam « Phone to Webcam ». Sous Windows 11, elle disparaît quand le récepteur
        /// se ferme. Sous Windows 10, elle reste dans la liste et affiche alors une mire.
        pub fn demarrer() -> Result<Self> {
            let Some(creer) = fonction_creer() else {
                anyhow::ensure!(
                    directshow_installee(),
                    "webcam virtuelle non installée : lance installer-webcam.ps1 en administrateur"
                );
                return Ok(Self { camera: None, memoire: None, dernier_essai: None, avertie: false });
            };
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                MFStartup(MF_VERSION, MFSTARTUP_FULL).context("démarrage de Media Foundation")?;
                let clsid = format!("{{{:?}}}", GUID::from_u128(CLSID_CAMERA));
                let camera = creer_camera(creer, &HSTRING::from("Phone to Webcam"), &HSTRING::from(clsid)).context(
                    "création de la webcam virtuelle impossible (ptw_camera.dll doit être \
                     installée avec installer-webcam.ps1)",
                )?;
                camera.Start(None).context("démarrage de la webcam virtuelle")?;
                Ok(Self { camera: Some(camera), memoire: None, dernier_essai: None, avertie: false })
            }
        }

        /// Écrit l'image dans la mémoire partagée. La zone n'existe que lorsqu'une application
        /// utilise la webcam : tant qu'elle manque, on réessaie une fois par seconde.
        ///
        /// Windows garde la zone en vie tant que nous la tenons ouverte : on la relâche donc
        /// toutes les 2 s pour savoir si la webcam l'utilise encore. Si oui, elle se rouvre aussitôt.
        pub fn envoyer(&mut self, image: &impl YUVSource) {
            if self.memoire.is_some() && self.dernier_essai.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) {
                self.memoire = None;
                self.dernier_essai = None;
            }
            if self.memoire.is_none() {
                let maintenant = Instant::now();
                if self.dernier_essai.is_some_and(|t| maintenant - t < Duration::from_secs(1)) {
                    return;
                }
                self.dernier_essai = Some(maintenant);
                match MemoirePartagee::ouvrir() {
                    Ok(m) => self.memoire = Some(m),
                    Err(_) => return,
                }
            }
            let (largeur, hauteur) = image.dimensions();
            let (pas_y, pas_u, pas_v) = image.strides();
            let i420 = ImageI420 { largeur, hauteur, y: image.y(), u: image.u(), v: image.v(), pas_y, pas_u, pas_v };
            let ok = self.memoire.as_ref().unwrap().zone().ecrire_i420(&i420, maintenant_ms());
            if !ok && !self.avertie {
                self.avertie = true;
                eprintln!("Image {largeur}x{hauteur} trop grande pour la webcam virtuelle (1920x1080 au plus)");
            }
        }
    }

    impl Drop for Webcam {
        fn drop(&mut self) {
            let Some(camera) = &self.camera else { return };
            unsafe {
                let _ = camera.Stop();
                let _ = camera.Remove();
                let _ = MFShutdown();
            }
        }
    }
}

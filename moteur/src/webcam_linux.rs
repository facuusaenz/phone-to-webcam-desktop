//! Webcam virtuelle Linux : écrit les images dans un périphérique v4l2loopback
//! (`/dev/videoN`), que Zoom, Teams, Chrome, Firefox, OBS... voient comme une webcam.
//!
//! Le module se charge une fois (voir `scripts/installer-webcam-linux.sh`) :
//! `modprobe v4l2loopback video_nr=10 card_label="Phone to Webcam" exclusive_caps=1`.
//! Les images sont toujours envoyées en I420 1280x720 : une image d'une autre taille
//! est mise à l'échelle avec des bandes noires, comme sous Windows.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use openh264::formats::YUVSource;

use crate::cadrage::cadrer_i420;

/// Nom donné au périphérique par `card_label`.
pub const NOM_PERIPHERIQUE: &str = "Phone to Webcam";
pub const LARGEUR: usize = 1280;
pub const HAUTEUR: usize = 720;

// Constantes et structures de <linux/videodev2.h> (ABI stable du noyau).
const V4L2_BUF_TYPE_VIDEO_OUTPUT: u32 = 2;
const V4L2_FIELD_NONE: u32 = 1;
const V4L2_PIX_FMT_YUV420: u32 = u32::from_le_bytes(*b"YU12");
const V4L2_COLORSPACE_SMPTE170M: u32 = 1;
const V4L2_CAP_VIDEO_OUTPUT: u32 = 0x0000_0002;
const V4L2_CAP_DEVICE_CAPS: u32 = 0x8000_0000;

#[repr(C)]
#[derive(Default)]
struct V4l2PixFormat {
    width: u32,
    height: u32,
    pixelformat: u32,
    field: u32,
    bytesperline: u32,
    sizeimage: u32,
    colorspace: u32,
    priv_: u32,
    flags: u32,
    ycbcr_enc: u32,
    quantization: u32,
    xfer_func: u32,
}

/// `struct v4l2_format` : le type puis une union de 200 octets alignée sur 8.
#[repr(C)]
struct V4l2Format {
    type_: u32,
    _alignement: u32,
    pix: V4l2PixFormat,
    _reste: [u8; 200 - std::mem::size_of::<V4l2PixFormat>()],
}

#[repr(C)]
struct V4l2Capability {
    driver: [u8; 16],
    card: [u8; 32],
    bus_info: [u8; 32],
    version: u32,
    capabilities: u32,
    device_caps: u32,
    reserved: [u32; 3],
}

const fn iowr(nr: u64, taille: usize) -> u64 {
    (3 << 30) | ((taille as u64) << 16) | ((b'V' as u64) << 8) | nr
}
const fn ior(nr: u64, taille: usize) -> u64 {
    (2 << 30) | ((taille as u64) << 16) | ((b'V' as u64) << 8) | nr
}
const VIDIOC_QUERYCAP: u64 = ior(0, std::mem::size_of::<V4l2Capability>());
const VIDIOC_S_FMT: u64 = iowr(5, std::mem::size_of::<V4l2Format>());

pub struct Webcam {
    fichier: File,
    chemin: PathBuf,
    tampon: Vec<u8>,
    avertie: bool,
}

impl Webcam {
    /// Ouvre le périphérique v4l2loopback « Phone to Webcam » (ou celui de la
    /// variable `PTW_V4L2`) et lui donne le format de sortie.
    pub fn demarrer() -> Result<Self> {
        let chemin = match std::env::var_os("PTW_V4L2") {
            Some(c) => PathBuf::from(c),
            None => trouver_peripherique()?,
        };
        let fichier = OpenOptions::new()
            .write(true)
            .open(&chemin)
            .with_context(|| format!("ouverture de {} (droits du groupe video ?)", chemin.display()))?;
        verifier_sortie(&fichier, &chemin)?;
        definir_format(&fichier).with_context(|| format!("format de {}", chemin.display()))?;
        Ok(Self { fichier, chemin, tampon: Vec::new(), avertie: false })
    }

    pub fn envoyer(&mut self, image: &impl YUVSource) {
        cadrer_i420(image, LARGEUR, HAUTEUR, &mut self.tampon);
        if let Err(e) = self.fichier.write_all(&self.tampon)
            && !self.avertie
        {
            self.avertie = true;
            eprintln!("écriture dans {} impossible : {e}", self.chemin.display());
        }
    }

    /// v4l2loopback ne dit pas si une application lit la webcam.
    pub fn est_utilisee(&self) -> bool {
        false
    }

    /// Faute de le savoir, on envoie toujours.
    pub fn attend_image(&self) -> bool {
        true
    }
}

/// Cherche dans /sys le périphérique v4l2loopback nommé « Phone to Webcam ».
fn trouver_peripherique() -> Result<PathBuf> {
    let dossier = Path::new("/sys/class/video4linux");
    let mut loopbacks = Vec::new();
    if let Ok(entrees) = fs::read_dir(dossier) {
        for e in entrees.flatten() {
            let nom = fs::read_to_string(e.path().join("name")).unwrap_or_default();
            let chemin = Path::new("/dev").join(e.file_name());
            if nom.trim() == NOM_PERIPHERIQUE {
                return Ok(chemin);
            }
            // Pilote du périphérique : lien device/driver -> .../v4l2_loopback
            let pilote = fs::read_link(e.path().join("device").join("driver")).unwrap_or_default();
            if pilote.to_string_lossy().contains("loopback") {
                loopbacks.push(chemin);
            }
        }
    }
    loopbacks.sort();
    match loopbacks.into_iter().next() {
        Some(c) => Ok(c),
        None => bail!(
            "périphérique v4l2loopback introuvable : installe-le avec scripts/installer-webcam-linux.sh \
             (ou : sudo modprobe v4l2loopback video_nr=10 card_label=\"{NOM_PERIPHERIQUE}\" exclusive_caps=1)"
        ),
    }
}

fn verifier_sortie(f: &File, chemin: &Path) -> Result<()> {
    // SAFETY : structure de la taille attendue par l'ioctl, remplie par le noyau.
    let mut cap: V4l2Capability = unsafe { std::mem::zeroed() };
    let r = unsafe { libc::ioctl(f.as_raw_fd(), VIDIOC_QUERYCAP as _, &mut cap) };
    if r < 0 {
        bail!("{} n'est pas un périphérique vidéo : {}", chemin.display(), std::io::Error::last_os_error());
    }
    let caps = if cap.capabilities & V4L2_CAP_DEVICE_CAPS != 0 { cap.device_caps } else { cap.capabilities };
    if caps & V4L2_CAP_VIDEO_OUTPUT == 0 {
        // Avec exclusive_caps=1, v4l2loopback annonce la sortie tant que personne n'écrit.
        bail!("{} n'accepte pas d'images (une autre application l'alimente déjà ?)", chemin.display());
    }
    Ok(())
}

fn definir_format(f: &File) -> Result<()> {
    let taille = LARGEUR * HAUTEUR * 3 / 2;
    let mut format = V4l2Format {
        type_: V4L2_BUF_TYPE_VIDEO_OUTPUT,
        _alignement: 0,
        pix: V4l2PixFormat {
            width: LARGEUR as u32,
            height: HAUTEUR as u32,
            pixelformat: V4L2_PIX_FMT_YUV420,
            field: V4L2_FIELD_NONE,
            bytesperline: LARGEUR as u32,
            sizeimage: taille as u32,
            colorspace: V4L2_COLORSPACE_SMPTE170M,
            ..Default::default()
        },
        _reste: [0; 200 - std::mem::size_of::<V4l2PixFormat>()],
    };
    // SAFETY : `format` a la disposition de `struct v4l2_format` (vérifiée par les tests).
    let r = unsafe { libc::ioctl(f.as_raw_fd(), VIDIOC_S_FMT as _, &mut format) };
    if r < 0 {
        bail!("VIDIOC_S_FMT : {}", std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disposition_des_structures_noyau() {
        // Valeurs de <linux/videodev2.h> sur x86_64 et aarch64.
        assert_eq!(std::mem::size_of::<V4l2PixFormat>(), 48);
        assert_eq!(std::mem::size_of::<V4l2Format>(), 208);
        assert_eq!(std::mem::size_of::<V4l2Capability>(), 104);
        assert_eq!(VIDIOC_S_FMT, 0xC0D0_5605);
        assert_eq!(VIDIOC_QUERYCAP, 0x8068_5600);
        assert_eq!(V4L2_PIX_FMT_YUV420, 0x3231_5559);
    }
}

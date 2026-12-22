//! Image partagée entre le récepteur et la webcam virtuelle Windows.
//!
//! La webcam virtuelle (DLL `ptw_camera.dll`) est chargée par le service « Frame Server »
//! de Windows, dans un autre processus et une autre session que le récepteur. Les deux
//! communiquent par une zone de mémoire partagée nommée, créée par la DLL dans l'espace
//! global (`Global\PhoneToWebcamImage`) et ouverte en écriture par le récepteur.
//!
//! Disposition (64 octets d'en-tête puis l'image NV12) :
//!
//! | Décalage | Champ        | Type | Rôle                                                  |
//! |----------|--------------|------|-------------------------------------------------------|
//! | 0        | magique      | u32  | `PTW1`                                                |
//! | 4        | version      | u32  | 1                                                     |
//! | 8        | sequence     | u32  | Verrou de séquence : impair pendant une écriture      |
//! | 12       | largeur      | u32  | Largeur de l'image en pixels (paire)                  |
//! | 16       | hauteur      | u32  | Hauteur de l'image en pixels (paire)                  |
//! | 20       | (réservé)    | u32  |                                                       |
//! | 24       | horodatage   | u64  | `GetTickCount64()` au moment de l'écriture, en ms     |
//! | 64       | image        | NV12 | largeur × hauteur × 3 / 2 octets, sans marge de ligne |

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering, fence};

pub const NOM: &str = "Global\\PhoneToWebcamImage";

/// Nom de la zone créée par la webcam DirectShow (Windows 10). Elle tourne dans l'application qui
/// ouvre la webcam, sans le privilège nécessaire pour créer un objet global : la zone se limite
/// donc à la session de l'utilisateur, où tourne aussi le récepteur.
pub const NOM_SESSION: &str = "Local\\PhoneToWebcamImage";

/// Identifiant COM de la webcam virtuelle (`ptw_camera.dll`), passé par le récepteur à
/// `MFCreateVirtualCamera`. Il ne doit plus changer une fois publié.
pub const CLSID_CAMERA: u128 = 0xb0cef6cd_aa9a_4a91_85da_e6a98e73674e;

/// Identifiant COM de la webcam DirectShow (`ptw_camera_dshow.dll`). Il ne doit plus changer.
pub const CLSID_CAMERA_DSHOW: u128 = 0x12d03304_6b19_46e0_b465_4a62d231baa6;

pub const MAGIQUE: u32 = u32::from_le_bytes(*b"PTW1");
pub const VERSION: u32 = 1;
pub const TAILLE_ENTETE: usize = 64;
pub const LARGEUR_MAX: usize = 1920;
pub const HAUTEUR_MAX: usize = 1080;
pub const TAILLE_IMAGE_MAX: usize = LARGEUR_MAX * HAUTEUR_MAX * 3 / 2;
pub const TAILLE_TOTALE: usize = TAILLE_ENTETE + TAILLE_IMAGE_MAX;

#[repr(C)]
pub struct Entete {
    pub magique: AtomicU32,
    pub version: AtomicU32,
    pub sequence: AtomicU32,
    pub largeur: AtomicU32,
    pub hauteur: AtomicU32,
    pub reserve: AtomicU32,
    pub horodatage_ms: AtomicU64,
}

const _: () = assert!(std::mem::size_of::<Entete>() <= TAILLE_ENTETE);

/// Plans d'une image YUV 4:2:0 planaire (I420), telle que fournie par le décodeur.
pub struct ImageI420<'a> {
    pub largeur: usize,
    pub hauteur: usize,
    pub y: &'a [u8],
    pub u: &'a [u8],
    pub v: &'a [u8],
    pub pas_y: usize,
    pub pas_u: usize,
    pub pas_v: usize,
}

/// Image NV12 lue depuis la mémoire partagée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InfoImage {
    pub largeur: usize,
    pub hauteur: usize,
    pub horodatage_ms: u64,
    pub sequence: u32,
}

/// Opérations sur une zone de [`TAILLE_TOTALE`] octets, quelle que soit son origine
/// (mémoire partagée Windows ou simple tampon pour les tests).
pub struct Zone {
    base: *mut u8,
}

// La zone est conçue pour être partagée entre processus et protégée par le verrou de séquence.
unsafe impl Send for Zone {}
unsafe impl Sync for Zone {}

impl Zone {
    /// # Safety
    /// `base` doit pointer sur au moins [`TAILLE_TOTALE`] octets valides, alignés sur 8,
    /// pendant toute la durée de vie de la zone.
    pub unsafe fn depuis_pointeur(base: *mut u8) -> Self {
        Self { base }
    }

    fn entete(&self) -> &Entete {
        unsafe { &*(self.base as *const Entete) }
    }

    fn donnees(&self) -> *mut u8 {
        unsafe { self.base.add(TAILLE_ENTETE) }
    }

    /// Prépare une zone neuve (côté webcam virtuelle).
    pub fn initialiser(&self) {
        let e = self.entete();
        e.sequence.store(0, Ordering::Relaxed);
        e.largeur.store(0, Ordering::Relaxed);
        e.hauteur.store(0, Ordering::Relaxed);
        e.horodatage_ms.store(0, Ordering::Relaxed);
        e.version.store(VERSION, Ordering::Relaxed);
        e.magique.store(MAGIQUE, Ordering::Release);
    }

    pub fn est_valide(&self) -> bool {
        let e = self.entete();
        e.magique.load(Ordering::Acquire) == MAGIQUE && e.version.load(Ordering::Relaxed) == VERSION
    }

    /// Écrit une image I420 en la convertissant en NV12 (côté récepteur).
    /// Renvoie `false` si l'image est trop grande ou mal formée.
    pub fn ecrire_i420(&self, img: &ImageI420, horodatage_ms: u64) -> bool {
        let (l, h) = (img.largeur & !1, img.hauteur & !1);
        if l == 0 || h == 0 || l > LARGEUR_MAX || h > HAUTEUR_MAX {
            return false;
        }
        if img.y.len() < img.pas_y * (h - 1) + l
            || img.u.len() < img.pas_u * (h / 2 - 1) + l / 2
            || img.v.len() < img.pas_v * (h / 2 - 1) + l / 2
        {
            return false;
        }
        let e = self.entete();
        let seq = e.sequence.load(Ordering::Relaxed);
        let debut = if seq.is_multiple_of(2) { seq.wrapping_add(1) } else { seq.wrapping_add(2) };
        e.sequence.store(debut, Ordering::Relaxed);
        fence(Ordering::Release);

        let dest = self.donnees();
        unsafe {
            for ligne in 0..h {
                std::ptr::copy_nonoverlapping(img.y.as_ptr().add(ligne * img.pas_y), dest.add(ligne * l), l);
            }
            let uv = dest.add(l * h);
            for ligne in 0..h / 2 {
                let u = &img.u[ligne * img.pas_u..ligne * img.pas_u + l / 2];
                let v = &img.v[ligne * img.pas_v..ligne * img.pas_v + l / 2];
                let d = uv.add(ligne * l);
                for i in 0..l / 2 {
                    *d.add(2 * i) = u[i];
                    *d.add(2 * i + 1) = v[i];
                }
            }
        }
        e.largeur.store(l as u32, Ordering::Relaxed);
        e.hauteur.store(h as u32, Ordering::Relaxed);
        e.horodatage_ms.store(horodatage_ms, Ordering::Relaxed);
        e.sequence.store(debut.wrapping_add(1), Ordering::Release);
        true
    }

    /// Numéro de séquence actuel, pour savoir si une nouvelle image est arrivée sans la copier.
    pub fn sequence(&self) -> u32 {
        self.entete().sequence.load(Ordering::Acquire)
    }

    /// Copie l'image courante (NV12) dans `dest` (côté webcam virtuelle).
    /// Renvoie `None` si aucune image n'a encore été écrite ou si l'écriture n'a pas
    /// pu être lue de façon cohérente après quelques essais.
    pub fn lire(&self, dest: &mut Vec<u8>) -> Option<InfoImage> {
        let e = self.entete();
        for _ in 0..4 {
            let s1 = e.sequence.load(Ordering::Acquire);
            if s1 % 2 == 1 {
                std::hint::spin_loop();
                continue;
            }
            let l = e.largeur.load(Ordering::Relaxed) as usize;
            let h = e.hauteur.load(Ordering::Relaxed) as usize;
            let t = e.horodatage_ms.load(Ordering::Relaxed);
            if l == 0 || h == 0 || l > LARGEUR_MAX || h > HAUTEUR_MAX {
                return None;
            }
            let taille = l * h * 3 / 2;
            dest.resize(taille, 0);
            unsafe { std::ptr::copy_nonoverlapping(self.donnees(), dest.as_mut_ptr(), taille) };
            fence(Ordering::Acquire);
            if e.sequence.load(Ordering::Relaxed) == s1 {
                return Some(InfoImage { largeur: l, hauteur: h, horodatage_ms: t, sequence: s1 });
            }
        }
        None
    }
}

/// Mise à l'échelle NV12 vers NV12 au plus proche voisin, en conservant les proportions
/// (bandes noires si besoin). `pas_dest` est la longueur d'une ligne de destination en octets.
pub fn redimensionner_nv12(
    src: &[u8],
    ls: usize,
    hs: usize,
    dest: &mut [u8],
    ld: usize,
    hd: usize,
    pas_dest: usize,
) {
    // Fond noir (Y = 16, U = V = 128).
    for ligne in 0..hd {
        dest[ligne * pas_dest..ligne * pas_dest + ld].fill(16);
    }
    let uv_dest = pas_dest * hd;
    for ligne in 0..hd / 2 {
        dest[uv_dest + ligne * pas_dest..uv_dest + ligne * pas_dest + ld].fill(128);
    }
    if ls == 0 || hs == 0 {
        return;
    }
    // Taille utile en gardant les proportions, alignée sur 2.
    let (mut lu, mut hu) = if ls * hd > hs * ld { (ld, hs * ld / ls) } else { (ls * hd / hs, hd) };
    lu &= !1;
    hu &= !1;
    if lu == 0 || hu == 0 {
        return;
    }
    let x0 = ((ld - lu) / 2) & !1;
    let y0 = ((hd - hu) / 2) & !1;

    let colonnes: Vec<usize> = (0..lu).map(|x| x * ls / lu).collect();
    for y in 0..hu {
        let ys = y * hs / hu;
        let ligne_src = &src[ys * ls..ys * ls + ls];
        let ligne_dest = &mut dest[(y0 + y) * pas_dest + x0..(y0 + y) * pas_dest + x0 + lu];
        for (d, &xs) in ligne_dest.iter_mut().zip(&colonnes) {
            *d = ligne_src[xs];
        }
    }
    let uv_src = ls * hs;
    for y in 0..hu / 2 {
        let ys = y * (hs / 2) / (hu / 2);
        let base_src = uv_src + ys * ls;
        let base_dest = uv_dest + (y0 / 2 + y) * pas_dest + x0;
        for x in 0..lu / 2 {
            let xs = x * (ls / 2) / (lu / 2);
            dest[base_dest + 2 * x] = src[base_src + 2 * xs];
            dest[base_dest + 2 * x + 1] = src[base_src + 2 * xs + 1];
        }
    }
}

#[cfg(windows)]
mod generateur;
#[cfg(windows)]
mod windows_impl;
#[cfg(windows)]
pub use generateur::Generateur;
#[cfg(windows)]
pub use windows_impl::{MemoirePartagee, maintenant_ms};

#[cfg(test)]
mod tests {
    use super::*;

    fn zone() -> (Vec<u64>, Zone) {
        let mut tampon = vec![0u64; TAILLE_TOTALE / 8 + 1];
        let z = unsafe { Zone::depuis_pointeur(tampon.as_mut_ptr() as *mut u8) };
        z.initialiser();
        (tampon, z)
    }

    #[test]
    fn ecriture_puis_lecture() {
        let (_t, z) = zone();
        let mut lu = Vec::new();
        assert!(z.lire(&mut lu).is_none());
        let (l, h) = (8, 4);
        let y: Vec<u8> = (0..l * h).map(|i| i as u8).collect();
        let u = vec![10u8; l / 2 * h / 2];
        let v = vec![20u8; l / 2 * h / 2];
        let img = ImageI420 { largeur: l, hauteur: h, y: &y, u: &u, v: &v, pas_y: l, pas_u: l / 2, pas_v: l / 2 };
        assert!(z.ecrire_i420(&img, 1234));
        let info = z.lire(&mut lu).unwrap();
        assert_eq!((info.largeur, info.hauteur, info.horodatage_ms), (8, 4, 1234));
        assert_eq!(info.sequence % 2, 0);
        assert_eq!(&lu[..l * h], &y[..]);
        assert_eq!(&lu[l * h..l * h + 4], &[10, 20, 10, 20]);
    }

    #[test]
    fn refuse_image_trop_grande() {
        let (_t, z) = zone();
        let y = vec![0u8; 4000 * 2];
        let img = ImageI420 { largeur: 4000, hauteur: 2, y: &y, u: &y, v: &y, pas_y: 4000, pas_u: 2000, pas_v: 2000 };
        assert!(!z.ecrire_i420(&img, 0));
    }

    #[test]
    fn redimensionnement_garde_les_proportions() {
        // Source 4x2 blanche (Y=235) vers 4x8 : l'image garde 4x2 au centre (lignes 2 et 3).
        let mut src = vec![235u8; 4 * 2];
        src.extend_from_slice(&[128u8; 4]);
        let mut dest = vec![0u8; 4 * 8 * 3 / 2];
        redimensionner_nv12(&src, 4, 2, &mut dest, 4, 8, 4);
        assert_eq!(&dest[0..8], &[16; 8]);
        assert_eq!(&dest[8..16], &[235; 8]);
        assert_eq!(&dest[16..32], &[16; 16]);
    }
}

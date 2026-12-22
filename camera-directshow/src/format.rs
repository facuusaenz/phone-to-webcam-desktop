//! Formats vidéo proposés aux applications, et conversion depuis et vers `AM_MEDIA_TYPE`.

use windows::Win32::Foundation::{E_OUTOFMEMORY, RECT};
use windows::Win32::Graphics::Gdi::BITMAPINFOHEADER;
use windows::Win32::Media::MediaFoundation::{
    AM_MEDIA_TYPE, FORMAT_VideoInfo, MEDIASUBTYPE_I420, MEDIASUBTYPE_IYUV, MEDIASUBTYPE_NV12, MEDIASUBTYPE_YUY2,
    MEDIATYPE_Video, VIDEOINFOHEADER,
};
use windows::Win32::System::Com::{CoTaskMemAlloc, CoTaskMemFree};
use windows::core::GUID;

/// Résolutions proposées, la première étant celle par défaut (comme la webcam Windows 11).
pub const RESOLUTIONS: [(usize, usize); 3] = [(1280, 720), (1920, 1080), (640, 480)];
/// Durée d'une image à 30 i/s, en unités de 100 ns.
pub const INTERVALLE: i64 = 333_333;
/// Cadence la plus lente acceptée : une image par seconde.
pub const INTERVALLE_MAX: i64 = 10_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pixels {
    Nv12,
    Yuy2,
    I420,
}

impl Pixels {
    pub const TOUS: [Pixels; 3] = [Pixels::Nv12, Pixels::Yuy2, Pixels::I420];

    pub fn guid(self) -> GUID {
        match self {
            Pixels::Nv12 => MEDIASUBTYPE_NV12,
            Pixels::Yuy2 => MEDIASUBTYPE_YUY2,
            Pixels::I420 => MEDIASUBTYPE_I420,
        }
    }

    fn depuis_guid(guid: &GUID) -> Option<Self> {
        if *guid == MEDIASUBTYPE_IYUV {
            return Some(Pixels::I420);
        }
        Self::TOUS.into_iter().find(|p| p.guid() == *guid)
    }

    fn bits(self) -> usize {
        if self == Pixels::Yuy2 { 16 } else { 12 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub pixels: Pixels,
    pub largeur: usize,
    pub hauteur: usize,
    /// Pixels d'une ligne en mémoire. Un afficheur peut demander des lignes plus longues que l'image.
    pub pas: usize,
    pub intervalle: i64,
}

impl Format {
    /// Tous les formats proposés, du préféré au moins utile.
    pub fn tous() -> Vec<Format> {
        Pixels::TOUS
            .iter()
            .flat_map(|&pixels| {
                RESOLUTIONS.iter().map(move |&(largeur, hauteur)| Format {
                    pixels,
                    largeur,
                    hauteur,
                    pas: largeur,
                    intervalle: INTERVALLE,
                })
            })
            .collect()
    }

    pub fn taille(&self) -> usize {
        self.pas * self.hauteur * self.pixels.bits() / 8
    }

    /// Lit un type complet. `None` si ce n'est pas un des formats proposés.
    ///
    /// # Safety
    /// `t` doit être nul ou pointer sur un type valide.
    pub unsafe fn lire(t: *const AM_MEDIA_TYPE) -> Option<Format> {
        unsafe {
            let t = t.as_ref()?;
            if t.majortype != MEDIATYPE_Video
                || t.formattype != FORMAT_VideoInfo
                || t.pbFormat.is_null()
                || (t.cbFormat as usize) < size_of::<VIDEOINFOHEADER>()
            {
                return None;
            }
            let pixels = Pixels::depuis_guid(&t.subtype)?;
            let v = std::ptr::read_unaligned(t.pbFormat as *const VIDEOINFOHEADER);
            let pas = usize::try_from(v.bmiHeader.biWidth).ok()?;
            let hauteur = v.bmiHeader.biHeight.unsigned_abs() as usize;
            // La partie utile est décrite par un rectangle quand les lignes sont plus longues.
            let vide = |r: &RECT| r.right <= r.left || r.bottom <= r.top;
            let utile = [v.rcTarget, v.rcSource].into_iter().find(|r| !vide(r));
            let largeur = match utile {
                Some(r) if r.left != 0 || r.top != 0 => return None,
                Some(r) => r.right as usize,
                None => pas,
            };
            if !RESOLUTIONS.contains(&(largeur, hauteur)) || pas < largeur || pas % 2 != 0 || pas > 4 * largeur {
                return None;
            }
            let intervalle =
                if v.AvgTimePerFrame <= 0 { INTERVALLE } else { v.AvgTimePerFrame.clamp(INTERVALLE, INTERVALLE_MAX) };
            Some(Format { pixels, largeur, hauteur, pas, intervalle })
        }
    }

    /// Indique si ce format convient à un type éventuellement incomplet (champs nuls = indifférent).
    ///
    /// # Safety
    /// `t` doit être nul ou pointer sur un type valide.
    pub unsafe fn convient(&self, t: *const AM_MEDIA_TYPE) -> bool {
        let Some(t) = (unsafe { t.as_ref() }) else { return true };
        let nul = GUID::zeroed();
        (t.majortype == nul || t.majortype == MEDIATYPE_Video)
            && (t.subtype == nul || Pixels::depuis_guid(&t.subtype) == Some(self.pixels))
            && (t.formattype == nul || t.formattype == FORMAT_VideoInfo)
    }

    /// Remplit `dest` avec le type correspondant. Le bloc de format est alloué avec
    /// `CoTaskMemAlloc` : il revient à l'appelant de le libérer.
    ///
    /// # Safety
    /// `dest` doit être un pointeur valide en écriture.
    pub unsafe fn ecrire(&self, dest: *mut AM_MEDIA_TYPE) -> windows::core::Result<()> {
        let taille = self.taille() as u32;
        let cadre = RECT { left: 0, top: 0, right: self.largeur as i32, bottom: self.hauteur as i32 };
        let info = VIDEOINFOHEADER {
            rcSource: cadre,
            rcTarget: cadre,
            dwBitRate: (taille as i64 * 8 * 10_000_000 / self.intervalle) as u32,
            dwBitErrorRate: 0,
            AvgTimePerFrame: self.intervalle,
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: self.pas as i32,
                biHeight: self.hauteur as i32,
                biPlanes: 1,
                biBitCount: self.pixels.bits() as u16,
                // Le code à quatre lettres est le début de l'identifiant du sous-type.
                biCompression: self.pixels.guid().data1,
                biSizeImage: taille,
                ..Default::default()
            },
        };
        unsafe {
            let bloc = CoTaskMemAlloc(size_of::<VIDEOINFOHEADER>()) as *mut u8;
            if bloc.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            std::ptr::write_unaligned(bloc as *mut VIDEOINFOHEADER, info);
            std::ptr::write(
                dest,
                AM_MEDIA_TYPE {
                    majortype: MEDIATYPE_Video,
                    subtype: self.pixels.guid(),
                    bFixedSizeSamples: true.into(),
                    bTemporalCompression: false.into(),
                    lSampleSize: taille,
                    formattype: FORMAT_VideoInfo,
                    pUnk: Default::default(),
                    cbFormat: size_of::<VIDEOINFOHEADER>() as u32,
                    pbFormat: bloc,
                },
            );
        }
        Ok(())
    }

    /// Comme [`Self::ecrire`], dans une structure allouée elle aussi avec `CoTaskMemAlloc`.
    pub fn allouer(&self) -> windows::core::Result<*mut AM_MEDIA_TYPE> {
        unsafe {
            let t = CoTaskMemAlloc(size_of::<AM_MEDIA_TYPE>()) as *mut AM_MEDIA_TYPE;
            if t.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            if let Err(e) = self.ecrire(t) {
                CoTaskMemFree(Some(t as *const _));
                return Err(e);
            }
            Ok(t)
        }
    }
}

/// Type temporaire, libéré à la fin de sa portée.
pub struct TypeMedia(AM_MEDIA_TYPE);

impl TypeMedia {
    pub fn nouveau(format: &Format) -> windows::core::Result<Self> {
        let mut t = AM_MEDIA_TYPE::default();
        unsafe { format.ecrire(&mut t)? };
        Ok(Self(t))
    }

    pub fn pointeur(&self) -> *const AM_MEDIA_TYPE {
        &self.0
    }
}

impl Drop for TypeMedia {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0.pbFormat as *const _)) };
    }
}

/// Libère un type rendu par une autre partie du graphe (`DeleteMediaType`).
///
/// # Safety
/// `t` doit être nul, ou venir de `CoTaskMemAlloc` et ne plus servir ensuite.
pub unsafe fn liberer(t: *mut AM_MEDIA_TYPE) {
    unsafe {
        if t.is_null() {
            return;
        }
        CoTaskMemFree(Some((*t).pbFormat as *const _));
        std::mem::ManuallyDrop::drop(&mut (*t).pUnk);
        CoTaskMemFree(Some(t as *const _));
    }
}

/// Convertit une image NV12 sans marge vers le format demandé.
pub fn depuis_nv12(src: &[u8], format: &Format, dest: &mut [u8]) {
    let (l, h, pas) = (format.largeur, format.hauteur, format.pas);
    let (luma, chroma) = src.split_at(l * h);
    match format.pixels {
        Pixels::Nv12 => {
            for (s, d) in luma.chunks_exact(l).chain(chroma.chunks_exact(l)).zip(dest.chunks_exact_mut(pas)) {
                d[..l].copy_from_slice(s);
            }
        }
        Pixels::Yuy2 => {
            for (y, d) in dest.chunks_exact_mut(pas * 2).take(h).enumerate() {
                let lignes = luma[y * l..(y + 1) * l].as_chunks().0.iter().zip(chroma[y / 2 * l..].as_chunks().0);
                for (d, (&[y0, y1], &[u, v])) in d.as_chunks_mut().0.iter_mut().zip(lignes) {
                    *d = [y0, u, y1, v];
                }
            }
        }
        Pixels::I420 => {
            let (dy, duv) = dest.split_at_mut(pas * h);
            for (s, d) in luma.chunks_exact(l).zip(dy.chunks_exact_mut(pas)) {
                d[..l].copy_from_slice(s);
            }
            let (du, dv) = duv.split_at_mut(pas / 2 * (h / 2));
            let plans = du.chunks_exact_mut(pas / 2).zip(dv.chunks_exact_mut(pas / 2));
            for (s, (du, dv)) in chroma.chunks_exact(l).zip(plans) {
                for (&[u, v], (du, dv)) in s.as_chunks().0.iter().zip(du.iter_mut().zip(dv)) {
                    (*du, *dv) = (u, v);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aller_retour_des_types() {
        for f in Format::tous() {
            // Avec des lignes plus longues que l'image, comme le demandent certains afficheurs.
            for f in [f, Format { pas: f.largeur + 64, intervalle: 666_666, ..f }] {
                let t = TypeMedia::nouveau(&f).unwrap();
                assert_eq!(unsafe { Format::lire(t.pointeur()) }, Some(f));
            }
        }
        assert_eq!(unsafe { Format::lire(std::ptr::null()) }, None);
    }

    #[test]
    fn conversions_depuis_nv12() {
        // Image 4x2 dans des lignes de 6 pixels.
        let src = [1, 2, 3, 4, 5, 6, 7, 8, 10, 20, 11, 21];
        let f = |pixels| Format { pixels, largeur: 4, hauteur: 2, pas: 6, intervalle: INTERVALLE };
        let convertir = |pixels| {
            let mut d = vec![0u8; f(pixels).taille()];
            depuis_nv12(&src, &f(pixels), &mut d);
            d
        };
        assert_eq!(convertir(Pixels::Nv12), [1, 2, 3, 4, 0, 0, 5, 6, 7, 8, 0, 0, 10, 20, 11, 21, 0, 0]);
        assert_eq!(convertir(Pixels::I420), [1, 2, 3, 4, 0, 0, 5, 6, 7, 8, 0, 0, 10, 11, 0, 20, 21, 0]);
        assert_eq!(
            convertir(Pixels::Yuy2),
            [1, 10, 2, 20, 3, 11, 4, 21, 0, 0, 0, 0, 5, 10, 6, 20, 7, 11, 8, 21, 0, 0, 0, 0]
        );
    }
}

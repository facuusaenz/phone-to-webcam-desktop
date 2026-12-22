//! Rotation et miroir de l'image côté PC, appliqués après le décodage : à la
//! webcam virtuelle et à l'aperçu. Utile quand le téléphone est posé en portrait
//! ou quand on veut l'effet « miroir » de la caméra avant.

use openh264::formats::YUVSource;

/// Rotation (sens horaire) puis miroir horizontal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Orientation {
    /// 0, 90, 180 ou 270 degrés. Toute autre valeur est ramenée au multiple de 90 inférieur.
    pub rotation: u16,
    pub miroir: bool,
}

impl Orientation {
    pub fn nouvelle(rotation: u16, miroir: bool) -> Self {
        Self { rotation: (rotation % 360) / 90 * 90, miroir }
    }

    pub fn est_neutre(&self) -> bool {
        self.rotation == 0 && !self.miroir
    }

    /// Taille de l'image une fois tournée.
    pub fn dimensions(&self, largeur: usize, hauteur: usize) -> (usize, usize) {
        if self.rotation % 180 == 90 { (hauteur, largeur) } else { (largeur, hauteur) }
    }

    /// Encodage compact pour un `AtomicU32` : rotation en bas, miroir sur le bit 16.
    pub(crate) fn coder(&self) -> u32 {
        self.rotation as u32 | (self.miroir as u32) << 16
    }

    pub(crate) fn decoder(v: u32) -> Self {
        Self::nouvelle((v & 0xffff) as u16, v >> 16 != 0)
    }
}

/// Transforme un plan d'image (`octets` octets par pixel, lignes de `pas` octets)
/// et écrit le résultat, sans marge, dans `dest`. Renvoie la taille obtenue.
pub fn transformer_plan(
    src: &[u8],
    largeur: usize,
    hauteur: usize,
    pas: usize,
    octets: usize,
    o: Orientation,
    dest: &mut Vec<u8>,
) -> (usize, usize) {
    let (ld, hd) = o.dimensions(largeur, hauteur);
    dest.clear();
    dest.resize(ld * hd * octets, 0);
    if ld == 0 || hd == 0 {
        return (ld, hd);
    }
    for yd in 0..hd {
        let ligne = &mut dest[yd * ld * octets..(yd + 1) * ld * octets];
        for xd in 0..ld {
            // Le miroir s'applique à l'image déjà tournée : on lit la colonne opposée.
            let xr = if o.miroir { ld - 1 - xd } else { xd };
            let (xs, ys) = match o.rotation {
                90 => (yd, hauteur - 1 - xr),
                180 => (largeur - 1 - xr, hauteur - 1 - yd),
                270 => (largeur - 1 - yd, xr),
                _ => (xr, yd),
            };
            let s = ys * pas + xs * octets;
            ligne[xd * octets..(xd + 1) * octets].copy_from_slice(&src[s..s + octets]);
        }
    }
    (ld, hd)
}

/// Image I420 compacte (plans Y, U, V sans marge), réutilisable d'une image à l'autre.
#[derive(Debug, Default)]
pub struct ImageI420 {
    largeur: usize,
    hauteur: usize,
    y: Vec<u8>,
    u: Vec<u8>,
    v: Vec<u8>,
}

impl ImageI420 {
    /// Remplace le contenu par `src` transformée selon `o`.
    pub fn transformer(&mut self, src: &impl YUVSource, o: Orientation) {
        let (l, h) = src.dimensions();
        let (py, pu, pv) = src.strides();
        let (lc, hc) = (l.div_ceil(2), h.div_ceil(2));
        let (ld, hd) = transformer_plan(src.y(), l, h, py, 1, o, &mut self.y);
        transformer_plan(src.u(), lc, hc, pu, 1, o, &mut self.u);
        transformer_plan(src.v(), lc, hc, pv, 1, o, &mut self.v);
        self.largeur = ld;
        self.hauteur = hd;
    }
}

/// Réduit un plan au plus proche voisin (`octets` = 1 pour les plans YUV).
fn reduire_plan(src: &[u8], ls: usize, hs: usize, pas: usize, ld: usize, hd: usize, dest: &mut Vec<u8>) {
    dest.clear();
    dest.resize(ld * hd, 0);
    if ld == 0 || hd == 0 {
        return;
    }
    let colonnes: Vec<usize> = (0..ld).map(|x| x * ls / ld).collect();
    for y in 0..hd {
        let ligne = &src[(y * hs / hd) * pas..];
        for (d, &xs) in dest[y * ld..(y + 1) * ld].iter_mut().zip(&colonnes) {
            *d = ligne[xs];
        }
    }
}

impl ImageI420 {
    /// Remplace le contenu par `src` réduite pour tenir dans `lmax` x `hmax` en gardant
    /// ses proportions (tailles paires). Ne fait rien d'utile si elle tient déjà.
    pub fn reduire(&mut self, src: &impl YUVSource, lmax: usize, hmax: usize) {
        let (l, h) = src.dimensions();
        let echelle = f64::min(lmax as f64 / l as f64, hmax as f64 / h as f64).min(1.0);
        let ld = ((l as f64 * echelle) as usize) & !1;
        let hd = ((h as f64 * echelle) as usize) & !1;
        let (py, pu, pv) = src.strides();
        let (lc, hc) = (l.div_ceil(2), h.div_ceil(2));
        reduire_plan(src.y(), l, h, py, ld, hd, &mut self.y);
        reduire_plan(src.u(), lc, hc, pu, ld / 2, hd / 2, &mut self.u);
        reduire_plan(src.v(), lc, hc, pv, ld / 2, hd / 2, &mut self.v);
        self.largeur = ld;
        self.hauteur = hd;
    }
}

impl ImageI420 {
    /// Remplace le contenu par une image NV12 (U et V entrelacés, lignes de `pas` octets).
    pub fn depuis_nv12(&mut self, y: &[u8], uv: &[u8], pas: usize, largeur: usize, hauteur: usize) {
        let (lc, hc) = (largeur.div_ceil(2), hauteur.div_ceil(2));
        self.largeur = largeur;
        self.hauteur = hauteur;
        self.y.resize(largeur * hauteur, 0);
        self.u.resize(lc * hc, 0);
        self.v.resize(lc * hc, 0);
        for (d, s) in self.y.chunks_exact_mut(largeur).zip(y.chunks(pas)) {
            d.copy_from_slice(&s[..largeur]);
        }
        for ((du, dv), s) in self.u.chunks_exact_mut(lc).zip(self.v.chunks_exact_mut(lc)).zip(uv.chunks(pas)) {
            for ((u, v), c) in du.iter_mut().zip(dv).zip(s.as_chunks::<2>().0) {
                *u = c[0];
                *v = c[1];
            }
        }
    }
}

/// Convertit une image en RGBA, réduite à `ld` x `hd` (plus proche voisin). Convertir
/// seulement les pixels gardés coûte moins que convertir l'image entière puis la réduire.
pub fn rgba_reduit(src: &impl YUVSource, ld: usize, hd: usize) -> Vec<u8> {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") {
        // SAFETY : on vient de vérifier que le processeur a AVX2.
        return unsafe { rgba_reduit_avx2(src, ld, hd) };
    }
    rgba_reduit_commun(src, ld, hd)
}

/// Même code, compilé avec des instructions qui traitent plus de pixels à la fois.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn rgba_reduit_avx2(src: &impl YUVSource, ld: usize, hd: usize) -> Vec<u8> {
    rgba_reduit_commun(src, ld, hd)
}

#[inline(always)]
fn rgba_reduit_commun(src: &impl YUVSource, ld: usize, hd: usize) -> Vec<u8> {
    let (ls, hs) = src.dimensions();
    let (py, pu, pv) = src.strides();
    let mut dest = vec![0u8; ld * hd * 4];
    if ls == 0 || hs == 0 || ld == 0 || hd == 0 {
        return dest;
    }
    let colonnes: Vec<u32> = (0..ld).map(|x| (x * ls / ld) as u32).collect();
    // On rassemble d'abord les pixels gardés, puis on calcule : la seconde boucle, sans
    // accès dispersés, est vectorisée par le compilateur.
    let mut yuv = vec![[0u8; 3]; ld];
    for (yd, ligne) in dest.chunks_exact_mut(ld * 4).enumerate() {
        let ys = yd * hs / hd;
        let y = &src.y()[ys * py..][..ls];
        let u = &src.u()[ys / 2 * pu..][..ls.div_ceil(2)];
        let v = &src.v()[ys / 2 * pv..][..ls.div_ceil(2)];
        for (d, &x) in yuv.iter_mut().zip(&colonnes) {
            let x = x as usize;
            *d = [y[x], u[x / 2], v[x / 2]];
        }
        for (px, &[y, u, v]) in ligne.as_chunks_mut::<4>().0.iter_mut().zip(&yuv) {
            // BT.601, plage limitée, en virgule fixe sur 16 bits.
            let l = 76309 * (y as i32 - 16) + 32768;
            let (cb, cr) = (u as i32 - 128, v as i32 - 128);
            let r = ((l + 104597 * cr) >> 16).clamp(0, 255);
            let g = ((l - 25675 * cb - 53279 * cr) >> 16).clamp(0, 255);
            let b = ((l + 132201 * cb) >> 16).clamp(0, 255);
            *px = (r as u32 | (g as u32) << 8 | (b as u32) << 16 | 0xff00_0000).to_le_bytes();
        }
    }
    dest
}

impl YUVSource for ImageI420 {
    fn dimensions(&self) -> (usize, usize) {
        (self.largeur, self.hauteur)
    }

    fn strides(&self) -> (usize, usize, usize) {
        let c = self.largeur.div_ceil(2);
        (self.largeur, c, c)
    }

    fn y(&self) -> &[u8] {
        &self.y
    }

    fn u(&self) -> &[u8] {
        &self.u
    }

    fn v(&self) -> &[u8] {
        &self.v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Image 3x2 :
    /// 1 2 3
    /// 4 5 6
    const SRC: [u8; 6] = [1, 2, 3, 4, 5, 6];

    fn t(rotation: u16, miroir: bool) -> (Vec<u8>, (usize, usize)) {
        let mut d = Vec::new();
        let taille = transformer_plan(&SRC, 3, 2, 3, 1, Orientation::nouvelle(rotation, miroir), &mut d);
        (d, taille)
    }

    #[test]
    fn rotations() {
        assert_eq!(t(0, false), (SRC.to_vec(), (3, 2)));
        // 90° horaire :
        // 4 1
        // 5 2
        // 6 3
        assert_eq!(t(90, false), (vec![4, 1, 5, 2, 6, 3], (2, 3)));
        assert_eq!(t(180, false), (vec![6, 5, 4, 3, 2, 1], (3, 2)));
        // 270° horaire :
        // 3 6
        // 2 5
        // 1 4
        assert_eq!(t(270, false), (vec![3, 6, 2, 5, 1, 4], (2, 3)));
    }

    #[test]
    fn miroir() {
        assert_eq!(t(0, true), (vec![3, 2, 1, 6, 5, 4], (3, 2)));
        // Tourné de 90° puis retourné : 1 4 / 2 5 / 3 6
        assert_eq!(t(90, true), (vec![1, 4, 2, 5, 3, 6], (2, 3)));
    }

    #[test]
    fn pixels_de_plusieurs_octets_et_marge() {
        // 2x1 en RGBA avec 4 octets de marge en fin de ligne.
        let src = [1, 1, 1, 1, 2, 2, 2, 2, 0, 0, 0, 0];
        let mut d = Vec::new();
        let taille = transformer_plan(&src, 2, 1, 12, 4, Orientation::nouvelle(0, true), &mut d);
        assert_eq!(taille, (2, 1));
        assert_eq!(d, vec![2, 2, 2, 2, 1, 1, 1, 1]);
    }

    #[test]
    fn reduction_pour_la_webcam() {
        // Image portrait 720x1280 (téléphone tourné de 90°) réduite pour tenir en 1920x1080.
        let src = ImageI420 {
            largeur: 720,
            hauteur: 1280,
            y: vec![10; 720 * 1280],
            u: vec![20; 360 * 640],
            v: vec![30; 360 * 640],
        };
        let mut d = ImageI420::default();
        d.reduire(&src, 1920, 1080);
        assert_eq!(d.dimensions(), (606, 1080));
        assert_eq!(d.y.len(), 606 * 1080);
        assert_eq!(d.u.len(), 303 * 540);
        assert!(d.u.iter().all(|&o| o == 20));
    }

    #[test]
    fn codage() {
        for o in [Orientation::nouvelle(270, true), Orientation::nouvelle(90, false), Orientation::default()] {
            assert_eq!(Orientation::decoder(o.coder()), o);
        }
        assert_eq!(Orientation::nouvelle(100, false).rotation, 90);
    }
}

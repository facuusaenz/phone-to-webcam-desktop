//! Mise à l'échelle d'une image I420 dans un cadre de taille fixe, avec des bandes
//! noires pour garder les proportions (webcam virtuelle Linux).

use openh264::formats::YUVSource;

/// Écrit dans `dest` (I420 compact, `ld` x `hd`, tailles paires) l'image `src` mise à
/// l'échelle au plus proche voisin et centrée, sur fond noir.
pub fn cadrer_i420(src: &impl YUVSource, ld: usize, hd: usize, dest: &mut Vec<u8>) {
    let (ls, hs) = src.dimensions();
    let (py, pu, pv) = src.strides();
    let (taille_y, taille_c) = (ld * hd, (ld / 2) * (hd / 2));
    dest.clear();
    dest.resize(taille_y, 16);
    dest.resize(taille_y + 2 * taille_c, 128);
    if ls == 0 || hs == 0 {
        return;
    }
    // Zone utile (paire) qui garde les proportions de la source.
    let echelle = f64::min(ld as f64 / ls as f64, hd as f64 / hs as f64);
    let lu = (((ls as f64 * echelle) as usize) & !1).max(2).min(ld);
    let hu = (((hs as f64 * echelle) as usize) & !1).max(2).min(hd);
    let (x0, y0) = (((ld - lu) / 2) & !1, ((hd - hu) / 2) & !1);

    let (plan_y, chroma) = dest.split_at_mut(taille_y);
    let (plan_u, plan_v) = chroma.split_at_mut(taille_c);
    copier_plan(src.y(), ls, hs, py, plan_y, ld, x0, y0, lu, hu);
    let (lsc, hsc) = (ls.div_ceil(2), hs.div_ceil(2));
    copier_plan(src.u(), lsc, hsc, pu, plan_u, ld / 2, x0 / 2, y0 / 2, lu / 2, hu / 2);
    copier_plan(src.v(), lsc, hsc, pv, plan_v, ld / 2, x0 / 2, y0 / 2, lu / 2, hu / 2);
}

#[allow(clippy::too_many_arguments)]
fn copier_plan(
    src: &[u8],
    ls: usize,
    hs: usize,
    pas: usize,
    dest: &mut [u8],
    ld: usize,
    x0: usize,
    y0: usize,
    lu: usize,
    hu: usize,
) {
    let colonnes: Vec<usize> = (0..lu).map(|x| x * ls / lu).collect();
    for y in 0..hu {
        let ligne = &src[(y * hs / hu) * pas..];
        let d = &mut dest[(y0 + y) * ld + x0..(y0 + y) * ld + x0 + lu];
        for (o, &xs) in d.iter_mut().zip(&colonnes) {
            *o = ligne[xs];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openh264::formats::YUVSlices;

    #[test]
    fn portrait_centre_avec_bandes_noires() {
        // 4x8 (portrait) gris clair dans un cadre 8x4 : zone utile 2x4 au centre.
        let y = [200u8; 4 * 8];
        let u = [90u8; 2 * 4];
        let v = [60u8; 2 * 4];
        let src = YUVSlices::new((&y, &u, &v), (4, 8), (4, 2, 2));
        let mut d = Vec::new();
        cadrer_i420(&src, 8, 4, &mut d);
        assert_eq!(d.len(), 8 * 4 * 3 / 2);
        // Zone utile 2x4 à partir de la colonne 2 (paire).
        assert_eq!(&d[0..8], &[16, 16, 200, 200, 16, 16, 16, 16]);
        assert_eq!(&d[24..32], &[16, 16, 200, 200, 16, 16, 16, 16]);
        let (u_d, v_d) = (&d[32..40], &d[40..48]);
        assert_eq!(&u_d[0..4], &[128, 90, 128, 128]);
        assert_eq!(&v_d[4..8], &[128, 60, 128, 128]);
    }
}

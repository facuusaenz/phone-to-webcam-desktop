//! Décodage H.264 : par la carte graphique sous Windows (Media Foundation), sinon par
//! le processeur (OpenH264). Les deux donnent exactement les mêmes pixels.

use anyhow::{Context, Result};
use openh264::decoder::{DecodedYUV, Decoder};
use openh264::formats::YUVSource;

#[cfg(windows)]
use crate::decodeur_mf::DecodeurMf;
use crate::orientation::ImageI420;

/// Images avalées sans rien rendre avant de conclure que la carte graphique ne sait pas
/// décoder ce flux.
#[cfg(windows)]
const MUET_MAX: u32 = 20;

pub struct Decodeur {
    #[cfg(windows)]
    materiel: Option<DecodeurMf>,
    #[cfg(windows)]
    muet: u32,
    logiciel: Option<Decoder>,
}

/// Image décodée, valable jusqu'au prochain décodage.
pub enum ImageDecodee<'a> {
    Materielle(&'a ImageI420),
    Logicielle(DecodedYUV<'a>),
    /// Décodée sans être lue : seule sa taille est connue, ses plans sont vides.
    NonLue((usize, usize)),
}

impl Decodeur {
    /// `logiciel` : ne pas essayer la carte graphique.
    pub fn nouveau(logiciel: bool) -> Result<Self> {
        #[cfg(windows)]
        if !logiciel {
            match DecodeurMf::nouveau() {
                Ok(d) => return Ok(Self { materiel: Some(d), muet: 0, logiciel: None }),
                Err(e) => eprintln!("Décodage matériel indisponible, décodage logiciel : {e:#}"),
            }
        }
        let _ = logiciel;
        Ok(Self {
            #[cfg(windows)]
            materiel: None,
            #[cfg(windows)]
            muet: 0,
            logiciel: Some(creer_logiciel()?),
        })
    }

    pub fn est_materiel(&self) -> bool {
        self.logiciel.is_none()
    }

    /// Décode une image complète (Annex B). `Ok(None)` : pas encore d'image à montrer.
    /// Après une erreur, il faut repartir d'une image clé. Si la carte graphique échoue,
    /// la suite est décodée par le processeur.
    ///
    /// Sans `lire`, l'image est décodée (les suivantes en dépendent) mais pas rendue
    /// lisible : seule sa taille est renvoyée.
    pub fn decoder(&mut self, donnees: &[u8], lire: bool) -> Result<Option<ImageDecodee<'_>>> {
        #[cfg(windows)]
        if let Some(d) = self.materiel.as_mut() {
            let echec = match d.decoder(donnees, lire) {
                Ok(true) => {
                    self.muet = 0;
                    None
                }
                Ok(false) => {
                    self.muet += 1;
                    if self.muet < MUET_MAX {
                        return Ok(None);
                    }
                    Some(anyhow::anyhow!("aucune image rendue"))
                }
                Err(e) => Some(e),
            };
            if let Some(e) = echec {
                self.materiel = None;
                self.logiciel = Some(creer_logiciel()?);
                return Err(e.context("décodage matériel abandonné, passage au décodage logiciel"));
            }
            return Ok(self.materiel.as_ref().map(|d| {
                if lire { ImageDecodee::Materielle(d.image()) } else { ImageDecodee::NonLue(d.dimensions()) }
            }));
        }
        let d = self.logiciel.as_mut().context("aucun décodeur")?;
        Ok(d.decode(donnees)?.map(|i| if lire { ImageDecodee::Logicielle(i) } else { ImageDecodee::NonLue(i.dimensions()) }))
    }
}

fn creer_logiciel() -> Result<Decoder> {
    Decoder::new().context("création du décodeur H.264")
}

impl YUVSource for ImageDecodee<'_> {
    fn dimensions(&self) -> (usize, usize) {
        match self {
            Self::Materielle(i) => i.dimensions(),
            Self::Logicielle(i) => i.dimensions(),
            Self::NonLue(d) => *d,
        }
    }

    fn strides(&self) -> (usize, usize, usize) {
        match self {
            Self::Materielle(i) => i.strides(),
            Self::Logicielle(i) => i.strides(),
            Self::NonLue(_) => (0, 0, 0),
        }
    }

    fn y(&self) -> &[u8] {
        match self {
            Self::Materielle(i) => i.y(),
            Self::Logicielle(i) => i.y(),
            Self::NonLue(_) => &[],
        }
    }

    fn u(&self) -> &[u8] {
        match self {
            Self::Materielle(i) => i.u(),
            Self::Logicielle(i) => i.u(),
            Self::NonLue(_) => &[],
        }
    }

    fn v(&self) -> &[u8] {
        match self {
            Self::Materielle(i) => i.v(),
            Self::Logicielle(i) => i.v(),
            Self::NonLue(_) => &[],
        }
    }
}

#[cfg(test)]
mod tests {
    use openh264::OpenH264API;
    use openh264::encoder::{BitRate, Encoder, EncoderConfig};
    use openh264::formats::YUVBuffer;

    use super::*;

    /// Images encodées d'une scène qui bouge, pour ne pas tester que des aplats.
    fn encoder(l: usize, h: usize, images: usize) -> Vec<Vec<u8>> {
        let config = EncoderConfig::new().bitrate(BitRate::from_bps(4_000_000)).skip_frames(false);
        let mut enc = Encoder::with_api_config(OpenH264API::from_source(), config).unwrap();
        (0..images)
            .map(|n| {
                let mut yuv = vec![0u8; l * h * 3 / 2];
                let (y, uv) = yuv.split_at_mut(l * h);
                for (i, p) in y.iter_mut().enumerate() {
                    *p = 16 + ((i % l * 3 + i / l * 2 + n * 5) % 220) as u8;
                }
                for (i, p) in uv.iter_mut().enumerate() {
                    *p = 60 + ((i % (l / 2) + n * 3) % 130) as u8;
                }
                enc.encode(&YUVBuffer::from_vec(yuv, l, h)).unwrap().to_vec()
            })
            .collect()
    }

    fn pixels(i: &ImageDecodee) -> Vec<Vec<u8>> {
        let (l, h) = i.dimensions();
        let (py, pu, pv) = i.strides();
        [(i.y(), py, l, h), (i.u(), pu, l / 2, h / 2), (i.v(), pv, l / 2, h / 2)]
            .map(|(p, pas, l, h)| (0..h).flat_map(|y| p[y * pas..y * pas + l].to_vec()).collect())
            .to_vec()
    }

    #[test]
    fn materiel_et_logiciel_donnent_les_memes_pixels() {
        let mut mat = Decodeur::nouveau(false).unwrap();
        if !mat.est_materiel() {
            eprintln!("pas de décodage matériel ici : test ignoré");
            return;
        }
        let mut log = Decodeur::nouveau(true).unwrap();
        // 1080 et 360 ne sont pas multiples de 16 : le décodeur cache des lignes. Le changement
        // de taille en route est celui d'un nouveau départ du téléphone.
        for (l, h) in [(1920, 1080), (640, 360), (1280, 720)] {
            for (n, d) in encoder(l, h, 12).iter().enumerate() {
                let a = mat.decoder(d, true).unwrap().map(|i| (i.dimensions(), pixels(&i)));
                let b = log.decoder(d, true).unwrap().map(|i| (i.dimensions(), pixels(&i)));
                let a = a.unwrap_or_else(|| panic!("{l}x{h} image {n} : rien, le décodeur prend du retard"));
                assert_eq!(a.0, (l, h));
                assert!(Some(a) == b, "{l}x{h} image {n} : pixels différents");
            }
        }
        assert!(mat.est_materiel());
    }

    #[test]
    fn apercu_identique_a_la_conversion_openh264() {
        let mut log = decodeur_logiciel();
        for d in encoder(640, 360, 3) {
            let Some(ImageDecodee::Logicielle(i)) = log.decoder(&d, true).unwrap() else { panic!("pas d'image") };
            let mut attendu = vec![0; 640 * 360 * 4];
            i.write_rgba8(&mut attendu);
            let obtenu = crate::orientation::rgba_reduit(&i, 640, 360);
            assert!(attendu.iter().zip(&obtenu).all(|(a, b)| a.abs_diff(*b) <= 2));
        }
    }

    fn decodeur_logiciel() -> Decodeur {
        Decodeur::nouveau(true).unwrap()
    }

    /// Mesure à lancer à la main : cargo test --release -p ptw_moteur duree -- --ignored --nocapture
    #[test]
    #[ignore]
    fn duree_des_etapes() {
        let images = encoder(1920, 1080, 60);
        let mut log = decodeur_logiciel();
        let (mut decodage, mut ancien, mut plein, mut reduit) = (0.0, 0.0, 0.0, 0.0);
        let mut rgba = vec![0; 1920 * 1080 * 4];
        let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1000.0 / 60.0;
        for d in &images {
            let t = std::time::Instant::now();
            let Some(ImageDecodee::Logicielle(i)) = log.decoder(d, true).unwrap() else { continue };
            decodage += ms(t);
            let t = std::time::Instant::now();
            i.write_rgba8(&mut rgba);
            ancien += ms(t);
            let t = std::time::Instant::now();
            std::hint::black_box(crate::orientation::rgba_reduit(&i, 1920, 1080));
            plein += ms(t);
            let t = std::time::Instant::now();
            std::hint::black_box(crate::orientation::rgba_reduit(&i, 960, 540));
            reduit += ms(t);
        }
        println!("décodage logiciel {decodage:.2} ms, conversion openh264 {ancien:.2} ms, pleine {plein:.2} ms, 960x540 {reduit:.2} ms");
        let mut mat = Decodeur::nouveau(false).unwrap();
        for lire in [true, false] {
            let t = std::time::Instant::now();
            for d in &images {
                mat.decoder(d, lire).unwrap();
            }
            println!("matériel {} (lecture : {lire}) {:.2} ms", mat.est_materiel(), ms(t));
        }
    }
}

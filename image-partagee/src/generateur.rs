//! Produit l'image de la webcam : la dernière image du téléphone si elle est récente,
//! sinon une mire d'attente.

use std::time::{Duration, Instant};

use crate::{MemoirePartagee, maintenant_ms, redimensionner_nv12};

/// Au-delà de ce délai sans nouvelle image, on affiche la mire d'attente.
const IMAGE_PERIMEE_MS: u64 = 2000;

pub struct Generateur {
    creer: fn() -> windows::core::Result<MemoirePartagee>,
    journal: fn(&str),
    memoire: Option<MemoirePartagee>,
    dernier_essai: Option<Instant>,
    copie: Vec<u8>,
    numero: u64,
}

impl Generateur {
    /// `creer` crée la mémoire partagée, au premier besoin.
    pub fn nouveau(creer: fn() -> windows::core::Result<MemoirePartagee>, journal: fn(&str)) -> Self {
        Self { creer, journal, memoire: None, dernier_essai: None, copie: Vec::new(), numero: 0 }
    }

    fn memoire(&mut self) -> Option<&MemoirePartagee> {
        if self.memoire.is_none() {
            let maintenant = Instant::now();
            let reessayer = self.dernier_essai.is_none_or(|t| maintenant - t > Duration::from_secs(2));
            if reessayer {
                self.dernier_essai = Some(maintenant);
                match (self.creer)() {
                    Ok(m) => {
                        (self.journal)("mémoire partagée prête");
                        self.memoire = Some(m);
                    }
                    Err(e) => (self.journal)(&format!("mémoire partagée impossible : {e}")),
                }
            }
        }
        self.memoire.as_ref()
    }

    /// Remplit `dest` (NV12, `pas` octets par ligne) avec une image `largeur` x `hauteur`.
    pub fn produire(&mut self, dest: &mut [u8], largeur: usize, hauteur: usize, pas: usize) {
        self.numero += 1;
        let mut copie = std::mem::take(&mut self.copie);
        let info = self.memoire().and_then(|m| m.zone().lire(&mut copie));
        let recente = info.filter(|i| maintenant_ms().saturating_sub(i.horodatage_ms) < IMAGE_PERIMEE_MS);
        match recente {
            Some(i) => redimensionner_nv12(&copie, i.largeur, i.hauteur, dest, largeur, hauteur, pas),
            None => mire_attente(dest, largeur, hauteur, pas, self.numero),
        }
        self.copie = copie;
    }
}

/// Fond gris foncé avec une silhouette de téléphone et un point qui clignote doucement,
/// pour montrer que la webcam fonctionne mais attend le téléphone.
fn mire_attente(dest: &mut [u8], largeur: usize, hauteur: usize, pas: usize, numero: u64) {
    let (lt, ht) = (hauteur / 5, hauteur * 2 / 5);
    let (x0, y0) = ((largeur - lt) / 2, (hauteur - ht) / 2);
    let bord = (hauteur / 90).max(2);
    let lueur = 60 + ((numero / 3) % 20) as u8 * 3;
    for y in 0..hauteur {
        let ligne = &mut dest[y * pas..y * pas + largeur];
        for (x, p) in ligne.iter_mut().enumerate() {
            let dans = x >= x0 && x < x0 + lt && y >= y0 && y < y0 + ht;
            let interieur = x >= x0 + bord && x < x0 + lt - bord && y >= y0 + bord && y < y0 + ht - bord;
            *p = if dans && !interieur { 170 } else if interieur { lueur } else { 40 };
        }
    }
    let uv = pas * hauteur;
    for y in 0..hauteur / 2 {
        dest[uv + y * pas..uv + y * pas + largeur].fill(128);
    }
}

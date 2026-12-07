//! API exposée à l'interface Flutter. Les types d'ici sont traduits en Dart par
//! flutter_rust_bridge (`flutter_rust_bridge_codegen generate`).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use flutter_rust_bridge::frb;
use phone_to_webcam_core::{decouverte, usb, PORT_PAR_DEFAUT};
use ptw_moteur::{Destination, Evenement, Moteur, Reglages, Webcam};

use crate::frb_generated::StreamSink;

static MOTEUR: Mutex<Option<Moteur>> = Mutex::new(None);
static WEBCAM: Mutex<Option<Arc<Mutex<Webcam>>>> = Mutex::new(None);

/// Largeur maximale de l'aperçu envoyé à Flutter (limite la copie d'images).
const LARGEUR_APERCU: usize = 960;

#[frb(init)]
pub fn init_app() {
    flutter_rust_bridge::setup_default_user_utils();
}

#[frb(sync)]
pub fn port_par_defaut() -> u16 {
    PORT_PAR_DEFAUT
}

/// Téléphone annoncé sur le Wi-Fi.
pub struct TelephoneWifi {
    pub nom: String,
    pub adresse: String,
    pub port: u16,
}

/// Écoute les annonces mDNS pendant `duree_ms` millisecondes.
pub fn chercher_telephones(duree_ms: u32) -> anyhow::Result<Vec<TelephoneWifi>> {
    let trouves = decouverte::chercher(Duration::from_millis(duree_ms as u64))?;
    Ok(trouves
        .into_iter()
        .map(|t| TelephoneWifi { nom: t.nom, adresse: t.adresse.to_string(), port: t.port })
        .collect())
}

/// État d'un téléphone branché en USB.
pub enum EtatUsbUi {
    /// Prêt : on peut s'y connecter.
    Pret,
    /// Attend que l'utilisateur autorise ce PC sur le téléphone.
    NonAutorise,
    /// Branché mais injoignable (câble, mode USB, débogage désactivé...).
    Indisponible,
}

/// Téléphone Android branché en USB.
pub struct TelephoneUsb {
    pub serie: String,
    /// Nom à afficher : le modèle si adb le donne, sinon le numéro de série.
    pub nom: String,
    pub etat: EtatUsbUi,
}

/// Téléphones Android branchés en USB, autorisés ou non. Erreur si adb est introuvable.
pub fn telephones_usb() -> anyhow::Result<Vec<TelephoneUsb>> {
    Ok(usb::lister_appareils_detail()?
        .into_iter()
        .map(|a| TelephoneUsb {
            nom: a.modele.unwrap_or_else(|| a.serie.clone()),
            serie: a.serie,
            etat: match a.etat {
                usb::EtatUsb::Pret => EtatUsbUi::Pret,
                usb::EtatUsb::NonAutorise => EtatUsbUi::NonAutorise,
                _ => EtatUsbUi::Indisponible,
            },
        })
        .collect())
}

pub struct EtatWebcam {
    pub disponible: bool,
    pub message: String,
}

/// Crée la webcam virtuelle « Phone to Webcam » si ce n'est pas déjà fait.
/// Elle reste active tant que l'application est ouverte.
pub fn demarrer_webcam() -> EtatWebcam {
    let mut w = WEBCAM.lock().unwrap();
    if w.is_some() {
        return EtatWebcam { disponible: true, message: "Webcam « Phone to Webcam » prête".into() };
    }
    match Webcam::demarrer() {
        Ok(webcam) => {
            *w = Some(Arc::new(Mutex::new(webcam)));
            EtatWebcam { disponible: true, message: "Webcam « Phone to Webcam » prête".into() }
        }
        Err(e) => EtatWebcam { disponible: false, message: format!("{e:#}") },
    }
}

/// Où se connecter. `usb` à vrai : câble USB (adb), sinon Wi-Fi vers `hote`.
pub struct DestinationUi {
    pub usb: bool,
    pub hote: String,
    pub serie: Option<String>,
    pub port: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenreEvenement {
    Connexion,
    Connecte,
    Statistiques,
    Batterie,
    WebcamUtilisee,
    WebcamLiberee,
    Deconnecte,
    Avertissement,
}

/// Événement du moteur, à plat pour rester simple côté Dart.
pub struct EvenementUi {
    pub genre: GenreEvenement,
    /// Texte lisible : adresse, nom de l'appareil, raison de la déconnexion...
    pub texte: String,
    pub largeur: u32,
    pub hauteur: u32,
    pub ips: f32,
    pub debit_kbps: f32,
    pub latence_ms: Option<u32>,
    pub sautees: u32,
    pub batterie: Option<u32>,
    pub en_charge: bool,
}

impl EvenementUi {
    fn nouveau(genre: GenreEvenement, texte: String) -> Self {
        Self {
            genre,
            texte,
            largeur: 0,
            hauteur: 0,
            ips: 0.0,
            debit_kbps: 0.0,
            latence_ms: None,
            sautees: 0,
            batterie: None,
            en_charge: false,
        }
    }
}

fn traduire(ev: Evenement) -> EvenementUi {
    use GenreEvenement as G;
    match ev {
        Evenement::Connexion { hote, port } => EvenementUi::nouveau(G::Connexion, format!("{hote}:{port}")),
        Evenement::Connecte { appareil, systeme, camera, largeur, hauteur, ips, .. } => EvenementUi {
            largeur,
            hauteur,
            ips: ips as f32,
            ..EvenementUi::nouveau(G::Connecte, format!("{appareil} ({systeme}), caméra {camera}"))
        },
        Evenement::Statistiques { largeur, hauteur, ips, debit_kbps, latence_ms, sautees } => EvenementUi {
            largeur,
            hauteur,
            ips,
            debit_kbps,
            latence_ms,
            sautees,
            ..EvenementUi::nouveau(G::Statistiques, String::new())
        },
        Evenement::Batterie { niveau, en_charge } => EvenementUi {
            batterie: Some(niveau),
            en_charge,
            ..EvenementUi::nouveau(G::Batterie, String::new())
        },
        Evenement::WebcamUtilisee(true) => EvenementUi::nouveau(G::WebcamUtilisee, String::new()),
        Evenement::WebcamUtilisee(false) => EvenementUi::nouveau(G::WebcamLiberee, String::new()),
        Evenement::Deconnecte { raison } => EvenementUi::nouveau(G::Deconnecte, raison),
        Evenement::Avertissement(a) => EvenementUi::nouveau(G::Avertissement, a),
    }
}

/// Démarre la réception. Les événements arrivent dans `evenements` ; un appel à
/// [`deconnecter`] (ou un nouvel appel à `connecter`) arrête la réception en cours.
pub fn connecter(destination: DestinationUi, evenements: StreamSink<EvenementUi>) -> anyhow::Result<()> {
    deconnecter();
    let dest = if destination.usb {
        Destination::Usb { serie: destination.serie, port: destination.port }
    } else {
        Destination::Ip { hote: destination.hote, port: destination.port }
    };
    let webcam = WEBCAM.lock().unwrap().clone();
    let reglages = Reglages { enregistrer: None, apercu: true, largeur_apercu_max: LARGEUR_APERCU };
    let moteur = Moteur::demarrer(dest, reglages, webcam, move |ev| {
        let _ = evenements.add(traduire(ev));
    })?;
    *MOTEUR.lock().unwrap() = Some(moteur);
    Ok(())
}

/// Arrête la réception en cours (la webcam virtuelle reste disponible).
pub fn deconnecter() {
    let moteur = MOTEUR.lock().unwrap().take();
    if let Some(m) = moteur {
        m.arreter();
    }
}

/// Image d'aperçu en RGBA.
pub struct ImageUi {
    pub numero: u64,
    pub largeur: u32,
    pub hauteur: u32,
    pub rgba: Vec<u8>,
}

/// Dernière image d'aperçu si elle est plus récente que `numero_connu`.
#[frb(sync)]
pub fn apercu(numero_connu: u64) -> Option<ImageUi> {
    let m = MOTEUR.lock().unwrap();
    let img = m.as_ref()?.apercu_depuis(numero_connu)?;
    Some(ImageUi { numero: img.numero, largeur: img.largeur as u32, hauteur: img.hauteur as u32, rgba: img.rgba.clone() })
}

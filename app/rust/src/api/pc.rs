//! API exposée à l'interface Flutter. Les types d'ici sont traduits en Dart par
//! flutter_rust_bridge (`flutter_rust_bridge_codegen generate`).

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use flutter_rust_bridge::frb;
use phone_to_webcam_core::{decouverte, usb, PORT_PAR_DEFAUT};
use ptw_moteur::{ControlePc, Controles, Destination, Evenement, Moteur, Orientation, Reglages, Webcam};

use crate::frb_generated::StreamSink;

static MOTEUR: Mutex<Option<Moteur>> = Mutex::new(None);
static WEBCAM: Mutex<Option<Arc<Mutex<Webcam>>>> = Mutex::new(None);
/// Débit choisi sur le PC en kbit/s (0 : celui du téléphone), gardé d'une connexion à l'autre.
static DEBIT_KBPS: AtomicU32 = AtomicU32::new(0);
static ORIENTATION: Mutex<Orientation> = Mutex::new(Orientation { rotation: 0, miroir: false });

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
    /// Le téléphone a appliqué le débit demandé (`debit_kbps`).
    DebitApplique,
    /// Le téléphone est passé à une autre caméra (`camera`).
    CameraChangee,
    /// Contrôles de la caméra connus ou changés (`controles`).
    Controles,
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
    /// Caméra en cours : « arriere » ou « avant » (vide si inconnue).
    pub camera: String,
    pub controles: Option<ControlesUi>,
}

/// Contrôles de la caméra du téléphone : valeurs actuelles et possibilités.
pub struct ControlesUi {
    pub zoom: f32,
    pub zoom_max: f32,
    pub lampe: bool,
    pub lampe_disponible: bool,
    /// Correction d'exposition en pas de `exposition_pas` EV.
    pub exposition: i32,
    pub exposition_min: i32,
    pub exposition_max: i32,
    pub exposition_pas: f32,
    /// Vrai : mise au point automatique continue ; faux : fixe.
    pub mise_au_point_auto: bool,
}

impl From<Controles> for ControlesUi {
    fn from(c: Controles) -> Self {
        Self {
            zoom: c.zoom.max(1.0),
            zoom_max: c.zoom_max.max(1.0),
            lampe: c.lampe,
            lampe_disponible: c.lampe_disponible,
            exposition: c.exposition,
            exposition_min: c.exposition_min,
            exposition_max: c.exposition_max,
            exposition_pas: c.exposition_pas,
            mise_au_point_auto: c.mise_au_point != "fixe",
        }
    }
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
            camera: String::new(),
            controles: None,
        }
    }
}

fn traduire(ev: Evenement) -> EvenementUi {
    use GenreEvenement as G;
    match ev {
        Evenement::Connexion { hote, port } => EvenementUi::nouveau(G::Connexion, format!("{hote}:{port}")),
        Evenement::Connecte { appareil, systeme, camera, largeur, hauteur, ips, debit } => EvenementUi {
            largeur,
            hauteur,
            ips: ips as f32,
            debit_kbps: debit as f32 / 1000.0,
            camera: camera.clone(),
            ..EvenementUi::nouveau(G::Connecte, format!("{appareil} ({systeme})"))
        },
        Evenement::Statistiques { largeur, hauteur, ips, debit_kbps, latence_ms, sautees, .. } => EvenementUi {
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
        Evenement::Controles(c) => EvenementUi {
            controles: Some(c.into()),
            ..EvenementUi::nouveau(G::Controles, String::new())
        },
        Evenement::CameraChangee(camera) => EvenementUi {
            camera,
            ..EvenementUi::nouveau(G::CameraChangee, String::new())
        },
        Evenement::DebitApplique(d) => EvenementUi {
            debit_kbps: d as f32 / 1000.0,
            ..EvenementUi::nouveau(G::DebitApplique, String::new())
        },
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
    let debit = DEBIT_KBPS.load(Ordering::Relaxed);
    let reglages = Reglages {
        enregistrer: None,
        apercu: true,
        largeur_apercu_max: LARGEUR_APERCU,
        debit: (debit > 0).then_some(debit * 1000),
        orientation: *ORIENTATION.lock().unwrap(),
        camera: None,
        decodage_logiciel: false,
    };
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

/// Demande au téléphone un débit en kbit/s, appliqué tout de suite et aux connexions
/// suivantes. 0 : garder le débit choisi sur le téléphone (à la prochaine connexion).
pub fn changer_debit(kbps: u32) {
    DEBIT_KBPS.store(kbps, Ordering::Relaxed);
    if kbps == 0 {
        return;
    }
    if let Some(m) = MOTEUR.lock().unwrap().as_ref() {
        m.changer_debit(kbps * 1000);
    }
}

/// Règle la caméra du téléphone. Seules les valeurs données changent ; le téléphone
/// répond par un événement `Controles` avec les valeurs retenues.
pub fn controler_camera(
    zoom: Option<f32>,
    lampe: Option<bool>,
    exposition: Option<i32>,
    mise_au_point_auto: Option<bool>,
) {
    if let Some(m) = MOTEUR.lock().unwrap().as_ref() {
        m.controler(ControlePc {
            zoom,
            lampe,
            exposition,
            mise_au_point: mise_au_point_auto.map(|a| if a { "continue" } else { "fixe" }.to_string()),
        });
    }
}

/// Passe à la caméra « arriere » ou « avant » du téléphone sans couper la vidéo.
pub fn changer_camera(camera: String) {
    if let Some(m) = MOTEUR.lock().unwrap().as_ref() {
        m.changer_camera(&camera);
    }
}

/// Rotation (0, 90, 180, 270 degrés, sens horaire) et miroir de l'image, appliqués
/// à la webcam et à l'aperçu dès l'image suivante.
pub fn orienter(rotation: u16, miroir: bool) {
    let o = Orientation::nouvelle(rotation, miroir);
    *ORIENTATION.lock().unwrap() = o;
    if let Some(m) = MOTEUR.lock().unwrap().as_ref() {
        m.orienter(o);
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

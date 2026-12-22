//! Moteur du récepteur Phone to Webcam, partagé par l'outil en ligne de commande
//! (`ptw-recepteur`) et l'application PC.
//!
//! Il tourne dans son propre fil d'exécution : connexion au téléphone (Wi-Fi ou USB),
//! reconnexion automatique, décodage H.264, envoi à la webcam virtuelle et préparation
//! d'une image d'aperçu. L'interface reçoit des [`Evenement`] et lit l'aperçu quand elle veut.

pub mod cadrage;
pub mod decodeur;
#[cfg(windows)]
mod decodeur_mf;
pub mod orientation;
pub mod webcam;
#[cfg(target_os = "linux")]
mod webcam_linux;

use std::collections::VecDeque;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use openh264::formats::YUVSource;
use phone_to_webcam_core::connexion::{self, Connexion};
use phone_to_webcam_core::protocole::{ConfigPc, ImageVideo};
pub use phone_to_webcam_core::protocole::{ControlePc, Controles};
use phone_to_webcam_core::usb;

use decodeur::Decodeur;
pub use orientation::Orientation;
pub use webcam::Webcam;

/// Où joindre le téléphone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Destination {
    /// Wi-Fi (ou tout réseau IP) : adresse et port du téléphone.
    Ip { hote: String, port: u16 },
    /// Câble USB Android : redirection de port avec adb, puis connexion à 127.0.0.1.
    Usb { serie: Option<String>, port: u16 },
}

impl Destination {
    /// Résout la destination en adresse TCP. Pour l'USB, lance `adb forward`.
    pub fn resoudre(&self) -> Result<(String, u16)> {
        match self {
            Destination::Ip { hote, port } => Ok((hote.clone(), *port)),
            Destination::Usb { serie, port } => {
                let tous = usb::lister_appareils_detail()?;
                let choisi = |a: &&usb::AppareilUsb| serie.as_ref().is_none_or(|s| *s == a.serie);
                if tous.iter().filter(choisi).any(|a| a.etat == usb::EtatUsb::NonAutorise)
                    && !tous.iter().filter(choisi).any(|a| a.etat == usb::EtatUsb::Pret)
                {
                    bail!("autorise ce PC sur le téléphone (fenêtre « Autoriser le débogage USB ? »).");
                }
                let appareils: Vec<String> =
                    tous.into_iter().filter(|a| a.etat == usb::EtatUsb::Pret).map(|a| a.serie).collect();
                if appareils.is_empty() {
                    bail!(
                        "aucun téléphone Android détecté par adb. Branche le câble, active le débogage USB \
                         et accepte l'autorisation sur le téléphone."
                    );
                }
                if let Some(s) = serie
                    && !appareils.contains(s)
                {
                    bail!("le téléphone {s} n'est plus branché.");
                }
                if serie.is_none() && appareils.len() > 1 {
                    bail!("plusieurs téléphones branchés, choisis-en un parmi : {}", appareils.join(", "));
                }
                usb::rediriger_port(serie.as_deref(), *port, *port)?;
                Ok(("127.0.0.1".into(), *port))
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Reglages {
    /// Enregistre aussi le flux H.264 brut dans ce fichier.
    pub enregistrer: Option<PathBuf>,
    /// Prépare une image d'aperçu RGBA.
    pub apercu: bool,
    /// Largeur maximale de l'aperçu (0 = taille réelle). Réduit le travail de l'interface.
    pub largeur_apercu_max: usize,
    /// Débit demandé au téléphone, en bits par seconde (`None` : celui du téléphone).
    pub debit: Option<u32>,
    /// Rotation et miroir appliqués à la webcam et à l'aperçu.
    pub orientation: Orientation,
    /// Caméra demandée au téléphone (« arriere » ou « avant », `None` : la sienne).
    pub camera: Option<String>,
    /// Décode avec le processeur même si la carte graphique sait le faire.
    pub decodage_logiciel: bool,
}

/// Réglages modifiables pendant que le moteur tourne.
struct Commandes {
    /// Débit voulu en bit/s, 0 = celui du téléphone.
    debit: AtomicU32,
    /// Le débit a changé et doit être envoyé au téléphone.
    debit_change: AtomicBool,
    orientation: AtomicU32,
    /// Caméra voulue (None : celle du téléphone), redemandée à chaque connexion.
    camera: Mutex<Option<String>>,
    camera_change: AtomicBool,
    /// Contrôles de la caméra à envoyer (zoom, lampe...), dans l'ordre.
    controles: Mutex<Vec<ControlePc>>,
    /// Dernière fois que l'interface a demandé l'aperçu.
    apercu_lu: Mutex<Option<Instant>>,
}

/// Ce que le moteur signale à l'interface.
#[derive(Debug, Clone, PartialEq)]
pub enum Evenement {
    /// Tentative de connexion en cours.
    Connexion { hote: String, port: u16 },
    Connecte { appareil: String, systeme: String, camera: String, largeur: u32, hauteur: u32, ips: u32, debit: u32 },
    /// Statistiques, une fois par seconde.
    Statistiques { largeur: u32, hauteur: u32, ips: f32, debit_kbps: f32, latence_ms: Option<u32>, sautees: u32, decodage_materiel: bool },
    Batterie { niveau: u32, en_charge: bool },
    /// Contrôles de la caméra (zoom, lampe...) : possibilités et valeurs actuelles.
    /// Envoyé à la connexion puis après chaque changement.
    Controles(Controles),
    /// Le téléphone est passé à une autre caméra (« arriere » ou « avant »).
    CameraChangee(String),
    /// Le téléphone a appliqué ce débit (bit/s), après un changement demandé par le PC.
    DebitApplique(u32),
    /// Une application utilise (ou n'utilise plus) la webcam virtuelle.
    WebcamUtilisee(bool),
    /// Connexion perdue ou impossible ; le moteur réessaie tout seul.
    Deconnecte { raison: String },
    /// Problème non bloquant à afficher.
    Avertissement(String),
}

/// Image d'aperçu, en RGBA 8 bits.
#[derive(Debug, Clone)]
pub struct ImageApercu {
    pub numero: u64,
    pub largeur: usize,
    pub hauteur: usize,
    pub rgba: Vec<u8>,
}

/// Moteur en marche. L'arrêter avec [`Moteur::arreter`] (ou en le laissant tomber).
pub struct Moteur {
    arret: Arc<AtomicBool>,
    fil: Option<JoinHandle<()>>,
    apercu: Arc<Mutex<Option<Arc<ImageApercu>>>>,
    commandes: Arc<Commandes>,
}

impl Moteur {
    /// Démarre le moteur. `webcam` est partagée : elle survit aux connexions et au moteur.
    pub fn demarrer<F>(
        destination: Destination,
        reglages: Reglages,
        webcam: Option<Arc<Mutex<Webcam>>>,
        sur_evenement: F,
    ) -> Result<Self>
    where
        F: FnMut(Evenement) + Send + 'static,
    {
        let fichier = match &reglages.enregistrer {
            Some(p) => Some(File::create(p).with_context(|| format!("création de {}", p.display()))?),
            None => None,
        };
        let arret = Arc::new(AtomicBool::new(false));
        let apercu = Arc::new(Mutex::new(None));
        let commandes = Arc::new(Commandes {
            debit: AtomicU32::new(reglages.debit.unwrap_or(0)),
            debit_change: AtomicBool::new(false),
            orientation: AtomicU32::new(reglages.orientation.coder()),
            camera: Mutex::new(reglages.camera.clone()),
            camera_change: AtomicBool::new(false),
            controles: Mutex::new(Vec::new()),
            apercu_lu: Mutex::new(None),
        });
        let contexte = Contexte {
            commandes: commandes.clone(),
            image_tournee: Default::default(),
            image_reduite: Default::default(),
            apercu_tourne: Vec::new(),
            destination,
            reglages,
            webcam,
            fichier,
            arret: arret.clone(),
            apercu: apercu.clone(),
            signaler: Box::new(sur_evenement),
            webcam_utilisee: false,
            numero_apercu: 0,
        };
        let fil = thread::Builder::new().name("ptw-moteur".into()).spawn(move || contexte.boucle())?;
        Ok(Self { arret, fil: Some(fil), apercu, commandes })
    }

    /// Demande au téléphone un autre débit (bit/s), appliqué sans couper la vidéo.
    /// Il est redemandé à chaque reconnexion.
    pub fn changer_debit(&self, debit: u32) {
        self.commandes.debit.store(debit, Ordering::Relaxed);
        self.commandes.debit_change.store(true, Ordering::Relaxed);
    }

    /// Demande au téléphone de passer à la caméra « arriere » ou « avant », sans couper.
    pub fn changer_camera(&self, camera: &str) {
        *self.commandes.camera.lock().unwrap() = Some(camera.to_string());
        self.commandes.camera_change.store(true, Ordering::Relaxed);
    }

    /// Règle la caméra du téléphone (zoom, lampe, exposition, mise au point).
    /// Le téléphone répond par [`Evenement::Controles`] avec les valeurs retenues.
    pub fn controler(&self, controle: ControlePc) {
        self.commandes.controles.lock().unwrap().push(controle);
    }

    /// Change la rotation et le miroir, dès l'image suivante.
    pub fn orienter(&self, orientation: Orientation) {
        self.commandes.orientation.store(orientation.coder(), Ordering::Relaxed);
    }

    /// Dernière image d'aperçu, si elle est plus récente que `numero_connu`.
    pub fn apercu_depuis(&self, numero_connu: u64) -> Option<Arc<ImageApercu>> {
        *self.commandes.apercu_lu.lock().unwrap() = Some(Instant::now());
        self.apercu.lock().unwrap().as_ref().filter(|i| i.numero > numero_connu).cloned()
    }

    pub fn est_arrete(&self) -> bool {
        self.fil.as_ref().is_none_or(|f| f.is_finished())
    }

    pub fn arreter(mut self) {
        self.arreter_interne();
    }

    fn arreter_interne(&mut self) {
        self.arret.store(true, Ordering::Relaxed);
        if let Some(f) = self.fil.take() {
            let _ = f.join();
        }
    }
}

impl Drop for Moteur {
    fn drop(&mut self) {
        self.arreter_interne();
    }
}

struct Contexte {
    commandes: Arc<Commandes>,
    /// Tampons réutilisés pour la rotation et le miroir.
    image_tournee: orientation::ImageI420,
    image_reduite: orientation::ImageI420,
    apercu_tourne: Vec<u8>,
    destination: Destination,
    reglages: Reglages,
    webcam: Option<Arc<Mutex<Webcam>>>,
    fichier: Option<File>,
    arret: Arc<AtomicBool>,
    apercu: Arc<Mutex<Option<Arc<ImageApercu>>>>,
    signaler: Box<dyn FnMut(Evenement) + Send>,
    webcam_utilisee: bool,
    numero_apercu: u64,
}

/// Taille maximale acceptée par la webcam virtuelle (mémoire partagée).
use ptw_image_partagee::{HAUTEUR_MAX as HAUTEUR_WEBCAM_MAX, LARGEUR_MAX as LARGEUR_WEBCAM_MAX};

/// Retard toléré entre l'image en cours et la plus récente reçue avant de sauter des images.
const RETARD_MAX: Duration = Duration::from_millis(200);

/// Écart d'horodatage entre la plus ancienne et la plus récente image en attente.
fn retard(file: &VecDeque<ImageVideo>) -> Duration {
    match (file.front(), file.back()) {
        (Some(a), Some(b)) => Duration::from_micros(b.pts_us.saturating_sub(a.pts_us)),
        _ => Duration::ZERO,
    }
}

/// Ce fil passe après ceux des autres applications : un jeu ou un logiciel qui a besoin du
/// processeur l'obtient d'abord, quitte à sauter quelques images de la webcam.
fn ceder_le_processeur() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

/// Sans demande de l'interface depuis ce temps, l'aperçu n'est plus préparé.
const APERCU_OUBLIE: Duration = Duration::from_millis(500);

impl Contexte {
    fn arrete(&self) -> bool {
        self.arret.load(Ordering::Relaxed)
    }

    /// Attend `duree` en restant réactif à l'arrêt.
    fn patienter(&self, duree: Duration) {
        let fin = Instant::now() + duree;
        while !self.arrete() && Instant::now() < fin {
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn boucle(mut self) {
        ceder_le_processeur();
        while !self.arrete() {
            let (hote, port) = match self.destination.resoudre() {
                Ok(d) => d,
                Err(e) => {
                    (self.signaler)(Evenement::Deconnecte { raison: format!("{e:#}") });
                    self.patienter(Duration::from_secs(2));
                    continue;
                }
            };
            (self.signaler)(Evenement::Connexion { hote: hote.clone(), port });
            let connexion = match Connexion::ouvrir(&hote, port, "phone-to-webcam") {
                Ok(c) => c,
                Err(e) => {
                    let raison = match self.destination {
                        // Par adb, la connexion locale réussit toujours puis se ferme si
                        // l'application du téléphone ne diffuse pas : l'erreur brute est obscure.
                        Destination::Usb { .. } => {
                            format!("le téléphone ne répond pas : appuie sur Démarrer dans l'application ({e:#})")
                        }
                        Destination::Ip { .. } => format!("{e:#}"),
                    };
                    (self.signaler)(Evenement::Deconnecte { raison });
                    self.patienter(Duration::from_secs(2));
                    continue;
                }
            };
            let h = &connexion.hello;
            // Les contrôles d'avant la connexion n'ont plus de sens pour cette caméra.
            self.commandes.controles.lock().unwrap().clear();
            (self.signaler)(Evenement::Connecte {
                appareil: h.appareil.clone(),
                systeme: h.systeme.clone(),
                camera: h.camera.clone(),
                largeur: h.largeur,
                hauteur: h.hauteur,
                ips: h.ips,
                debit: h.debit,
            });
            if let Some(c) = h.controles.clone() {
                (self.signaler)(Evenement::Controles(c));
            }
            let raison = match self.recevoir(&connexion) {
                Ok(r) => r,
                Err(e) => format!("{e:#}"),
            };
            if self.arrete() {
                break;
            }
            (self.signaler)(Evenement::Deconnecte { raison });
            self.patienter(Duration::from_secs(1));
        }
        if let Destination::Usb { serie, port } = &self.destination {
            usb::retirer_redirection(serie.as_deref(), *port);
        }
    }

    /// Reçoit et décode jusqu'à la coupure ou l'arrêt. Renvoie la raison de la fin.
    fn recevoir(&mut self, connexion: &Connexion) -> Result<String> {
        let mut decodeur = Decodeur::nouveau(self.reglages.decodage_logiciel)?;
        // Tant qu'on n'a pas vu d'image clé, on ne peut rien décoder.
        let mut attend_cle = true;
        let _ = connexion.emetteur.demander_image_cle();
        // Le débit choisi sur le PC est redemandé à chaque connexion.
        self.commandes.debit_change.store(self.commandes.debit.load(Ordering::Relaxed) > 0, Ordering::Relaxed);
        // La caméra choisie sur le PC aussi, si ce n'est pas déjà celle du téléphone.
        let voulue = self.commandes.camera.lock().unwrap().clone();
        self.commandes
            .camera_change
            .store(voulue.is_some_and(|c| c != connexion.hello.camera), Ordering::Relaxed);
        let mut en_attente: VecDeque<ImageVideo> = VecDeque::new();
        let mut stats = Statistiques::nouvelles();
        let mut latence = None;
        let mut camera_actuelle = connexion.hello.camera.clone();
        let mut dernier_apercu = Instant::now() - Duration::from_secs(1);

        while !self.arrete() {
            if self.commandes.debit_change.swap(false, Ordering::Relaxed) {
                let debit = self.commandes.debit.load(Ordering::Relaxed);
                connexion.emetteur.configurer(&ConfigPc { debit: Some(debit), ..Default::default() })?;
            }
            let controles = std::mem::take(&mut *self.commandes.controles.lock().unwrap());
            for c in &controles {
                connexion.emetteur.controler(c)?;
            }
            let camera = self.commandes.camera.lock().unwrap().clone();
            if self.commandes.camera_change.swap(false, Ordering::Relaxed)
                && let Some(camera) = camera
            {
                connexion.emetteur.configurer(&ConfigPc { camera: Some(camera), ..Default::default() })?;
            }

            // 1. On récupère tout ce qui est arrivé (au plus 20 ms d'attente si rien n'est là).
            let mut attente = Duration::from_millis(20);
            while let Ok(ev) = connexion.evenements.recv_timeout(attente) {
                attente = Duration::ZERO;
                match ev {
                    connexion::Evenement::Video(img) => {
                        stats.octets += img.donnees.len() as u64;
                        if let Some(f) = self.fichier.as_mut() {
                            f.write_all(&img.donnees)?;
                        }
                        en_attente.push_back(img);
                    }
                    connexion::Evenement::Latence(rtt) => latence = Some((rtt / 2).as_millis() as u32),
                    connexion::Evenement::Statut(s) => {
                        if let Some(c) = s.camera
                            && c != camera_actuelle
                        {
                            camera_actuelle = c.clone();
                            (self.signaler)(Evenement::CameraChangee(c));
                        }
                        if let Some(c) = s.controles {
                            (self.signaler)(Evenement::Controles(c));
                        }
                        if let Some(d) = s.debit {
                            (self.signaler)(Evenement::DebitApplique(d));
                        }
                        if let Some(b) = s.batterie {
                            (self.signaler)(Evenement::Batterie { niveau: b, en_charge: s.en_charge.unwrap_or(false) });
                        }
                    }
                    connexion::Evenement::Fermee(r) => return Ok(r),
                }
            }

            // 2. Si le PC a pris du retard, on saute les vieilles images plutôt que de les
            //    afficher en différé : on repart de la dernière image clé reçue, ou on
            //    jette tout et on en demande une nouvelle.
            if retard(&en_attente) > RETARD_MAX {
                match en_attente.iter().rposition(|i| i.est_cle()) {
                    Some(p) if p > 0 => {
                        stats.sautees += p as u32;
                        en_attente.drain(..p);
                    }
                    Some(_) => {}
                    None => {
                        stats.sautees += en_attente.len() as u32;
                        en_attente.clear();
                        attend_cle = true;
                        let _ = connexion.emetteur.demander_image_cle();
                    }
                }
            }

            // 3. Décodage : toutes les images passent au décodeur (références H.264), mais
            //    seule la plus récente va à la webcam et à l'aperçu.
            let debut_lot = Instant::now();
            while let Some(img) = en_attente.pop_front() {
                if attend_cle && !(img.est_cle() || img.est_config()) {
                    stats.sautees += 1;
                    continue;
                }
                if img.est_cle() {
                    attend_cle = false;
                }
                let derniere = en_attente.is_empty() || debut_lot.elapsed() >= Duration::from_millis(30);
                let pour_webcam = derniere && self.webcam.as_ref().is_some_and(|w| w.lock().unwrap().attend_image());
                let pour_apercu = derniere
                    && self.reglages.apercu
                    && dernier_apercu.elapsed() >= Duration::from_millis(30)
                    && self.commandes.apercu_lu.lock().unwrap().is_some_and(|t| t.elapsed() < APERCU_OUBLIE);
                match decodeur.decoder(&img.donnees, pour_webcam || pour_apercu) {
                    Ok(Some(yuv)) => {
                        stats.images += 1;
                        let (l, h) = yuv.dimensions();
                        stats.largeur = l as u32;
                        stats.hauteur = h as u32;
                        let o = Orientation::decoder(self.commandes.orientation.load(Ordering::Relaxed));
                        if pour_webcam {
                            if o.est_neutre() {
                                self.envoyer_webcam(&yuv);
                            } else {
                                let mut tournee = std::mem::take(&mut self.image_tournee);
                                tournee.transformer(&yuv, o);
                                self.envoyer_webcam(&tournee);
                                self.image_tournee = tournee;
                            }
                        }
                        if pour_apercu {
                            dernier_apercu = Instant::now();
                            self.publier_apercu(&yuv, o);
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        (self.signaler)(Evenement::Avertissement(format!(
                            "erreur de décodage ({e:#}), demande d'une image clé"
                        )));
                        attend_cle = true;
                        let _ = connexion.emetteur.demander_image_cle();
                    }
                }
                if debut_lot.elapsed() >= Duration::from_millis(30) {
                    break;
                }
            }

            // 4. Statistiques toutes les secondes.
            let e = stats.debut.elapsed();
            if e >= Duration::from_secs(1) {
                (self.signaler)(Evenement::Statistiques {
                    largeur: stats.largeur,
                    hauteur: stats.hauteur,
                    ips: stats.images as f32 / e.as_secs_f32(),
                    debit_kbps: stats.octets as f32 * 8.0 / 1000.0 / e.as_secs_f32(),
                    latence_ms: latence,
                    sautees: stats.sautees,
                    decodage_materiel: decodeur.est_materiel(),
                });
                stats = Statistiques { largeur: stats.largeur, hauteur: stats.hauteur, ..Statistiques::nouvelles() };
            }
        }
        Ok("arrêt demandé".into())
    }

    fn envoyer_webcam(&mut self, yuv: &impl YUVSource) {
        let Some(w) = &self.webcam else { return };
        let (l, h) = yuv.dimensions();
        let utilisee = {
            let mut w = w.lock().unwrap();
            if l > LARGEUR_WEBCAM_MAX || h > HAUTEUR_WEBCAM_MAX {
                // Image trop grande pour la mémoire partagée (par exemple 720x1280 une fois
                // tournée de 90°) : on la réduit, la webcam ajoute ensuite des bandes noires.
                self.image_reduite.reduire(yuv, LARGEUR_WEBCAM_MAX, HAUTEUR_WEBCAM_MAX);
                w.envoyer(&self.image_reduite);
            } else {
                w.envoyer(yuv);
            }
            w.est_utilisee()
        };
        if utilisee != self.webcam_utilisee {
            self.webcam_utilisee = utilisee;
            (self.signaler)(Evenement::WebcamUtilisee(utilisee));
        }
    }

    fn publier_apercu(&mut self, yuv: &impl YUVSource, o: Orientation) {
        let (l, h) = yuv.dimensions();
        let max = self.reglages.largeur_apercu_max;
        let (mut lf, mut hf) = if max > 0 && l > max { (max, h * max / l) } else { (l, h) };
        let mut rgba_final = orientation::rgba_reduit(yuv, lf, hf);
        if !o.est_neutre() {
            (lf, hf) = orientation::transformer_plan(&rgba_final, lf, hf, lf * 4, 4, o, &mut self.apercu_tourne);
            std::mem::swap(&mut rgba_final, &mut self.apercu_tourne);
        }
        self.numero_apercu += 1;
        *self.apercu.lock().unwrap() =
            Some(Arc::new(ImageApercu { numero: self.numero_apercu, largeur: lf, hauteur: hf, rgba: rgba_final }));
    }
}

struct Statistiques {
    debut: Instant,
    images: u32,
    octets: u64,
    sautees: u32,
    largeur: u32,
    hauteur: u32,
}

impl Statistiques {
    fn nouvelles() -> Self {
        Self { debut: Instant::now(), images: 0, octets: 0, sautees: 0, largeur: 0, hauteur: 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destination_ip() {
        let d = Destination::Ip { hote: "192.168.1.2".into(), port: 47470 };
        assert_eq!(d.resoudre().unwrap(), ("192.168.1.2".to_string(), 47470));
    }
}

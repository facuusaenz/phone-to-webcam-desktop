//! ptw-recepteur : récepteur PC en ligne de commande.
//!
//! Se connecte à l'application mobile (Wi-Fi ou USB), affiche la vidéo dans une fenêtre
//! et, sous Windows 11, l'envoie à la webcam virtuelle « Phone to Webcam » utilisable
//! dans Zoom, Teams, Discord, OBS... Tout le travail est fait par le crate `ptw_moteur`.

use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::Parser;
use minifb::{Key, KeyRepeat, ScaleMode, Window, WindowOptions};
use phone_to_webcam_core::{PORT_PAR_DEFAUT, decouverte};
use ptw_moteur::{ControlePc, Controles, Destination, Evenement, Moteur, Orientation, Reglages, Webcam};

#[derive(Parser, Debug)]
#[command(name = "ptw-recepteur", version, about = "Utilise la caméra du téléphone comme webcam du PC (Phone to Webcam)")]
struct Options {
    /// Adresse IP du téléphone (affichée dans l'application mobile).
    #[arg(long, conflicts_with_all = ["usb", "chercher"])]
    ip: Option<String>,

    /// Connexion par câble USB (Android, débogage USB activé, adb requis).
    #[arg(long)]
    usb: bool,

    /// Numéro de série adb du téléphone, si plusieurs sont branchés.
    #[arg(long, requires = "usb")]
    serie: Option<String>,

    /// Cherche les téléphones sur le Wi-Fi (mDNS) et se connecte au premier trouvé.
    #[arg(long)]
    chercher: bool,

    /// Port TCP de l'application mobile.
    #[arg(long, default_value_t = PORT_PAR_DEFAUT)]
    port: u16,

    /// Enregistre aussi le flux brut dans un fichier .h264 (lisible par VLC ou ffplay).
    #[arg(long)]
    enregistrer: Option<PathBuf>,

    /// N'ouvre pas de fenêtre d'aperçu (la webcam virtuelle reste active).
    #[arg(long)]
    sans_fenetre: bool,

    /// Ne crée pas la webcam virtuelle (aperçu seulement).
    #[arg(long)]
    sans_webcam: bool,

    /// Débit demandé au téléphone, en kbit/s (par défaut : celui choisi sur le téléphone).
    #[arg(long, value_parser = clap::value_parser!(u32).range(250..=20000))]
    debit: Option<u32>,

    /// Rotation de l'image en degrés, sens horaire.
    #[arg(long, default_value = "0", value_parser = ["0", "90", "180", "270"])]
    rotation: String,

    /// Retourne l'image horizontalement (effet miroir).
    #[arg(long)]
    miroir: bool,

    /// Caméra du téléphone à utiliser (par défaut : celle choisie sur le téléphone).
    /// Dans la fenêtre : C change de caméra, + et - règlent le zoom, L allume la lampe.
    #[arg(long, value_parser = ["arriere", "avant"])]
    camera: Option<String>,

    /// Décode la vidéo avec le processeur au lieu de la carte graphique.
    #[arg(long)]
    decodage_logiciel: bool,
}

fn main() {
    let opts = Options::parse();
    if let Err(e) = executer(opts) {
        eprintln!("Erreur : {e:#}");
        std::process::exit(1);
    }
}

fn destination(opts: &Options) -> Result<Destination> {
    if opts.usb {
        return Ok(Destination::Usb { serie: opts.serie.clone(), port: opts.port });
    }
    if let Some(ip) = &opts.ip {
        return Ok(Destination::Ip { hote: ip.clone(), port: opts.port });
    }
    if opts.chercher {
        println!("Recherche des téléphones sur le Wi-Fi pendant 4 secondes...");
        let trouves = decouverte::chercher(Duration::from_secs(4))?;
        for t in &trouves {
            println!("  - {} ({}:{})", t.nom, t.adresse, t.port);
        }
        let premier = trouves.first().context(
            "aucun téléphone trouvé. Vérifie que l'application mobile diffuse et que le PC est sur \
             le même Wi-Fi, ou utilise --ip",
        )?;
        return Ok(Destination::Ip { hote: premier.adresse.to_string(), port: premier.port });
    }
    bail!("indique --ip <adresse>, --usb ou --chercher (voir --help)")
}

fn executer(opts: Options) -> Result<()> {
    let dest = destination(&opts)?;

    let webcam = if opts.sans_webcam {
        None
    } else {
        match Webcam::demarrer() {
            Ok(w) => {
                println!("Webcam virtuelle « Phone to Webcam » prête : choisis-la dans Zoom, Teams, Discord...");
                Some(Arc::new(Mutex::new(w)))
            }
            Err(e) => {
                eprintln!("Webcam virtuelle indisponible : {e:#}. Aperçu seulement.");
                None
            }
        }
    };

    let (tx, rx) = mpsc::channel::<String>();
    let reglages = Reglages {
        enregistrer: opts.enregistrer.clone(),
        apercu: !opts.sans_fenetre,
        largeur_apercu_max: 1280,
        debit: opts.debit.map(|k| k * 1000),
        orientation: Orientation::nouvelle(opts.rotation.parse()?, opts.miroir),
        camera: opts.camera.clone(),
        decodage_logiciel: opts.decodage_logiciel,
    };
    let mut appareil = String::new();
    // Caméra en cours, pour la touche C de la fenêtre.
    let camera_en_cours = Arc::new(Mutex::new(String::new()));
    let camera_evenements = camera_en_cours.clone();
    // Contrôles connus, pour les touches + / - (zoom) et L (lampe).
    let controles_en_cours: Arc<Mutex<Option<Controles>>> = Arc::new(Mutex::new(None));
    let controles_evenements = controles_en_cours.clone();
    let moteur = Moteur::demarrer(dest, reglages, webcam, move |ev| {
        let texte = match ev {
            Evenement::Connexion { hote, port } => format!("Connexion à {hote}:{port}..."),
            Evenement::Connecte { appareil: a, systeme, camera, largeur, hauteur, ips, debit } => {
                appareil = a.clone();
                *camera_evenements.lock().unwrap() = camera.clone();
                format!("Connecté à {a} ({systeme}) : caméra {camera}, {largeur}x{hauteur}, {ips} i/s, {} kbit/s", debit / 1000)
            }
            Evenement::Statistiques { largeur, hauteur, ips, debit_kbps, latence_ms, sautees, decodage_materiel } => {
                if sautees > 0 {
                    eprintln!("{sautees} images sautées pour rattraper le retard (réseau ou décodage trop lent)");
                }
                format!(
                    "TITRE:Phone to Webcam - {appareil} - {largeur}x{hauteur} - {ips:.0} i/s - {debit_kbps:.0} kbit/s - réseau ~{} ms - décodage {}",
                    latence_ms.map(|l| l.to_string()).unwrap_or("?".into()),
                    if decodage_materiel { "matériel" } else { "logiciel" }
                )
            }
            Evenement::Batterie { niveau, .. } => format!("Batterie du téléphone : {niveau} %"),
            Evenement::Controles(c) => {
                *controles_evenements.lock().unwrap() = Some(c.clone());
                format!(
                    "Caméra : zoom x{:.1} (max x{:.0}), lampe {}, exposition {}",
                    c.zoom,
                    c.zoom_max,
                    if c.lampe { "allumée" } else { "éteinte" },
                    c.exposition
                )
            }
            Evenement::CameraChangee(c) => {
                *camera_evenements.lock().unwrap() = c.clone();
                format!("Caméra du téléphone : {c}")
            }
            Evenement::DebitApplique(d) => format!("Débit du téléphone : {} kbit/s", d / 1000),
            Evenement::WebcamUtilisee(true) => "Webcam virtuelle utilisée par une application : envoi des images".into(),
            Evenement::WebcamUtilisee(false) => "Webcam virtuelle libérée".into(),
            Evenement::Deconnecte { raison } => format!("Déconnecté ({raison}). Nouvel essai..."),
            Evenement::Avertissement(a) => format!("Attention : {a}"),
        };
        let _ = tx.send(texte);
    })?;

    if opts.sans_fenetre {
        // Pas de fenêtre : on affiche les messages jusqu'à Ctrl+C.
        for texte in rx {
            println!("{}", texte.strip_prefix("TITRE:").unwrap_or(&texte));
        }
        return Ok(());
    }

    let mut fenetre: Option<Window> = None;
    let mut tampon: Vec<u32> = Vec::new();
    let mut numero = 0;
    loop {
        for texte in rx.try_iter() {
            match (texte.strip_prefix("TITRE:"), fenetre.as_mut()) {
                (Some(t), Some(w)) => w.set_title(t),
                (Some(t), None) => println!("{t}"),
                (None, _) => println!("{texte}"),
            }
        }
        if let Some(img) = moteur.apercu_depuis(numero) {
            numero = img.numero;
            if fenetre.is_none() {
                let mut w = Window::new(
                    "Phone to Webcam",
                    img.largeur,
                    img.hauteur,
                    WindowOptions { resize: true, scale_mode: ScaleMode::AspectRatioStretch, ..Default::default() },
                )
                .context("ouverture de la fenêtre")?;
                w.set_target_fps(120);
                fenetre = Some(w);
            }
            tampon.resize(img.largeur * img.hauteur, 0);
            for (px, c) in tampon.iter_mut().zip(img.rgba.chunks_exact(4)) {
                *px = (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32;
            }
            if let Some(w) = fenetre.as_mut() {
                w.update_with_buffer(&tampon, img.largeur, img.hauteur)?;
            }
        } else if let Some(w) = fenetre.as_mut() {
            w.update();
        } else {
            thread::sleep(Duration::from_millis(10));
        }
        if let Some(w) = &fenetre {
            if !w.is_open() || w.is_key_down(Key::Escape) {
                break;
            }
            if let Some(c) = controles_en_cours.lock().unwrap().clone() {
                let pas = if w.is_key_pressed(Key::Equal, KeyRepeat::Yes) || w.is_key_pressed(Key::NumPadPlus, KeyRepeat::Yes) {
                    0.5
                } else if w.is_key_pressed(Key::Minus, KeyRepeat::Yes) || w.is_key_pressed(Key::NumPadMinus, KeyRepeat::Yes) {
                    -0.5
                } else {
                    0.0
                };
                if pas != 0.0 {
                    let zoom = (c.zoom + pas).clamp(1.0, c.zoom_max.max(1.0));
                    moteur.controler(ControlePc { zoom: Some(zoom), ..Default::default() });
                }
                if c.lampe_disponible && w.is_key_pressed(Key::L, KeyRepeat::No) {
                    moteur.controler(ControlePc { lampe: Some(!c.lampe), ..Default::default() });
                }
            }
            if w.is_key_pressed(Key::C, KeyRepeat::No) {
                let autre = if *camera_en_cours.lock().unwrap() == "avant" { "arriere" } else { "avant" };
                println!("Passage à la caméra {autre}...");
                moteur.changer_camera(autre);
            }
        }
    }
    moteur.arreter();
    Ok(())
}

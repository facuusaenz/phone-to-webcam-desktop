//! ptw-recepteur : récepteur PC simple pour le premier jalon.
//!
//! Se connecte à l'application mobile (Wi-Fi ou USB), décode le flux H.264,
//! l'affiche dans une fenêtre et, sous Windows 11, l'envoie à la webcam virtuelle
//! « Phone to Webcam » utilisable dans Zoom, Teams, Discord, OBS...

mod webcam;

use std::collections::VecDeque;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::Parser;
use minifb::{Key, ScaleMode, Window, WindowOptions};
use openh264::decoder::Decoder;
use openh264::formats::YUVSource;
use phone_to_webcam_core::connexion::{Connexion, Evenement};
use phone_to_webcam_core::protocole::ImageVideo;
use phone_to_webcam_core::{PORT_PAR_DEFAUT, decouverte, usb};

#[derive(Parser, Debug)]
#[command(
    name = "ptw-recepteur",
    version,
    about = "Affiche sur le PC la caméra du téléphone (Phone to Webcam, premier jalon)"
)]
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
}

fn main() {
    let opts = Options::parse();
    if let Err(e) = executer(opts) {
        eprintln!("Erreur : {e:#}");
        std::process::exit(1);
    }
}

/// Détermine l'hôte et le port auxquels se connecter.
fn destination(opts: &Options) -> Result<(String, u16)> {
    if opts.usb {
        let appareils = usb::lister_appareils()?;
        if appareils.is_empty() {
            bail!(
                "aucun téléphone Android détecté par adb. Branche le câble, active le débogage USB \
                 et accepte l'autorisation sur le téléphone."
            );
        }
        if opts.serie.is_none() && appareils.len() > 1 {
            bail!("plusieurs téléphones branchés, précise --serie parmi : {}", appareils.join(", "));
        }
        usb::rediriger_port(opts.serie.as_deref(), opts.port, opts.port)?;
        println!("USB : port {} redirigé vers le téléphone via adb", opts.port);
        return Ok(("127.0.0.1".into(), opts.port));
    }
    if let Some(ip) = &opts.ip {
        return Ok((ip.clone(), opts.port));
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
        return Ok((premier.adresse.to_string(), premier.port));
    }
    bail!("indique --ip <adresse>, --usb ou --chercher (voir --help)")
}

fn executer(opts: Options) -> Result<()> {
    let (hote, port) = destination(&opts)?;
    let mut fichier = match &opts.enregistrer {
        Some(p) => Some(File::create(p).with_context(|| format!("création de {}", p.display()))?),
        None => None,
    };

    let mut fenetre: Option<Window> = None;
    let mut affichage = Affichage::default();
    let mut webcam = if opts.sans_webcam {
        None
    } else {
        match webcam::Webcam::demarrer() {
            Ok(w) => {
                println!("Webcam virtuelle « Phone to Webcam » prête : choisis-la dans Zoom, Teams, Discord...");
                Some(w)
            }
            Err(e) => {
                eprintln!("Webcam virtuelle indisponible : {e:#}. Aperçu seulement.");
                None
            }
        }
    };

    loop {
        println!("Connexion à {hote}:{port}...");
        let connexion = match Connexion::ouvrir(&hote, port, "ptw-recepteur") {
            Ok(c) => c,
            Err(e) => {
                eprintln!("{e:#}. Nouvel essai dans 2 secondes.");
                if fenetre_fermee(&fenetre) {
                    return Ok(());
                }
                thread::sleep(Duration::from_secs(2));
                continue;
            }
        };
        let h = &connexion.hello;
        println!(
            "Connecté à {} ({}) : caméra {}, {}x{}, {} i/s, {} kbit/s",
            h.appareil,
            h.systeme,
            h.camera,
            h.largeur,
            h.hauteur,
            h.ips,
            h.debit / 1000
        );
        affichage.appareil = h.appareil.clone();

        if fenetre.is_none() && !opts.sans_fenetre {
            let mut w = Window::new(
                "Phone to Webcam",
                h.largeur.max(320) as usize,
                h.hauteur.max(240) as usize,
                WindowOptions { resize: true, scale_mode: ScaleMode::AspectRatioStretch, ..Default::default() },
            )
            .context("ouverture de la fenêtre")?;
            w.set_target_fps(120);
            fenetre = Some(w);
        }

        let raison = recevoir(&connexion, &mut fenetre, &mut webcam, &mut fichier, &mut affichage)?;
        match raison {
            FinReception::FenetreFermee => return Ok(()),
            FinReception::Coupure(r) => {
                eprintln!("Connexion perdue ({r}). Reconnexion...");
                thread::sleep(Duration::from_secs(1));
            }
        }
    }
}

enum FinReception {
    FenetreFermee,
    Coupure(String),
}

#[derive(Default)]
struct Affichage {
    appareil: String,
    largeur: usize,
    hauteur: usize,
    tampon: Vec<u32>,
    rgb: Vec<u8>,
    images: u32,
    octets: u64,
    latence: Option<Duration>,
    debut_mesure: Option<Instant>,
    ips_mesurees: f32,
    debit_mesure: f32,
    /// Images jetées depuis la dernière mesure parce que le PC avait pris du retard.
    sautees: u32,
}

/// Retard toléré entre l'image en cours et la plus récente reçue avant de sauter des images.
const RETARD_MAX: Duration = Duration::from_millis(200);

/// Écart d'horodatage entre la plus ancienne et la plus récente image en attente.
fn retard(file: &VecDeque<ImageVideo>) -> Duration {
    match (file.front(), file.back()) {
        (Some(a), Some(b)) => Duration::from_micros(b.pts_us.saturating_sub(a.pts_us)),
        _ => Duration::ZERO,
    }
}

fn fenetre_fermee(f: &Option<Window>) -> bool {
    matches!(f, Some(w) if !w.is_open() || w.is_key_down(Key::Escape))
}

fn recevoir(
    connexion: &Connexion,
    fenetre: &mut Option<Window>,
    webcam: &mut Option<webcam::Webcam>,
    fichier: &mut Option<File>,
    aff: &mut Affichage,
) -> Result<FinReception> {
    let mut decodeur = Decoder::new().context("création du décodeur H.264")?;
    // Tant qu'on n'a pas vu d'image clé, on ne peut rien décoder.
    let mut attend_cle = true;
    let _ = connexion.emetteur.demander_image_cle();
    aff.debut_mesure = Some(Instant::now());
    let mut en_attente: VecDeque<ImageVideo> = VecDeque::new();

    loop {
        if fenetre_fermee(fenetre) {
            return Ok(FinReception::FenetreFermee);
        }

        // 1. On récupère tout ce qui est arrivé (au plus 5 ms d'attente si rien n'est là).
        let mut attente = Duration::from_millis(5);
        while let Ok(ev) = connexion.evenements.recv_timeout(attente) {
            attente = Duration::ZERO;
            match ev {
                Evenement::Video(img) => {
                    aff.octets += img.donnees.len() as u64;
                    if let Some(f) = fichier.as_mut() {
                        f.write_all(&img.donnees)?;
                    }
                    en_attente.push_back(img);
                }
                Evenement::Latence(rtt) => aff.latence = Some(rtt / 2),
                Evenement::Statut(s) => {
                    if let Some(b) = s.batterie {
                        println!("Batterie du téléphone : {b} %");
                    }
                }
                Evenement::Fermee(r) => return Ok(FinReception::Coupure(r)),
            }
        }

        // 2. Si le PC a pris du retard, on saute les vieilles images plutôt que de les
        //    afficher en différé : on repart de la dernière image clé reçue, ou on
        //    jette tout et on en demande une nouvelle.
        if retard(&en_attente) > RETARD_MAX {
            match en_attente.iter().rposition(|i| i.est_cle()) {
                Some(p) if p > 0 => {
                    aff.sautees += p as u32;
                    en_attente.drain(..p);
                }
                Some(_) => {}
                None => {
                    aff.sautees += en_attente.len() as u32;
                    en_attente.clear();
                    attend_cle = true;
                    let _ = connexion.emetteur.demander_image_cle();
                }
            }
        }

        // 3. Décodage : toutes les images passent au décodeur (références H.264), mais
        //    seule la dernière est convertie en RVB et affichée.
        let mut nouvelle_image = false;
        let debut_lot = Instant::now();
        while let Some(img) = en_attente.pop_front() {
            if attend_cle && !(img.est_cle() || img.est_config()) {
                aff.sautees += 1;
                continue;
            }
            if img.est_cle() {
                attend_cle = false;
            }
            match decodeur.decode(&img.donnees) {
                Ok(Some(yuv)) => {
                    aff.images += 1;
                    let derniere = en_attente.is_empty() || debut_lot.elapsed() >= Duration::from_millis(30);
                    if derniere {
                        let (l, h) = yuv.dimensions();
                        if aff.rgb.len() != l * h * 3 {
                            aff.rgb = vec![0; l * h * 3];
                            aff.tampon = vec![0; l * h];
                        }
                        aff.largeur = l;
                        aff.hauteur = h;
                        if fenetre.is_some() {
                            yuv.write_rgb8(&mut aff.rgb);
                        }
                        if let Some(w) = webcam.as_mut() {
                            w.envoyer(&yuv);
                        }
                        nouvelle_image = true;
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    eprintln!("Erreur de décodage ({e}), demande d'une image clé");
                    attend_cle = true;
                    let _ = connexion.emetteur.demander_image_cle();
                }
            }
            // Au plus ~30 ms de décodage avant de rafraîchir la fenêtre.
            if nouvelle_image && debut_lot.elapsed() >= Duration::from_millis(30) {
                break;
            }
        }

        // Statistiques toutes les secondes.
        if let Some(d) = aff.debut_mesure {
            let e = d.elapsed();
            if e >= Duration::from_secs(1) {
                aff.ips_mesurees = aff.images as f32 / e.as_secs_f32();
                aff.debit_mesure = aff.octets as f32 * 8.0 / 1000.0 / e.as_secs_f32();
                if aff.sautees > 0 {
                    eprintln!(
                        "{} images sautées pour rattraper le retard (réseau ou décodage trop lent)",
                        aff.sautees
                    );
                }
                aff.images = 0;
                aff.octets = 0;
                aff.sautees = 0;
                aff.debut_mesure = Some(Instant::now());
                let titre = format!(
                    "Phone to Webcam - {} - {}x{} - {:.0} i/s - {:.0} kbit/s - réseau ~{} ms",
                    aff.appareil,
                    aff.largeur,
                    aff.hauteur,
                    aff.ips_mesurees,
                    aff.debit_mesure,
                    aff.latence.map(|l| l.as_millis().to_string()).unwrap_or("?".into())
                );
                match fenetre.as_mut() {
                    Some(w) => w.set_title(&titre),
                    None => println!("{titre}"),
                }
            }
        }

        if let Some(w) = fenetre.as_mut() {
            if nouvelle_image {
                for (px, c) in aff.tampon.iter_mut().zip(aff.rgb.chunks_exact(3)) {
                    *px = (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32;
                }
                w.update_with_buffer(&aff.tampon, aff.largeur, aff.hauteur)?;
            } else {
                w.update();
            }
        }
    }
}

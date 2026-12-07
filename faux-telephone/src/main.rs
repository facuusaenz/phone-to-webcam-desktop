//! faux-telephone : simule l'application mobile avec une mire animée.
//!
//! Sert à tester le récepteur PC sans téléphone :
//!   faux-telephone            (écoute sur le port 47470)
//!   ptw-recepteur --ip 127.0.0.1

use std::io::{BufReader, BufWriter};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::Parser;
use openh264::OpenH264API;
use openh264::encoder::{BitRate, Encoder, EncoderConfig, FrameRate, FrameType, IntraFramePeriod};
use openh264::formats::YUVBuffer;
use phone_to_webcam_core::PORT_PAR_DEFAUT;
use phone_to_webcam_core::protocole::*;

#[derive(Parser)]
#[command(about = "Simule l'application mobile Phone to Webcam avec une mire animée")]
struct Options {
    #[arg(long, default_value_t = PORT_PAR_DEFAUT)]
    port: u16,
    #[arg(long, default_value_t = 1280)]
    largeur: usize,
    #[arg(long, default_value_t = 720)]
    hauteur: usize,
    #[arg(long, default_value_t = 30)]
    ips: u32,
    /// Nombre d'images à envoyer avant de couper (0 = sans limite). Utile pour les tests.
    #[arg(long, default_value_t = 0)]
    images: u64,
}

fn main() -> Result<()> {
    let o = Options::parse();
    let ecoute = TcpListener::bind(("0.0.0.0", o.port)).context("ouverture du port")?;
    println!("Faux téléphone en écoute sur le port {}", o.port);
    for client in ecoute.incoming() {
        let client = client?;
        println!("Client connecté : {}", client.peer_addr()?);
        match servir(client, &o) {
            Ok(()) => println!("Fin de diffusion"),
            Err(e) => println!("Client déconnecté : {e:#}"),
        }
        if o.images > 0 {
            return Ok(());
        }
    }
    Ok(())
}

/// Contrôles simulés, proches de ceux d'un téléphone courant.
fn controles_initiaux() -> Controles {
    Controles {
        zoom: 1.0,
        zoom_max: 8.0,
        lampe: false,
        lampe_disponible: true,
        exposition: 0,
        exposition_min: -12,
        exposition_max: 12,
        exposition_pas: 1.0 / 6.0,
        mise_au_point: "continue".into(),
    }
}

/// Limites du débit accepté par CONFIG, comme sur le vrai téléphone.
const DEBIT_MIN: u32 = 250_000;
const DEBIT_MAX: u32 = 20_000_000;

fn servir(flux: TcpStream, o: &Options) -> Result<()> {
    flux.set_nodelay(true)?;
    let mut lecteur = BufReader::new(flux.try_clone()?);
    let ecrivain = Arc::new(Mutex::new(BufWriter::new(flux)));

    let premier = lire_message(&mut lecteur)?;
    if premier.type_message() != Some(TypeMessage::Hello) {
        bail!("le client n'a pas commencé par HELLO");
    }
    let debit = 2_500_000;
    let hello = HelloTelephone {
        proto: VERSION_PROTOCOLE,
        appareil: "Faux téléphone".into(),
        systeme: "simulation".into(),
        camera: "mire".into(),
        largeur: o.largeur as u32,
        hauteur: o.hauteur as u32,
        ips: o.ips,
        debit,
        cameras: vec!["mire".into()],
        controles: Some(controles_initiaux()),
    };
    ecrire_message(&mut *ecrivain.lock().unwrap(), &Message::nouveau(TypeMessage::Hello, serde_json::to_vec(&hello)?))?;

    let cle_demandee = Arc::new(AtomicBool::new(true));
    let fini = Arc::new(AtomicBool::new(false));
    // Débit demandé par le PC (CONFIG) ; l'encodeur est recréé quand il change.
    let debit_demande = Arc::new(AtomicU32::new(debit));
    {
        let ecrivain = ecrivain.clone();
        let cle = cle_demandee.clone();
        let fini = fini.clone();
        let debit_demande = debit_demande.clone();
        let mut controles = controles_initiaux();
        thread::spawn(move || {
            while let Ok(m) = lire_message(&mut lecteur) {
                match m.type_message() {
                    Some(TypeMessage::Keyframe) => cle.store(true, Ordering::Relaxed),
                    Some(TypeMessage::Ping) => {
                        let r = Message::nouveau(TypeMessage::Pong, m.contenu);
                        if ecrire_message(&mut *ecrivain.lock().unwrap(), &r).is_err() {
                            break;
                        }
                    }
                    Some(TypeMessage::Control) => {
                        let Ok(c) = serde_json::from_slice::<ControlePc>(&m.contenu) else { continue };
                        eprintln!("CONTROL : {c:?}");
                        if let Some(z) = c.zoom {
                            controles.zoom = z.clamp(1.0, controles.zoom_max);
                        }
                        if let Some(l) = c.lampe {
                            controles.lampe = l;
                        }
                        if let Some(e) = c.exposition {
                            controles.exposition = e.clamp(controles.exposition_min, controles.exposition_max);
                        }
                        if let Some(f) = c.mise_au_point {
                            controles.mise_au_point = f;
                        }
                        let statut = Statut { controles: Some(controles.clone()), ..Statut::default() };
                        let r = Message::nouveau(TypeMessage::Status, serde_json::to_vec(&statut).unwrap());
                        if ecrire_message(&mut *ecrivain.lock().unwrap(), &r).is_err() {
                            break;
                        }
                    }
                    Some(TypeMessage::Config) => {
                        let Ok(c) = serde_json::from_slice::<ConfigPc>(&m.contenu) else { continue };
                        if let Some(camera) = c.camera {
                            eprintln!("CONFIG : caméra {camera}");
                            cle.store(true, Ordering::Relaxed);
                            let statut = Statut { camera: Some(camera), ..Statut::default() };
                            let r = Message::nouveau(TypeMessage::Status, serde_json::to_vec(&statut).unwrap());
                            if ecrire_message(&mut *ecrivain.lock().unwrap(), &r).is_err() {
                                break;
                            }
                        }
                        if let Some(d) = c.debit {
                            let d = d.clamp(DEBIT_MIN, DEBIT_MAX);
                            eprintln!("CONFIG : débit {} kbit/s", d / 1000);
                            debit_demande.store(d, Ordering::Relaxed);
                            let statut = Statut { debit: Some(d), ..Statut::default() };
                            let r = Message::nouveau(TypeMessage::Status, serde_json::to_vec(&statut).unwrap());
                            if ecrire_message(&mut *ecrivain.lock().unwrap(), &r).is_err() {
                                break;
                            }
                        }
                    }
                    _ => {}
                }
            }
            fini.store(true, Ordering::Relaxed);
        });
    }

    let creer_encodeur = |debit: u32| {
        let config = EncoderConfig::new()
            .bitrate(BitRate::from_bps(debit))
            .max_frame_rate(FrameRate::from_hz(o.ips as f32))
            .intra_frame_period(IntraFramePeriod::from_num_frames(o.ips * 2));
        Encoder::with_api_config(OpenH264API::from_source(), config)
    };
    let mut debit_actuel = debit;
    let mut encodeur = creer_encodeur(debit_actuel)?;
    let mut yuv = vec![0u8; o.largeur * o.hauteur * 3 / 2];
    let periode = Duration::from_secs_f64(1.0 / o.ips as f64);
    let debut = Instant::now();
    let mut n: u64 = 0;
    while !fini.load(Ordering::Relaxed) {
        dessiner_mire(&mut yuv, o.largeur, o.hauteur, n);
        let tampon = YUVBuffer::from_vec(yuv.clone(), o.largeur, o.hauteur);
        let d = debit_demande.load(Ordering::Relaxed);
        if d != debit_actuel {
            debit_actuel = d;
            encodeur = creer_encodeur(d)?;
        }
        if cle_demandee.swap(false, Ordering::Relaxed) {
            encodeur.force_intra_frame();
        }
        let flux = encodeur.encode(&tampon)?;
        let cle = matches!(flux.frame_type(), FrameType::IDR | FrameType::I);
        let donnees = flux.to_vec();
        if !donnees.is_empty() {
            let img = ImageVideo {
                drapeaux: if cle { DRAPEAU_CLE } else { 0 },
                pts_us: debut.elapsed().as_micros() as u64,
                donnees,
            };
            ecrire_message(&mut *ecrivain.lock().unwrap(), &Message::nouveau(TypeMessage::Video, img.encoder()))?;
        }
        n += 1;
        if o.images > 0 && n >= o.images {
            return Ok(());
        }
        let cible = debut + periode * n as u32;
        if let Some(d) = cible.checked_duration_since(Instant::now()) {
            thread::sleep(d);
        }
    }
    Ok(())
}

/// Barres de couleur qui défilent, plus un carré blanc qui se déplace.
fn dessiner_mire(yuv: &mut [u8], l: usize, h: usize, n: u64) {
    // Couleurs (Y, U, V) : blanc, jaune, cyan, vert, magenta, rouge, bleu, noir.
    const BARRES: [(u8, u8, u8); 8] = [
        (235, 128, 128), (210, 16, 146), (170, 166, 16), (145, 54, 34),
        (106, 202, 222), (81, 90, 240), (41, 240, 110), (16, 128, 128),
    ];
    let decalage = (n as usize * 4) % l;
    let (y_plan, uv) = yuv.split_at_mut(l * h);
    let (u_plan, v_plan) = uv.split_at_mut(l * h / 4);
    let cote = h / 6;
    let cx = (n as usize * 7) % (l - cote);
    let cy = h / 2 - cote / 2;
    for y in 0..h {
        for x in 0..l {
            let b = BARRES[((x + decalage) % l) * 8 / l];
            let dans_carre = x >= cx && x < cx + cote && y >= cy && y < cy + cote;
            y_plan[y * l + x] = if dans_carre { 235 } else { b.0 };
            if y % 2 == 0 && x % 2 == 0 {
                let i = (y / 2) * (l / 2) + x / 2;
                u_plan[i] = if dans_carre { 128 } else { b.1 };
                v_plan[i] = if dans_carre { 128 } else { b.2 };
            }
        }
    }
}

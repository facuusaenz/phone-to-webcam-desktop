//! Client TCP : se connecte au téléphone, échange les HELLO puis reçoit le flux.

use std::io::{BufReader, BufWriter};
use std::net::{Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use crate::protocole::*;

/// Événement reçu du téléphone.
#[derive(Debug)]
pub enum Evenement {
    Video(ImageVideo),
    Statut(Statut),
    /// Aller-retour mesuré par PING/PONG.
    Latence(Duration),
    /// La connexion est fermée (avec la raison).
    Fermee(String),
}

/// Partie « envoi » de la connexion, partageable entre fils d'exécution.
#[derive(Clone)]
pub struct Emetteur {
    flux: Arc<Mutex<BufWriter<TcpStream>>>,
}

impl Emetteur {
    pub fn envoyer(&self, m: &Message) -> std::io::Result<()> {
        let mut f = self.flux.lock().unwrap();
        ecrire_message(&mut *f, m)
    }

    /// Demande au téléphone une nouvelle image clé (après une perte ou au démarrage du décodeur).
    pub fn demander_image_cle(&self) -> std::io::Result<()> {
        self.envoyer(&Message::nouveau(TypeMessage::Keyframe, Vec::new()))
    }

    /// Règle la caméra : zoom, lampe, exposition, mise au point (message CONTROL).
    pub fn controler(&self, controle: &ControlePc) -> std::io::Result<()> {
        let json = serde_json::to_vec(controle).map_err(std::io::Error::other)?;
        self.envoyer(&Message::nouveau(TypeMessage::Control, json))
    }

    /// Change des réglages du téléphone pendant la diffusion (message CONFIG).
    pub fn configurer(&self, config: &ConfigPc) -> std::io::Result<()> {
        let json = serde_json::to_vec(config).map_err(std::io::Error::other)?;
        self.envoyer(&Message::nouveau(TypeMessage::Config, json))
    }
}

pub struct Connexion {
    pub hello: HelloTelephone,
    pub emetteur: Emetteur,
    pub evenements: Receiver<Evenement>,
    pub adresse: SocketAddr,
    /// Pour couper la connexion à la fin (voir `Drop`).
    flux: TcpStream,
}

/// Les fils de lecture et de PING ont chacun leur copie du flux : sans coupure explicite,
/// la connexion resterait ouverte et le téléphone, qui n'accepte qu'un PC à la fois,
/// refuserait la suivante.
impl Drop for Connexion {
    fn drop(&mut self) {
        let _ = self.flux.shutdown(Shutdown::Both);
    }
}

impl Connexion {
    /// Se connecte au téléphone à l'adresse `hote:port`.
    pub fn ouvrir(hote: &str, port: u16, nom_client: &str) -> Result<Self> {
        let adresse = (hote, port)
            .to_socket_addrs()
            .with_context(|| format!("adresse invalide : {hote}:{port}"))?
            .next()
            .context("adresse introuvable")?;
        let flux = TcpStream::connect_timeout(&adresse, Duration::from_secs(5))
            .with_context(|| format!("connexion impossible à {adresse}"))?;
        flux.set_nodelay(true)?;
        flux.set_read_timeout(Some(Duration::from_secs(10)))?;

        let emetteur = Emetteur { flux: Arc::new(Mutex::new(BufWriter::new(flux.try_clone()?))) };
        let hello_pc = HelloPc { proto: VERSION_PROTOCOLE, client: nom_client.to_string() };
        emetteur.envoyer(&Message::nouveau(TypeMessage::Hello, serde_json::to_vec(&hello_pc)?))?;

        let a_couper = flux.try_clone()?;
        let mut lecteur = BufReader::with_capacity(256 * 1024, flux);
        let premier = lire_message(&mut lecteur).context("pas de réponse du téléphone")?;
        if premier.type_message() != Some(TypeMessage::Hello) {
            bail!("réponse inattendue du téléphone (type 0x{:02x})", premier.type_octet);
        }
        let hello: HelloTelephone =
            serde_json::from_slice(&premier.contenu).context("HELLO du téléphone illisible")?;
        if hello.proto != VERSION_PROTOCOLE {
            bail!(
                "version de protocole différente : téléphone {}, PC {}",
                hello.proto,
                VERSION_PROTOCOLE
            );
        }

        let (tx, rx) = mpsc::channel();
        let debut = Instant::now();

        // Fil de lecture.
        {
            let tx = tx.clone();
            thread::spawn(move || {
                loop {
                    let m = match lire_message(&mut lecteur) {
                        Ok(m) => m,
                        Err(e) => {
                            let raison = match e.kind() {
                                std::io::ErrorKind::UnexpectedEof => "le téléphone a coupé la connexion".to_string(),
                                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => {
                                    "le téléphone ne répond plus".to_string()
                                }
                                _ => e.to_string(),
                            };
                            let _ = tx.send(Evenement::Fermee(raison));
                            return;
                        }
                    };
                    let ev = match m.type_message() {
                        Some(TypeMessage::Video) => match ImageVideo::decoder(&m.contenu) {
                            Ok(img) => Evenement::Video(img),
                            Err(_) => continue,
                        },
                        Some(TypeMessage::Status) => match serde_json::from_slice(&m.contenu) {
                            Ok(s) => Evenement::Statut(s),
                            Err(_) => continue,
                        },
                        Some(TypeMessage::Pong) if m.contenu.len() == 8 => {
                            let envoye = u64::from_be_bytes(m.contenu[..8].try_into().unwrap());
                            let maintenant = debut.elapsed().as_micros() as u64;
                            Evenement::Latence(Duration::from_micros(maintenant.saturating_sub(envoye)))
                        }
                        // Messages inconnus ou pas encore gérés : ignorés (compatibilité future).
                        _ => continue,
                    };
                    if tx.send(ev).is_err() {
                        return;
                    }
                }
            });
        }

        // Fil de PING, une fois par seconde.
        {
            let em = emetteur.clone();
            thread::spawn(move || {
                loop {
                    thread::sleep(Duration::from_secs(1));
                    let t = debut.elapsed().as_micros() as u64;
                    if em.envoyer(&Message::nouveau(TypeMessage::Ping, t.to_be_bytes().to_vec())).is_err() {
                        return;
                    }
                }
            });
        }

        Ok(Self { hello, emetteur, evenements: rx, adresse, flux: a_couper })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn abandonner_la_connexion_libere_le_telephone() {
        let ecoute = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = ecoute.local_addr().unwrap().port();
        let telephone = thread::spawn(move || {
            let (mut flux, _) = ecoute.accept().unwrap();
            flux.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            lire_message(&mut flux).unwrap();
            let hello = HelloTelephone { proto: VERSION_PROTOCOLE, ..Default::default() };
            ecrire_message(&mut flux, &Message::nouveau(TypeMessage::Hello, serde_json::to_vec(&hello).unwrap())).unwrap();
            // Aucun message attendu : la lecture doit finir par une coupure, pas par un PING.
            lire_message(&mut flux).map(|m| m.type_octet).map_err(|e| e.kind())
        });
        drop(Connexion::ouvrir("127.0.0.1", port, "test").unwrap());
        let fin = telephone.join().unwrap();
        assert!(
            matches!(fin, Err(std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted)),
            "connexion restée ouverte : {fin:?}"
        );
    }
}

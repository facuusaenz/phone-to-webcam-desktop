//! Protocole Phone to Webcam, version 1.
//!
//! Chaque message sur la connexion TCP a la forme :
//!
//! ```text
//! [type : 1 octet][longueur : u32 gros-boutiste][contenu : longueur octets]
//! ```
//!
//! Voir `docs/protocole.md` à la racine du projet pour le détail.

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};

pub const VERSION_PROTOCOLE: u32 = 1;

/// Taille maximale acceptée pour un message (protection contre un flux corrompu).
pub const TAILLE_MAX: u32 = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TypeMessage {
    Hello = 0x01,
    Pair = 0x02,
    Config = 0x03,
    Video = 0x10,
    Control = 0x20,
    Status = 0x21,
    Keyframe = 0x22,
    Ping = 0x30,
    Pong = 0x31,
    Audio = 0x40,
}

impl TypeMessage {
    pub fn depuis_octet(o: u8) -> Option<Self> {
        use TypeMessage::*;
        Some(match o {
            0x01 => Hello,
            0x02 => Pair,
            0x03 => Config,
            0x10 => Video,
            0x20 => Control,
            0x21 => Status,
            0x22 => Keyframe,
            0x30 => Ping,
            0x31 => Pong,
            0x40 => Audio,
            _ => return None,
        })
    }
}

/// Message brut : type (éventuellement inconnu) et contenu.
#[derive(Debug, Clone)]
pub struct Message {
    pub type_octet: u8,
    pub contenu: Vec<u8>,
}

impl Message {
    pub fn nouveau(t: TypeMessage, contenu: Vec<u8>) -> Self {
        Self { type_octet: t as u8, contenu }
    }

    pub fn type_message(&self) -> Option<TypeMessage> {
        TypeMessage::depuis_octet(self.type_octet)
    }
}

pub fn ecrire_message<W: Write>(w: &mut W, m: &Message) -> io::Result<()> {
    let mut entete = [0u8; 5];
    entete[0] = m.type_octet;
    entete[1..5].copy_from_slice(&(m.contenu.len() as u32).to_be_bytes());
    w.write_all(&entete)?;
    w.write_all(&m.contenu)?;
    w.flush()
}

pub fn lire_message<R: Read>(r: &mut R) -> io::Result<Message> {
    let mut entete = [0u8; 5];
    r.read_exact(&mut entete)?;
    let longueur = u32::from_be_bytes(entete[1..5].try_into().unwrap());
    if longueur > TAILLE_MAX {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("message trop grand ({longueur} octets)"),
        ));
    }
    let mut contenu = vec![0u8; longueur as usize];
    r.read_exact(&mut contenu)?;
    Ok(Message { type_octet: entete[0], contenu })
}

/// HELLO envoyé par le téléphone.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HelloTelephone {
    pub proto: u32,
    pub appareil: String,
    pub systeme: String,
    pub camera: String,
    pub largeur: u32,
    pub hauteur: u32,
    pub ips: u32,
    pub debit: u32,
    #[serde(default)]
    pub cameras: Vec<String>,
    /// Absent avec une application mobile plus ancienne.
    #[serde(default)]
    pub controles: Option<Controles>,
}

/// HELLO envoyé par le PC.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HelloPc {
    pub proto: u32,
    pub client: String,
}

/// CONFIG envoyé par le PC pour changer un réglage pendant la diffusion.
/// Seuls les champs présents sont modifiés.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct ConfigPc {
    /// Débit cible de l'encodeur, en bits par seconde.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debit: Option<u32>,
    /// Caméra à utiliser : "arriere" ou "avant". Le téléphone change de caméra sans
    /// couper la connexion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<String>,
}

/// CONTROL envoyé par le PC : réglages de la caméra. Seuls les champs présents changent.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct ControlePc {
    /// Facteur de zoom, de 1 à `Controles::zoom_max`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoom: Option<f32>,
    /// Lampe (flash allumé en continu).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lampe: Option<bool>,
    /// Correction d'exposition, en pas de `Controles::exposition_pas` EV.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposition: Option<i32>,
    /// « continue » (automatique) ou « fixe » (garde la mise au point actuelle).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mise_au_point: Option<String>,
}

/// Valeurs actuelles et possibilités des contrôles de la caméra (HELLO et STATUS).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Controles {
    #[serde(default)]
    pub zoom: f32,
    #[serde(default)]
    pub zoom_max: f32,
    #[serde(default)]
    pub lampe: bool,
    #[serde(default)]
    pub lampe_disponible: bool,
    #[serde(default)]
    pub exposition: i32,
    #[serde(default)]
    pub exposition_min: i32,
    #[serde(default)]
    pub exposition_max: i32,
    #[serde(default)]
    pub exposition_pas: f32,
    #[serde(default)]
    pub mise_au_point: String,
}

/// STATUS envoyé par le téléphone.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Statut {
    #[serde(default)]
    pub batterie: Option<u32>,
    #[serde(default)]
    pub en_charge: Option<bool>,
    #[serde(default)]
    pub temperature: Option<f32>,
    /// Débit actuel de l'encodeur (bits par seconde), renvoyé aussi après un CONFIG.
    #[serde(default)]
    pub debit: Option<u32>,
    /// Caméra en cours et taille de l'image (changent après un changement de caméra).
    #[serde(default)]
    pub camera: Option<String>,
    #[serde(default)]
    pub largeur: Option<u32>,
    #[serde(default)]
    pub hauteur: Option<u32>,
    #[serde(default)]
    pub controles: Option<Controles>,
}

pub const DRAPEAU_CLE: u8 = 0b0000_0001;
pub const DRAPEAU_CONFIG: u8 = 0b0000_0010;

/// Contenu d'un message VIDEO : unités NAL H.264 au format Annex B.
#[derive(Debug, Clone)]
pub struct ImageVideo {
    pub drapeaux: u8,
    /// Horodatage de capture côté téléphone, en microsecondes.
    pub pts_us: u64,
    pub donnees: Vec<u8>,
}

impl ImageVideo {
    pub fn est_cle(&self) -> bool {
        self.drapeaux & DRAPEAU_CLE != 0
    }

    pub fn est_config(&self) -> bool {
        self.drapeaux & DRAPEAU_CONFIG != 0
    }

    pub fn decoder(contenu: &[u8]) -> io::Result<Self> {
        if contenu.len() < 9 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "message VIDEO trop court"));
        }
        Ok(Self {
            drapeaux: contenu[0],
            pts_us: u64::from_be_bytes(contenu[1..9].try_into().unwrap()),
            donnees: contenu[9..].to_vec(),
        })
    }

    pub fn encoder(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(9 + self.donnees.len());
        v.push(self.drapeaux);
        v.extend_from_slice(&self.pts_us.to_be_bytes());
        v.extend_from_slice(&self.donnees);
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aller_retour_message() {
        let img = ImageVideo { drapeaux: DRAPEAU_CLE, pts_us: 123_456, donnees: vec![0, 0, 0, 1, 0x65, 1, 2] };
        let m = Message::nouveau(TypeMessage::Video, img.encoder());
        let mut tampon = Vec::new();
        ecrire_message(&mut tampon, &m).unwrap();
        assert_eq!(tampon.len(), 5 + 9 + 7);
        let lu = lire_message(&mut tampon.as_slice()).unwrap();
        assert_eq!(lu.type_message(), Some(TypeMessage::Video));
        let img2 = ImageVideo::decoder(&lu.contenu).unwrap();
        assert!(img2.est_cle());
        assert_eq!(img2.pts_us, 123_456);
        assert_eq!(img2.donnees, img.donnees);
    }

    #[test]
    fn refuse_message_trop_grand() {
        let mut tampon = vec![0x10, 0xFF, 0xFF, 0xFF, 0xFF];
        tampon.extend_from_slice(&[0; 4]);
        assert!(lire_message(&mut tampon.as_slice()).is_err());
    }
}

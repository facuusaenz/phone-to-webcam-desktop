//! Cœur partagé de l'application desktop Phone to Webcam.
//!
//! - [`protocole`] : format des messages échangés avec le téléphone.
//! - [`connexion`] : client TCP qui reçoit le flux vidéo.
//! - [`decouverte`] : recherche des téléphones en Wi-Fi (mDNS).
//! - [`usb`] : redirection de port via adb pour la connexion USB Android.

pub mod connexion;
pub mod decouverte;
pub mod protocole;
pub mod usb;

/// Port TCP par défaut sur lequel l'application mobile écoute.
pub const PORT_PAR_DEFAUT: u16 = 47470;

/// Type de service mDNS annoncé par l'application mobile.
pub const SERVICE_MDNS: &str = "_phonetowebcam._tcp.local.";

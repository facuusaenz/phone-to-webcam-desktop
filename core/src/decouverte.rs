//! Découverte des téléphones en Wi-Fi via mDNS / Bonjour.

use std::net::IpAddr;
use std::time::{Duration, Instant};

use anyhow::Result;
use mdns_sd::{ServiceDaemon, ServiceEvent};

use crate::SERVICE_MDNS;

#[derive(Debug, Clone)]
pub struct TelephoneTrouve {
    pub nom: String,
    pub adresse: IpAddr,
    pub port: u16,
}

/// Écoute les annonces mDNS pendant `duree` et renvoie les téléphones trouvés.
pub fn chercher(duree: Duration) -> Result<Vec<TelephoneTrouve>> {
    let demon = ServiceDaemon::new()?;
    let recepteur = demon.browse(SERVICE_MDNS)?;
    let fin = Instant::now() + duree;
    let mut trouves: Vec<TelephoneTrouve> = Vec::new();
    while let Some(reste) = fin.checked_duration_since(Instant::now()) {
        match recepteur.recv_timeout(reste) {
            Ok(ServiceEvent::ServiceResolved(info)) => {
                let nom = info
                    .get_property_val_str("nom")
                    .map(str::to_string)
                    .unwrap_or_else(|| mdns_sd::instance_name_unescaped(info.get_fullname()));
                // On privilégie IPv4, plus simple à afficher et à saisir.
                let mut adresses: Vec<IpAddr> =
                    info.get_addresses_v4().into_iter().map(IpAddr::V4).collect();
                adresses.sort();
                if let Some(adresse) = adresses.first().copied()
                    && !trouves.iter().any(|t| t.adresse == adresse && t.port == info.get_port()) {
                        trouves.push(TelephoneTrouve { nom, adresse, port: info.get_port() });
                    }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let _ = demon.shutdown();
    Ok(trouves)
}

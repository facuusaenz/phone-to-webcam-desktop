//! Connexion USB Android : on redirige un port local du PC vers le port du
//! téléphone avec `adb forward`, puis on se connecte à 127.0.0.1 comme en Wi-Fi.

use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context, Result, bail};

/// Cherche l'exécutable adb : variable ADB, puis SDK Android, puis PATH.
pub fn trouver_adb() -> PathBuf {
    if let Some(p) = std::env::var_os("ADB") {
        return PathBuf::from(p);
    }
    let exe = if cfg!(windows) { "adb.exe" } else { "adb" };
    let mut candidats = Vec::new();
    for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(sdk) = std::env::var_os(var) {
            candidats.push(PathBuf::from(sdk).join("platform-tools").join(exe));
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        // Emplacement par défaut du SDK installé par Android Studio sous Windows.
        candidats.push(PathBuf::from(local).join("Android").join("Sdk").join("platform-tools").join(exe));
    }
    // À côté de notre exécutable (adb embarqué, prévu en phase 2).
    if let Ok(moi) = std::env::current_exe()
        && let Some(dossier) = moi.parent() {
            candidats.push(dossier.join(exe));
        }
    candidats.into_iter().find(|p| p.is_file()).unwrap_or_else(|| PathBuf::from(exe))
}

/// Liste les numéros de série des téléphones branchés et autorisés.
pub fn lister_appareils() -> Result<Vec<String>> {
    let adb = trouver_adb();
    let sortie = Command::new(&adb)
        .arg("devices")
        .output()
        .with_context(|| format!("impossible de lancer {}", adb.display()))?;
    let texte = String::from_utf8_lossy(&sortie.stdout);
    Ok(texte
        .lines()
        .skip(1)
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            match (it.next(), it.next()) {
                (Some(serie), Some("device")) => Some(serie.to_string()),
                _ => None,
            }
        })
        .collect())
}

/// Redirige `tcp:port_local` du PC vers `tcp:port_telephone` du téléphone.
/// Si `serie` vaut `None`, adb choisit l'unique téléphone branché.
pub fn rediriger_port(serie: Option<&str>, port_local: u16, port_telephone: u16) -> Result<()> {
    let adb = trouver_adb();
    let mut cmd = Command::new(&adb);
    if let Some(s) = serie {
        cmd.args(["-s", s]);
    }
    cmd.args(["forward", &format!("tcp:{port_local}"), &format!("tcp:{port_telephone}")]);
    let sortie = cmd
        .output()
        .with_context(|| format!("impossible de lancer {} (adb est-il installé ?)", adb.display()))?;
    if !sortie.status.success() {
        bail!(
            "adb forward a échoué : {}",
            String::from_utf8_lossy(&sortie.stderr).trim()
        );
    }
    Ok(())
}

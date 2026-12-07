//! Connexion USB Android : on redirige un port local du PC vers le port du
//! téléphone avec `adb forward`, puis on se connecte à 127.0.0.1 comme en Wi-Fi.
//!
//! L'application PC Windows embarque `adb.exe` à côté de son exécutable : rien à
//! installer. Sinon adb est cherché dans le SDK Android puis dans le PATH.

use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context, Result, bail};

const EXE: &str = if cfg!(windows) { "adb.exe" } else { "adb" };

/// Cherche l'exécutable adb, dans cet ordre : variable `ADB`, adb embarqué à côté
/// de notre exécutable, SDK Android (`ANDROID_HOME`, `ANDROID_SDK_ROOT`, dossier
/// par défaut d'Android Studio sous Windows), puis le PATH.
pub fn trouver_adb() -> PathBuf {
    if let Some(p) = std::env::var_os("ADB") {
        return PathBuf::from(p);
    }
    let mut candidats = Vec::new();
    if let Ok(moi) = std::env::current_exe()
        && let Some(dossier) = moi.parent()
    {
        candidats.push(dossier.join(EXE));
    }
    for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(sdk) = std::env::var_os(var) {
            candidats.push(PathBuf::from(sdk).join("platform-tools").join(EXE));
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        candidats.push(PathBuf::from(local).join("Android").join("Sdk").join("platform-tools").join(EXE));
    }
    candidats.into_iter().find(|p| p.is_file()).unwrap_or_else(|| PathBuf::from(EXE))
}

/// Prépare une commande adb. Sous Windows, aucune fenêtre console ne s'ouvre
/// (l'application PC interroge adb toutes les deux secondes).
fn adb() -> Command {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut cmd = Command::new(trouver_adb());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn lancer(cmd: &mut Command) -> Result<std::process::Output> {
    cmd.output().with_context(|| {
        format!("impossible de lancer {} (adb est-il installé ?)", trouver_adb().display())
    })
}

/// État d'un téléphone vu par adb.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EtatUsb {
    /// Prêt : on peut se connecter.
    Pret,
    /// Le téléphone attend que l'utilisateur autorise ce PC (fenêtre sur le téléphone).
    NonAutorise,
    /// Branché mais adb ne lui parle pas (câble, mode de connexion USB...).
    HorsLigne,
    /// Autre état renvoyé par adb (recovery, sideload...).
    Autre(String),
}

/// Téléphone Android branché en USB.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppareilUsb {
    pub serie: String,
    pub etat: EtatUsb,
    /// Modèle lisible (« Pixel 7 »), quand adb le donne.
    pub modele: Option<String>,
}

/// Liste tous les téléphones vus par adb, autorisés ou non.
pub fn lister_appareils_detail() -> Result<Vec<AppareilUsb>> {
    let sortie = lancer(adb().args(["devices", "-l"]))?;
    Ok(analyser_devices(&String::from_utf8_lossy(&sortie.stdout)))
}

/// Numéros de série des téléphones prêts.
pub fn lister_appareils() -> Result<Vec<String>> {
    Ok(lister_appareils_detail()?
        .into_iter()
        .filter(|a| a.etat == EtatUsb::Pret)
        .map(|a| a.serie)
        .collect())
}

/// Lit la sortie de `adb devices -l`.
fn analyser_devices(texte: &str) -> Vec<AppareilUsb> {
    texte
        .lines()
        .filter(|l| !l.starts_with("List of devices") && !l.starts_with('*'))
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let serie = it.next()?.to_string();
            let etat = match it.next()? {
                "device" => EtatUsb::Pret,
                "unauthorized" => EtatUsb::NonAutorise,
                "offline" => EtatUsb::HorsLigne,
                autre => EtatUsb::Autre(autre.to_string()),
            };
            let modele = it
                .find_map(|champ| champ.strip_prefix("model:"))
                .map(|m| m.replace('_', " "));
            Some(AppareilUsb { serie, etat, modele })
        })
        .collect()
}

/// Redirige `tcp:port_local` du PC vers `tcp:port_telephone` du téléphone.
/// Si `serie` vaut `None`, adb choisit l'unique téléphone branché.
pub fn rediriger_port(serie: Option<&str>, port_local: u16, port_telephone: u16) -> Result<()> {
    let mut cmd = adb();
    if let Some(s) = serie {
        cmd.args(["-s", s]);
    }
    cmd.args(["forward", &format!("tcp:{port_local}"), &format!("tcp:{port_telephone}")]);
    let sortie = lancer(&mut cmd)?;
    if !sortie.status.success() {
        bail!("adb forward a échoué : {}", String::from_utf8_lossy(&sortie.stderr).trim());
    }
    Ok(())
}

/// Retire la redirection créée par [`rediriger_port`]. Les erreurs sont ignorées
/// (téléphone débranché entre-temps).
pub fn retirer_redirection(serie: Option<&str>, port_local: u16) {
    let mut cmd = adb();
    if let Some(s) = serie {
        cmd.args(["-s", s]);
    }
    cmd.args(["forward", "--remove", &format!("tcp:{port_local}")]);
    let _ = cmd.output();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_la_liste_des_appareils() {
        let sortie = "* daemon not running; starting now at tcp:5037\n\
* daemon started successfully\n\
List of devices attached\n\
R58M12ABC              device usb:1-1 product:a51 model:SM_A515F device:a51 transport_id:1\n\
emulator-5554          unauthorized transport_id:2\n\
0123456789             offline\n\
\n";
        let a = analyser_devices(sortie);
        assert_eq!(a.len(), 3);
        assert_eq!(a[0].serie, "R58M12ABC");
        assert_eq!(a[0].etat, EtatUsb::Pret);
        assert_eq!(a[0].modele.as_deref(), Some("SM A515F"));
        assert_eq!(a[1].etat, EtatUsb::NonAutorise);
        assert_eq!(a[1].modele, None);
        assert_eq!(a[2].etat, EtatUsb::HorsLigne);
    }
}

# Phone to Webcam Desktop

Application PC de Phone to Webcam : elle reçoit la vidéo de la caméra du téléphone (application
[phone-to-webcam-mobile](https://github.com/facuusaenz/phone-to-webcam-mobile)) en Wi-Fi ou en USB.

> État : **phase 1**. Le récepteur affiche la vidéo dans une fenêtre et, sous Windows 11, l'expose
> comme webcam « Phone to Webcam » à Zoom, Teams, Discord, OBS, Caméra Windows...
> L'interface Flutter desktop arrive ensuite.

## Contenu

| Dossier           | Rôle                                                                 |
|-------------------|----------------------------------------------------------------------|
| `core/`           | Cœur Rust partagé : protocole, connexion TCP, découverte mDNS, USB via adb |
| `recepteur/`      | `ptw-recepteur` : récepteur simple avec fenêtre d'aperçu        |
| `camera-virtuelle/` | `ptw_camera.dll` : webcam virtuelle Windows 11 (source Media Foundation) |
| `image-partagee/` | Mémoire partagée entre le récepteur et la webcam virtuelle           |
| `faux-telephone/` | Simule le téléphone avec une mire animée, pour tester sans téléphone |
| `scripts/`        | Installation et désinstallation de la webcam virtuelle               |
| `docs/`           | [Protocole](docs/protocole.md), [webcam virtuelle](docs/webcam-virtuelle.md) |

## Compiler

Prérequis : [Rust](https://rustup.rs) stable. Sous Windows, la chaîne MSVC (Visual Studio Build Tools,
charge de travail « Développement Desktop en C++ ») est nécessaire pour compiler le décodeur OpenH264.

```sh
cargo build --release
cargo test
```

Les exécutables sont dans `target/release/`.

## Utiliser

Sur le téléphone, ouvre Phone to Webcam et appuie sur **Démarrer**. Puis sur le PC :

```sh
# Wi-Fi, en cherchant le téléphone automatiquement (mDNS)
ptw-recepteur --chercher

# Wi-Fi, avec l'adresse affichée sur le téléphone
ptw-recepteur --ip 192.168.1.42

# USB (Android) : débogage USB activé et adb installé
ptw-recepteur --usb

# Enregistrer aussi le flux brut (lisible par VLC)
ptw-recepteur --ip 192.168.1.42 --enregistrer essai.h264
```

Le titre de la fenêtre affiche la résolution, les images par seconde, le débit et la latence réseau.
Échap ou la croix ferme la fenêtre. Si la connexion tombe, le récepteur se reconnecte seul.

`adb` est cherché dans la variable `ADB`, puis dans `ANDROID_HOME` / `ANDROID_SDK_ROOT`,
puis dans `%LOCALAPPDATA%\Android\Sdk\platform-tools`, puis à côté de l'exécutable, puis dans le `PATH`.

## Webcam virtuelle (Windows 11)

Installation, une seule fois, dans un PowerShell **ouvert en administrateur**, à la racine du dépôt :

```powershell
cargo build --release
powershell -ExecutionPolicy Bypass -File scripts\installer-webcam.ps1
```

Le script copie `ptw_camera.dll` dans `C:\Program Files\Phone to Webcam` et l'enregistre.
Relance-le après chaque modification de la webcam virtuelle.

Ensuite, lance simplement `ptw-recepteur` (sans droits administrateur) : il crée la webcam
« Phone to Webcam », qui existe tant qu'il tourne. Choisis-la dans Zoom, Teams, Discord,
OBS ou l'application Caméra. Sans image du téléphone, elle affiche une silhouette de téléphone.

- `--sans-fenetre` : pas d'aperçu, seulement la webcam.
- `--sans-webcam` : aperçu seulement.
- Désinstaller : `scripts\desinstaller-webcam.ps1` en administrateur.

En cas de souci, voir [docs/webcam-virtuelle.md](docs/webcam-virtuelle.md#dépannage).

### Si l'image est lente ou saccadée

- Lance toujours le récepteur compilé en `--release` (`cargo run --release -p ptw-recepteur -- ...`).
- Si le PC prend plus de 200 ms de retard, le récepteur saute les vieilles images et repart
  de la dernière image clé. Le nombre d'images sautées s'affiche dans la console.
- En Wi-Fi, préfère la bande 5 GHz (le PC et le téléphone sur le même réseau 5 GHz) et baisse
  la qualité dans l'application mobile si le débit affiché dans le titre reste sous le débit demandé.
- Le câble USB (`--usb`) reste le plus stable.

### Tester sans téléphone

```sh
cargo run --release -p faux-telephone
cargo run --release -p ptw-recepteur -- --ip 127.0.0.1
```

## Suite prévue

1. Interface Flutter desktop reliée au cœur par `flutter_rust_bridge` (liste des téléphones, aperçu, réglages).
2. Décodage matériel (Media Foundation) à la place d'OpenH264, adb embarqué pour l'USB.
3. Webcam virtuelle sous Windows 10 (filtre DirectShow), macOS et Linux.

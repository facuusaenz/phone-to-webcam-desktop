# Phone to Webcam Desktop

Application PC de Phone to Webcam : elle reçoit la vidéo de la caméra du téléphone (application
[phone-to-webcam-mobile](https://github.com/facuusaenz/phone-to-webcam-mobile)) en Wi-Fi ou en USB.

> État : **phase 2** (USB Android sans installation, réglages depuis le PC). L'application PC
> (Flutter) trouve le téléphone, affiche la vidéo et, sous Windows, l'expose comme webcam « Phone to Webcam »
> à Zoom, Teams, Discord, OBS, Caméra Windows... Le récepteur en ligne de commande `ptw-recepteur` fait la même chose sans interface.

## Contenu

| Dossier           | Rôle                                                                 |
|-------------------|----------------------------------------------------------------------|
| `core/`           | Cœur Rust partagé : protocole, connexion TCP, découverte mDNS, USB via adb |
| `app/`            | Application PC Flutter (Windows, macOS, Linux), reliée au moteur par `flutter_rust_bridge` |
| `moteur/`         | Moteur de réception : connexion, reconnexion, décodage, aperçu, webcam virtuelle |
| `recepteur/`      | `ptw-recepteur` : récepteur en ligne de commande avec fenêtre d'aperçu |
| `camera-virtuelle/` | `ptw_camera.dll` : webcam virtuelle Windows 11 (source Media Foundation) |
| `camera-directshow/` | `ptw_camera_dshow.dll` : webcam virtuelle Windows 10 (filtre DirectShow, 64 et 32 bits) |
| `image-partagee/` | Mémoire partagée entre le récepteur et la webcam virtuelle           |
| `faux-telephone/` | Simule le téléphone avec une mire animée, pour tester sans téléphone |
| `scripts/`        | Installation et désinstallation de la webcam virtuelle (Windows, Linux) |
| `docs/`           | [Protocole](docs/protocole.md), [webcam virtuelle](docs/webcam-virtuelle.md) |

## Compiler

Prérequis : [Rust](https://rustup.rs) stable. Sous Windows, la chaîne MSVC (Visual Studio Build Tools,
charge de travail « Développement Desktop en C++ ») est nécessaire pour compiler le décodeur OpenH264.

```sh
cargo build --release
cargo test
```

Les exécutables sont dans `target/release/`.

## Application PC (Flutter)

Prérequis en plus de Rust : [Flutter](https://docs.flutter.dev/get-started/install) stable
récent (Dart 3.14 ou plus). Sous Windows, Visual Studio 2022 avec « Développement Desktop en C++ ».

```sh
cd app
flutter run -d windows        # ou : flutter build windows --release
```

Le crate Rust de l'application (`app/rust`) est compilé automatiquement par Flutter. L'exécutable
publié est `app/build/windows/x64/runner/Release/phone-to-webcam.exe`, avec ses DLL à côté.

**adb embarqué** : au premier build Windows, les platform-tools Android de Google sont téléchargés
et `adb.exe` (avec `AdbWinApi.dll` et `AdbWinUsbApi.dll`) est copié à côté de l'exécutable. L'USB
marche donc sans installer les outils Android ; il reste à activer le débogage USB sur le téléphone.
Options CMake : `-DPTW_EMBARQUER_ADB=OFF` pour ne pas l'embarquer, `-DPTW_PLATFORM_TOOLS=<dossier>`
pour utiliser un dossier platform-tools déjà présent.

À l'ouverture, l'application démarre la webcam virtuelle (si elle est installée, voir
plus bas) et cherche les téléphones en Wi-Fi et en USB. Choisis **Wi-Fi** ou **USB** en haut de la
liste (l'application passe d'elle-même en USB quand un téléphone est branché), clique sur un
téléphone, ou tape l'adresse IP affichée sur le téléphone puis « Se connecter ».

Sous la vidéo, les commandes rapides changent de caméra sans arrêter la diffusion (c'est aussi
possible depuis le téléphone), tournent l'image, activent le miroir et la lampe. **Vidéo seule**
(F11, Échap pour revenir) masque les réglages. Le panneau de gauche règle le zoom, l'exposition,
la mise au point et la **Qualité** : le débit est envoyé au téléphone sans couper la vidéo.
La rotation et le miroir sont appliqués par le PC à la webcam et à l'aperçu.
Mode de connexion, adresse IP, qualité, rotation et miroir sont gardés d'un lancement à l'autre
(sous Windows, dans `%APPDATA%\Phone to Webcam\preferences.json`).
Si la connexion tombe, l'application se reconnecte seule.

Tests : `flutter test` (interface, avec un faux moteur) et `flutter test integration_test -d windows`
(démarrage avec le vrai moteur).

Après une modification de `app/rust/src/api/`, régénérer le pont Dart :

```sh
cargo install flutter_rust_bridge_codegen --version 2.13.0
cd app && flutter_rust_bridge_codegen generate
```

## Récepteur en ligne de commande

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

# Débit demandé au téléphone (kbit/s), téléphone posé en portrait, effet miroir
ptw-recepteur --usb --debit 8000 --rotation 90 --miroir

# Caméra avant (dans la fenêtre : C change de caméra, + et - zooment, L allume la lampe)
ptw-recepteur --usb --camera avant
```

Le titre de la fenêtre affiche la résolution, les images par seconde, le débit et la latence réseau.
Échap ou la croix ferme la fenêtre. Si la connexion tombe, le récepteur se reconnecte seul.

`adb` est cherché dans la variable `ADB`, puis à côté de l'exécutable, puis dans
`ANDROID_HOME` / `ANDROID_SDK_ROOT`, puis dans `%LOCALAPPDATA%\Android\Sdk\platform-tools`, puis dans le `PATH`.

## Webcam virtuelle (Windows)

Installation, une seule fois, dans un PowerShell **ouvert en administrateur**, à la racine du dépôt :

```powershell
cargo build --release
# Windows 10 seulement, pour les applications 32 bits :
rustup target add i686-pc-windows-msvc
cargo build --release -p ptw_camera_dshow --target i686-pc-windows-msvc

powershell -ExecutionPolicy Bypass -File scripts\installer-webcam.ps1
```

Le script copie dans `C:\Program Files\Phone to Webcam` la webcam qui convient à ta version de
Windows (`ptw_camera.dll` pour Windows 11, `ptw_camera_dshow.dll` pour Windows 10) et l'enregistre.
Relance-le après chaque modification de la webcam virtuelle.

Ensuite, lance simplement `ptw-recepteur` (sans droits administrateur), puis choisis
« Phone to Webcam » dans Zoom, Teams, Discord, OBS ou un navigateur. Sous Windows 11, la webcam
existe tant que le récepteur tourne. Sous Windows 10, elle reste dans la liste, et l'application
Caméra de Windows ne la voit pas (elle ignore les webcams DirectShow). Sans image du téléphone, elle affiche une silhouette de téléphone.

- `--sans-fenetre` : pas d'aperçu, seulement la webcam.
- `--sans-webcam` : aperçu seulement.
- Désinstaller : `scripts\desinstaller-webcam.ps1` en administrateur.

En cas de souci, voir [docs/webcam-virtuelle.md](docs/webcam-virtuelle.md#dépannage).

## Webcam virtuelle (Linux)

Sous Linux, la webcam passe par le module noyau **v4l2loopback**. Installation, une fois :

```sh
sudo sh scripts/installer-webcam-linux.sh
```

Le script installe le paquet de la distribution (Debian/Ubuntu, Fedora avec RPM Fusion,
Arch, openSUSE) et crée `/dev/video10` nommé « Phone to Webcam », recréé à chaque démarrage.
Ensuite l'application PC (ou `ptw-recepteur`) y envoie les images en 1280x720 ; Zoom, Teams,
Chrome, Firefox, OBS la voient dès que la vidéo arrive. Pour l'enlever :
`sudo sh scripts/desinstaller-webcam-linux.sh`. La variable `PTW_V4L2=/dev/videoN` force un
autre périphérique.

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

## Performances

La carte graphique décode la vidéo (Windows), y compris une puce intégrée au processeur. Sans carte
capable, ou si elle échoue en route, l'application passe seule au décodage par le processeur (OpenH264).
Pour comparer : `ptw-recepteur --decodage-logiciel`.

Le moteur tourne en priorité basse et ne prépare que les images regardées : rien pour l'aperçu quand
la fenêtre est réduite, rien pour la webcam quand aucune application ne l'utilise.

## Suite prévue

1. Webcam virtuelle sous macOS.

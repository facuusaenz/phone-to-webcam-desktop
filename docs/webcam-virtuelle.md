# Webcam virtuelle Windows

## Fonctionnement (Windows 11)

```
téléphone ──H.264──▶ ptw-recepteur ──NV12──▶ mémoire partagée ──▶ ptw_camera.dll ──▶ Zoom, Teams...
                     (décode)                Global\PhoneToWebcamImage   (Frame Server)
```

1. `ptw-recepteur` appelle `MFCreateVirtualCamera` (Windows 11, build 22000 ou plus) avec l'identifiant
   COM de `ptw_camera.dll`. La webcam « Phone to Webcam » existe tant que le récepteur tourne
   (durée de vie « session », accès « utilisateur courant »).
2. Quand une application ouvre la webcam, le service **Frame Server** de Windows charge
   `ptw_camera.dll` (compte LocalService, session 0). La DLL crée la mémoire partagée
   `Global\PhoneToWebcamImage`, ouverte à tous en lecture et écriture.
3. Le récepteur ouvre cette mémoire et y écrit chaque image décodée, convertie en NV12.
   La disposition est décrite dans `image-partagee/src/lib.rs` ; un verrou de séquence évite
   de lire une image à moitié écrite.
4. À chaque demande d'image, la DLL copie la dernière image, la met à la taille demandée
   par l'application (1280x720 par défaut, 1920x1080 ou 640x480) en gardant les proportions,
   et la renvoie. Sans image récente (plus de 2 secondes), elle affiche une mire d'attente.

La DLL est écrite en Rust avec le crate `windows`. Sa structure reprend l'exemple
[VCamSample](https://github.com/smourier/VCamSample) de Simon Mourier (licence MIT) :
activateur (`IMFActivate`), source (`IMFMediaSourceEx`, `IMFSampleAllocatorControl`, `IKsControl`)
et flux (`IMFMediaStream2`).

## Windows 10 : DirectShow

```
téléphone ──H.264──▶ ptw-recepteur ──NV12──▶ mémoire partagée ──▶ ptw_camera_dshow.dll
                     (décode)                Local\PhoneToWebcamImage   (dans Zoom, OBS, Chrome...)
```

Windows 10 n'a pas `MFCreateVirtualCamera`. La webcam y est un filtre source DirectShow, inscrit dans
la liste des caméras. Les différences avec Windows 11 :

- Chaque application charge la DLL dans son propre processus, d'où une version 64 bits et une
  version 32 bits. Plusieurs applications peuvent utiliser la webcam en même temps.
- La mémoire partagée est limitée à la session de l'utilisateur (`Local\`), car une application
  ordinaire n'a pas le droit de créer un objet global. Le récepteur essaie les deux noms.
- La webcam reste dans la liste quand le récepteur est fermé, et montre alors la mire d'attente.
- Les applications qui n'utilisent que Media Foundation, comme Caméra de Windows, ne la voient pas.

Formats proposés : NV12, YUY2 et I420, en 1280x720, 1920x1080 et 640x480, jusqu'à 30 i/s.

Pour l'essayer sous Windows 11 : `installer-webcam.ps1 -DirectShow`, puis lance le récepteur ou
l'application avec la variable d'environnement `PTW_DIRECTSHOW=1`. Sans droits administrateur, pour
l'utilisateur actuel seulement : `regsvr32 /n /i:user ptw_camera_dshow.dll` (`regsvr32 /n /u /i:user`
pour la retirer).

## Pourquoi « C:\Program Files » ?

Le Frame Server tourne sous le compte LocalService, qui ne peut pas lire ton dossier utilisateur.
La DLL doit donc être enregistrée depuis un dossier lisible par tous : c'est ce que fait
`scripts/installer-webcam.ps1`. L'enregistrement se fait dans `HKEY_LOCAL_MACHINE`, d'où les
droits administrateur.

## Dépannage

- **« Webcam virtuelle indisponible »** au lancement du récepteur : la DLL n'est pas installée
  (lance `scripts\installer-webcam.ps1` en administrateur).
- **La webcam n'apparaît pas** dans une application : vérifie que le récepteur tourne, puis
  redémarre l'application (certaines ne relisent la liste des caméras qu'au démarrage).
- **Mire d'attente au lieu de l'image** : le récepteur n'a pas encore reçu d'image du téléphone,
  ou n'a pas pu ouvrir la mémoire partagée. La console affiche « Webcam virtuelle utilisée par une
  application » quand la liaison est faite.
- **Journal de la DLL** : lance [DebugView](https://learn.microsoft.com/sysinternals/downloads/debugview)
  en administrateur, active *Capture Global Win32*, et filtre sur `[Phone to Webcam]`.
- **Après une mise à jour de la DLL**, si l'ancienne version reste chargée : relance
  `installer-webcam.ps1`, ou redémarre le service « Windows Camera Frame Server » (ou le PC).

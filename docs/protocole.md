# Protocole Phone to Webcam, version 1

Le téléphone est le **serveur** : il écoute sur le port TCP **47470**. Le PC est le **client**.

- En Wi-Fi, le PC se connecte à l'adresse IP du téléphone.
- En USB (Android), le PC exécute `adb forward tcp:47470 tcp:47470` puis se connecte à `127.0.0.1:47470`.
  Le protocole est donc identique dans les deux cas.

Le téléphone s'annonce en mDNS / Bonjour avec le type de service `_phonetowebcam._tcp`
et les attributs TXT `nom` (fabricant et modèle) et `proto` (version du protocole).

## Format des messages

Tous les messages, dans les deux sens, ont la même forme :

| Champ    | Taille        | Description                                   |
|----------|---------------|-----------------------------------------------|
| type     | 1 octet       | Type du message (tableau ci-dessous)           |
| longueur | 4 octets      | Taille du contenu, entier non signé gros-boutiste |
| contenu  | longueur      | Dépend du type                                 |

Un message de plus de 16 Mio est refusé. Un type inconnu est ignoré, pour rester
compatible avec les versions futures.

| Code | Nom      | Sens             | Contenu                                                   | État      |
|------|----------|------------------|-----------------------------------------------------------|-----------|
| 0x01 | HELLO    | les deux         | JSON (voir plus bas)                                      | fait      |
| 0x02 | PAIR     | les deux         | code d'appairage                                          | à venir   |
| 0x03 | CONFIG   | PC → téléphone   | JSON : `debit`, `camera` (faits) ; résolution, i/s (à venir) | en partie |
| 0x10 | VIDEO    | téléphone → PC   | drapeaux (1 octet) + horodatage µs (8 octets) + H.264 Annex B | fait  |
| 0x20 | CONTROL  | PC → téléphone   | JSON : `zoom`, `lampe`, `exposition`, `mise_au_point`     | fait      |
| 0x21 | STATUS   | téléphone → PC   | JSON : `batterie`, `en_charge`, `temperature`, `debit`, `camera`, `largeur`, `hauteur`, `controles` | fait |
| 0x22 | KEYFRAME | PC → téléphone   | vide : demande une image clé                              | fait      |
| 0x30 | PING     | PC → téléphone   | horodatage du PC en µs (u64 gros-boutiste)                | fait      |
| 0x31 | PONG     | téléphone → PC   | copie exacte du contenu du PING                           | fait      |
| 0x40 | AUDIO    | téléphone → PC   | paquets Opus                                              | phase 6   |

## Déroulement d'une connexion

1. Le PC se connecte et envoie `HELLO` : `{"proto": 1, "client": "ptw-recepteur"}`.
2. Le téléphone ouvre la caméra et répond `HELLO` :
   ```json
   {"proto": 1, "appareil": "Google Pixel 7", "systeme": "Android 15",
    "camera": "arriere", "largeur": 1280, "hauteur": 720, "ips": 30,
    "debit": 4000000, "cameras": ["arriere", "avant"]}
   ```
   `largeur` et `hauteur` sont la taille réellement utilisée, qui peut différer de la demande.
3. Le téléphone envoie un message `VIDEO` par image encodée :
   - drapeau `0x02` (config) : SPS et PPS, envoyés une fois au démarrage de l'encodeur ;
   - drapeau `0x01` (image clé) : SPS + PPS + image IDR, pour qu'un décodeur puisse démarrer à tout moment ;
   - drapeau `0x00` : image ordinaire.
4. Le PC envoie un `PING` par seconde pour mesurer la latence réseau, et un `KEYFRAME`
   au démarrage ou après une erreur de décodage.
5. Le téléphone envoie un `STATUS` toutes les 10 secondes.

## Réglages pendant la diffusion (CONFIG)

Le PC peut changer le débit sans couper la vidéo :

```json
{"debit": 8000000}
```

Le téléphone borne la valeur entre 250 kbit/s et 20 Mbit/s, l'applique à l'encodeur
(`MediaCodec.PARAMETER_KEY_VIDEO_BITRATE` sur Android) et répond tout de suite par un
`STATUS` contenant `debit`, le débit réellement appliqué. Les champs absents ne changent
pas. Le PC renvoie son choix à chaque reconnexion.

Il peut aussi changer de caméra sans couper la connexion :

```json
{"camera": "avant"}
```

Le téléphone arrête la capture, ouvre l'autre caméra (environ une demi-seconde sans image)
et redémarre l'encodeur, qui envoie de nouveau SPS/PPS et une image clé. Il envoie ensuite
un `STATUS` avec `camera`, `largeur` et `hauteur`. Le même changement peut être fait depuis
l'application du téléphone pendant la diffusion.

La rotation et le miroir sont faits côté PC, après le décodage : ils ne passent pas par
le protocole.

## Contrôles de la caméra (CONTROL)

Le `HELLO` du téléphone contient `controles`, l'état et les possibilités de la caméra :

```json
{"zoom": 1.0, "zoom_max": 8.0, "lampe": false, "lampe_disponible": true,
 "exposition": 0, "exposition_min": -12, "exposition_max": 12, "exposition_pas": 0.1667,
 "mise_au_point": "continue"}
```

Le PC envoie un `CONTROL` avec les seuls champs à changer, par exemple
`{"zoom": 2.5, "lampe": true}`. `exposition` est un nombre de pas de `exposition_pas` EV ;
`mise_au_point` vaut `continue` (automatique) ou `fixe` (la netteté ne bouge plus). Le
téléphone borne les valeurs, les applique (Camera2 : `CONTROL_ZOOM_RATIO`, `FLASH_MODE_TORCH`,
`CONTROL_AE_EXPOSURE_COMPENSATION`, `CONTROL_AF_MODE`) puis répond par un `STATUS` avec
`controles`. Après un changement de caméra, les contrôles repartent de leurs valeurs par défaut.

## Gestion du retard

- Le téléphone place les images dans une file d'environ une seconde. Si elle déborde
  (réseau trop lent), il la vide, demande une image clé à l'encodeur et jette les images
  jusqu'à cette image clé.
- Le PC décode toutes les images reçues (nécessaire en H.264) mais n'affiche que la plus récente.

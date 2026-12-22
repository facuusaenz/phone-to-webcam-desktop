import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../preferences.dart';
import '../service.dart';
import 'panneau.dart';
import 'scene.dart';

/// Écran unique de l'application PC : téléphone et réglages à gauche, vidéo à droite.
class EcranPrincipal extends StatefulWidget {
  const EcranPrincipal({super.key, required this.service, this.preferences});

  final ServicePc service;
  final Preferences? preferences;

  @override
  State<EcranPrincipal> createState() => _EcranPrincipalState();
}

enum _Etat { deconnecte, connexion, connecte }

enum _Mode { wifi, usb }

class _EcranPrincipalState extends State<EcranPrincipal> {
  ServicePc get _service => widget.service;
  late final Preferences _preferences = widget.preferences ?? Preferences();

  EtatWebcam? _webcam;
  bool _webcamUtilisee = false;

  List<TelephoneWifi> _wifi = const [];
  bool _rechercheWifi = false;
  _Mode _mode = _Mode.wifi;
  bool _modeChoisi = false;
  List<TelephoneUsb> _usb = const [];
  bool _rechercheUsb = false;
  String? _erreurUsb;
  Timer? _minuteurUsb;

  late final _ip = TextEditingController(text: _preferences.ip);
  late final _port = TextEditingController(text: '${_preferences.port ?? _service.portParDefaut}');

  _Etat _etat = _Etat.deconnecte;
  String _cible = '';
  String _appareil = '';
  String? _message;
  EvenementUi? _stats;
  int? _batterie;

  /// Débit choisi sur le PC en kbit/s, 0 = celui du téléphone.
  late int _debitChoisi = _preferences.debitKbps;

  /// Débit annoncé ou appliqué par le téléphone.
  int? _debitTelephone;
  late int _rotation = _preferences.rotation;
  late bool _miroir = _preferences.miroir;

  /// Panneau de gauche masqué : la vidéo prend toute la fenêtre.
  bool _videoSeule = false;

  /// Caméra du téléphone : "arriere", "avant", ou vide si inconnue.
  String _camera = '';
  /// Contrôles de la caméra annoncés par le téléphone (null : pas encore connus).
  ControlesUi? _controles;
  StreamSubscription<EvenementUi>? _abonnement;

  Timer? _minuteurApercu;
  BigInt _numeroApercu = BigInt.zero;
  bool _decodageApercu = false;

  /// Hors de setState : seule la vidéo est redessinée à chaque image, pas tout l'écran.
  final _image = ValueNotifier<ui.Image?>(null);

  @override
  void initState() {
    super.initState();
    _service.demarrerWebcam().then((w) {
      if (mounted) setState(() => _webcam = w);
    });
    if (_debitChoisi > 0) _service.changerDebit(_debitChoisi);
    if (_rotation != 0 || _miroir) _service.orienter(_rotation, _miroir);
    if (_preferences.usb ?? false) _mode = _Mode.usb;
    _chercherWifi();
    _chercherUsb();
    // Les téléphones branchés apparaissent seuls : adb est interrogé toutes les 2 s.
    _minuteurUsb = Timer.periodic(const Duration(seconds: 2), (_) {
      if (_etat == _Etat.deconnecte && !_rechercheUsb && !_fenetreCachee) _chercherUsb(silencieux: true);
    });
    _minuteurApercu = Timer.periodic(const Duration(milliseconds: 33), (_) => _lireApercu());
  }

  @override
  void dispose() {
    _minuteurApercu?.cancel();
    _minuteurUsb?.cancel();
    _abonnement?.cancel();
    _service.deconnecter();
    _image.value?.dispose();
    _image.dispose();
    _ip.dispose();
    _port.dispose();
    super.dispose();
  }

  Future<void> _chercherWifi() async {
    setState(() => _rechercheWifi = true);
    try {
      final t = await _service.chercherTelephones(const Duration(seconds: 3));
      if (mounted) setState(() => _wifi = t);
    } catch (_) {
      // Recherche impossible (pare-feu, pas de réseau) : la saisie d'IP reste possible.
    } finally {
      if (mounted) setState(() => _rechercheWifi = false);
    }
  }

  Future<void> _chercherUsb({bool silencieux = false}) async {
    _rechercheUsb = true;
    if (!silencieux) setState(() {});
    try {
      final u = await _service.telephonesUsb();
      if (!mounted) return;
      setState(() {
        _usb = u;
        _erreurUsb = null;
        // Un téléphone branché avant que l'utilisateur ait choisi : on passe en USB.
        if (!_modeChoisi && u.isNotEmpty) _mode = _Mode.usb;
      });
    } catch (e) {
      if (mounted) {
        setState(
          () => _erreurUsb =
              'adb introuvable. Il est livré avec l\'application : '
              'réinstalle-la, ou installe les outils Android (platform-tools).',
        );
      }
    } finally {
      _rechercheUsb = false;
      if (mounted && !silencieux) setState(() {});
    }
  }

  void _connecter(DestinationUi destination, String cible) {
    _abonnement?.cancel();
    setState(() {
      _etat = _Etat.connexion;
      _cible = cible;
      _message = null;
      _stats = null;
      _batterie = null;
      _controles = null;
      _camera = '';
      // Le moteur recommence à compter ses images à chaque connexion.
      _numeroApercu = BigInt.zero;
    });
    _preferences.usb = destination.usb;
    _preferences.enregistrer();
    _abonnement = _service
        .connecter(destination)
        .listen(
          _surEvenement,
          onError: (Object e) {
            if (mounted) setState(() => _message = '$e');
          },
        );
  }

  void _connecterIp() {
    final hote = _ip.text.trim();
    final port = int.tryParse(_port.text.trim()) ?? _service.portParDefaut;
    if (hote.isEmpty) return;
    _preferences
      ..ip = hote
      ..port = port;
    _connecter(DestinationUi(usb: false, hote: hote, port: port), '$hote:$port');
  }

  Future<void> _deconnecter() async {
    unawaited(_abonnement?.cancel());
    _abonnement = null;
    await _service.deconnecter();
    if (!mounted) return;
    setState(() {
      _etat = _Etat.deconnecte;
      _message = null;
      _stats = null;
      _webcamUtilisee = false;
      _videoSeule = false;
    });
    _montrerImage(null);
  }

  void _montrerImage(ui.Image? image) {
    final ancienne = _image.value;
    _image.value = image;
    ancienne?.dispose();
  }

  void _changerCamera() {
    final autre = _camera == 'avant' ? 'arriere' : 'avant';
    // Affiché tout de suite ; le téléphone confirme quand l'autre caméra tourne.
    setState(() => _camera = autre);
    _service.changerCamera(autre);
  }

  void _orienter(int rotation, bool miroir) {
    setState(() {
      _rotation = rotation;
      _miroir = miroir;
    });
    _service.orienter(rotation, miroir);
    _preferences
      ..rotation = rotation
      ..miroir = miroir
      ..enregistrer();
  }

  void _surEvenement(EvenementUi e) {
    if (!mounted) return;
    setState(() {
      switch (e.genre) {
        case GenreEvenement.connexion:
          _etat = _Etat.connexion;
        case GenreEvenement.connecte:
          _etat = _Etat.connecte;
          _appareil = e.texte;
          _message = null;
          _debitTelephone = e.debitKbps.round();
          _camera = e.camera;
        case GenreEvenement.cameraChangee:
          _camera = e.camera;
        case GenreEvenement.controles:
          _controles = e.controles;
        case GenreEvenement.debitApplique:
          _debitTelephone = e.debitKbps.round();
        case GenreEvenement.statistiques:
          _stats = e;
        case GenreEvenement.batterie:
          _batterie = e.batterie;
        case GenreEvenement.webcamUtilisee:
          _webcamUtilisee = true;
        case GenreEvenement.webcamLiberee:
          _webcamUtilisee = false;
        case GenreEvenement.deconnecte:
          _etat = _Etat.connexion;
          _message = e.texte;
          _webcamUtilisee = false;
        case GenreEvenement.avertissement:
          _message = e.texte;
      }
    });
  }

  static bool get _fenetreCachee => switch (WidgetsBinding.instance.lifecycleState) {
    AppLifecycleState.hidden || AppLifecycleState.paused => true,
    _ => false,
  };

  void _lireApercu() {
    // Fenêtre réduite : sans demande, le moteur cesse de préparer l'aperçu. La webcam continue.
    if (_etat == _Etat.deconnecte || _decodageApercu || _fenetreCachee) return;
    final img = _service.apercu(_numeroApercu);
    if (img == null) return;
    _numeroApercu = img.numero;
    _decodageApercu = true;
    ui.decodeImageFromPixels(img.rgba, img.largeur, img.hauteur, ui.PixelFormat.rgba8888, (image) {
      _decodageApercu = false;
      if (!mounted || _etat == _Etat.deconnecte) {
        image.dispose();
        return;
      }
      _montrerImage(image);
    });
  }

  @override
  Widget build(BuildContext context) {
    return CallbackShortcuts(
      bindings: {
        const SingleActivator(LogicalKeyboardKey.f11): () {
          if (_etat != _Etat.deconnecte) setState(() => _videoSeule = !_videoSeule);
        },
        const SingleActivator(LogicalKeyboardKey.escape): () {
          if (_videoSeule) setState(() => _videoSeule = false);
        },
      },
      child: Focus(
        autofocus: true,
        child: Scaffold(
          body: LayoutBuilder(
            builder: (context, contraintes) {
              final scene = _scene();
              if (_videoSeule) return scene;
              if (contraintes.maxWidth < 760) {
                // Fenêtre étroite : la vidéo au-dessus des réglages.
                return Column(
                  children: [
                    SizedBox(height: contraintes.maxHeight * 0.45, child: scene),
                    Expanded(child: _panneau(context)),
                  ],
                );
              }
              return Row(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  SizedBox(width: 340, child: _panneau(context)),
                  Expanded(child: scene),
                ],
              );
            },
          ),
        ),
      ),
    );
  }

  Widget _scene() {
    final connecte = _etat == _Etat.connecte;
    final cameraConnue = _camera == 'arriere' || _camera == 'avant';
    final controles = _controles;
    return Scene(
      image: _image,
      titre: _appareil,
      connecte: connecte,
      stats: _stats,
      attente: switch (_etat) {
        _Etat.deconnecte => GuideConnexion(usb: _mode == _Mode.usb),
        _Etat.connexion => MessageScene(titre: 'Connexion à $_cible', detail: _message),
        _Etat.connecte => null,
      },
      commandes: _etat == _Etat.deconnecte
          ? const []
          : [
              if (connecte && cameraConnue)
                CommandeScene(
                  key: const Key('changer-camera'),
                  icone: Icons.cameraswitch_outlined,
                  libelle: _camera == 'avant' ? 'Caméra avant' : 'Caméra arrière',
                  aide: _camera == 'avant' ? 'Passer à la caméra arrière' : 'Passer à la caméra avant',
                  surAppui: _changerCamera,
                ),
              CommandeScene(
                key: const Key('rotation'),
                icone: Icons.rotate_90_degrees_cw_outlined,
                libelle: 'Rotation $_rotation°',
                aide: 'Tourner l\'image d\'un quart de tour',
                actif: _rotation != 0,
                surAppui: () => _orienter((_rotation + 90) % 360, _miroir),
              ),
              CommandeScene(
                key: const Key('miroir'),
                icone: Icons.flip,
                libelle: 'Miroir',
                aide: 'Retourner l\'image gauche-droite',
                actif: _miroir,
                surAppui: () => _orienter(_rotation, !_miroir),
              ),
              if (connecte && controles != null && controles.lampeDisponible)
                CommandeScene(
                  key: const Key('lampe'),
                  icone: controles.lampe ? Icons.flashlight_on : Icons.flashlight_off,
                  libelle: 'Lampe',
                  actif: controles.lampe,
                  surAppui: () => _service.controlerCamera(lampe: !controles.lampe),
                ),
              CommandeScene(
                key: const Key('video-seule'),
                icone: _videoSeule ? Icons.fullscreen_exit : Icons.fullscreen,
                libelle: _videoSeule ? 'Afficher les réglages' : 'Vidéo seule',
                aide: 'F11',
                surAppui: () => setState(() => _videoSeule = !_videoSeule),
              ),
            ],
    );
  }

  Widget _panneau(BuildContext context) {
    final controles = _controles;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(20, 20, 20, 16),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                'Phone to Webcam',
                style: Theme.of(context).textTheme.titleLarge?.copyWith(fontWeight: FontWeight.w700),
              ),
              const SizedBox(height: 12),
              EtatWebcamLigne(etat: _webcam, utilisee: _webcamUtilisee),
            ],
          ),
        ),
        const Divider(),
        Expanded(
          child: ListView(
            children: [
              if (_etat == _Etat.deconnecte) _choixTelephone(context) else _telephone(context),
              if (_etat == _Etat.connecte && controles != null) ...[
                const Divider(),
                Section(
                  titre: 'Caméra du téléphone',
                  enfants: [
                    ReglagesCamera(
                      // Valeurs locales remises à zéro à chaque changement de caméra.
                      key: ValueKey('camera-$_camera'),
                      controles: controles,
                      surControle: ({zoom, exposition, miseAuPointAuto}) => _service.controlerCamera(
                        zoom: zoom,
                        exposition: exposition,
                        miseAuPointAuto: miseAuPointAuto,
                      ),
                    ),
                  ],
                ),
              ],
              const Divider(),
              Section(
                titre: 'Qualité',
                enfants: [
                  ChoixQualite(
                    debitChoisi: _debitChoisi,
                    debitTelephone: _etat == _Etat.connecte ? _debitTelephone : null,
                    surDebit: (kbps) {
                      setState(() => _debitChoisi = kbps);
                      _service.changerDebit(kbps);
                      _preferences
                        ..debitKbps = kbps
                        ..enregistrer();
                    },
                  ),
                ],
              ),
            ],
          ),
        ),
      ],
    );
  }

  /// Téléphone en cours : nom, batterie, dernier problème, bouton pour se déconnecter.
  Widget _telephone(BuildContext context) {
    final couleurs = Theme.of(context).colorScheme;
    final connecte = _etat == _Etat.connecte;
    return Section(
      titre: connecte ? 'Connecté' : 'Connexion en cours',
      enfants: [
        Text(connecte ? _appareil : _cible),
        if (_batterie != null) ...[
          const SizedBox(height: 4),
          Text('Batterie : $_batterie %', style: TextStyle(color: couleurs.onSurfaceVariant)),
        ],
        // Pendant la connexion, le message est déjà au centre de la vidéo.
        if (connecte && _message != null) ...[
          const SizedBox(height: 8),
          Text(_message!, style: TextStyle(color: couleurs.error)),
        ],
        const SizedBox(height: 12),
        OutlinedButton(
          key: const Key('bouton-deconnecter'),
          onPressed: _deconnecter,
          child: Text(connecte ? 'Déconnecter' : 'Annuler'),
        ),
      ],
    );
  }

  Widget _choixTelephone(BuildContext context) {
    final usb = _mode == _Mode.usb;
    return Section(
      titre: 'Téléphone',
      action: BoutonActualiser(
        enCours: usb ? _rechercheUsb : _rechercheWifi,
        surAppui: usb ? _chercherUsb : _chercherWifi,
      ),
      enfants: [
        SegmentedButton<_Mode>(
          key: const Key('choix-mode'),
          showSelectedIcon: false,
          segments: const [
            ButtonSegment(value: _Mode.wifi, icon: Icon(Icons.wifi), label: Text('Wi-Fi')),
            ButtonSegment(value: _Mode.usb, icon: Icon(Icons.usb), label: Text('USB')),
          ],
          selected: {_mode},
          onSelectionChanged: (m) => setState(() {
            _mode = m.first;
            _modeChoisi = true;
          }),
        ),
        const SizedBox(height: 12),
        if (usb) ..._choixUsb(context) else ..._choixWifi(context),
      ],
    );
  }

  List<Widget> _choixUsb(BuildContext context) {
    final theme = Theme.of(context);
    return [
      if (_erreurUsb != null)
        Text(_erreurUsb!, style: TextStyle(color: theme.colorScheme.error))
      else if (_usb.isEmpty)
        Text('Aucun téléphone branché. Il apparaîtra ici tout seul.', style: theme.textTheme.bodySmall),
      for (final t in _usb)
        LigneTelephone(
          icone: Icons.usb,
          nom: t.nom,
          detail: switch (t.etat) {
            EtatUsbUi.pret => t.serie,
            EtatUsbUi.nonAutorise => 'Accepte « Autoriser le débogage USB » sur le téléphone',
            EtatUsbUi.indisponible => 'Injoignable : débranche et rebranche le câble',
          },
          surAppui: t.etat != EtatUsbUi.pret
              ? null
              : () => _connecter(
                  DestinationUi(usb: true, hote: '127.0.0.1', serie: t.serie, port: _service.portParDefaut),
                  '${t.nom} (USB)',
                ),
        ),
    ];
  }

  List<Widget> _choixWifi(BuildContext context) {
    final theme = Theme.of(context);
    return [
      if (_wifi.isEmpty)
        Text(
          _rechercheWifi ? 'Recherche sur le réseau...' : 'Aucun téléphone trouvé sur ce réseau.',
          style: theme.textTheme.bodySmall,
        ),
      for (final t in _wifi)
        LigneTelephone(
          icone: Icons.wifi,
          nom: t.nom,
          detail: '${t.adresse}:${t.port}',
          surAppui: () => _connecter(DestinationUi(usb: false, hote: t.adresse, port: t.port), t.nom),
        ),
      const SizedBox(height: 16),
      Row(
        children: [
          Expanded(
            child: TextField(
              key: const Key('champ-ip'),
              controller: _ip,
              decoration: const InputDecoration(labelText: 'Adresse IP', hintText: '192.168.1.42'),
              onSubmitted: (_) => _connecterIp(),
            ),
          ),
          const SizedBox(width: 8),
          SizedBox(
            width: 84,
            child: TextField(
              controller: _port,
              keyboardType: TextInputType.number,
              inputFormatters: [FilteringTextInputFormatter.digitsOnly],
              decoration: const InputDecoration(labelText: 'Port'),
              onSubmitted: (_) => _connecterIp(),
            ),
          ),
        ],
      ),
      const SizedBox(height: 12),
      // Actif seulement avec une adresse : un appui ne reste jamais sans effet.
      ValueListenableBuilder(
        valueListenable: _ip,
        builder: (context, valeur, _) => FilledButton(
          key: const Key('bouton-connecter'),
          onPressed: valeur.text.trim().isEmpty ? null : _connecterIp,
          child: const Text('Se connecter'),
        ),
      ),
    ];
  }
}

import 'dart:async';
import 'dart:ui' as ui;

import 'package:material_ui/material_ui.dart';

import '../service.dart';

/// Écran unique de l'application PC : choix du téléphone à gauche, aperçu à droite.
class EcranPrincipal extends StatefulWidget {
  const EcranPrincipal({super.key, required this.service});

  final ServicePc service;

  @override
  State<EcranPrincipal> createState() => _EcranPrincipalState();
}

enum _Etat { deconnecte, connexion, connecte }

enum _Mode { wifi, usb }

class _EcranPrincipalState extends State<EcranPrincipal> {
  ServicePc get _service => widget.service;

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

  final _ip = TextEditingController();
  late final _port = TextEditingController(text: '${_service.portParDefaut}');

  _Etat _etat = _Etat.deconnecte;
  String _cible = '';
  String _appareil = '';
  String? _message;
  EvenementUi? _stats;
  int? _batterie;
  StreamSubscription<EvenementUi>? _abonnement;

  Timer? _minuteurApercu;
  BigInt _numeroApercu = BigInt.zero;
  ui.Image? _image;

  @override
  void initState() {
    super.initState();
    _service.demarrerWebcam().then((w) {
      if (mounted) setState(() => _webcam = w);
    });
    _chercherWifi();
    _chercherUsb();
    // Les téléphones branchés apparaissent seuls : adb est interrogé toutes les 2 s.
    _minuteurUsb = Timer.periodic(const Duration(seconds: 2), (_) {
      if (_etat == _Etat.deconnecte && !_rechercheUsb) _chercherUsb(silencieux: true);
    });
    _minuteurApercu = Timer.periodic(const Duration(milliseconds: 33), (_) => _lireApercu());
  }

  @override
  void dispose() {
    _minuteurApercu?.cancel();
    _minuteurUsb?.cancel();
    _abonnement?.cancel();
    _service.deconnecter();
    _image?.dispose();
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
        setState(() => _erreurUsb = 'adb introuvable. Il est livré avec l\'application : '
            'réinstalle-la, ou installe les outils Android (platform-tools).');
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
    });
    _abonnement = _service.connecter(destination).listen(_surEvenement, onError: (Object e) {
      if (mounted) setState(() => _message = '$e');
    });
  }

  void _connecterIp() {
    final hote = _ip.text.trim();
    final port = int.tryParse(_port.text.trim()) ?? _service.portParDefaut;
    if (hote.isEmpty) return;
    _connecter(DestinationUi(usb: false, hote: hote, port: port), '$hote:$port');
  }

  Future<void> _deconnecter() async {
    unawaited(_abonnement?.cancel());
    _abonnement = null;
    await _service.deconnecter();
    setState(() {
      _etat = _Etat.deconnecte;
      _message = null;
      _stats = null;
      _image?.dispose();
      _image = null;
    });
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
        case GenreEvenement.avertissement:
          _message = e.texte;
      }
    });
  }

  void _lireApercu() {
    if (_etat == _Etat.deconnecte) return;
    final img = _service.apercu(_numeroApercu);
    if (img == null) return;
    _numeroApercu = img.numero;
    ui.decodeImageFromPixels(img.rgba, img.largeur, img.hauteur, ui.PixelFormat.rgba8888, (image) {
      if (!mounted) {
        image.dispose();
        return;
      }
      setState(() {
        _image?.dispose();
        _image = image;
      });
    });
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      body: Row(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          SizedBox(width: 360, child: _panneau(context)),
          const VerticalDivider(width: 1),
          Expanded(child: _apercu(context)),
        ],
      ),
    );
  }

  Widget _panneau(BuildContext context) {
    final theme = Theme.of(context);
    return ListView(
      padding: const EdgeInsets.all(16),
      children: [
        Text('Phone to Webcam', style: theme.textTheme.headlineSmall),
        const SizedBox(height: 12),
        _CarteWebcam(etat: _webcam, utilisee: _webcamUtilisee),
        const SizedBox(height: 12),
        if (_etat != _Etat.deconnecte) _carteConnexion(context) else ..._choixTelephone(context),
      ],
    );
  }

  List<Widget> _choixTelephone(BuildContext context) {
    final theme = Theme.of(context);
    return [
      SegmentedButton<_Mode>(
        key: const Key('choix-mode'),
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
      const SizedBox(height: 8),
      if (_mode == _Mode.wifi) ..._choixWifi(theme) else ..._choixUsb(theme),
    ];
  }

  List<Widget> _choixUsb(ThemeData theme) {
    return [
      _Titre(
        'Téléphones branchés',
        action: _rechercheUsb
            ? const _Sablier()
            : IconButton(tooltip: 'Actualiser', icon: const Icon(Icons.refresh), onPressed: _chercherUsb),
      ),
      if (_erreurUsb != null) Text(_erreurUsb!, style: TextStyle(color: theme.colorScheme.error)),
      if (_erreurUsb == null && _usb.isEmpty)
        Text(
          'Aucun téléphone branché.\n'
          '1. Active les options pour les développeurs puis le débogage USB sur le téléphone.\n'
          '2. Branche le câble et accepte « Autoriser le débogage USB ».\n'
          '3. Appuie sur Démarrer dans l\'application du téléphone.',
          style: theme.textTheme.bodySmall,
        ),
      for (final t in _usb)
        ListTile(
          contentPadding: EdgeInsets.zero,
          leading: Icon(Icons.usb, color: t.etat == EtatUsbUi.pret ? theme.colorScheme.primary : null),
          title: Text(t.nom),
          subtitle: Text(switch (t.etat) {
            EtatUsbUi.pret => t.serie,
            EtatUsbUi.nonAutorise => 'Accepte « Autoriser le débogage USB » sur le téléphone',
            EtatUsbUi.indisponible => 'Injoignable : débranche et rebranche le câble',
          }),
          enabled: t.etat == EtatUsbUi.pret,
          onTap: () => _connecter(
            DestinationUi(usb: true, hote: '127.0.0.1', serie: t.serie, port: _service.portParDefaut),
            '${t.nom} (USB)',
          ),
        ),
    ];
  }

  List<Widget> _choixWifi(ThemeData theme) {
    return [
      _Titre(
        'Sur le réseau',
        action: _rechercheWifi
            ? const _Sablier()
            : IconButton(tooltip: 'Rechercher', icon: const Icon(Icons.refresh), onPressed: _chercherWifi),
      ),
      if (_wifi.isEmpty && !_rechercheWifi)
        Text(
          'Aucun téléphone trouvé. Appuie sur Démarrer dans l\'application mobile, '
          'puis relance la recherche.',
          style: theme.textTheme.bodySmall,
        ),
      for (final t in _wifi)
        ListTile(
          contentPadding: EdgeInsets.zero,
          leading: const Icon(Icons.wifi),
          title: Text(t.nom),
          subtitle: Text('${t.adresse}:${t.port}'),
          onTap: () => _connecter(DestinationUi(usb: false, hote: t.adresse, port: t.port), t.nom),
        ),
      const SizedBox(height: 8),
      const _Titre('Adresse IP'),
      Row(children: [
        Expanded(
          child: TextField(
            key: const Key('champ-ip'),
            controller: _ip,
            decoration: const InputDecoration(hintText: '192.168.1.42', isDense: true),
            onSubmitted: (_) => _connecterIp(),
          ),
        ),
        const SizedBox(width: 8),
        SizedBox(
          width: 72,
          child: TextField(
            controller: _port,
            decoration: const InputDecoration(labelText: 'Port', isDense: true),
          ),
        ),
      ]),
      const SizedBox(height: 8),
      FilledButton(
        key: const Key('bouton-connecter'),
        onPressed: _connecterIp,
        child: const Text('Se connecter'),
      ),
    ];
  }

  Widget _carteConnexion(BuildContext context) {
    final theme = Theme.of(context);
    final s = _stats;
    final connecte = _etat == _Etat.connecte;
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(children: [
              Icon(connecte ? Icons.videocam : Icons.sync, color: connecte ? Colors.green : null),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  connecte ? 'Connecté' : 'Connexion à $_cible...',
                  style: theme.textTheme.titleMedium,
                ),
              ),
            ]),
            if (connecte) ...[
              const SizedBox(height: 8),
              Text(_appareil),
            ],
            if (s != null && connecte) ...[
              const SizedBox(height: 8),
              Text('${s.largeur}x${s.hauteur} · ${s.ips.toStringAsFixed(0)} i/s · '
                  '${s.debitKbps.toStringAsFixed(0)} kbit/s'),
              Text('Latence réseau : ${s.latenceMs != null ? '~${s.latenceMs} ms' : '?'}'),
              if (s.sautees > 0) Text('${s.sautees} images sautées (réseau lent)'),
            ],
            if (_batterie != null) Text('Batterie du téléphone : $_batterie %'),
            if (_message != null) ...[
              const SizedBox(height: 8),
              Text(_message!, style: TextStyle(color: theme.colorScheme.error)),
            ],
            const SizedBox(height: 12),
            OutlinedButton.icon(
              key: const Key('bouton-deconnecter'),
              onPressed: _deconnecter,
              icon: const Icon(Icons.link_off),
              label: const Text('Déconnecter'),
            ),
          ],
        ),
      ),
    );
  }

  Widget _apercu(BuildContext context) {
    final image = _image;
    return ColoredBox(
      color: Colors.black,
      child: Center(
        child: image != null
            ? RawImage(image: image, fit: BoxFit.contain)
            : Text(
                _etat == _Etat.deconnecte
                    ? 'Choisis un téléphone à gauche'
                    : 'En attente de la vidéo...',
                style: const TextStyle(color: Colors.white70),
              ),
      ),
    );
  }
}

class _CarteWebcam extends StatelessWidget {
  const _CarteWebcam({required this.etat, required this.utilisee});

  final EtatWebcam? etat;
  final bool utilisee;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final e = etat;
    final (icone, titre, detail) = switch (e) {
      null => (Icons.hourglass_empty, 'Webcam virtuelle', 'Préparation...'),
      EtatWebcam(disponible: true) => (
          Icons.videocam,
          'Webcam « Phone to Webcam » prête',
          utilisee ? 'Utilisée par une application' : 'Choisis-la dans Zoom, Teams, Discord, OBS...',
        ),
      EtatWebcam(:final message) => (Icons.videocam_off, 'Webcam virtuelle indisponible', message),
    };
    return Card(
      child: ListTile(
        leading: Icon(icone, color: e?.disponible == true ? theme.colorScheme.primary : null),
        title: Text(titre),
        subtitle: Text(detail),
      ),
    );
  }
}

class _Titre extends StatelessWidget {
  const _Titre(this.texte, {this.action});

  final String texte;
  final Widget? action;

  @override
  Widget build(BuildContext context) {
    return SizedBox(
      height: 40,
      child: Row(children: [
        Expanded(child: Text(texte, style: Theme.of(context).textTheme.titleSmall)),
        ?action,
      ]),
    );
  }
}

class _Sablier extends StatelessWidget {
  const _Sablier();

  @override
  Widget build(BuildContext context) => const Padding(
        padding: EdgeInsets.all(12),
        child: SizedBox(width: 16, height: 16, child: CircularProgressIndicator(strokeWidth: 2)),
      );
}

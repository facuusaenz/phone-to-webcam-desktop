import 'dart:convert';
import 'dart:io';

/// Choix de l'utilisateur gardés d'un lancement à l'autre, dans un petit fichier JSON.
/// Sans fichier (tests), tout reste en mémoire.
class Preferences {
  Preferences([this._fichier]);

  final File? _fichier;

  /// Dernière connexion en USB (`null` : jamais choisie).
  bool? usb;
  String ip = '';
  int? port;

  /// Débit demandé en kbit/s, 0 = celui du téléphone.
  int debitKbps = 0;
  int rotation = 0;
  bool miroir = false;

  /// Lit les préférences. Un fichier absent ou abîmé donne les valeurs par défaut.
  static Preferences charger([File? fichier]) {
    final p = Preferences(fichier ?? _emplacement());
    try {
      final f = p._fichier;
      if (f == null || !f.existsSync()) return p;
      p._lire(jsonDecode(f.readAsStringSync()));
    } catch (_) {
      // Illisible : il sera réécrit au prochain changement.
    }
    return p;
  }

  void _lire(Object? json) {
    if (json is! Map) return;
    if (json['usb'] case final bool v) usb = v;
    if (json['ip'] case final String v) ip = v;
    if (json['port'] case final int v when v > 0 && v < 65536) port = v;
    if (json['debit_kbps'] case final int v) debitKbps = v;
    if (json['rotation'] case final int v when const [0, 90, 180, 270].contains(v)) rotation = v;
    if (json['miroir'] case final bool v) miroir = v;
  }

  void enregistrer() {
    final f = _fichier;
    if (f == null) return;
    try {
      f.parent.createSync(recursive: true);
      f.writeAsStringSync(jsonEncode({
        'usb': usb,
        'ip': ip,
        'port': port,
        'debit_kbps': debitKbps,
        'rotation': rotation,
        'miroir': miroir,
      }));
    } on FileSystemException {
      // Disque plein ou dossier protégé : l'application marche quand même.
    }
  }

  static File? _emplacement() {
    final env = Platform.environment;
    final accueil = env['HOME'];
    final dossier = Platform.isWindows
        ? env['APPDATA']
        : Platform.isMacOS
        ? (accueil == null ? null : '$accueil/Library/Application Support')
        : env['XDG_CONFIG_HOME'] ?? (accueil == null ? null : '$accueil/.config');
    return dossier == null ? null : File('$dossier/Phone to Webcam/preferences.json');
  }
}

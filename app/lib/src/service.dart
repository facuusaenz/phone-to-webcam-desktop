import 'dart:typed_data';

import 'rust/api/pc.dart' as pc;

export 'rust/api/pc.dart'
    show ControlesUi, DestinationUi, EtatUsbUi, EtatWebcam, EvenementUi, GenreEvenement, TelephoneUsb, TelephoneWifi;

/// Image d'aperçu RGBA.
class ImageApercu {
  const ImageApercu(this.numero, this.largeur, this.hauteur, this.rgba);
  final BigInt numero;
  final int largeur;
  final int hauteur;
  final Uint8List rgba;
}

/// Ce dont l'interface a besoin. L'implémentation réelle appelle le moteur Rust ;
/// les tests en fournissent une fausse.
abstract class ServicePc {
  int get portParDefaut;
  Future<pc.EtatWebcam> demarrerWebcam();
  Future<List<pc.TelephoneWifi>> chercherTelephones(Duration duree);
  Future<List<pc.TelephoneUsb>> telephonesUsb();
  Stream<pc.EvenementUi> connecter(pc.DestinationUi destination);
  Future<void> deconnecter();
  ImageApercu? apercu(BigInt numeroConnu);

  /// Débit demandé au téléphone en kbit/s (0 : celui choisi sur le téléphone).
  Future<void> changerDebit(int kbps);

  /// Rotation (0, 90, 180, 270, sens horaire) et miroir de l'image.
  Future<void> orienter(int rotation, bool miroir);

  /// Passe à la caméra "arriere" ou "avant" du téléphone sans couper la vidéo.
  Future<void> changerCamera(String camera);

  /// Zoom, lampe, exposition, mise au point : seules les valeurs données changent.
  Future<void> controlerCamera({double? zoom, bool? lampe, int? exposition, bool? miseAuPointAuto});
}

class ServiceRust implements ServicePc {
  @override
  int get portParDefaut => pc.portParDefaut();

  @override
  Future<pc.EtatWebcam> demarrerWebcam() => pc.demarrerWebcam();

  @override
  Future<List<pc.TelephoneWifi>> chercherTelephones(Duration duree) =>
      pc.chercherTelephones(dureeMs: duree.inMilliseconds);

  @override
  Future<List<pc.TelephoneUsb>> telephonesUsb() => pc.telephonesUsb();

  @override
  Stream<pc.EvenementUi> connecter(pc.DestinationUi destination) => pc.connecter(destination: destination);

  @override
  Future<void> deconnecter() => pc.deconnecter();

  @override
  Future<void> changerDebit(int kbps) => pc.changerDebit(kbps: kbps);

  @override
  Future<void> orienter(int rotation, bool miroir) => pc.orienter(rotation: rotation, miroir: miroir);

  @override
  Future<void> changerCamera(String camera) => pc.changerCamera(camera: camera);

  @override
  Future<void> controlerCamera({double? zoom, bool? lampe, int? exposition, bool? miseAuPointAuto}) =>
      pc.controlerCamera(zoom: zoom, lampe: lampe, exposition: exposition, miseAuPointAuto: miseAuPointAuto);

  @override
  ImageApercu? apercu(BigInt numeroConnu) {
    final i = pc.apercu(numeroConnu: numeroConnu);
    if (i == null) return null;
    return ImageApercu(i.numero, i.largeur, i.hauteur, i.rgba);
  }
}

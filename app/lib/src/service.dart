import 'dart:typed_data';

import 'rust/api/pc.dart' as pc;

export 'rust/api/pc.dart'
    show DestinationUi, EtatUsbUi, EtatWebcam, EvenementUi, GenreEvenement, TelephoneUsb, TelephoneWifi;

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
  Stream<pc.EvenementUi> connecter(pc.DestinationUi destination) =>
      pc.connecter(destination: destination);

  @override
  Future<void> deconnecter() => pc.deconnecter();

  @override
  ImageApercu? apercu(BigInt numeroConnu) {
    final i = pc.apercu(numeroConnu: numeroConnu);
    if (i == null) return null;
    return ImageApercu(i.numero, i.largeur, i.hauteur, i.rgba);
  }
}

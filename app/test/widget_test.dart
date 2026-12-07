import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phone_to_webcam_pc/main.dart';
import 'package:phone_to_webcam_pc/src/service.dart';

/// Faux service : aucune dépendance au moteur Rust.
class FauxService implements ServicePc {
  FauxService({this.usb = const []});

  List<TelephoneUsb> usb;
  final evenements = StreamController<EvenementUi>();
  DestinationUi? derniere;
  bool deconnecte = false;

  @override
  int get portParDefaut => 47470;

  @override
  Future<EtatWebcam> demarrerWebcam() async =>
      const EtatWebcam(disponible: true, message: 'Webcam « Phone to Webcam » prête');

  @override
  Future<List<TelephoneWifi>> chercherTelephones(Duration duree) async => const [
    TelephoneWifi(nom: 'Pixel de test', adresse: '192.168.1.20', port: 47470),
  ];

  @override
  Future<List<TelephoneUsb>> telephonesUsb() async => usb;

  @override
  Stream<EvenementUi> connecter(DestinationUi destination) {
    derniere = destination;
    return evenements.stream;
  }

  @override
  Future<void> deconnecter() async => deconnecte = true;

  @override
  ImageApercu? apercu(BigInt numeroConnu) => null;

  int? debit;
  (int, bool)? orientation;

  @override
  Future<void> changerDebit(int kbps) async => debit = kbps;

  @override
  Future<void> orienter(int rotation, bool miroir) async => orientation = (rotation, miroir);

  String? camera;

  @override
  Future<void> changerCamera(String c) async => camera = c;

  final controlesRecus = <Map<String, Object?>>[];

  @override
  Future<void> controlerCamera({double? zoom, bool? lampe, int? exposition, bool? miseAuPointAuto}) async =>
      controlesRecus.add({'zoom': zoom, 'lampe': lampe, 'exposition': exposition, 'map': miseAuPointAuto});
}

EvenementUi evenement(GenreEvenement genre, {String texte = '', int? batterie, String camera = ''}) => EvenementUi(
  genre: genre,
  texte: texte,
  largeur: 1280,
  hauteur: 720,
  ips: 30,
  debitKbps: 4000,
  latenceMs: 12,
  sautees: 0,
  batterie: batterie,
  enCharge: false,
  camera: camera,
);

void main() {
  testWidgets('liste les téléphones et se connecte par IP', (tester) async {
    tester.view.physicalSize = const Size(1280, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    final service = FauxService();
    await tester.pumpWidget(PhoneToWebcamApp(service: service));
    await tester.pump();

    expect(find.text('Pixel de test'), findsOneWidget);

    await tester.enterText(find.byKey(const Key('champ-ip')), '10.0.0.5');
    await tester.tap(find.byKey(const Key('bouton-connecter')));
    await tester.pump();

    expect(service.derniere?.hote, '10.0.0.5');
    expect(service.derniere?.port, 47470);
    expect(service.derniere?.usb, isFalse);

    service.evenements.add(evenement(GenreEvenement.connecte, texte: 'Pixel de test (Android 15)', camera: 'arriere'));
    service.evenements.add(evenement(GenreEvenement.statistiques));
    service.evenements.add(evenement(GenreEvenement.batterie, batterie: 80));
    await tester.pump();

    expect(find.text('Connecté'), findsOneWidget);
    expect(find.textContaining('1280x720'), findsOneWidget);
    expect(find.textContaining('80 %'), findsOneWidget);

    // Contrôles de la caméra.
    service.evenements.add(EvenementUi(
      genre: GenreEvenement.controles,
      texte: '',
      largeur: 0,
      hauteur: 0,
      ips: 0,
      debitKbps: 0,
      sautees: 0,
      enCharge: false,
      camera: '',
      controles: const ControlesUi(
        zoom: 1,
        zoomMax: 8,
        lampe: false,
        lampeDisponible: true,
        exposition: 0,
        expositionMin: -12,
        expositionMax: 12,
        expositionPas: 1 / 6,
        miseAuPointAuto: true,
      ),
    ));
    await tester.pump();
    await tester.pump();
    expect(find.text('Caméra du téléphone'), findsOneWidget);
    await tester.tap(find.byKey(const Key('lampe')));
    await tester.pump();
    expect(service.controlesRecus.last['lampe'], isTrue);
    await tester.drag(find.byKey(const Key('zoom')), const Offset(500, 0));
    await tester.pump();
    expect(service.controlesRecus.last['zoom'], 8.0);
    await tester.tap(find.byKey(const Key('mise-au-point')));
    await tester.pump();
    expect(service.controlesRecus.last['map'], isFalse);

    // Changement de caméra pendant la diffusion.
    await tester.tap(find.text('Avant'));
    await tester.pump();
    expect(service.camera, 'avant');
    service.evenements.add(evenement(GenreEvenement.cameraChangee, camera: 'avant'));
    await tester.pump();

    await tester.ensureVisible(find.byKey(const Key('bouton-deconnecter')));
    await tester.pump();
    await tester.tap(find.byKey(const Key('bouton-deconnecter')));
    for (var i = 0; i < 5; i++) {
      await tester.pump(const Duration(milliseconds: 10));
    }
    expect(service.deconnecte, isTrue);
    expect(find.byKey(const Key('bouton-deconnecter')), findsNothing);

    await tester.pumpWidget(const SizedBox());
  });

  testWidgets('passe en USB quand un téléphone est branché et s\'y connecte', (tester) async {
    tester.view.physicalSize = const Size(1280, 1400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    final service = FauxService();
    await tester.pumpWidget(PhoneToWebcamApp(service: service));
    await tester.pump();
    expect(find.text('Pixel de test'), findsOneWidget, reason: 'Wi-Fi par défaut');

    service.usb = const [
      TelephoneUsb(serie: 'R58M12ABC', nom: 'Galaxy A51', etat: EtatUsbUi.pret),
      TelephoneUsb(serie: 'XYZ', nom: 'XYZ', etat: EtatUsbUi.nonAutorise),
    ];
    await tester.pump(const Duration(seconds: 2));
    await tester.pump();

    expect(find.text('Galaxy A51'), findsOneWidget);
    expect(find.textContaining('Autoriser le débogage USB'), findsOneWidget);
    expect(find.text('Pixel de test'), findsNothing);

    // Le téléphone non autorisé n'est pas cliquable.
    await tester.tap(find.text('XYZ'));
    await tester.pump();
    expect(service.derniere, isNull);

    await tester.tap(find.text('Galaxy A51'));
    await tester.pump();
    expect(service.derniere?.usb, isTrue);
    expect(service.derniere?.serie, 'R58M12ABC');
    expect(find.textContaining('Galaxy A51 (USB)'), findsOneWidget);

    await tester.pumpWidget(const SizedBox());
  });

  testWidgets('change la qualité, la rotation et le miroir', (tester) async {
    tester.view.physicalSize = const Size(1280, 1400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    final service = FauxService();
    await tester.pumpWidget(PhoneToWebcamApp(service: service));
    await tester.pump();

    await tester.tap(find.byKey(const Key('choix-debit')));
    await tester.pumpAndSettle(
      const Duration(milliseconds: 100),
      EnginePhase.sendSemanticsUpdate,
      const Duration(seconds: 2),
    );
    await tester.tap(find.text('Haute (8 Mbit/s)').last);
    await tester.pump(const Duration(milliseconds: 500));
    expect(service.debit, 8000);

    await tester.tap(find.text('90°'));
    await tester.pump();
    expect(service.orientation, (90, false));

    await tester.tap(find.byKey(const Key('miroir')));
    await tester.pump();
    expect(service.orientation, (90, true));

    await tester.pumpWidget(const SizedBox());
  });
}

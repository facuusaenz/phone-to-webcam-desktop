import 'package:material_ui/material_ui.dart';

import 'src/preferences.dart';
import 'src/rust/frb_generated.dart';
import 'src/service.dart';
import 'src/ui/ecran_principal.dart';
import 'src/ui/theme.dart';

Future<void> main() async {
  await RustLib.init();
  runApp(PhoneToWebcamApp(service: ServiceRust(), preferences: Preferences.charger()));
}

class PhoneToWebcamApp extends StatelessWidget {
  const PhoneToWebcamApp({super.key, required this.service, this.preferences});

  final ServicePc service;

  /// Absentes (tests) : valeurs par défaut, rien n'est écrit sur le disque.
  final Preferences? preferences;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'Phone to Webcam',
      debugShowCheckedModeBanner: false,
      theme: themeApplication(Brightness.light),
      darkTheme: themeApplication(Brightness.dark),
      home: EcranPrincipal(service: service, preferences: preferences),
    );
  }
}

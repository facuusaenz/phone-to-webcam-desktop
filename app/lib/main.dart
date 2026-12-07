import 'package:material_ui/material_ui.dart';

import 'src/rust/frb_generated.dart';
import 'src/service.dart';
import 'src/ui/ecran_principal.dart';

Future<void> main() async {
  await RustLib.init();
  runApp(PhoneToWebcamApp(service: ServiceRust()));
}

class PhoneToWebcamApp extends StatelessWidget {
  const PhoneToWebcamApp({super.key, required this.service});

  final ServicePc service;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'Phone to Webcam',
      debugShowCheckedModeBanner: false,
      theme: ThemeData(colorSchemeSeed: Colors.teal, useMaterial3: true),
      darkTheme: ThemeData(
        colorSchemeSeed: Colors.teal,
        brightness: Brightness.dark,
        useMaterial3: true,
      ),
      home: EcranPrincipal(service: service),
    );
  }
}

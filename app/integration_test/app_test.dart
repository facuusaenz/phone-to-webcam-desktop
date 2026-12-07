import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:phone_to_webcam_pc/main.dart';
import 'package:phone_to_webcam_pc/src/rust/frb_generated.dart';
import 'package:phone_to_webcam_pc/src/service.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async => RustLib.init());

  testWidgets('démarre avec le vrai moteur Rust', (tester) async {
    await tester.pumpWidget(PhoneToWebcamApp(service: ServiceRust()));
    await tester.pump(const Duration(seconds: 4));
    expect(find.text('Se connecter'), findsOneWidget);
  });
}

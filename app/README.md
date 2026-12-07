# Phone to Webcam : application PC

Interface Flutter desktop de Phone to Webcam. Le travail (réseau, décodage, webcam virtuelle) est
fait par le moteur Rust du dépôt (`../moteur`), appelé à travers `flutter_rust_bridge`.

| Dossier        | Rôle                                                         |
|----------------|--------------------------------------------------------------|
| `lib/`         | Interface (`src/ui/`) et accès au moteur (`src/service.dart`) |
| `lib/src/rust/`| Code Dart généré par `flutter_rust_bridge_codegen`, ne pas modifier |
| `rust/`        | Crate `ptw_pont` : fonctions Rust exposées à Dart (`src/api/pc.rs`) |
| `rust_builder/`| Compilation du crate Rust par Flutter (cargokit)             |

Voir le [README principal](../README.md) pour compiler et lancer l'application.

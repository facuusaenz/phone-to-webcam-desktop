import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../service.dart';
import 'theme.dart';

/// Zone vidéo : état et mesures en haut, image au centre, commandes rapides en bas.
class Scene extends StatelessWidget {
  const Scene({
    super.key,
    required this.image,
    required this.titre,
    required this.connecte,
    required this.stats,
    required this.attente,
    required this.commandes,
  });

  final ValueListenable<ui.Image?> image;
  final String titre;
  final bool connecte;
  final EvenementUi? stats;

  /// Affiché au centre tant que la vidéo n'arrive pas (null : la vidéo arrive).
  final Widget? attente;
  final List<Widget> commandes;

  @override
  Widget build(BuildContext context) {
    return Theme(
      data: themeApplication(Brightness.dark),
      child: ColoredBox(
        color: couleurScene,
        child: Column(
          children: [
            if (connecte) _BandeauEtat(titre: titre, stats: stats),
            Expanded(
              child: ValueListenableBuilder<ui.Image?>(
                valueListenable: image,
                builder: (context, img, _) {
                  final message = attente ?? (img == null ? const MessageScene(titre: 'En attente de la vidéo') : null);
                  return Stack(
                    fit: StackFit.expand,
                    children: [
                      if (img != null)
                        // Connexion perdue : la dernière image reste, assombrie.
                        Opacity(opacity: message == null ? 1 : 0.25, child: RawImage(image: img, fit: BoxFit.contain)),
                      if (message != null)
                        Center(child: SingleChildScrollView(padding: const EdgeInsets.all(24), child: message)),
                    ],
                  );
                },
              ),
            ),
            if (commandes.isNotEmpty)
              Container(
                width: double.infinity,
                color: couleurSceneBarre,
                padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
                child: Wrap(alignment: WrapAlignment.center, spacing: 4, runSpacing: 4, children: commandes),
              ),
          ],
        ),
      ),
    );
  }
}

class _BandeauEtat extends StatelessWidget {
  const _BandeauEtat({required this.titre, required this.stats});

  final String titre;
  final EvenementUi? stats;

  @override
  Widget build(BuildContext context) {
    final s = stats;
    const style = TextStyle(color: couleurSceneTexteDoux, fontSize: 13, fontFeatures: chiffresFixes);
    return Container(
      color: couleurSceneBarre,
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 10),
      child: Row(
        children: [
          Expanded(
            child: Text(
              titre,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(color: couleurSceneTexte, fontWeight: FontWeight.w600),
            ),
          ),
          if (s != null)
            Expanded(
              flex: 2,
              child: Text(
                [
                  '${s.largeur}x${s.hauteur}',
                  '${s.ips.toStringAsFixed(0)} i/s',
                  '${(s.debitKbps / 1000).toStringAsFixed(1).replaceAll('.', ',')} Mbit/s',
                  if (s.latenceMs != null) '${s.latenceMs} ms',
                  if (s.sautees > 0) '${s.sautees} images sautées',
                ].join('   '),
                textAlign: TextAlign.end,
                overflow: TextOverflow.ellipsis,
                style: style,
              ),
            ),
        ],
      ),
    );
  }
}

/// Message au centre de la scène.
class MessageScene extends StatelessWidget {
  const MessageScene({super.key, required this.titre, this.detail, this.enCours = true});

  final String titre;
  final String? detail;
  final bool enCours;

  @override
  Widget build(BuildContext context) {
    return ConstrainedBox(
      constraints: const BoxConstraints(maxWidth: 420),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (enCours) ...[
            const SizedBox(width: 24, height: 24, child: CircularProgressIndicator(strokeWidth: 2)),
            const SizedBox(height: 16),
          ],
          Text(
            titre,
            textAlign: TextAlign.center,
            style: const TextStyle(color: couleurSceneTexte, fontSize: 18, fontWeight: FontWeight.w600),
          ),
          if (detail != null) ...[
            const SizedBox(height: 8),
            Text(detail!, textAlign: TextAlign.center, style: const TextStyle(color: couleurSceneTexteDoux, height: 1.4)),
          ],
        ],
      ),
    );
  }
}

/// Marche à suivre affichée quand aucun téléphone n'est connecté.
class GuideConnexion extends StatelessWidget {
  const GuideConnexion({super.key, required this.usb});

  final bool usb;

  @override
  Widget build(BuildContext context) {
    final etapes = usb
        ? const [
            'Sur le téléphone, active le débogage USB dans les options pour les développeurs.',
            'Branche le câble et accepte « Autoriser le débogage USB ».',
            'Ouvre Phone to Webcam sur le téléphone et appuie sur Démarrer.',
            'Choisis le téléphone dans la liste.',
          ]
        : const [
            'Mets le téléphone et le PC sur le même Wi-Fi.',
            'Ouvre Phone to Webcam sur le téléphone et appuie sur Démarrer.',
            'Choisis le téléphone dans la liste, ou saisis l\'adresse qu\'il affiche.',
          ];
    return ConstrainedBox(
      constraints: const BoxConstraints(maxWidth: 440),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            usb ? 'Connecter le téléphone par câble' : 'Connecter le téléphone en Wi-Fi',
            style: const TextStyle(color: couleurSceneTexte, fontSize: 22, fontWeight: FontWeight.w600),
          ),
          const SizedBox(height: 20),
          for (final (i, etape) in etapes.indexed)
            Padding(
              padding: const EdgeInsets.only(bottom: 14),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  SizedBox(
                    width: 28,
                    child: Text(
                      '${i + 1}',
                      style: const TextStyle(color: couleurAccentSombre, fontSize: 15, fontWeight: FontWeight.w700),
                    ),
                  ),
                  Expanded(
                    child: Text(etape, style: const TextStyle(color: couleurSceneTexteDoux, fontSize: 15, height: 1.4)),
                  ),
                ],
              ),
            ),
        ],
      ),
    );
  }
}

/// Commande rapide sous la vidéo. [actif] la met en évidence (miroir, lampe...).
class CommandeScene extends StatelessWidget {
  const CommandeScene({
    super.key,
    required this.icone,
    required this.libelle,
    required this.surAppui,
    this.actif = false,
    this.aide,
  });

  final IconData icone;
  final String libelle;
  final String? aide;
  final bool actif;
  final VoidCallback surAppui;

  @override
  Widget build(BuildContext context) {
    final bouton = TextButton.icon(
      onPressed: surAppui,
      icon: Icon(icone, size: 20),
      label: Text(libelle, style: const TextStyle(fontFeatures: chiffresFixes)),
      style: TextButton.styleFrom(
        foregroundColor: actif ? couleurAccentSombre : couleurSceneTexte,
        backgroundColor: actif ? couleurAccentSombre.withValues(alpha: 0.14) : null,
        minimumSize: const Size(0, 40),
        padding: const EdgeInsets.symmetric(horizontal: 14),
        shape: const RoundedRectangleBorder(borderRadius: BorderRadius.all(Radius.circular(8))),
      ),
    );
    return Semantics(
      toggled: actif,
      child: aide == null ? bouton : Tooltip(message: aide!, child: bouton),
    );
  }
}

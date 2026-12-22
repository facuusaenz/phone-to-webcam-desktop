import 'package:material_ui/material_ui.dart';

import '../service.dart';
import 'theme.dart';

/// Bloc du panneau de gauche : un titre, une action facultative, un contenu.
class Section extends StatelessWidget {
  const Section({super.key, required this.titre, this.action, required this.enfants});

  final String titre;
  final Widget? action;
  final List<Widget> enfants;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 12, 20, 16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          SizedBox(
            height: 40,
            child: Row(
              children: [
                Expanded(child: Text(titre, style: Theme.of(context).textTheme.titleSmall)),
                ?action,
              ],
            ),
          ),
          ...enfants,
        ],
      ),
    );
  }
}

/// Bouton « actualiser », remplacé par un indicateur pendant la recherche.
class BoutonActualiser extends StatelessWidget {
  const BoutonActualiser({super.key, required this.enCours, required this.surAppui});

  final bool enCours;
  final VoidCallback surAppui;

  @override
  Widget build(BuildContext context) => enCours
      ? const Padding(
          padding: EdgeInsets.all(12),
          child: SizedBox(width: 16, height: 16, child: CircularProgressIndicator(strokeWidth: 2)),
        )
      : IconButton(tooltip: 'Relancer la recherche', icon: const Icon(Icons.refresh), onPressed: surAppui);
}

/// État de la webcam virtuelle, toujours visible en haut du panneau.
class EtatWebcamLigne extends StatelessWidget {
  const EtatWebcamLigne({super.key, required this.etat, required this.utilisee});

  final EtatWebcam? etat;
  final bool utilisee;

  @override
  Widget build(BuildContext context) {
    final couleurs = Theme.of(context).colorScheme;
    final (couleur, titre, detail) = switch (etat) {
      null => (couleurs.outline, 'Webcam en préparation', null),
      EtatWebcam(disponible: true) when utilisee => (
        couleurAntenne,
        'Webcam utilisée par une application',
        null,
      ),
      EtatWebcam(disponible: true) => (
        couleurs.primary,
        'Webcam prête',
        'Choisis « Phone to Webcam » dans Zoom, Teams, Discord ou OBS.',
      ),
      EtatWebcam(:final message) => (couleurs.error, 'Webcam indisponible', message),
    };
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Padding(
          padding: const EdgeInsets.only(top: 5, right: 10),
          child: Container(
            width: 10,
            height: 10,
            decoration: BoxDecoration(color: couleur, shape: BoxShape.circle),
          ),
        ),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(titre, style: const TextStyle(fontWeight: FontWeight.w600)),
              if (detail != null)
                Text(detail, style: TextStyle(fontSize: 12.5, height: 1.4, color: couleurs.onSurfaceVariant)),
            ],
          ),
        ),
      ],
    );
  }
}

/// Téléphone trouvé en Wi-Fi ou en USB.
class LigneTelephone extends StatelessWidget {
  const LigneTelephone({super.key, required this.icone, required this.nom, required this.detail, this.surAppui});

  final IconData icone;
  final String nom;
  final String detail;

  /// Null : le téléphone est visible mais on ne peut pas encore s'y connecter.
  final VoidCallback? surAppui;

  @override
  Widget build(BuildContext context) {
    final couleurs = Theme.of(context).colorScheme;
    const rayon = BorderRadius.all(Radius.circular(8));
    return Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: Material(
        type: MaterialType.transparency,
        child: ListTile(
          shape: RoundedRectangleBorder(borderRadius: rayon, side: BorderSide(color: couleurs.outlineVariant)),
          contentPadding: const EdgeInsets.symmetric(horizontal: 12),
          leading: Icon(icone, color: surAppui == null ? null : couleurs.primary),
          title: Text(nom, overflow: TextOverflow.ellipsis),
          subtitle: Text(detail),
          trailing: surAppui == null ? null : const Icon(Icons.chevron_right),
          enabled: surAppui != null,
          onTap: surAppui,
        ),
      ),
    );
  }
}

/// Débit demandé au téléphone.
class ChoixQualite extends StatelessWidget {
  const ChoixQualite({super.key, required this.debitChoisi, required this.debitTelephone, required this.surDebit});

  final int debitChoisi;
  final int? debitTelephone;
  final ValueChanged<int> surDebit;

  static const debits = <int, String>{
    0: 'Choisie sur le téléphone',
    1000: 'Wi-Fi lent (1 Mbit/s)',
    2500: 'Économe (2,5 Mbit/s)',
    4000: 'Normale (4 Mbit/s)',
    8000: 'Haute (8 Mbit/s)',
    12000: 'Très haute, USB (12 Mbit/s)',
  };

  @override
  Widget build(BuildContext context) {
    final telephone = debitTelephone;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        DropdownButton<int>(
          key: const Key('choix-debit'),
          isExpanded: true,
          value: debits.containsKey(debitChoisi) ? debitChoisi : 0,
          items: [for (final e in debits.entries) DropdownMenuItem(value: e.key, child: Text(e.value))],
          onChanged: (v) => surDebit(v ?? 0),
        ),
        if (telephone != null && telephone > 0) ...[
          const SizedBox(height: 6),
          Text(
            'Débit réglé sur le téléphone : ${(telephone / 1000).toStringAsFixed(1).replaceAll('.', ',')} Mbit/s',
            style: Theme.of(context).textTheme.bodySmall,
          ),
        ],
      ],
    );
  }
}

typedef SurControle = void Function({double? zoom, int? exposition, bool? miseAuPointAuto});

/// Zoom, exposition et mise au point de la caméra du téléphone.
class ReglagesCamera extends StatefulWidget {
  const ReglagesCamera({super.key, required this.controles, required this.surControle});

  final ControlesUi controles;
  final SurControle surControle;

  @override
  State<ReglagesCamera> createState() => _ReglagesCameraState();
}

class _ReglagesCameraState extends State<ReglagesCamera> {
  // Valeurs pendant qu'on fait glisser un curseur (null : celles du téléphone).
  double? _zoom;
  double? _exposition;

  @override
  void didUpdateWidget(ReglagesCamera ancien) {
    super.didUpdateWidget(ancien);
    // Le téléphone a confirmé : on reprend ses valeurs (bornées par lui). Les autres
    // reconstructions (mesures chaque seconde) ne doivent pas faire sauter le curseur.
    if (!identical(ancien.controles, widget.controles)) {
      _zoom = null;
      _exposition = null;
    }
  }

  @override
  Widget build(BuildContext context) {
    final c = widget.controles;
    final zoom = (_zoom ?? c.zoom).clamp(1.0, c.zoomMax);
    final exposition = (_exposition ?? c.exposition.toDouble()).clamp(
      c.expositionMin.toDouble(),
      c.expositionMax.toDouble(),
    );
    final ev = exposition * c.expositionPas;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (c.zoomMax > 1.0)
          _Curseur(
            cle: const Key('zoom'),
            titre: 'Zoom',
            valeur: zoom,
            texte: '${zoom.toStringAsFixed(1).replaceAll('.', ',')} x',
            min: 1,
            max: c.zoomMax,
            divisions: ((c.zoomMax - 1) * 10).round().clamp(1, 1000),
            surChangement: (v) => setState(() => _zoom = v),
            surFin: (v) => widget.surControle(zoom: v),
          ),
        if (c.expositionMax > c.expositionMin)
          _Curseur(
            cle: const Key('exposition'),
            titre: 'Exposition',
            valeur: exposition,
            texte: '${ev > 0 ? '+' : ''}${ev.toStringAsFixed(1).replaceAll('.', ',')} EV',
            min: c.expositionMin.toDouble(),
            max: c.expositionMax.toDouble(),
            divisions: c.expositionMax - c.expositionMin,
            surChangement: (v) => setState(() => _exposition = v),
            surFin: (v) => widget.surControle(exposition: v.round()),
          ),
        Material(
          type: MaterialType.transparency,
          child: SwitchListTile(
            key: const Key('mise-au-point'),
            contentPadding: EdgeInsets.zero,
            dense: true,
            title: const Text('Mise au point automatique', style: TextStyle(fontSize: 14)),
            subtitle: c.miseAuPointAuto ? null : const Text('La netteté reste à la distance actuelle'),
            value: c.miseAuPointAuto,
            onChanged: (v) => widget.surControle(miseAuPointAuto: v),
          ),
        ),
      ],
    );
  }
}

class _Curseur extends StatelessWidget {
  const _Curseur({
    required this.cle,
    required this.titre,
    required this.valeur,
    required this.texte,
    required this.min,
    required this.max,
    required this.divisions,
    required this.surChangement,
    required this.surFin,
  });

  final Key cle;
  final String titre;
  final double valeur;
  final String texte;
  final double min;
  final double max;
  final int divisions;
  final ValueChanged<double> surChangement;
  final ValueChanged<double> surFin;

  @override
  Widget build(BuildContext context) {
    return Column(
      children: [
        Row(
          children: [
            Expanded(child: Text(titre)),
            Text(texte, style: const TextStyle(fontFeatures: chiffresFixes)),
          ],
        ),
        Slider(
          key: cle,
          padding: const EdgeInsets.symmetric(vertical: 12),
          min: min,
          max: max,
          value: valeur,
          divisions: divisions,
          semanticFormatterCallback: (_) => texte,
          onChanged: surChangement,
          onChangeEnd: surFin,
        ),
      ],
    );
  }
}

# Fenêtre isolée : conception

Statut : version 1 validée, codée et essayée par gducos le 2026-12-18. Version 2 demandée le même jour après cet essai ; là où elles diffèrent, la section « Version 2 » l'emporte.

## Version 2 : sans habillage, verrouillée

Retour d'essai : la version 1 ne se distinguait pas assez du partage classique. Demande : une seule fenêtre, qu'on ne peut pas changer, sans habillage GD Remote.

- **Habillage** : onglet, bordure et barre d'outils masqués dès que la fenêtre est isolée. Choisir une autre fenêtre devient impossible ; fermer la fenêtre locale termine la session.
- **Verrouillage** : l'hôte garde la fenêtre au-dessus des autres (`HWND_TOPMOST`) et lui rend son état initial à la fin. Le focus local redonne le focus à la fenêtre distante, ou à sa boîte de dialogue ouverte.
- **Déplacement** : l'hôte signale si le curseur est sur une barre de titre (`WM_NCHITTEST`). Un glisser à cet endroit déplace la fenêtre locale ; un clic ou un double-clic est transmis au relâchement.
- **Taille** : redimensionner la fenêtre locale redimensionne la fenêtre distante, dans la limite de la zone de travail distante. Un changement distant ajuste la fenêtre locale, dans la limite de l'écran local. Échelle adaptative imposée.
- **Réduire** : réduire à distance réduit la fenêtre locale ; la restaurer restaure la fenêtre distante.
- **Fermer** : la fermeture de l'appli distante ferme la fenêtre locale et la session.
- **Compatibilité** : `support_window_view` vaut désormais `2`. Une version 1 en face masque le bouton.

Limites connues :

- Si la fenêtre locale contient plusieurs onglets, l'habillage reste affiché.
- Une reconnexion ramène à l'écran entier, avec l'habillage.
- Si GD Remote s'arrête brutalement à distance, la fenêtre peut rester au-dessus des autres jusqu'à sa fermeture.
- L'icône de la barre des tâches reste celle de GD Remote ; seul le titre change.
- Les menus qui débordent restent coupés.

## But

Afficher une seule fenêtre du PC distant Windows dans la fenêtre de session locale, à la manière simplifiée du mode Unity de VMware.

## Usage

1. Bouton « Fenêtre » dans la barre d'outils de session : liste des fenêtres ouvertes à distance.
2. Choix d'une fenêtre : elle passe au premier plan à distance. La fenêtre locale se recadre sur elle et prend son titre.
3. « Écran entier » dans le même menu : retour à l'affichage normal.

La barre de titre locale est conservée, car elle sert à déplacer la fenêtre locale.

## Principe

Capture, encodage et transport vidéo inchangés. L'écran distant complet transite toujours : **ce mode n'est pas une protection de confidentialité**.

- **PC distant** : `src/server/window_view.rs` (nouveau, Windows) liste les fenêtres, active celle choisie, relève sa position toutes les 200 ms dans un thread dédié et n'envoie que les changements.
- **Protocole** : `libs/base/protos/message.proto`, dans `Misc`, champs 1001 à 1003 (loin des numéros upstream). `libs/hbb_common` n'est pas touché.
- **PC local** : `FfiModel.rect` devient l'intersection de la fenêtre et de son écran. Image, souris et échelle en dépendent déjà. `flutter/lib/models/window_view.dart` (nouveau) porte les calculs purs.
- **Compatibilité** : l'hôte annonce `support_window_view` dans `platform_additions`. Sans cette annonce, le bouton est masqué.

## Règles

| Cas | Comportement |
|---|---|
| Session sans droit clavier/souris, caméra, fichiers ou terminal | Demande ignorée par l'hôte, bouton masqué |
| Identifiant de fenêtre absent de la liste de l'hôte | Refusé, réponse « terminée » |
| Fenêtre fermée ou réduite | Retour à l'écran entier, avec message |
| Reconnexion ou changement manuel d'écran | Retour à l'écran entier, sans message |
| Fenêtre sur un autre écran | Bascule sur l'écran qui en contient la plus grande partie |
| Fenêtre à cheval | Partie hors de l'écran choisi non affichée |
| Autre fenêtre passée devant | Visible dans le cadre ; rechoisir la fenêtre la ramène devant |
| Menu qui déborde | Coupé au bord |
| Bouton de souris enfoncé | Cadre figé, nouvelle position appliquée au relâchement. Un glisser distant est donc limité au cadre courant |
| Redimensionnement local | Image mise à l'échelle, fenêtre distante inchangée |
| Fenêtre distante plus grande que la fenêtre locale | Réduite pour tenir ; la fenêtre locale ne grandit jamais |
| Seconde fenêtre locale du même PC qui choisit une autre fenêtre | La première revient à l'écran entier |

Sont listées les fenêtres de premier niveau visibles, titrées, sans propriétaire, hors fenêtres outils et fenêtres masquées par DWM (bureaux virtuels, applis suspendues). Titres limités à 256 caractères.

## Hors périmètre

Plusieurs fenêtres à la fois, hôte Linux/macOS, client mobile ou web, son par fenêtre, détachement des menus.

## Vérification

- CI légère : tests Dart du recadrage, du choix d'écran, de la taille locale et des bornes de clic.
- CI complète existante : compilation Windows et Android, test d'installation.
- Essai réel entre deux PC : mise à l'échelle 100/125/150 %, deux écrans, appli lancée en administrateur, hôte installé et hôte portable.

Risque principal : Windows peut refuser le passage au premier plan (`SetForegroundWindow`). Seul l'essai réel le tranche.

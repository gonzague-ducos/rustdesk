# Mode Unity : conception

Statut : **principe à revoir**, constat du 2026-12-19. L'étape 0 a échoué : laptop-5 est un PC ARM64.

- Le pilote Amyuni livré n'existe que pour x86 et x64 (`setupapi.dev.log` : `0xe0000228`, aucun pilote compatible).
- Le seul pilote libre trouvé pour ARM64, [Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver), est refusé par Windows 11 ARM sans désactiver des protections (tickets 465 et 483, encore reproduit le 2026-12-10 avec la version 26.12.3). Écarté.
- Les écrans virtuels restent valables pour un PC distant x64. Pour laptop-5, il faut capturer chaque fenêtre ; conception à écrire. Le protocole, le suivi de plusieurs fenêtres et les fenêtres locales de la branche `feat/mode-unity` sont réutilisables.

S'appuie sur la fenêtre sans habillage de [`2026-12-18-fenetre-isolee-design.md`](2026-12-18-fenetre-isolee-design.md), section « Version 2 ».

## But

Utiliser jusqu'à quatre applis du PC distant Windows en même temps, chacune dans sa propre fenêtre locale sans habillage, comme le mode Unity de VMware.

## Principe

Un écran virtuel par appli. L'hôte y déplace la fenêtre, seule. La capture d'écran existante filme cet écran, et une fenêtre locale l'affiche, recadrée sur l'appli.

Déjà dans le code, réutilisé tel quel :

- pilote d'écrans virtuels Amyuni, livré avec l'installeur, quatre écrans au maximum ;
- un flux vidéo par écran, et plusieurs fenêtres locales sur une seule connexion (`openMonitorSession`) ;
- recadrage, déplacement, redimensionnement, réduction et fermeture de la fenêtre sans habillage.

Voie écartée : capturer chaque fenêtre (`Windows.Graphics.Capture`). Nouvelle capture à écrire, menus à gérer à part, et fonctionnement incertain depuis le service système. Reste la solution de secours si l'étape 0 échoue.

## Usage

1. La session s'ouvre normalement. Sa fenêtre reste le poste de commande : écran entier, barre d'outils, bouton « Fenêtre ».
2. Choisir une appli ouvre une **nouvelle** fenêtre locale sans habillage. La fenêtre de session reste ouverte et peut être réduite.
3. Recommencer pour une autre appli. Au-delà de quatre, un message le signale.
4. Fermer l'appli ferme sa fenêtre locale. Fermer la fenêtre locale par la barre des tâches rend l'appli au laptop sans la fermer.
5. La connexion se termine avec la dernière fenêtre locale.

Si l'hôte ne gère pas les écrans virtuels, notamment quand son service Windows est arrêté, le bouton garde le comportement actuel : une seule fenêtre, sur l'écran physique.

## PC distant

- **Suivi** : `connection.rs` garde une table des fenêtres suivies, par identifiant, au lieu d'une seule. `focus`, `resize` et `stop` précisent désormais la fenêtre visée.
- **Réserve d'écrans** : un écran virtuel est ajouté seulement s'il n'y en a pas de libre. Le pilote ne permet pas de choisir lequel retirer : un écran libéré reste branché pour l'appli suivante, et tous ceux que GD Remote a ajoutés sont retirés à la fin de la session.
- **Identité** : un écran est désigné par son nom de périphérique, jamais par son numéro, qui peut changer à chaque ajout.
- **Aller et retour** : la position d'origine (`WINDOWPLACEMENT`) est mémorisée avant le déplacement et rendue à la fin.
- **Au-dessus des autres** : inutile sur un écran virtuel, donc non appliqué.
- **Droits** : ceux du mode actuel, soit une session bureau à distance avec contrôle clavier et souris.

## PC local

- Choisir une appli demande à la fenêtre principale d'ouvrir une fenêtre de session pour l'écran attribué, avec l'identifiant de l'appli.
- Chaque fenêtre ignore les messages des autres applis. Aujourd'hui, elle y verrait une prise de contrôle et quitterait le mode.
- Quand la liste des écrans change, chaque fenêtre recalcule l'écran de son appli d'après sa position.

## Cas particuliers

| Cas | Comportement |
|---|---|
| Ajout d'écran refusé ou trop lent | Message, l'appli reste où elle est |
| Appli déjà isolée | Sa fenêtre locale passe devant |
| Coupure réseau | Applis rendues au laptop, fenêtres d'applis fermées, session rétablie en écran entier |
| Arrêt brutal de GD Remote à distance | Applis à récupérer au retrait des écrans virtuels ; à vérifier en essai |
| Mode confidentialité actif | Isolement refusé : ce mode utilise les mêmes écrans virtuels |
| Écrans virtuels déjà branchés par l'utilisateur | Comptés dans la limite de quatre, jamais retirés |
| Appli lancée en administrateur | Nécessite GD Remote installé comme service |

## Limites acceptées

- Une seule souris et un seul clavier, partagés avec la personne devant le laptop.
- Le curseur du laptop peut s'égarer sur un écran virtuel, invisible sur place.
- L'écran du laptop peut clignoter à chaque ajout d'écran.
- La taille d'une appli est bornée par celle de l'écran virtuel, 1920 × 1080 au départ.
- Le son reste commun à toutes les applis.

## Étapes, chacune essayée avant la suivante

0. **Sans code** : valider la fenêtre unique sans habillage, puis ajouter un écran virtuel depuis le menu Affichage et y glisser une appli. Critère : image fluide, clignotement acceptable, laptop utilisable après le retrait.
1. **Une appli** sur écran virtuel, dans sa propre fenêtre locale, avec retour propre sur le laptop.
2. **Deux à quatre applis** : table de suivi, réserve d'écrans, limite.
3. **Débordements** : cadre étendu aux menus et boîtes de dialogue de l'appli présents sur le même écran virtuel.
4. **Confort**, à décider plus tard : icône de l'appli dans la barre des tâches, lanceur d'applis, écran virtuel à la taille de l'écran local.

## Vérification

- Tests Dart : choix de l'écran après un changement de liste, messages d'une autre appli ignorés.
- Test Rust : attribution et libération des écrans de la réserve, sans le pilote.
- Compilation GitHub, puis essai réel à chaque étape.

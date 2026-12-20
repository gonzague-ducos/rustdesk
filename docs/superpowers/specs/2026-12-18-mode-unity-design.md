# Mode Unity : conception

Statut : codé le 2026-12-19 sur `feat/mode-unity`, fonctionne de station vers laptop-5 (déclaré par gducos le 2026-12-20). Remplace le mode à une seule fenêtre de [`2026-12-18-fenetre-isolee-design.md`](2026-12-18-fenetre-isolee-design.md), dont il garde la fenêtre sans habillage.

## But

Utiliser plusieurs applis du PC distant Windows en même temps, chacune dans sa propre fenêtre locale sans habillage, comme le mode Unity de VMware.

## Historique de la décision

1. Première conception, validée par gducos : un écran virtuel par appli.
2. Échec le 2026-12-19 : laptop-5 est un PC ARM64. Le pilote Amyuni livré n'existe que pour x86 et x64 (`setupapi.dev.log` : `0xe0000228`). Le pilote libre [Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver) est refusé par Windows 11 ARM sans désactiver des protections (tickets 465 et 483). Écarté.
3. Essai concluant sur laptop-5 : `PrintWindow` avec `PW_RENDERFULLCONTENT` photographie Excel, Firefox, Edge et Opera cachés à 100 %, en 36 à 58 ms. Retenu, sans pilote.

## Principe

Chaque appli est filmée comme si elle était un écran, numéroté à partir de 1000. La chaîne vidéo existante (encodage, transport, une fenêtre locale par numéro d'écran) sert sans changement.

- **Appli active à distance** : copie de la zone de l'écran qu'elle occupe. Elle est au premier plan, donc ses menus et boîtes de dialogue sont dans l'image, coupés à ses bords.
- **Appli en arrière-plan** : `PrintWindow`, cinq images par seconde au plus.
- **Boîtes de dialogue** : une fenêtre du même programme au premier plan compte comme l'appli active, car Office rattache ses boîtes à une fenêtre cachée et non au classeur. Une boîte qui bloque l'appli reste devant quand la fenêtre locale reprend le focus.
- **Focus** : activer une fenêtre locale met l'appli distante au premier plan. L'hôte attend que ce soit fait (300 ms au plus) avant de traiter le clic qui suit, pour qu'il ne tombe pas sur une autre appli. La molette est ignorée sur une fenêtre locale inactive. Le clavier n'est pris que tant que la souris est sur la fenêtre d'appli (sous Windows, une session ordinaire le garde tant que sa fenêtre est active).

- **Barre des tâches** : l'hôte envoie le titre et l'icône de l'appli (`WindowLook`), vérifiés chaque seconde et renvoyés s'ils changent. Le poste local les donne à la fenêtre, avec un identifiant de barre des tâches (`AppUserModelID`) propre à chacune. Une pastille bleue dans le coin de l'icône et le nom du PC distant (alias, sinon nom d'hôte, sinon identifiant) à la fin du titre en indiquent l'origine. Une version plus ancienne en face ignore ce message.

## Usage

1. La fenêtre de session reste le poste de commande.
2. Choisir une appli dans « Fenêtre » l'ouvre à part. Huit au maximum, toutes connexions confondues.
3. Fermer l'appli ferme sa fenêtre locale. Fermer la fenêtre locale laisse l'appli ouverte à distance.
4. La connexion se termine avec la dernière fenêtre locale.

## Règles

| Cas | Comportement |
|---|---|
| Appli déjà ouverte à part | Sa fenêtre locale passe devant |
| Reconnexion | Fenêtres d'applis fermées, session en écran entier |
| Fenêtre distante redimensionnée | Flux relancé à la nouvelle taille |
| Fenêtre distante réduite | Fenêtre locale réduite |
| Fenêtre de session fermée, applis ouvertes | L'écran entier n'est plus transmis |
| Identifiant absent de la liste de l'hôte | Refusé, rien n'est filmé |
| Droits | Session bureau à distance avec contrôle clavier et souris |

`support_window_view` vaut `3` ; une version plus ancienne en face masque le bouton.

## Limites

- Pas d'icône pour les applis qui n'en déclarent pas par `WM_GETICON` ni par leur classe (certaines du Microsoft Store) : celle de GD Remote reste.
- Une seule souris et un seul clavier, partagés avec la personne devant le PC distant.
- Un menu ou une boîte de dialogue qui déborde de l'appli est coupé.
- Une fenêtre toujours au-dessus des autres, ou une notification, apparaît dans l'image de l'appli active.
- Certaines applis suspendent leur affichage quand elles sont cachées (vidéo dans un navigateur).
- Chaque appli en arrière-plan coûte du processeur à distance.
- Applis en administrateur : GD Remote doit tourner comme service.

# T2's Daddy

Runner PC non officiel, proposé par défaut par [T2 Launcher](https://github.com/depre99ed/leonida-launcher) (anciennement Leonida Launcher, même dépôt).
Unofficial PC runner, the default runner of T2 Launcher (formerly Leonida Launcher, same repository).

- Menu F10 sur le côté (manette : LB + RB + croix haut) · side F10 menu (pad: LB + RB + D-pad up)
- Panneau F9 à placer, à dimensionner et à personnaliser (infos, fond, couleurs) · F9 panel you can place, size and customise
- Sauvegarde au combo LB + RB + croix bas (ou F11) et rappel après 15 min sans sauvegarde · save combo and reminder

## Nouveautés de la 1.2.3-t2.7 · What's new in 1.2.3-t2.7

- **Modèle DLSS « M » par défaut** (il était « K ») : le feuillage est mieux reconstruit. « K » reste disponible (`LARP_DLSS_PRESET=K`, ou le menu F10) et reste un peu plus rapide au banc · **DLSS preset M by default** (it was K): foliage is rebuilt better. K is still available and a little faster on the bench.
- Compteurs du lancer de rayons placés dans la mémoire de la carte graphique · ray tracing counters now live in card memory. Mesure en cours · measurement in progress.
- Les lignes d'attente de la carte graphique sont écrites au niveau « info », une toutes les cinq secondes · the GPU wait diagnostics lines are logged at info, one per five seconds.
- Émulation de `clzero` : une zone mémoire connue répond 65 536 fois (au lieu de 4 096) avant de redemander à Windows (`LARP_CLZERO_REGION_USES`) · `clzero` emulation trusts a known region 65,536 times (was 4,096).
- Un verrou de chargement de bibliothèques est libéré même si le chargement échoue, ce qui évite de bloquer les suivants (upstream #2198) · the library loader lock is released when a load fails, so it no longer blocks later ones.
- Essais **coupés par défaut**, pour les curieux : correctif du gel des longues sessions (`LARP_FIX_709`), anisotropie 16x (`LARP_ANISO_16`), part de mémoire annoncée au jeu (`LARP_TITLE_USE_SHARE`) · off-by-default experiments: long-session freeze fix, 16x anisotropy, memory share told to the title. See `docs/environment-variables.md`.

## Nouveautés de la 1.2.3-t2.6 · What's new in 1.2.3-t2.6

- **Son de voiture sur la musique du dossier `musique`** (`LARP_RADIO_CABIN`, activé par défaut) : dans le véhicule on entend l'habitacle (basses, aigus adoucis, petites réflexions) ; en descendant, la musique s'entend de l'extérieur (portière ouverte, puis fermée, puis qui s'éloigne) avant de s'éteindre en douceur. Le son suit la direction de la caméra · **car sound on the `musique` folder's music** (on by default): the cabin in the vehicle, then heard from outside once you get out, following the camera's direction. Spotify n'est pas concerné · Spotify is not affected.
- Menu F10 : navigation à la manette (haut / bas changent de ligne, gauche / droite changent la valeur), **choisir n'applique plus tout de suite** (sélection en attente, A pour appliquer), recherche dans tous les onglets, filtres rapides, animations, nouveau curseur · F10 menu: pad navigation, a choice is applied only with A, search across every tab, quick filters, motion, new cursor.
- Échelle de LOD du monde maintenue comme dans `settings.ini` (`LARP_LOD_HOLD`, activé par défaut) · the world LOD scale is held where `settings.ini` wants it.
- Essais **coupés par défaut**, pour les curieux : musique mêlée à la radio du jeu (`LARP_RADIO_MUSIC_INGAME`, `LARP_RADIO_MUSIC_XMA`), recherche de la position de la voiture (`LARP_RADIO_CAR_FINDER`), lectures parallèles des archives (`LARP_DSTORAGE_PARALLEL_READS`), seconde chance des textures sans propriétaire (`LARP_OWNERLESS_SECOND_CHANCE`) · off-by-default experiments, listed in `docs/environment-variables.md`.

## Nouveautés de la 1.2.3-t2.5 · What's new in 1.2.3-t2.5

- **Mode musique** : dans un véhicule, la radio du jeu est remplacée par l'appli Spotify de bureau (pilotée par les commandes multimédia de Windows) ou par les fichiers que vous mettez dans le dossier `musique` à côté de `bin\` (MP3, FLAC, OGG, WAV, M4A). Rien n'est téléchargé et **aucune musique n'est fournie**. Touche F3 / double appui bas de la croix pour l'activer, F2 / F1 pour changer de piste, titre affiché à chaque piste · **music mode**: in a vehicle the game's radio is replaced by the desktop Spotify app (driven through Windows' media controls) or by the files you put in the `musique` folder next to `bin\`. Nothing is downloaded and **no music is provided**.
- Menu F10 refait, en 7 onglets, avec icônes, commutateurs et choix courts en segments, **utilisable à la souris** (clic gauche : valeur suivante, clic droit : précédente) · F10 menu redesigned in 7 tabs, usable with the mouse
- Nouvel onglet Musique, onglet « Image » renommé « Graphismes », options du runner rangées par fonction, profil « Beau » · new Music tab, Image tab renamed Graphics, runner options grouped by purpose, a "Beautiful" profile
- Compilation des pipelines en jeu : indicateur discret en bas à droite par défaut (`LARP_PIPELINE_PROGRESS=full` pour la carte avec barre, `off` pour rien) · pipeline compilation shown as a small indicator by default
- Réglages détaillés : `docs/environment-variables.md` · settings listed in `docs/environment-variables.md`

## Nouveautés de la 1.2.3-t2.4 · What's new in 1.2.3-t2.4

- Environ +2 images par seconde au banc : les fils de préparation des commandes passent en priorité plus haute, l'image reste identique · about +2 fps on the bench: the command-recording threads run at a higher priority, same picture
- Mémoire graphique stable sur une longue partie : les allocateurs de commandes sont recyclés · steady graphics memory over a long session: command allocators are recycled
- Modèle DLSS « K » par défaut (0,6 ms de moins que « M » au banc) · DLSS preset K by default (0.6 ms faster than M on the bench)
- DLSS 5 (rendu neuronal, DLSS-NR) : option **coupée par défaut**, à activer dans le menu F10 (options du runner, au prochain lancement). Elle demande le fichier du modèle de NVIDIA `nvngx_dlssnr.dll`, qui n'est **pas fourni** (licence de NVIDIA) ; sans lui, le runner continue normalement · DLSS 5 (neural rendering): **off by default**, turned on in the F10 menu (runner options, next launch). It needs NVIDIA's model file `nvngx_dlssnr.dll`, which is **not provided**; without it the runner carries on as usual.
- Réglages avancés par variables d'environnement, tous coupés ou sans effet par défaut : voir `docs/environment-variables.md` · advanced switches, listed in `docs/environment-variables.md`

## Installer · Install

Le plus simple : [T2 Launcher](https://github.com/depre99ed/leonida-launcher/releases/latest), qui le propose au premier lancement.
Sinon, télécharger l'archive de la [dernière version](https://github.com/depre99ed/t2s-daddy/releases/latest) et la décompresser.
The easiest way is T2 Launcher; otherwise download the archive of the latest release and extract it.

Les fichiers du jeu ne sont pas fournis · game files are not included.

## Licence

GPL v3 (fichier [LICENSE](LICENSE)). Basé sur LARP de LarpCity, sous la même licence · based on LarpCity's LARP, same licence.

DLSS-NR (rendu neuronal) : intégration portée de [larp-frontier](https://github.com/cuddlyblanket/larp-frontier) de cuddlyblanket et contributeurs (GPL-3.0-or-later), `crates/larp-gpu/src/nr.rs` · ported from larp-frontier. Le modèle `nvngx_dlssnr.dll` de NVIDIA n'est pas dans ce dépôt · NVIDIA's model is not part of this repository.

## Composants tiers · Third-party components

- Icônes des onglets du menu F10 : [Material Symbols](https://fonts.google.com/icons) de Google, licence Apache 2.0 (texte dans `crates/larp-gpu/assets/icons/`) · F10 tab icons: Material Symbols by Google, Apache-2.0.
- Lecture du dossier `musique` : crate [symphonia](https://github.com/pdeljanov/Symphonia) (MPL-2.0, compatible GPL v3) et ses sous-crates `symphonia-*` (MPL-2.0). Autres dépendances ajoutées : `bitflags`, `bytemuck`, `core_detect`, `encoding_rs`, `extended`, `multiversion_no_op`, `scopeguard`, `simdutf8` (MIT, Apache 2.0, Zlib ou BSD-3-Clause, voir `Cargo.lock`) · music folder decoding by symphonia (MPL-2.0) and the other crates listed.
- Le mode musique pilote l'appli Spotify de bureau installée par le joueur, ou lit les fichiers que le joueur met lui-même dans son dossier `musique` ; rien n'est téléchargé, aucune musique n'est fournie · the music mode drives the player's own desktop Spotify app, or plays files the player puts in the `musique` folder; nothing is downloaded, no music is provided.

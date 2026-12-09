# T2's Daddy

Runner PC non officiel, proposé par défaut par [T2 Launcher](https://github.com/depre99ed/leonida-launcher) (anciennement Leonida Launcher, même dépôt).
Unofficial PC runner, the default runner of T2 Launcher (formerly Leonida Launcher, same repository).

- Menu F10 sur le côté (manette : LB + RB + croix haut) · side F10 menu (pad: LB + RB + D-pad up)
- Panneau F9 à placer, à dimensionner et à personnaliser (infos, fond, couleurs) · F9 panel you can place, size and customise
- Sauvegarde au combo LB + RB + croix bas (ou F11) et rappel après 15 min sans sauvegarde · save combo and reminder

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

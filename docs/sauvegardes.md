# Sauvegardes assistées (`LARP_SAVE_ASSIST`)

La partie « en jeu » du système de sauvegarde semi-automatique : combo manette,
touche clavier, proposition à l'écran, minuterie, détection « le jeu permet de
sauvegarder », demande de sauvegarde au jeu, et journal d'événements pour le
launcher (qui garde l'historique des sauvegardes). Le contrat avec le launcher
est `contrat-sauvegardes.md` (dépôt du launcher) ; ce fichier dit ce que le
runner en fait.

**Tout est coupé par défaut.** Sans `LARP_SAVE_ASSIST=1` (ou `observe`), aucun
fil ne démarre, la manette, la vibration et les sauvegardes passent comme avant.

Le jeu sauvegarde toujours par sa propre routine : le runner n'écrit jamais une
sauvegarde, ne la change pas d'emplacement, ne la re-signe pas.

## Variables

| Variable | Valeurs | Défaut | Sens |
|---|---|---|---|
| `LARP_SAVE_ASSIST` | `0`, `1`, `observe` | `0` | `1` : combo, touche, proposition, notifications, événements. `observe` : événements et journal seulement (ni combo, ni proposition, ni demande). |
| `LARP_SAVE_PROMPT_MIN` | minutes entières | `15` | Minutes sans sauvegarde d'un emplacement (`SARC*`) avant la proposition ; `0` = jamais (combo seul). |
| `LARP_SAVE_KEY` | nom de touche de `controls.ini`, `none` | `F8` | Équivalent clavier du combo. Voir plus bas : F8 est souvent prise, le runner prend alors **F11**. |
| `LARP_EVENTS_FILE` | chemin | absent | Fichier JSON Lines où les événements sont ajoutés. |
| `LARP_SAVE_DEBUG` | `0`, `1` | `0` | Chaque changement de l'état lu, chaque proposition et chaque demande dans le journal (niveau info). |

## Combo et touche

- Manette (Xbox et PlayStation, par SDL3 ou XInput, boutons par position) :
  **LB + RB + croix bas maintenus 1 s** (L1 + R1 + bas). Une demande par appui ;
  pour recommencer, tout relâcher.
- Ce que le jeu ne reçoit pas : la croix bas tant que les deux gâchettes hautes
  sont tenues ; les trois boutons dès que le combo est complet, jusqu'à ce
  qu'ils soient relâchés (0,35 s au plus après la fin du combo). LB et RB tenus
  *avant* que le combo soit complet passent au jeu (roue des armes, couverture),
  comme pour le combo du menu F10 (**LB + RB + croix haut maintenus 0,4 s**,
  L1 + R1 + haut) : relâchés sans mouvement de stick, ils ne changent rien. Les
  deux combos ne se confondent pas : haut et bas ensemble ne déclenchent ni l'un
  ni l'autre, et la croix haut ne passe pas non plus au jeu tant que les deux
  gâchettes hautes sont tenues.
- Rien n'est pris quand le menu F10 est ouvert (LB/RB changent d'onglet, bas
  descend dans la liste).
- Clavier : `LARP_SAVE_KEY`, à l'appui. Le jeu ne reçoit pas la touche.
  **F8 est déjà prise** par le runner quand le crochet de recentrage de la
  caméra des véhicules est posé (souris-clavier avec la caméra directe, build
  1.0.2.1 : le cas habituel) et, dans une version diagnostics, par
  l'enregistreur de passes. F5, F6, F7, F9 et F10 sont aussi au runner. Une
  touche prise donne **F11** (libre dans le runner), et le journal le dit
  (`save assist: F8 is … : the save key is F11 instead`).
- Si une proposition est affichée, le combo ou la touche l'accepte
  (`save_prompt accepted`, puis `save_request` avec `source: prompt`).
- Petite vibration (0,12 s, un quart de puissance) quand le jeu a mis la
  sauvegarde en file, si la demande venait de la manette.

## Proposition et notifications

Un petit bandeau en haut au centre (sous la barre de progression des
pipelines), sur une ligne :

- proposition, 8 s : « Sauvegarder maintenant ? Maintiens LB + RB + ↓ »
  (L1 + R1 sur manette PlayStation ; « Appuie sur F11 » quand le clavier
  pilote le jeu). Sans le pont (plus bas), rien ne peut demander la sauvegarde
  au jeu : la proposition devient un rappel, « Pas de sauvegarde depuis
  15 min ».
- « Sauvegarde demandée… », puis « Sauvegardé » (vert) quand le jeu a écrit
  l'emplacement, ou « Impossible maintenant : <raison> » / « Échec de la
  sauvegarde (0x…) » (orange).

Textes traduits dans les 10 langues de `locales/` (clés `save.*`), langue du
runner (`LARP_LANGUAGE`, menu F10, sinon celle du système).

La proposition vient après `LARP_SAVE_PROMPT_MIN` minutes sans sauvegarde d'un
emplacement, comptées depuis l'entrée en jeu de la session (ou la dernière
sauvegarde), seulement si rien ne s'y oppose ; elle ne revient pas avant
5 minutes après avoir été ignorée ou acceptée, et part dès que quelque chose
s'y oppose. Ce qui s'y oppose :

| Signal | Source | Raison |
|---|---|---|
| menu F10 ouvert, carte du monde ouverte, fenêtre en arrière-plan | runner | `menu` |
| jeu en pause ou menu du jeu (octets de pause du build 1.0.2.1) | runner | `menu` |
| jeu retenu au menu pendant la compilation des pipelines ; pas de joueur local (build 1.0.2.1) ; pas encore en jeu | runner | `loading` |
| mise à jour d'un emplacement ouverte (< 30 s), ou emplacement écrit il y a moins de 10 s | runner (xgamesave) | `in_progress` |
| plugin du pont arrêté depuis 1,5 s (le jeu n'exécute plus ses scripts : pause, chargement) | pont | `menu` |
| écran de chargement, écran pas « fondu entrée », chargement en attente, joueur pas « en jeu », pas de ped | pont | `loading` |
| sauvegarde en cours, autosauvegarde en attente | pont | `in_progress` |
| mort, arrestation | pont | `dead` |
| cinématique, changement de personnage, contrôle du joueur coupé | pont | `cutscene` |
| niveau de recherche > 0 | pont | `wanted` |
| combat | pont | `combat` |
| mission | **aucun natif connu** | (`mission` jamais donnée pour l'instant) |

« En jeu » : le pont dit joueur en jeu, sinon (build 1.0.2.1) il y a un joueur
local, sinon un emplacement a été lu (« Save Game Data ») ou écrit.

## Événements (`LARP_EVENTS_FILE`)

Comme le contrat : UTF-8, une ligne JSON par événement, ajout seulement, écrit
et vidé sur disque (`sync_data`) ligne par ligne par un fil à part (le jeu
n'attend jamais le disque ; une ligne qui ne s'écrit pas est perdue, le jeu
continue). `t` en UTC à la seconde.

```json
{"t":"2026-12-08T17:00:00Z","type":"session","state":"start"}
{"t":"…","type":"session","state":"in_game"}
{"t":"…","type":"save_prompt","state":"shown"}
{"t":"…","type":"save_prompt","state":"accepted"}
{"t":"…","type":"save_request","source":"prompt","result":"queued"}
{"t":"…","type":"save_committed","container":"SARC0015","version":226,"source":"prompt","title":"(Auto) BuckMe"}
{"t":"…","type":"save_request","source":"combo","result":"refused","reason":"wanted"}
{"t":"…","type":"save_failed","container":"SARC0015","hresult":"0x80830002"}
{"t":"…","type":"session","state":"exit"}
```

- `save_committed` pour chaque conteneur écrit (aussi `Player`,
  `SettingsProfileSettings`) ; `version` = le `v<N>` du dossier ; `title` =
  « Save Game Header », UTF-16LE de 0x24 à 0x124.
- `source` : `combo` ou `prompt` pour le premier emplacement `SARC*` écrit
  moins de 120 s après que le jeu a accepté une demande du runner ; sinon
  `game` (les autres conteneurs sont toujours `game`).
- `save_failed` : la soumission de la mise à jour a échoué (rien n'est écrit,
  jamais de `save_committed` pour elle). Les codes sont ceux de l'émulation
  (`0x80830002` pas d'accès, `0x80830003` disque plein, `0x80830005` trop gros,
  `0x80830006` quota). Une erreur que le jeu détecte avant de soumettre ne se
  voit pas.
- `session exit` : écrit avant la fin du processus (300 ms au plus), sur
  toutes les sorties qui passent par l'arrêt des manettes.

## Le pont : demander la sauvegarde au jeu

Demander une sauvegarde et savoir si le jeu le permet passe par les natifs de
script du jeu. Le runner **n'appelle aucun natif lui-même** : il lit ce que lui
dit un fournisseur d'état (`crates/larp-hle/src/save_assist/game_state.rs`) :

- `Unknown` (stub) ou un pont muet : seuls les signaux du runner ; le combo
  répond « indisponible » (`reason: unavailable`), la proposition est un rappel.
- `Bridge` : une page de mémoire partagée `Local\LarpSaveAssist-<pid>` que
  remplit un plugin compagnon, **`tools/save-bridge`** (`LarpSaveBridge.asi`),
  qui tourne sur **ViceHook** (github.com/0x000NULL/vicehook). ViceHook lie les
  natifs par leur identifiant dans le jeu en cours, exécute le script du plugin
  en fibre sur le fil de script du jeu (élu et stable), et protège chaque appel
  (une faute rend des zéros). Le plugin lit l'état ~4 fois par seconde ; à une
  demande, il relit, vérifie les bits que le runner lui donne, puis appelle
  `_REQUEST_AUTO_SAVE`, qui met en file une autosauvegarde dans `SARC0015`
  (refusée par le jeu si un chargement est en attente ou une opération déjà en
  file).

Pourquoi pas les natifs dans le runner : le runner n'a pas de point d'accroche
par image sur le fil de script ; chaque gestionnaire de natif commence par
`cmp dword [rcx+10h], 0` suivi d'un saut relatif (`js`), que
`callhook::hook_entry` ne sait pas déplacer ; et Rust n'a pas de garde SEH pour
un natif qui fait une faute. ViceHook fait déjà tout cela, sous licence MIT, et
tourne sous LARP 1.2.3 (issue larpcity/larp#2740).

### Installation (non vérifiée en jeu)

1. Compiler le runner : `cargo build --release -p larp`.
2. Compiler le plugin : `cargo build --release --manifest-path tools/save-bridge/Cargo.toml`,
   puis copier `tools/save-bridge/target/release/larp_save_bridge.dll` sous le nom
   `LarpSaveBridge.asi`.
3. Mettre `ViceHook.dll` (version 0.3.2 ou plus, à télécharger soi-même depuis
   la page de ViceHook) et `LarpSaveBridge.asi` dans `Larp\mods\`.
   LARP charge aussi les `.asi` de ce dossier (issue #2740) : le plugin, chargé
   deux fois, n'a qu'une copie active (elle « possède » la page).
4. `ViceHook.log` dit « LarpSaveBridge: linked to larp's save assist » et la
   liste des natifs non liés (attendu : `none`).

### Page partagée, ABI 1

Champs `u32` petit-boutiens, 0x50 octets ; « runner » = écrit par le runner,
« plugin » = écrit par la copie du plugin qui possède la page.

| Offset | Champ | Qui | Sens |
|---|---|---|---|
| 0x00 | `magic` | runner | `0x3142534C` (« LSB1 »), écrit en dernier |
| 0x04 | `abi` | runner | 1 |
| 0x08 | `pid` | runner | processus |
| 0x0C | `owner` | plugin | étiquette de la copie qui répond |
| 0x10 | `heartbeat` | plugin | +1 à chaque image où le script tourne |
| 0x14 | `seq` | plugin | seqlock de l'état (impair pendant l'écriture) |
| 0x18 | `known` | plugin | bits lus |
| 0x1C | `value` | plugin | leurs valeurs |
| 0x20 | `wanted` | plugin | niveau de recherche (-1 inconnu) |
| 0x24 | `frame` | plugin | `GET_FRAME_COUNT` |
| 0x28 | `game_version` | plugin | `getGameVersion()` de ViceHook (1794606036 = 1.0.2.1) |
| 0x2C | `hook_version` | plugin | `getHookVersion()` |
| 0x30 | `request` | runner | numéro de demande (+1 à chaque demande, jamais 0) |
| 0x34 | `must_clear` | runner | bits qui doivent être à 0 |
| 0x38 | `must_set` | runner | bits qui doivent être à 1 |
| 0x3C | `answered` | plugin | dernière demande traitée (écrit en dernier) |
| 0x40 | `result` | plugin | 1 en file, 2 état contre, 3 le jeu a dit non, 4 natif absent, 5 observation seule |
| 0x44 | `failed` | plugin | bits en échec (résultat 2) |
| 0x48 | `mode` | runner | 1 observation, 2 demandes permises |
| 0x4C | `debug` | runner | 1 : le plugin journalise l'état dans `ViceHook.log` |

### Natifs utilisés (build Xbox Series 1.0.2.1)

Noms et sens : lectures communautaires du code décompilé, **non vérifiées**.
Sources : la NativeDB de ScriptHook VI (CC BY 4.0, via `data/` de
ViceHook) et rage.tools `vi-natives` (dépôt sans licence : on n'en reprend que
les identifiants). Un bit qu'on n'a pas pu lire ne compte ni pour ni contre.

| Bit | Natif | Id | Arguments | Confiance | Usage |
|---|---|---|---|---|---|
| — | `PLAYER_PED_ID` | `0x6471F11FF69D8A77` | — → entité | verified-medium | ped du joueur (bit `ped`) |
| — | `GET_PLAYER_INDEX` | `0x26A8372BB81C7A4F` | — → int | corroborated | index du joueur |
| playing | `IS_PLAYER_PLAYING` | `0x93551A734004CA67` | index | corroborated | doit être 1 |
| dead | `IS_PLAYER_DEAD` | `0x98670C68D163C034` | index | corroborated | doit être 0 |
| control | `IS_PLAYER_CONTROL_ON` | `0xBF3072E0CFFAE89E` | index | model-verified-medium (sans nom dans la NativeDB) | doit être 1 |
| arrested | `IS_PLAYER_BEING_ARRESTED` | `0x9C3A7C8B37E7C516` | ped, false | hash-proven | doit être 0 |
| combat | `IS_PED_IN_COMBAT` | `0x9959D871B7A60E03` | ped, aucune cible | corroborated | doit être 0 (cible nulle = « n'importe qui », lecture héritée de l'opus précédent : à vérifier) |
| wanted | `GET_PLAYER_WANTED_LEVEL` | `0xF6740262543ACD06` | ped → int | verified-medium | doit être 0 |
| switching | `IS_PLAYER_SWITCH_IN_PROGRESS` | `0xAD6886E212DF34E0` | — | verified-descriptive | doit être 0 |
| faded_in | `IS_SCREEN_FADED_IN` | `0x0430B50DC8065BD9` | — | verified-descriptive | doit être 1 |
| cutscene | `_IS_CUTSCENE_PLAYING` | `0x5729033625EDA6F2` | — | iter1-medium | doit être 0 |
| loading_screen | `GET_IS_LOADING_SCREEN_ACTIVE` | `0x6F9A64F38E2B40A7` | — | corroborated | doit être 0 |
| saving | `_IS_SAVE_IN_PROGRESS` | `0xF5B05E48C919637E` | — | ghidra-consensus | doit être 0 |
| autosave_pending | `_IS_AUTO_SAVE_PENDING` | `0xCAF5A18E7A234107` | — | iter1-medium | doit être 0 |
| load_pending | `_SAVEGAME_IS_LOAD_PENDING` | `0x91C7DC428878E14F` | — | **estimate low** | doit être 0 (le drapeau sur lequel la demande refuse déjà) |
| autosave_enabled | `_SAVEGAME_IS_AUTOSAVE_ENABLED` | `0x3CFB9100DA269303` | — | iter2-medium | journal seulement |
| autosave_queued | `0x0F62045B14D3B3B1` | | — | **deux lectures** : `_IS_AUTOSAVE_QUEUED` (vi-natives) / `IPL_GROUP_SWAP_IS_ACTIVE` (NativeDB) | journal seulement |
| mission_hud | `_UI_IS_MISSION_HUD_ITEM_VISIBLE` | `0x2500C6A2BC6DF401` | — | iter1-medium | journal seulement (piste pour « mission ») |
| — | `GET_FRAME_COUNT` | `0x030EFF3E882056A7` | — | corroborated | journal |
| — | `_REQUEST_AUTO_SAVE` | `0x84760FFBBA83E5AF` | — → bool | iter2-medium (sans nom dans la NativeDB) | **la demande** |

## Plan d'essais (chacun sur une COPIE des données)

Jamais sur les vraies sauvegardes : copier le dossier de données
(`robocopy "<Larp>\data" "D:\Games\essais-sauvegardes\data" /E`) et lancer avec
`LARP_DATA_DIR=D:\Games\essais-sauvegardes\data`,
`LARP_EVENTS_FILE=D:\Games\essais-sauvegardes\events.jsonl`,
`LARP_SAVE_DEBUG=1`. Après chaque essai, comparer `events.jsonl`, le journal
(`save assist:`) et `ViceHook.log`.

1. **Rien ne change sans la variable** : sans `LARP_SAVE_ASSIST`, aucune ligne
   `save assist` dans le journal, F8 change toujours le recentrage caméra en
   véhicule, LB/RB/bas passent au jeu, pas de bandeau.
2. **Observation sans plugin** (`LARP_SAVE_ASSIST=observe`) : charger une
   partie, faire une sauvegarde manuelle et laisser une autosauvegarde se faire.
   Attendu : `session start`, `in_game`, `save_committed` avec le bon
   conteneur, le bon `v<N>` (dossier) et le bon titre, `source: game` ;
   `session exit` à la fermeture. Dans le journal, les lignes `runner: menu …
   loading … local player …` doivent suivre pause, carte, F10, Alt+Tab,
   chargement.
3. **Observation avec le plugin** (même variable, ViceHook + plugin installés) :
   `ViceHook.log` dit « linked », aucun natif absent ; le journal montre
   `bridge Live: playing=1 …`. Noter les bits dans chaque situation pour
   valider chaque natif : menu pause (le pont passe-t-il `Stalled` ?), carte,
   téléphone, cinématique (`cutscene`, `control`), changement de personnage
   (`switching`), étoiles de recherche (`wanted`), combat (`combat`), mort
   (`dead`), arrestation (`arrested`), écran de chargement, début et fin de
   mission (`mission_hud` ?), autosauvegarde du jeu (`saving`,
   `autosave_pending`, `0x0F62…`).
4. **Demande en balade libre** (`LARP_SAVE_ASSIST=1`, `LARP_SAVE_PROMPT_MIN=0`) :
   combo 1 s sur manette Xbox. Attendu : « Sauvegarde demandée… », vibration,
   `ViceHook.log` « request 1: result 1 », `save_request queued`, puis
   `save_committed SARC0015 … source: combo`, « Sauvegardé ». Recharger cette
   sauvegarde depuis le menu du jeu : position, heure, état du monde corrects.
5. **Même chose** avec une manette PlayStation (SDL3) et avec la touche
   clavier (F11 ou celle que le journal annonce).
6. **Refus** : avec des étoiles de recherche, en combat, pendant une
   cinématique, mort, en arrestation, au menu pause, carte ouverte : toast
   « Impossible maintenant : … », `save_request refused` avec la bonne raison,
   aucun `save_committed`.
7. **Pendant une mission** (le plus important, rien ne la détecte encore) :
   faire le combo en mission. Le jeu met-il la sauvegarde en file ? Si oui,
   recharger la sauvegarde obtenue (sur la copie !) : reprend-elle au début de
   la mission, au point de contrôle, ou casse-t-elle la mission ? Chercher un
   signal de mission : console de ViceHook, `trace 0x37A6A63FE57FA549`
   (`SET_MISSION_FLAG`) et `trace 0x2500C6A2BC6DF401` en lançant une mission.
8. **Échec d'écriture** : rendre le dossier `SARC0015~…` de la copie en
   lecture seule (refus d'écriture pour l'utilisateur), faire le combo.
   Attendu : `save_failed` avec un code, aucun `save_committed`, toast
   « Échec de la sauvegarde », le message du jeu.
9. **Menu F10 ouvert** : le combo navigue dans le menu (onglets, liste) et ne
   demande rien ; aucune proposition tant qu'il est ouvert ; rien ne « fuit »
   au jeu en le refermant.
10. **Proposition** (`LARP_SAVE_PROMPT_MIN=1`) : après 1 min sans sauvegarde
    en balade, bandeau 8 s (`shown`, puis `expired`) ; revient 5 min plus tard ;
    acceptée par le combo (`accepted`, `save_request source: prompt`) ; jamais
    dans les cas de l'essai 6 ni en mission (une fois un signal trouvé).
11. **Fuites du combo** : LB + RB puis bas, à pied, en voiture, roue des armes
    ouverte : noter toute action du jeu.
12. **Double chargement** : `ViceHook.log` montre-t-il deux « linked » ? Un
    seul « request » par demande.

## Limites connues

- Aucune détection de mission : une demande pendant une mission peut être
  acceptée par le jeu. Le coffre du launcher garde la version précédente.
- Les sens des natifs sont des lectures communautaires ; ceux marqués
  « estimate low » ou à deux lectures ne servent qu'au journal, sauf
  `_SAVEGAME_IS_LOAD_PENDING`, qui double un refus du jeu lui-même.
- Les octets de pause et le joueur local ne sont lus que sur le build 1.0.2.1
  (adresses fixes, déjà utilisées par la caméra souris).
- Le pont dépend de ViceHook (non fourni ici) et de sa compatibilité avec la
  version de LARP.

<p align="center">
  <img src="../../assets/branding/app-icon-352.png" width="76" alt="Icône Oh-My-Notes">
</p>

<h1 align="center">Oh-My-Notes</h1>

<p align="center">
  <b>Des notes rapides et locales, enregistrées comme de vrais fichiers sur votre appareil.</b><br>
  Un espace de travail natif en Rust + GPUI pour macOS et Windows, complété par un studio Android léger pour smartphones et tablettes propulsé par le même cœur Rust : Markdown enrichi, annotations manuscrites, tableaux blancs Excalidraw, bases de données SQLite multivues, Web Clipper et outils pour agents IA. Gratuit, open source et zéro télémétrie.
</p>

<p align="center">
  <a href="../../README.md">English</a> · <a href="../../README.zh-CN.md">简体中文</a> · <a href="README.zh-TW.md">繁體中文</a> · <a href="README.ja.md">日本語</a> · <a href="README.ko.md">한국어</a> · <a href="README.es.md">Español</a> · Français
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="https://img.shields.io/github/v/release/retvyn/oh-my-notes?label=release&color=2f6feb" alt="Dernière version"></a>
  <a href="https://github.com/retvyn/oh-my-notes/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/retvyn/oh-my-notes/ci.yml?branch=main&label=CI" alt="Statut CI"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20arm64%20%26%20Intel%20%7C%20Windows%20x64%20%26%20ARM64%20%7C%20Android%20arm64--v8a%20%26%20Universal-lightgrey" alt="macOS arm64 et Intel, Windows x64 et ARM64, Android arm64-v8a et Universal">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20GPUI-dea584?logo=rust" alt="Conçu avec Rust et GPUI">
  <a href="../../LICENSE"><img src="https://img.shields.io/github/license/retvyn/oh-my-notes?color=green" alt="Licence MIT"></a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-macos.svg" height="54" alt="Télécharger pour macOS — Apple Silicon et Intel"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-windows.svg" height="54" alt="Télécharger pour Windows — x64 et ARM64"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-android.svg" height="54" alt="Télécharger pour Android — arm64-v8a et Universal"></a>
</p>

<p align="center">
  <a href="#téléchargement"><b>Téléchargement</b></a> ·
  <a href="#fonctionnalités">Fonctionnalités</a> ·
  <a href="#synchronisation-et-sauvegarde">Synchronisation</a> ·
  <a href="#travailler-avec-des-agents-ia">Agents IA</a> ·
  <a href="#performances-et-architecture">Performances</a> ·
  <a href="#contribuer">Contribuer</a>
</p>

<p align="center">
  <img src="../../docs/images/readme-home.webp" width="100%" alt="Fenêtre de bureau Oh-My-Notes avec barre latérale translucide listant les dossiers et vue en piles de cartes avec miniatures de couverture.">
</p>

> [!NOTE]
> Oh-My-Notes est en **bêta** et évolue rapidement. Merci de signaler les bugs ou de proposer vos idées sur [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) plutôt que d'ouvrir des pull requests non sollicitées.

## Pourquoi Oh-My-Notes

- **De vrais fichiers, aucun enfermement.** Chaque dossier est un vrai répertoire sur disque (`.md`, `.mdz`, `.xml`, `.excalidraw`, `.sqlite`) — ouvrez vos dossiers existants sur place aux côtés d'Obsidian, VS Code ou Git.
- **Vitesse GPU native à 120 Hz.** Conçu directement avec Rust et [GPUI](https://www.gpui.rs/), sans Electron ni WebView : saisie dans une note d'un million de caractères en `5,06 ms` P50 par image (budget de `8,3 ms` à 120 Hz).
- **Privé par défaut.** Aucun compte, aucun cloud hébergé, journaux de plantage uniquement locaux, chiffrement local XChaCha20-Poly1305 des documents/dossiers en option et zéro télémétrie — la synchronisation auto-hébergée, la réécriture IA et le téléchargement de polices restent désactivés tant que vous ne les activez pas, et les mises à jour intégrées depuis GitHub Releases sont réglables dans les Réglages sans jamais redémarrer automatiquement.

## Fonctionnalités

### Écrire, annoter et coder

<p align="center">
  <img src="../../docs/images/readme-write.webp" width="100%" alt="Note ouverte dans Oh-My-Notes présentant des titres, une illustration intégrée et des équations mathématiques KaTeX en ligne et en bloc.">
</p>

- **Markdown en direct et documents enrichis :** Raccourcis en ligne `#`, `-`, `[]`, `>` et menu `/` (`H1`–`H9`, listes, tâches, encadrés, colonnes, tableaux à cellules fusionnées, couvertures, propriétés, sommaire, sous-pages, rappels, comptes à rebours et commentaires en ligne), plus `@mentions`, `[[liens wiki]]` avec rétroliens, **documents intégrés `![[page]]`** (carte ou aperçu/édition en direct), **rangées multi-images côte à côte et annotation d'images**, **reproduction de mise en forme**, **édition multi-curseur** (`⌘D` / `Ctrl+D`, `⌥+clic`) et stockage DocxXML préservant les collages HTML/Feishu.
- **Blocs de code intelligents :** Coloration syntaxique, coloration GFM en ligne complète, bascule sur place entre aperçu GFM rendu et source brute, sélection horizontale fluide et copie intégrale sans retour à la ligne, avec mémorisation du langage/retour à la ligne par défaut et détection automatique du langage au collage.
- **Annotations manuscrites, maths et diagrammes hors ligne :** 12 tracés stylo/surligneur en 7 couleurs (respectant la réduction des animations), plus équations KaTeX hors ligne (`katex-rs`) et diagrammes Mermaid natifs en Rust (`pele-rs`) s'adaptant aux thèmes clair et sombre.
- **Modes d'écriture, Vim, correction et réécriture IA optionnelle :** Concentration, Machine à écrire, Focus paragraphe (`⌘⇧F`), Lecture, curseur fluide, **mode Vim** (`⌘⇧J` / `Ctrl+Shift+J` avec Normal/Insertion/Visuel, sauts Flash, Which-Key, coupure automatique de l'IME), correction orthographique et grammaticale native macOS/Windows et **réécriture IA sur place optionnelle** (OpenAI / Anthropic / Gemini / Ollama, BYOK, aperçu diff en ligne et annulation en une étape, désactivée par défaut).

### Tableaux blancs infinis

<p align="center">
  <img src="../../docs/images/readme-board.webp" width="100%" alt="Tableau blanc Oh-My-Notes rassemblant schémas, graphiques, photos, annotations manuscrites, cadres, flèches liées et pense-bêtes.">
</p>

Intégrez des tableaux blancs compatibles Excalidraw dans n'importe quelle note ou enregistrez des fichiers `.excalidraw` autonomes interopérables avec excalidraw.com. Inclut **cartes de notes à la Heptabase** (placez des notes sur le canevas, reliez-les par flèches, disposition automatique, édition en direct dans un tiroir latéral et extraction de sélections vers des cartes liées), formes, AutoShape, flèches intelligentes, tracé libre, pense-bêtes, cadres, recadrage d'image, lasso, remplissage, pointeur laser, pipette, raccourcis d'organigramme, conversion Mermaid vers tableau et bibliothèques de formes — rendus par moteur hybride GPUI + `vello_cpu` pour des tableaux fluides de plus de 10 000 formes avec zoom par pincement.

### Bases de données SQLite multivues

- **23 types de champs, corps de fiche et sous-bases intégrées :** Stockez vos enregistrements dans des fichiers `.sqlite` locaux ou affichez directement n'importe quel dossier comme base de données, avec colonnes formule, recherche, relation, progression, note/étoiles, **Note** (chaque cellule est une vraie note), **éditeur de corps enrichi dans le tiroir de détail**, **sous-bases intégrées** dans les documents et import CSV.
- **5 vues natives :** **Grille**, **Kanban**, **Calendrier**, **Gantt** et **Formulaire** partagent un **ViewConfig** unifié (filtres, tris, regroupements, statistiques de colonne, visibilité/ordre des champs et mise en page de vue) — également pilotable via `omn table view`.

### Web Clipper

- **Capture intégrée (`⌘⇧U` / `Ctrl+Shift+U`) :** Extraction basée sur Readability en mode **Article**, **Page entière** ou **Signet**, enregistrant les propriétés de source (`source`, `clipped`, `author`, `published`, `site`, `tags`) et mettant en cache local les images distantes dans `.assets/`.
- **CLI et lien profond :** Capturez des URL ou du HTML redirigé via `omn clip <url>` (`--mode`, `--in`, `--tag`, `--no-images`, `--kind doc|md`, `--html -`), ou transmettez des pages depuis des outils externes via `ohmynotes://clip`.
- **Extension navigateur sans build :** Chargez l'extension Manifest V3 depuis [integrations/web-clipper/](../../integrations/web-clipper/README.md) dans Chrome, Edge, Brave, Arc ou Firefox (`Alt+Shift+C`) — aucun worker en arrière-plan, aucun démon HTTP local, zéro télémétrie.

### Espaces, apparence et outils de bibliothèque

- **Espaces, onglets, plan et position de lecture :** **Espaces** colorés (`⌃⌘1`–`⌃⌘9` / `Alt+1`–`Alt+9`) avec **Favoris globaux**, onglets épinglés (`⌘T` / `⌘⇧T`), volets scindés horizontaux/verticaux redimensionnables, multi-fenêtres, Toujours au premier plan, Notes rapides macOS (`⌥ Space`), **restauration de la dernière position de lecture par document** sur ordinateur et Android (ou ouverture propre en haut la première fois, y compris pour les longs fichiers Markdown chargés progressivement) et **plan du document** déplié à côté du texte lorsque la largeur le permet, replié automatiquement dans les fenêtres étroites ou scindées pour ne jamais masquer le texte (avec aperçu flottant à la demande), mémorisation de votre dernier choix et réglage global (**Dernier choix** / **Déplié** / **Replié**).
- **Vrais dossiers, recherche et protection :** Piles de cartes ou listes triables, dossiers imbriqués avec glisser-déposer annulable, édition sur place de fichiers `.md` et `.mdz`, recherche plein texte dans l'espace actif (`⌘J`) avec mise en évidence dans la barre latérale, rechercher/remplacer par regex, **verrouillage de documents et dossiers** (protection lecture seule OS), **chiffrement XChaCha20-Poly1305 de documents et dossiers** (exclus de la recherche et des aperçus tant qu'ils sont verrouillés, avec verrouillage automatique après inactivité) et rétention réglable de la corbeille.
- **Verre natif, ambiances, thèmes et 10 langues :** Translucidité native macOS Liquid Glass / Vibrancy et Windows DWM, 6 **ambiances de l'espace** (**Prairie ensoleillée**, **Brume céladon**, **Papier chaud**, **Atelier clair**, **Nuit obsidienne**, **Crête nocturne**) avec arrière-plans photographiques sur bureau et Android, 4 thèmes de document (**Feishu**, **Craft**, **Notion**, **Obsidian**), 5 **teintes papier**, mode sombre adaptatif (`⌃⌘D`), CSS personnalisé à rechargement à chaud ([docs/THEMES.md](../../docs/THEMES.md)), 10 langues d'interface (dont l'arabe RTL) et raccourcis personnalisables (`⌘ /`).
- **Import, export et historique :** Import non destructif depuis **Obsidian**, **Logseq**, **iA Writer**, **Typora**, **SiYuan** ou tout dossier Markdown ; export en **Word (`.docx`)**, **EPUB (`.epub`)**, archives autonomes **`.mdz`**, Markdown, HTML, SVG, PDF ou impression ; instantanés locaux automatiques à rétention réglable (conservés indéfiniment par défaut), historique optionnel priorisant l’espace de stockage (avec copies locales hors ligne configurables, comparaison, restauration et renommage en place) et `omn assets clean`.

## Téléchargement

| Plateforme | Architecture | Paquets (`oh-my-notes-<version>-*`) | Prérequis |
|---|---|---|---|
| **macOS** | Apple Silicon (`arm64`) | `macos-arm64.dmg` · `macos-arm64.zip` | macOS 13+ |
| **macOS** | Intel (`x86_64`) | `macos-x86_64.dmg` · `macos-x86_64.zip` | macOS 13+ |
| **Windows** | `x64` | `windows-x64-setup.exe` · `windows-x64-portable.zip` | Windows 10 (1809)+ |
| **Windows** | `ARM64` | `windows-arm64-setup.exe` · `windows-arm64-portable.zip` | Windows 10/11 ARM64 |
| **Android** | `arm64-v8a` *(Recommandé)* | `android-arm64-v8a.apk` | Android 8.0+ (API 26+) |
| **Android** | Universal (`arm64-v8a`, `armeabi-v7a`, `x86_64`) | `android-universal.apk` | Android 8.0+ (API 26+) |

- **macOS :** Ouvrez le `.dmg` correspondant et glissez **Oh My Notes** dans Applications (le `.zip` contient le même bundle `.app`).
- **Installateur Windows (`-setup.exe`) :** Installe par utilisateur, ajoute `omn.exe` au `PATH` et ne supprime jamais vos notes à la désinstallation (cliquez sur **Informations complémentaires → Exécuter quand même** si SmartScreen s'affiche).
- **Windows portable (`-portable.zip`) :** Extrayez et lancez `oh_my_notes.exe` ; réglages et caches restent à côté dans `data/`.
- **Android (`.apk`) :** Installez `android-arm64-v8a.apk` (~8,7 Mo) sur les smartphones et tablettes ARM 64 bits récents, ou `android-universal.apk` (~21 Mo) sur les appareils ARM 32 bits / `x86_64` et émulateurs. Partage le même moteur Rust `fdl_core` avec orientation adaptative téléphone/tablette, cartes dossiers tactiles en pochette, contrôles segmentés accélérés par GPU, feuilles inférieures et tiroir latéral glissables à inertie, pile de retour/Échap LIFO, tableaux blancs adaptatifs 120 Hz en mode sombre, édition enrichie préservant les métadonnées bureau, bases SQLite, synchronisation WebDAV/S3/Cloudflare et sauvegarde locale Zip64.

Les binaires et `SHA256SUMS.txt` sont publiés sur [GitHub Releases](https://github.com/retvyn/oh-my-notes/releases). Les versions bureau (macOS `.app`, installateur et archive portable Windows) prennent en charge la **mise à jour intégrée vérifiée par SHA-256** directement depuis GitHub Releases, avec interrupteur **Mises à jour automatiques** dans les Réglages (`Réglages › À propos` et `Réglages › Réseau et confidentialité`), en attendant toujours que vous cliquiez sur **Redémarrer pour mettre à jour** (enregistrement préalable des documents ouverts, jamais de redémarrage automatique). Au premier lancement, un dossier **Oh My Notes** s'ouvre dans Documents avec un guide interactif **Getting started**, sans toucher aux fichiers existants.

## Synchronisation et sauvegarde

Choisissez comment synchroniser et sauvegarder, sans cloud hébergé officiel :

1. **Synchronisation cloud intégrée (`Réglages › Synchronisation et sauvegarde`) :** Connectez votre propre **bucket compatible S3** (S3, R2, MinIO, Aliyun OSS, B2), **WebDAV** (Nextcloud, Nutstore, NAS), **Google Drive** (Mon Drive, Drives partagés ou `appDataFolder` masqué, avec exploration/création de dossiers distants et collage de liens ou d'ID), **OneDrive** ou **Dropbox** — avec synchronisation en arrière-plan non bloquante, annulation coopérative et progression en direct, synchronisation incrémentale O(changements) en une seule requête (Google Drive `/changes`, OneDrive `/delta`, curseurs Dropbox, WebDAV RFC 6578 `sync-collection`), transferts parallèles à 6 voies et synchronisation en flux dossier par dossier priorisant les documents, transferts en flux d'octets à mémoire constante et chiffrement E2EE par blocs pour les pièces jointes de plusieurs centaines de Mo à plusieurs Go (avec S3 Multipart Upload et reconnexions propres sur EOF/TLS `close_notify`), contrôles conditionnels `If-Match` contre les écrasements concurrents, vérification d'intégrité et d'empreintes natives sans téléchargement lorsque disponibles (ETag multipart S3, OneDrive `quickXorHash`, avec repli en flux maîtrisé sinon), protection des fichiers fictifs iCloud et instantanés SQLite cohérents face au WAL, liaisons d'espaces unifiées bureau/CLI, synchronisation automatique planifiée/à l'enregistrement et restauration d'historique distant sur Android, historique optionnel stocké en priorité sur le backend distant avec réduction locale après envoi et repli hors ligne, règles de conflit, protection contre les suppressions massives et transfert par QR code.
2. **Sauvegarde locale complète (`Réglages › Synchronisation et sauvegarde`) :** Archivez tous vos espaces de notes et réglages non sensibles en instantanés Zip64 atomiques dans n'importe quel dossier local (idéal pour iCloud Drive, OneDrive monté localement ou un NAS sans configuration distante), avec sauvegardes automatiques planifiées, rétention maximale configurable (Illimité par défaut, suppression automatique des archives les plus anciennes) et un gestionnaire (**Gérer les sauvegardes**) pour supprimer ou restaurer avec instantané de sécurité préalable et relocalisation de chemins entre machines.
3. **Cloudflare Worker auto-hébergé :** Synchronisation privée en temps réel sur votre propre compte Cloudflare (D1 + Durable Objects + R2 optionnel) avec E2EE et historique par bloc (`omn log`, `omn diff`, `omn blame`, `omn revert`). Déployez via **Réglages › Synchronisation et sauvegarde**, `omn sync deploy` ou [Deploy to Cloudflare](https://deploy.workers.cloudflare.com/?url=https://github.com/retvyn/oh-my-notes/tree/main/cloud/selfhost) — voir [cloud/selfhost/README.md](../../cloud/selfhost/README.md).
4. **Miroir Git et synchronisation de dossiers :** Créez un miroir Git de n'importe quel dossier avec `omn sync mirror`, ou synchronisez vos fichiers via iCloud Drive, Syncthing ou Git.

## Travailler avec des agents IA

La CLI `omn` intégrée partage `fdl_core` avec l'application de bureau pour lire et éditer plans et blocs (`--expect-rev`, `--dry-run`), capturer des pages web, configurer des vues de base de données, modifier tableaux blancs et commentaires, exécuter des transactions JS atomiques (`omn run`) et servir MCP sur stdio (`omn mcp`), avec affichage en direct dans les fenêtres ouvertes et instantanés automatiques.

1. **Installer la skill d'agent** ([skills/oh-my-notes/SKILL.md](../../skills/oh-my-notes/SKILL.md), requiert Node.js) :

   ```sh
   npx skills add retvyn/oh-my-notes -g -y -a claude-code   # ou -a codex ; omettez -a pour choisir interactivement
   ```

2. **Ajouter `omn` au `PATH` :** Sur macOS, cliquez sur **Réglages › Agent › Installer la commande** (ou `ln -sf "/Applications/Oh My Notes.app/Contents/MacOS/omn" ~/.local/bin/omn`) ; sur Windows, l'installateur ajoute `omn.exe` automatiquement.
3. **Vérifier :** Exécutez `omn ls` pour lister les dossiers ouverts. Les agents peuvent s'auto-installer via [docs/AGENT_INSTALL.md](../../docs/AGENT_INSTALL.md) (référence complète : [skills/oh-my-notes/references/guide.md](../../skills/oh-my-notes/references/guide.md)).

### Plugins MCP Codex et Claude

Exposent directement les outils MCP stdio `omn` et `omn_run` à Codex et Claude :

```sh
# Codex
codex plugin marketplace add retvyn/oh-my-notes
codex plugin add oh-my-notes@oh-my-notes

# Claude Code
claude plugin marketplace add retvyn/oh-my-notes
claude plugin install oh-my-notes@oh-my-notes
```

Voir [integrations/codex/README.md](../../integrations/codex/README.md) et [integrations/claude/README.md](../../integrations/claude/README.md) (y compris la configuration de `omn.exe` sous Windows).

## Performances et architecture

Temps d'image sur 100 opérations consécutives dans un document mixte de **1 001 307 caractères** et 549 chapitres (budget 120 Hz : `8,3 ms`) :

| Opération | P50 | P95 |
|---|---:|---:|
| Saisie | **5,06 ms** | 5,78 ms |
| Retour arrière | **4,99 ms** | 5,55 ms |
| Défilement | **2,08 ms** | 4,14 ms |

**Empreinte :** DMG macOS `arm64` ~26 Mo · installateur Windows `x64` ~27 Mo · APK Android `arm64-v8a` ~8,7 Mo · sans démon d'arrière-plan.

**Moteur central et vérification :** Recherche SIMD sans allocation (~0,09–0,11 ms sur des documents de 1,35 Mo ; 26× plus rapide en CJK / 5× en ASCII), diff Myers (jusqu'à 35× plus rapide), bascule de marque sur un bloc (>1 000× plus rapide), sauvegardes locales Zip64 à ~1,3 Go/s avec confinement des chemins/liens symboliques et nettoyage des fichiers WAL SQLite, analyse XML bornée en profondeur et en portée de tableau, isolation stdin MCP non bloquante et bibliothèque verrouillée, protections bureau pour les mises à jour signées et liens/paquets externes, CSP stricte et assainissement XSS/SVG par liste blanche dans Android WebView avec bac à sable d'origine et édition/restauration protégées contre les courses critiques, plus **115 preuves formelles d'invariants Z3** (`formal/z3/verify.sh`), tests d'idempotence et de propriétés issus de l'historique de bugs et 15 contrôles d'hygiène statique (`python3 scripts/lint.py`).

<sub>Mesuré sur Apple M5 Pro / 48 Gio, macOS 26.5, build release. Contrôle déterministe du budget d'allocations et de latence : `python3 tools/perf/check_core_budget.py` ; suite de vérification complète : `python3 scripts/check.py --full`.</sub>

### Crates de l'espace de travail

| Crate | Chemin | Rôle |
|---|---|---|
| `oh_my_notes` | `.` | Application de bureau GPUI (fournit aussi la CLI via le lien symbolique `omn` / `--cli`) |
| `fdl_core` | `crates/core` | Cœur sans GPUI : documents, Markdown/DocxXML, bases SQLite, tableaux blancs, Mermaid, Web Clipper et synchronisation/sauvegarde |
| `oh_my_notes_cli` | `crates/cli` | CLI `omn` autonome, moteur de scripts JS et serveur MCP |
| `oh_my_notes_cli_shim` | `crates/cli-shim` | Lanceur console Windows empaqueté en `omn.exe` |
| `oh_my_notes_android` | `crates/android` | Cœur natif JNI (`cdylib`) propulsant l'application smartphones et tablettes Android (`android/` + `android-web/`) |

## Contribuer

Les signalements de bugs et demandes de fonctionnalités ont leur place sur [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues). La vérification locale s'exécute via `python3 scripts/lint.py`, `bash formal/z3/verify.sh` et `python3 scripts/check.py --full`. Voir tous les [Contributeurs](https://github.com/retvyn/oh-my-notes/graphs/contributors).

## Licence

Le code source est sous licence [MIT](../../LICENSE) ; les icônes intégrées dans `assets/icons/` (MIT) et `assets/editor-icons/` (MIT / Lucide ISC) conservent leurs licences d'origine. Le nom **Oh-My-Notes** et l'icône de l'application sont exclus de la licence MIT et doivent être remplacés dans les forks.

## Star History

<a href="https://www.star-history.com/#retvyn/oh-my-notes&type=date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date&theme=dark" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date" />
  </picture>
</a>

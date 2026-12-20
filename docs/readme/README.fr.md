<p align="center">
  <img src="../../assets/branding/app-icon-352.png" width="76" alt="Icône Oh-My-Notes">
</p>

<h1 align="center">Oh-My-Notes</h1>

<p align="center">
  <b>Des notes rapides et locales, enregistrées comme de vrais fichiers sur votre ordinateur.</b><br>
  Un espace de travail natif en Rust + GPUI pour macOS et Windows : Markdown enrichi, annotations manuscrites, tableaux blancs Excalidraw, bases de données SQLite multivues, Web Clipper et outils pour agents IA. Gratuit, open source et zéro télémétrie.
</p>

<p align="center">
  <a href="../../README.md">English</a> · <a href="../../README.zh-CN.md">简体中文</a> · <a href="README.zh-TW.md">繁體中文</a> · <a href="README.ja.md">日本語</a> · <a href="README.ko.md">한국어</a> · <a href="README.es.md">Español</a> · Français
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="https://img.shields.io/github/v/release/retvyn/oh-my-notes?label=release&color=2f6feb" alt="Dernière version"></a>
  <a href="https://github.com/retvyn/oh-my-notes/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/retvyn/oh-my-notes/ci.yml?branch=main&label=CI" alt="Statut CI"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20arm64%20%26%20Intel%20%7C%20Windows%20x64%20%26%20ARM64-lightgrey" alt="macOS arm64 et Intel, Windows x64 et ARM64">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20GPUI-dea584?logo=rust" alt="Conçu avec Rust et GPUI">
  <a href="../../LICENSE"><img src="https://img.shields.io/github/license/retvyn/oh-my-notes?color=green" alt="Licence MIT"></a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-macos.svg" height="54" alt="Télécharger pour macOS — Apple Silicon et Intel"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-windows.svg" height="54" alt="Télécharger pour Windows — x64 et ARM64"></a>
</p>

<p align="center">
  <a href="#téléchargement"><b>Téléchargement</b></a> ·
  <a href="#fonctionnalités">Fonctionnalités</a> ·
  <a href="#synchronisation-et-sauvegarde">Synchronisation</a> ·
  <a href="#travailler-avec-des-agents-ia">Agents IA</a> ·
  <a href="#performances-et-architecture">Performances</a> ·
  <a href="../../docs/BUILD_PLATFORMS.md">Compilation et empaquetage</a> ·
  <a href="../../CONTRIBUTING.md">Contribuer</a>
</p>

<p align="center">
  <img src="../../docs/images/readme-home.webp" width="100%" alt="Fenêtre de bureau Oh-My-Notes avec barre latérale translucide listant les dossiers et vue en piles de cartes avec miniatures de couverture.">
</p>

> [!NOTE]
> Oh-My-Notes est en **bêta** et évolue rapidement. Merci de signaler les bugs ou de proposer vos idées sur [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) plutôt que d'ouvrir des pull requests non sollicitées.

## Pourquoi Oh-My-Notes

- **De vrais fichiers, aucun enfermement.** Chaque dossier est un vrai répertoire sur disque (`.md`, `.xml`, `.excalidraw`, `.sqlite`) — ouvrez vos dossiers existants sur place aux côtés d'Obsidian, VS Code ou Git.
- **Vitesse GPU native à 120 Hz.** Conçu directement avec Rust et [GPUI](https://www.gpui.rs/), sans Electron ni WebView ; la saisie dans une note d'un million de caractères prend en moyenne `5,06 ms` par image (sous le budget de `8,3 ms` à 120 Hz).
- **Espace de travail local tout-en-un.** Notes, annotations manuscrites, KaTeX/Mermaid hors ligne, tableaux Excalidraw, bases SQLite à 5 vues, Web Clipper et Espaces réunis dans une seule application native légère.
- **Privé par défaut.** Aucun compte, aucun cloud officiel, journaux de plantage uniquement locaux et zéro télémétrie — les mises à jour, la synchronisation auto-hébergée et le téléchargement de polices restent désactivés tant que vous ne les activez pas.

## Fonctionnalités

### Écrire, annoter et coder

<p align="center">
  <img src="../../docs/images/readme-write.webp" width="100%" alt="Note ouverte dans Oh-My-Notes présentant des titres, une illustration intégrée et des équations mathématiques KaTeX en ligne et en bloc.">
</p>

- **Markdown en direct et documents enrichis :** Mettez en forme à la volée avec `#`, `-`, `[]`, `>` ou le menu `/` (`H1`–`H9`, listes, tâches, encadrés, colonnes, tableaux à cellules fusionnées, couvertures, propriétés, plan/sommaire, sous-pages, rappels, comptes à rebours et commentaires en ligne). Prend en charge les `@mentions`, les `[[liens wiki]]` avec rétroliens et le stockage DocxXML préservant les collages HTML/Feishu.
- **Blocs de code intelligents :** Coloration syntaxique avec aperçu Markdown GFM en direct (clic pour éditer la source et bascule d'aperçu) et coloration GFM en ligne complète, mémorisation du langage et du retour à la ligne par défaut pour les nouveaux blocs, et détection automatique du langage au collage.
- **Annotations manuscrites, maths et diagrammes hors ligne :** 12 tracés stylo/surligneur en 7 couleurs (respectant la réduction des animations), plus équations KaTeX hors ligne (`katex-rs`) et diagrammes Mermaid natifs en Rust (`pele-rs`) s'adaptant aux thèmes clair et sombre.
- **Modes d'écriture, Vim et correction native :** Concentration, Machine à écrire, Focus paragraphe (`⌘⇧F`), Lecture, curseur fluide, **mode Vim** (`⌘⇧J` / `Ctrl+Shift+J` avec Normal/Insertion/Visuel, sauts Flash, Which-Key, coupure automatique de l'IME) et correction orthographique et grammaticale native macOS/Windows activable à la demande.

### Tableaux blancs infinis

<p align="center">
  <img src="../../docs/images/readme-board.webp" width="100%" alt="Tableau blanc Oh-My-Notes rassemblant schémas, graphiques, photos, annotations manuscrites, cadres, flèches liées et pense-bêtes.">
</p>

Intégrez des tableaux blancs compatibles Excalidraw dans n'importe quelle note ou enregistrez des fichiers `.excalidraw` autonomes interopérables avec excalidraw.com. Inclut formes, AutoShape, flèches intelligentes, tracé libre, pense-bêtes, cadres, recadrage d'image, lasso, remplissage, pointeur laser, pipette, raccourcis d'organigramme, conversion Mermaid vers tableau et bibliothèques de formes — rendus par moteur hybride GPUI + `vello_cpu` pour des tableaux fluides de plus de 10 000 formes avec zoom par pincement.

### Bases de données SQLite multivues

- **23 types de champs et dossier comme base de données :** Stockez vos enregistrements dans des fichiers `.sqlite` locaux ou affichez directement n'importe quel dossier comme base de données, avec colonnes formule, recherche, relation, progression, note/étoiles et **Note** (chaque cellule est une vraie note), plus import CSV.
- **5 vues natives :** **Grille**, **Kanban**, **Calendrier**, **Gantt** et **Formulaire** partagent un **ViewConfig** unifié (filtres, tris, regroupements, statistiques de colonne, visibilité/ordre des champs, piles Kanban, dates et échelle Calendrier/Gantt, champs obligatoires Formulaire) — également pilotable via `omn table view`.

### Web Clipper

- **Capture intégrée (`⌘⇧U` / `Ctrl+Shift+U`) :** Extraction basée sur Readability en mode **Article**, **Page entière** ou **Signet**, enregistrant les propriétés de source structurées (`source`, `clipped`, `author`, `published`, `site`, `tags`) et mettant en cache local les images distantes dans `.assets/`.
- **CLI et lien profond :** Capturez des URL ou du HTML redirigé via `omn clip <url>` (`--mode`, `--in`, `--tag`, `--no-images`, `--kind doc|md`, `--html -`), ou transmettez des pages depuis des outils externes via `ohmynotes://clip`.
- **Extension navigateur sans build :** Chargez l'extension Manifest V3 depuis [integrations/web-clipper/](../../integrations/web-clipper/README.md) dans Chrome, Edge, Brave, Arc ou Firefox (`Alt+Shift+C`) — aucun worker en arrière-plan, aucun démon HTTP local, zéro télémétrie.

### Espaces, apparence et outils de bibliothèque

- **Espaces, onglets et volets scindés :** **Espaces** racines colorés (`⌃⌘1`–`⌃⌘9` / `Alt+1`–`Alt+9`) avec **Favoris globaux**, onglets épinglés (`⌘T` / `⌘⇧T`), volets scindés horizontaux/verticaux redimensionnables, multi-fenêtres, Toujours au premier plan et Notes rapides macOS (`⌥ Space`).
- **Vrais dossiers et recherche :** Piles de cartes ou listes triables, dossiers imbriqués avec glisser-déposer annulable, édition sur place de fichiers `.md` autonomes, recherche plein texte (`⌘J`), rechercher/remplacer par regex et rétention réglable de la corbeille.
- **Verre natif, thèmes et 10 langues :** Translucidité native macOS Liquid Glass / Vibrancy et Windows DWM, 4 thèmes (**Feishu**, **Craft**, **Notion**, **Obsidian**), 5 **teintes papier**, mode sombre adaptatif (`⌃⌘D`), CSS personnalisé à rechargement à chaud ([docs/THEMES.md](../../docs/THEMES.md)), 10 langues d'interface (dont l'arabe RTL) et raccourcis personnalisables (`⌘ /`).
- **Import, export et historique :** Import non destructif depuis **Obsidian**, **Logseq**, **iA Writer**, **Typora**, **SiYuan** ou tout dossier Markdown ; export en Markdown, HTML, SVG, PDF ou impression ; instantanés locaux automatiques (jusqu'à 30) avec comparaison/restauration en place et `omn assets clean`.

## Téléchargement

| Plateforme | Architecture | Paquets | Prérequis |
|---|---|---|---|
| **macOS** | Apple Silicon (`arm64`) | `oh-my-notes-<version>-macos-arm64.dmg` · `oh-my-notes-<version>-macos-arm64.zip` | macOS 13+ |
| **macOS** | Intel (`x86_64`) | `oh-my-notes-<version>-macos-x86_64.dmg` · `oh-my-notes-<version>-macos-x86_64.zip` | macOS 13+ |
| **Windows** | `x64` | `oh-my-notes-<version>-windows-x64-setup.exe` · `oh-my-notes-<version>-windows-x64-portable.zip` | Windows 10 (1809)+ |
| **Windows** | `ARM64` | `oh-my-notes-<version>-windows-arm64-setup.exe` · `oh-my-notes-<version>-windows-arm64-portable.zip` | Windows 10/11 ARM64 |

- **macOS :** Ouvrez le `.dmg` correspondant et glissez **Oh My Notes** dans Applications (le `.zip` contient le même bundle `.app`).
- **Installateur Windows (`-setup.exe`) :** Installe par utilisateur, ajoute `omn.exe` au `PATH` et ne supprime jamais vos notes à la désinstallation (cliquez sur **Informations complémentaires → Exécuter quand même** si SmartScreen s'affiche).
- **Windows portable (`-portable.zip`) :** Extrayez et lancez `oh_my_notes.exe` ; réglages et caches restent à côté dans `data/`.

Les binaires et `SHA256SUMS.txt` sont publiés sur [GitHub Releases](https://github.com/retvyn/oh-my-notes/releases) ; la compilation depuis les sources est détaillée dans [docs/BUILD_PLATFORMS.md](../../docs/BUILD_PLATFORMS.md). Au premier lancement, un dossier **Oh My Notes** s'ouvre dans Documents avec un guide interactif **Getting started**, sans toucher aux fichiers existants.

## Synchronisation et sauvegarde

Oh-My-Notes ne propose aucun cloud hébergé officiel — choisissez comment synchroniser :

1. **Synchronisation cloud intégrée (`Réglages › Synchronisation`) :** Connectez votre propre **bucket compatible S3** (S3, R2, MinIO, Aliyun OSS, B2), **WebDAV** (Nextcloud, Nutstore, NAS), **Google Drive**, **OneDrive** ou **Dropbox** — avec chiffrement côté client en option, règles de conflit, protection contre les suppressions massives, synchronisation automatique et transfert de configuration par QR code.
2. **Cloudflare Worker auto-hébergé :** Synchronisation privée en temps réel sur votre propre compte Cloudflare (D1 + Durable Objects + R2 optionnel) avec E2EE et historique par bloc (`omn log`, `omn diff`, `omn blame`, `omn revert`). Déployez via **Réglages › Synchronisation**, `omn sync deploy` ou [Deploy to Cloudflare](https://deploy.workers.cloudflare.com/?url=https://github.com/retvyn/oh-my-notes/tree/main/cloud/selfhost) — voir [cloud/selfhost/README.md](../../cloud/selfhost/README.md).
3. **Miroir Git et synchronisation de dossiers :** Créez un miroir Git de n'importe quel dossier avec `omn sync mirror`, ou synchronisez vos fichiers via iCloud Drive, Syncthing ou Git.

## Travailler avec des agents IA

La CLI `omn` intégrée partage `fdl_core` avec l'application de bureau pour lire et éditer plans et blocs (`--expect-rev`, `--dry-run`), capturer des pages web (`omn clip`), configurer des vues de base de données (`omn table view`), modifier tableaux blancs et commentaires, exécuter des transactions JS atomiques (`omn run`) et servir MCP sur stdio (`omn mcp` / `omn mcp --app`). Les modifications s'affichent en direct dans les fenêtres ouvertes, avec instantanés automatiques et zéro télémétrie.

1. **Installer la skill d'agent** ([skills/oh-my-notes/SKILL.md](../../skills/oh-my-notes/SKILL.md), requiert Node.js) :

   ```sh
   npx skills add retvyn/oh-my-notes -g -y -a claude-code   # ou -a codex ; omettez -a pour choisir interactivement
   ```

2. **Ajouter `omn` au `PATH` :** Sur macOS, cliquez sur **Réglages › Agent › Installer la commande** (ou `ln -sf "/Applications/Oh My Notes.app/Contents/MacOS/omn" ~/.local/bin/omn`) ; sur Windows, l'installateur ajoute `omn.exe` automatiquement.
3. **Vérifier :** Exécutez `omn ls` pour lister les dossiers ouverts. Les agents peuvent s'auto-installer via [docs/AGENT_INSTALL.md](../../docs/AGENT_INSTALL.md) (référence complète : [skills/oh-my-notes/references/guide.md](../../skills/oh-my-notes/references/guide.md)).

### Plugins MCP Codex et Claude

Exposent les outils `omn` et `omn_run` (ainsi que les MCP Apps en panneau latéral lorsqu'elles sont prises en charge) :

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

**Empreinte :** paquet macOS ~18 Mo · installateur Windows ~14 Mo · Rust + GPUI pur (sans Electron, WebView ni démon d'arrière-plan).

<sub>Mesuré sur Apple M5 Pro / 48 Gio, macOS 26.5, build release. Scripts de reproduction, contrôle de budget d'allocations (`tools/perf/check_core_budget.py`) et benchmark GUI à 5 scénarios (`tools/perf/oh_my_notes_bench.py`) : [docs/PERFORMANCE.md](../../docs/PERFORMANCE.md).</sub>

### Crates de l'espace de travail

| Crate | Chemin | Rôle |
|---|---|---|
| `oh_my_notes` | `.` | Application de bureau GPUI (fournit aussi la CLI via le lien symbolique `omn` / `--cli`) |
| `fdl_core` | `crates/core` | Cœur sans GPUI : documents, Markdown/DocxXML, bases SQLite, tableaux blancs, Mermaid, Web Clipper et synchronisation |
| `oh_my_notes_cli` | `crates/cli` | CLI `omn` autonome, moteur de scripts JS et serveur MCP |
| `oh_my_notes_cli_shim` | `crates/cli-shim` | Lanceur console Windows empaqueté en `omn.exe` |

## Feuille de route

- [x] Documents enrichis, Markdown en direct, blocs de code intelligents (aperçu Markdown en direct, coloration GFM, valeurs par défaut mémorisées, détection automatique du langage), 12 annotations manuscrites, KaTeX et Mermaid hors ligne
- [x] Tableaux blancs Excalidraw intégrés et autonomes (plus de 10 000 formes via `vello_cpu`)
- [x] Bases de données SQLite multivues et dossier comme base de données (23 types de champs ; Grille, Kanban, Calendrier, Gantt et Formulaire avec ViewConfig partagé et `omn table view`)
- [x] Web Clipper (boîte de dialogue intégrée, extraction Readability, cache local d'images, `omn clip`, `ohmynotes://clip`, extension MV3 sans build)
- [x] Espaces colorés, Favoris globaux, multi-fenêtres, onglets, volets scindés, modes d'écriture et Vim, et correction orthographique/grammaticale native du système
- [x] Liquid Glass natif, 4 thèmes, 5 teintes papier, CSS à chaud, 10 langues d'interface et import non destructif (Obsidian, Logseq, SiYuan, Typora, iA Writer)
- [x] CLI `omn`, transactions JS atomiques, skill d'agent et plugins MCP Codex / Claude
- [x] Synchronisation auto-hébergée (S3, WebDAV, Google Drive, OneDrive, Dropbox, Cloudflare Worker E2EE, miroir Git)
- [x] Quatre cibles de bureau natives : macOS Apple Silicon, macOS Intel, Windows x64 et Windows ARM64

## Contribuer

Les signalements de bugs et demandes de fonctionnalités ont leur place sur [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues). Les instructions de compilation, niveaux de tests, contrôles de lint statique (`python3 scripts/lint.py`) et conventions figurent dans [CONTRIBUTING.md](../../CONTRIBUTING.md) et [docs/BUILD_PLATFORMS.md](../../docs/BUILD_PLATFORMS.md). Voir tous les [Contributeurs](https://github.com/retvyn/oh-my-notes/graphs/contributors).

## Licence

Le code source est sous licence [MIT](../../LICENSE) ; les icônes intégrées dans `assets/icons/` (MIT) et `assets/editor-icons/` (MIT / Lucide ISC) conservent leurs licences d'origine. Le nom **Oh-My-Notes** et l'icône de l'application sont exclus de la licence MIT et doivent être remplacés dans les forks.

## Star History

<a href="https://www.star-history.com/#retvyn/oh-my-notes&type=date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date&theme=dark" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date" />
  </picture>
</a>

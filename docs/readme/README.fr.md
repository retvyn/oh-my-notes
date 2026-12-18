<p align="center">
  <img src="../../assets/branding/app-icon-352.png" width="76" alt="Icône Oh-My-Notes">
</p>

<h1 align="center">Oh-My-Notes</h1>

<p align="center">
  <b>Des notes rapides et locales, enregistrées comme de vrais fichiers sur votre ordinateur.</b><br>
  Un espace de travail natif en Rust + GPUI pour macOS et Windows : Markdown enrichi, annotations manuscrites, tableaux blancs Excalidraw, bases de données SQLite, Espaces colorés et outils pour agents IA. Gratuit, open source et zéro télémétrie.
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
  <a href="../../docs/BUILD_PLATFORMS.md">Compilation</a> ·
  <a href="../../CONTRIBUTING.md">Contribuer</a>
</p>

<p align="center">
  <img src="../../docs/images/readme-home.webp" width="100%" alt="Fenêtre de bureau Oh-My-Notes avec barre latérale translucide listant les dossiers et vue en piles de cartes avec aperçus.">
</p>

> [!NOTE]
> Oh-My-Notes est en **bêta** et évolue rapidement. Pour signaler un bug ou proposer une idée, [ouvrez une issue](https://github.com/retvyn/oh-my-notes/issues). Nous privilégions pour l'instant les issues avant les pull requests afin de garder des revues rapides.

## Pourquoi Oh-My-Notes

- **De vrais fichiers, aucun enfermement.** Chaque dossier de la barre latérale est un vrai répertoire sur disque : `.md` pour le Markdown, `.xml` pour les documents enrichis DocxXML, `.excalidraw` pour les tableaux blancs et `.sqlite` pour les bases de données. Travaillez sur place aux côtés d'Obsidian, VS Code ou Git.
- **Vitesse GPU native à 120 Hz.** Toute l'interface est rendue sur le GPU par Rust et [GPUI](https://www.gpui.rs/), sans Electron ni WebView. Sur un document d'un million de caractères, la saisie prend en médiane `5,06 ms` par image (pour un budget de `8,3 ms` à 120 Hz).
- **Espaces, onglets et volets scindés.** Regroupez vos dossiers racines en **Espaces** colorés avec **Favoris globaux**, naviguez entre plusieurs fenêtres, onglets épinglables et volets scindés horizontalement ou verticalement, ou passez en mode Concentration, Machine à écrire, Lecture ou **Vim**.
- **Écrire, annoter, dessiner et structurer au même endroit.** Markdown instantané, 12 annotations à main levée, formules KaTeX et diagrammes Mermaid hors ligne, tableaux blancs Excalidraw et bases SQLite dans un seul binaire léger.
- **Privé par défaut — zéro télémétrie.** Aucun compte, aucun cloud officiel, journaux de plantage uniquement locaux et aucun appel réseau en arrière-plan sans votre configuration explicite.

## Fonctionnalités

### Écrire et annoter

<p align="center">
  <img src="../../docs/images/readme-write.webp" width="100%" alt="Note ouverte dans Oh-My-Notes présentant des titres, une illustration intégrée et des équations mathématiques KaTeX en ligne et en bloc.">
</p>

- **Markdown instantané et documents enrichis :** Tapez `#`, `-`, `[]` ou `>` pour mettre en forme à la volée, ou ouvrez le menu `/` pour les titres (`H1`–`H9`), listes, tâches, citations, encadrés, colonnes, tableaux à cellules fusionnées, code coloré, couvertures, propriétés, plan/sommaire, sous-pages, rappels, comptes à rebours et commentaires en ligne. Les `@mentions` et `[[liens wiki]]` créent des rétroliens automatiques ; le collage depuis HTML ou DocxXML préserve la structure.
- **12 annotations manuscrites :** Soulignez ou entourez vos passages (ondulé, cercle, surligneur, souligné, ligne, pointillé, double, barré, croix, flèche, crochet, cadre) en 7 couleurs avec animation fluide respectant la réduction des animations.
- **KaTeX et Mermaid hors ligne :** Équations LaTeX (`katex-rs`) et diagrammes Mermaid natifs en Rust (`pele-rs`) rendus localement et adaptés automatiquement au thème clair ou sombre.
- **Modes d'écriture, Vim et correction native :** Modes Concentration, Machine à écrire, Focus paragraphe (`⌘⇧F`), Lecture, curseur fluide et zoom sur le texte seul. Appuyez sur `⌘⇧J` (`Ctrl+Shift+J`) pour activer le **mode Vim** (Normal, Insertion, Visuel, curseur bloc, sauts Flash, aide Which-Key et coupure automatique de l'IME). **Correcteur orthographique et grammatical natif macOS / Windows** activable à la demande avec dictionnaire local.

### Dessiner sur des tableaux infinis

<p align="center">
  <img src="../../docs/images/readme-board.webp" width="100%" alt="Tableau blanc Oh-My-Notes rassemblant schémas, graphiques, photos, annotations manuscrites, cadres, flèches liées et pense-bêtes.">
</p>

Intégrez un tableau blanc compatible Excalidraw dans une note ou enregistrez-le comme fichier `.excalidraw` autonome compatible avec excalidraw.com. Comprend formes, AutoShape, flèches liées, tracé libre, texte, pense-bêtes, cadres, images, recadrage, lasso, remplissage, pointeur laser, pipette, raccourcis d'organigramme, conversion Mermaid vers tableau et bibliothèques de formes. Le rendu hybride GPUI + `vello_cpu` reste fluide au-delà de 10 000 formes.

### Espaces, onglets, volets scindés et vrais dossiers

- **Espaces colorés et Favoris globaux :** Attribuez à chaque dossier racine sa couleur, son intensité et son icône/emoji ; basculez d'un Espace à l'autre avec `⌃⌘1`–`⌃⌘9` (macOS) ou `Alt+1`–`Alt+9` (Windows) et épinglez des **Favoris globaux**.
- **Onglets, scission et fenêtres :** Onglets épinglés (`⌘T`, `⌘⇧T`, `⌘1`–`⌘9`), volets scindés horizontalement et verticalement redimensionnables, multi-fenêtres, Toujours au premier plan et Notes rapides globales sur macOS (`⌥ Space`).
- **Navigation et recherche :** Cartes empilées ou vue liste triable, dossiers imbriqués avec glisser-déposer annulable, édition sur place de fichiers `.md` isolés, recherche globale (`⌘J`), rechercher/remplacer par regex et corbeille à rétention réglable.

### Bases de données SQLite structurées

Stockez vos données dans des bases locales `.sqlite` ou ouvrez directement un dossier en vue **dossier comme base de données**. Prend en charge **23 types de champs** (texte, sélection unique/multiple, personne, date, pièce jointe, nombre, case à cocher, URL, formule, recherche, numérotation auto, téléphone, e-mail, lieu, code-barres, progression, devise, note/étoiles, relation, date de création/modification et **Note**, où chaque cellule est une vraie note) avec filtres, tris, regroupements, agrégations et import CSV.

### Verre natif, thèmes et 10 langues

- **Liquid Glass et transparence native :** Rendu natif macOS Liquid Glass / Vibrancy et Windows DWM avec curseur d'opacité et mode translucide sur toute l'application (opaque automatiquement en plein écran).
- **Thèmes, teintes papier et CSS :** 4 styles intégrés (**Feishu**, **Craft**, **Notion**, **Obsidian**), 5 **teintes papier** (**Default**, **Warm**, **Sepia**, **Sage**, **Slate**), mode sombre adaptatif (`⌃⌘D`), polices d'interface/document/code personnalisables et CSS personnalisé avec rechargement à chaud ([docs/THEMES.md](../../docs/THEMES.md)).
- **10 langues et raccourcis personnalisables :** Anglais, chinois simplifié, chinois traditionnel, japonais, coréen, français, espagnol, arabe (RTL complet), turc et vietnamien. Appuyez sur `⌘ /` (`Ctrl + /`) pour consulter, modifier ou effacer chaque raccourci.

### Import, export et historique des versions

- **Import sans altérer les originaux :** **Fichier › Importer depuis une autre app…** détecte vos coffres **Obsidian** (en conservant les `[[wikilinks]]`), **Logseq**, **iA Writer**, **Typora** et **SiYuan** (bases converties en tableaux), ou importe tout dossier Markdown.
- **Export :** Markdown, HTML, SVG (tableaux blancs), PDF ou impression directe.
- **Historique local et nettoyage :** Chaque enregistrement garde un instantané (20 par défaut, jusqu'à 30) avec comparaison en place, nommage et restauration en un clic ; nettoyez les fichiers inutilisés dans Réglages › Synchronisation ou via `omn assets clean`.

## Téléchargement

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-macos.svg" height="54" alt="Télécharger pour macOS — Apple Silicon et Intel"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-windows.svg" height="54" alt="Télécharger pour Windows — x64 et ARM64"></a>
</p>

| Plateforme | Architecture | Paquets | Prérequis |
|---|---|---|---|
| **macOS** | Apple Silicon (`arm64`) | `oh-my-notes-<version>-macos-arm64.dmg` · `oh-my-notes-<version>-macos-arm64.zip` | macOS 13 ou ultérieur |
| **macOS** | Intel (`x86_64`) | `oh-my-notes-<version>-macos-x86_64.dmg` · `oh-my-notes-<version>-macos-x86_64.zip` | macOS 13 ou ultérieur |
| **Windows** | `x64` | `oh-my-notes-<version>-windows-x64-setup.exe` · `oh-my-notes-<version>-windows-x64-portable.zip` | Windows 10 (1809) ou ultérieur |
| **Windows** | `ARM64` | `oh-my-notes-<version>-windows-arm64-setup.exe` · `oh-my-notes-<version>-windows-arm64-portable.zip` | Windows 10/11 ARM64 |

- **macOS (Apple Silicon et Intel) :** Ouvrez le `.dmg` correspondant puis glissez **Oh My Notes** dans Applications. Le `.zip` contient le même bundle `.app`.
- **Windows (installateur `x64` et `ARM64`) :** Lancez `-setup.exe`. Par défaut l'installation est limitée à l'utilisateur courant, ajoute `omn.exe` au `PATH` et la désinstallation ne supprime jamais vos notes. Si SmartScreen s'affiche, cliquez sur **Informations complémentaires → Exécuter quand même**.
- **Windows (portable `x64` et `ARM64`) :** Extrayez `-portable.zip` et lancez `oh_my_notes.exe` ; réglages, journaux et caches restent dans un dossier `data/` adjacent.

Toutes les versions et `SHA256SUMS.txt` sont publiés sur [GitHub Releases](https://github.com/retvyn/oh-my-notes/releases). Pour compiler depuis les sources : [docs/BUILD_PLATFORMS.md](../../docs/BUILD_PLATFORMS.md).

Au premier lancement, Oh-My-Notes ouvre le dossier **Oh My Notes** dans Documents avec un guide interactif **Getting started**, sans jamais écraser vos notes existantes.

## Synchronisation et sauvegarde

Oh-My-Notes ne propose pas de cloud hébergé officiel ; vous gardez la maîtrise de votre stockage :

1. **Synchronisation de stockage intégrée (`Réglages › Synchronisation`) :** Connectez vos propres **buckets S3** (AWS S3, Cloudflare R2, MinIO, OSS, Backblaze B2), **WebDAV** (Nextcloud, Nutstore, NAS), **Google Drive**, **OneDrive** ou **Dropbox**, avec chiffrement côté client, gestion des conflits, protection contre les suppressions massives et transfert de configuration par QR code.
2. **Cloudflare Worker auto-hébergé :** Déployez un serveur de synchronisation temps réel sur votre propre compte Cloudflare (D1 + Durable Objects + R2 optionnel) avec chiffrement de bout en bout (E2EE) et historique par bloc (`omn log`, `omn diff`, `omn blame`, `omn revert`). Déploiement intégré, via `omn sync deploy` ou le bouton [Deploy to Cloudflare](https://deploy.workers.cloudflare.com/?url=https://github.com/retvyn/oh-my-notes/tree/main/cloud/selfhost). Guide : [cloud/selfhost/README.md](../../cloud/selfhost/README.md).
3. **Miroir Git et synchronisation locale :** Utilisez `omn sync mirror` ou synchronisez vos fichiers directement avec iCloud Drive, Syncthing ou Git.

## Travailler avec des agents IA

L'outil en ligne de commande `omn`, livré dans l'application, édite votre bibliothèque avec le même moteur `fdl_core`. Il offre lecture de plans et de blocs, verrouillage optimiste (`--expect-rev`) et `--dry-run`, mise à jour des liens lors des déplacements, édition de bases, tableaux blancs et commentaires, scripts JavaScript atomiques (`omn run`) et serveur MCP stdio (`omn mcp` / `omn mcp --app`), sans aucune télémétrie.

1. **Installer la skill** ([skills/oh-my-notes/SKILL.md](../../skills/oh-my-notes/SKILL.md), requiert Node.js) :

   ```sh
   npx skills add retvyn/oh-my-notes -g -y -a claude-code   # ou -a codex
   ```

2. **Ajouter `omn` au `PATH` :** sur macOS cliquez sur **Réglages › Agent › Installer la commande** (`~/.local/bin`) ; sur Windows l'installateur ajoute `omn.exe` automatiquement.
3. **Vérifier :** `omn ls` liste les dossiers ouverts. Détails : [docs/AGENT_INSTALL.md](../../docs/AGENT_INSTALL.md) et [skills/oh-my-notes/references/guide.md](../../skills/oh-my-notes/references/guide.md).

### Plugins MCP Codex et Claude

```sh
# Codex
codex plugin marketplace add retvyn/oh-my-notes
codex plugin add oh-my-notes@oh-my-notes

# Claude Code
claude plugin marketplace add retvyn/oh-my-notes
claude plugin install oh-my-notes@oh-my-notes
```

Détails dans [integrations/codex/README.md](../../integrations/codex/README.md) et [integrations/claude/README.md](../../integrations/claude/README.md).

## Performances et architecture

Temps de traitement d'image sur 100 opérations consécutives dans un document mixte de **1 001 307 caractères** et 549 chapitres :

| Opération | P50 | P95 |
|---|---:|---:|
| Saisie | **5,06 ms** | 5,78 ms |
| Retour arrière | **4,99 ms** | 5,55 ms |
| Défilement | **2,08 ms** | 4,14 ms |

Un écran 120 Hz accorde `8,3 ms` par image : même au P95, il reste de la marge.

| Mesure | Valeur |
|---|---|
| Paquet macOS | ~18 Mo |
| Installateur Windows | ~14 Mo |
| Exécution | Rust + GPUI natif — sans Electron, sans WebView, sans service d'arrière-plan |

<sub>Mesuré sur Apple M5 Pro / 48 Gio, macOS 26.5, build release. Méthodologie et scripts : [docs/PERFORMANCE.md](../../docs/PERFORMANCE.md).</sub>

| Crate | Chemin | Rôle |
|---|---|---|
| `oh_my_notes` | `.` | Application de bureau GPUI (fournit aussi la CLI via `omn` / `--cli`) |
| `fdl_core` | `crates/core` | Cœur sans GPUI : documents, Markdown/DocxXML, SQLite, tableaux blancs, Mermaid et sync |
| `oh_my_notes_cli` | `crates/cli` | CLI `omn`, moteur de scripts JS et serveur MCP |
| `oh_my_notes_cli_shim` | `crates/cli-shim` | Lanceur console Windows empaqueté en `omn.exe` |

## Feuille de route

- [x] Documents enrichis et édition Markdown sur place (titres, encadrés, tableaux, colonnes, code, propriétés, commentaires, rétroliens)
- [x] 12 annotations manuscrites, KaTeX hors ligne et Mermaid natif en Rust
- [x] Tableaux blancs Excalidraw intégrés ou autonomes (10 000+ formes via `vello_cpu`)
- [x] Espaces colorés, Favoris globaux, multi-fenêtres, onglets et volets scindés
- [x] Bases de données SQLite (23 types de champs, vue grille et dossier comme base)
- [x] Modes d'écriture (Concentration, Machine à écrire, Focus paragraphe, Lecture), mode Vim et correcteur natif
- [x] Liquid Glass natif, 4 thèmes, 5 teintes papier, CSS à chaud et 10 langues d'interface
- [x] Import depuis Obsidian, Logseq, SiYuan, Typora, iA Writer et tout dossier Markdown
- [x] CLI `omn`, scripts JS atomiques, skill agent et plugins MCP Codex / Claude
- [x] Synchronisation auto-hébergée (S3, WebDAV, Google Drive, OneDrive, Dropbox, Cloudflare Worker E2EE et miroir Git)
- [x] Quatre cibles de bureau prises en charge : macOS Apple Silicon, macOS Intel, Windows x64, Windows ARM64
- [ ] Vues de base de données supplémentaires (Kanban, Calendrier, Gantt, Formulaire)
- [ ] Capture web (Web clipper)

## Contribuer

Les signalements et idées sont les bienvenus sur [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues). Consultez [CONTRIBUTING.md](../../CONTRIBUTING.md), [docs/BUILD_PLATFORMS.md](../../docs/BUILD_PLATFORMS.md) et la page [Contributeurs](https://github.com/retvyn/oh-my-notes/graphs/contributors).

## Licence

Le code source est sous licence [MIT](../../LICENSE).

Le nom **Oh-My-Notes** et l'icône de l'application ne sont pas couverts par la licence MIT et doivent être remplacés dans les forks.

## Star History

<a href="https://www.star-history.com/#retvyn/oh-my-notes&type=date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date&theme=dark" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date" />
  </picture>
</a>

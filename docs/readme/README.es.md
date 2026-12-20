<p align="center">
  <img src="../../assets/branding/app-icon-352.png" width="76" alt="Icono de Oh-My-Notes">
</p>

<h1 align="center">Oh-My-Notes</h1>

<p align="center">
  <b>Notas rápidas y locales que viven como archivos reales en tu equipo.</b><br>
  Un espacio de trabajo nativo en Rust + GPUI para macOS y Windows: Markdown enriquecido, anotaciones a mano alzada, pizarras Excalidraw, bases de datos SQLite multivista, Web Clipper y herramientas para agentes de IA. Gratis, de código abierto y sin telemetría.
</p>

<p align="center">
  <a href="../../README.md">English</a> · <a href="../../README.zh-CN.md">简体中文</a> · <a href="README.zh-TW.md">繁體中文</a> · <a href="README.ja.md">日本語</a> · <a href="README.ko.md">한국어</a> · Español · <a href="README.fr.md">Français</a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="https://img.shields.io/github/v/release/retvyn/oh-my-notes?label=release&color=2f6feb" alt="Última versión"></a>
  <a href="https://github.com/retvyn/oh-my-notes/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/retvyn/oh-my-notes/ci.yml?branch=main&label=CI" alt="Estado de CI"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20arm64%20%26%20Intel%20%7C%20Windows%20x64%20%26%20ARM64-lightgrey" alt="macOS arm64 e Intel, Windows x64 y ARM64">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20GPUI-dea584?logo=rust" alt="Construido con Rust y GPUI">
  <a href="../../LICENSE"><img src="https://img.shields.io/github/license/retvyn/oh-my-notes?color=green" alt="Licencia MIT"></a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-macos.svg" height="54" alt="Descargar para macOS — Apple Silicon e Intel"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-windows.svg" height="54" alt="Descargar para Windows — x64 y ARM64"></a>
</p>

<p align="center">
  <a href="#descargas"><b>Descargas</b></a> ·
  <a href="#funciones">Funciones</a> ·
  <a href="#sincronización-y-copia-de-seguridad">Sincronización</a> ·
  <a href="#trabajo-con-agentes-de-ia">Agentes IA</a> ·
  <a href="#rendimiento-y-arquitectura">Rendimiento</a> ·
  <a href="../../docs/BUILD_PLATFORMS.md">Compilación y empaquetado</a> ·
  <a href="../../CONTRIBUTING.md">Contribuir</a>
</p>

<p align="center">
  <img src="../../docs/images/readme-home.webp" width="100%" alt="Ventana de escritorio de Oh-My-Notes con barra lateral translúcida y vista de carpetas en pilas de tarjetas con miniaturas de portada.">
</p>

> [!NOTE]
> Oh-My-Notes está en **beta** y evoluciona rápidamente. Por favor, reporta errores o ideas en [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) en lugar de abrir pull requests sin discusión previa.

## Por qué Oh-My-Notes

- **Archivos reales, cero encierro.** Cada carpeta es un directorio real en disco (`.md`, `.xml`, `.excalidraw`, `.sqlite`): abre carpetas existentes directamente junto a Obsidian, VS Code o Git.
- **Velocidad GPU nativa a 120 Hz.** Construido directamente con Rust y [GPUI](https://www.gpui.rs/), sin Electron ni WebView; escribir en una nota de un millón de caracteres promedia `5.06 ms` por fotograma (por debajo del margen de `8.3 ms` a 120 Hz).
- **Espacio de trabajo local todo en uno.** Notas, anotaciones a mano alzada, KaTeX/Mermaid sin conexión, pizarras Excalidraw, bases de datos SQLite de 5 vistas, Web Clipper y Espacios conviven en una sola app nativa ligera.
- **Privado por defecto.** Sin cuenta, sin nube oficial, registros de fallos solo en local y cero telemetría: las actualizaciones, la sincronización autoalojada y la descarga de fuentes permanecen desactivadas hasta que las actives.

## Funciones

### Escribir, anotar y programar

<p align="center">
  <img src="../../docs/images/readme-write.webp" width="100%" alt="Nota abierta en Oh-My-Notes con encabezados, una ilustración incrustada y ecuaciones matemáticas KaTeX en línea y en bloque.">
</p>

- **Markdown en vivo y documentos enriquecidos:** Da formato al instante con `#`, `-`, `[]`, `>` o el menú `/` (`H1`–`H9`, listas, tareas, bloques destacados, columnas, tablas con celdas combinadas, portadas, propiedades, esquema/índice, subpáginas, recordatorios, cuentas regresivas y comentarios en línea). Admite `@menciones`, `[[wikilinks]]` con enlaces inversos y almacenamiento DocxXML que conserva el pegado desde HTML/Feishu.
- **Bloques de código inteligentes:** Resaltado de sintaxis con vista previa de Markdown GFM en vivo (clic para editar el código fuente y alternar vista previa) y resaltado GFM en línea completo; recuerda el lenguaje y el ajuste de línea predeterminados en nuevos bloques, y detecta el lenguaje automáticamente al pegar.
- **Anotaciones a mano alzada, matemáticas y diagramas sin conexión:** 12 trazos de lápiz/resaltador en 7 colores (respetando Reducir movimiento), además de ecuaciones KaTeX sin conexión (`katex-rs`) y diagramas Mermaid nativos en Rust (`pele-rs`) que se adaptan a temas claros y oscuros.
- **Modos de escritura, Vim y corrección nativa:** Concentración, Máquina de escribir, Enfoque de párrafo (`⌘⇧F`), Lectura, cursor suave, **modo Vim** (`⌘⇧J` / `Ctrl+Shift+J` con Normal/Insertar/Visual, saltos Flash, Which-Key y desactivación automática de IME) y corrección ortográfica y gramatical opcional de macOS/Windows.

### Pizarras infinitas

<p align="center">
  <img src="../../docs/images/readme-board.webp" width="100%" alt="Pizarra de Oh-My-Notes con diagramas, gráficos, fotografías, etiquetas manuscritas, marcos, flechas conectadas y notas adhesivas.">
</p>

Inserta pizarras compatibles con Excalidraw en cualquier nota o guarda archivos `.excalidraw` independientes interoperables con excalidraw.com. Incluye formas, AutoShape, flechas inteligentes, dibujo a mano alzada, notas adhesivas, marcos, recorte de imágenes, lazo, relleno, puntero láser, cuentagotas, atajos de diagramas de flujo, conversión de Mermaid a pizarra y bibliotecas de formas, renderizados con GPUI híbrido + `vello_cpu` para pizarras fluidas de más de 10 000 formas con zoom táctil (pinch-to-zoom).

### Bases de datos SQLite multivista

- **23 tipos de campo y carpeta como base de datos:** Guarda registros en archivos `.sqlite` locales o abre cualquier carpeta directamente como base de datos, con columnas de fórmula, búsqueda, relación, progreso, valoración y **Nota** (cada celda es una nota real), además de importación CSV.
- **5 vistas nativas:** **Cuadrícula**, **Kanban**, **Calendario**, **Gantt** y **Formulario** comparten un **ViewConfig** unificado (filtros, ordenación, agrupación, estadísticas de columna, visibilidad/orden de campos, apilado Kanban, fechas y escala de Calendario/Gantt, y campos obligatorios de Formulario), también automatizable mediante `omn table view`.

### Web Clipper

- **Recortador integrado (`⌘⇧U` / `Ctrl+Shift+U`):** Extracción basada en Readability en modo **Artículo**, **Página completa** o **Marcador**, guardando propiedades de origen estructuradas (`source`, `clipped`, `author`, `published`, `site`, `tags`) y almacenando en caché local las imágenes remotas dentro de `.assets/`.
- **CLI y enlace profundo:** Recorta URL o HTML por tubería con `omn clip <url>` (`--mode`, `--in`, `--tag`, `--no-images`, `--kind doc|md`, `--html -`), o envía páginas desde herramientas externas mediante `ohmynotes://clip`.
- **Extensión de navegador sin compilación:** Carga la extensión Manifest V3 desde [integrations/web-clipper/](../../integrations/web-clipper/README.md) en Chrome, Edge, Brave, Arc o Firefox (`Alt+Shift+C`): sin workers en segundo plano, sin demonio HTTP local y sin telemetría.

### Espacios, apariencia y herramientas de biblioteca

- **Espacios, pestañas y paneles divididos:** **Espacios** principales con color (`⌃⌘1`–`⌃⌘9` / `Alt+1`–`Alt+9`) y **Favoritos globales**, pestañas fijadas (`⌘T` / `⌘⇧T`), división horizontal y vertical ajustable, multiventana, Siempre visible (Always-on-Top) y Notas rápidas en macOS (`⌥ Space`).
- **Carpetas reales y búsqueda:** Pilas de tarjetas o listas ordenables, carpetas anidadas con arrastre reversible, edición directa de archivos `.md` independientes, búsqueda de texto completo (`⌘J`), buscar y reemplazar con expresiones regulares y retención configurable de la papelera.
- **Cristal nativo, temas y 10 idiomas:** Translucidez nativa de macOS Liquid Glass / Vibrancy y Windows DWM, 4 temas (**Feishu**, **Craft**, **Notion**, **Obsidian**), 5 **tonos de papel**, modo oscuro adaptativo (`⌃⌘D`), CSS personalizado con recarga en vivo ([docs/THEMES.md](../../docs/THEMES.md)), 10 idiomas de interfaz (incluido árabe RTL) y atajos reasignables (`⌘ /`).
- **Importación, exportación e historial:** Importación no destructiva desde **Obsidian**, **Logseq**, **iA Writer**, **Typora**, **SiYuan** o cualquier carpeta Markdown; exportación a Markdown, HTML, SVG, PDF o impresión; instantáneas locales automáticas (hasta 30) con vista de diferencias/restauración en línea y `omn assets clean`.

## Descargas

| Plataforma | Arquitectura | Paquetes | Requisitos |
|---|---|---|---|
| **macOS** | Apple Silicon (`arm64`) | `oh-my-notes-<version>-macos-arm64.dmg` · `oh-my-notes-<version>-macos-arm64.zip` | macOS 13+ |
| **macOS** | Intel (`x86_64`) | `oh-my-notes-<version>-macos-x86_64.dmg` · `oh-my-notes-<version>-macos-x86_64.zip` | macOS 13+ |
| **Windows** | `x64` | `oh-my-notes-<version>-windows-x64-setup.exe` · `oh-my-notes-<version>-windows-x64-portable.zip` | Windows 10 (1809)+ |
| **Windows** | `ARM64` | `oh-my-notes-<version>-windows-arm64-setup.exe` · `oh-my-notes-<version>-windows-arm64-portable.zip` | Windows 10/11 ARM64 |

- **macOS:** Abre el `.dmg` correspondiente y arrastra **Oh My Notes** a Aplicaciones (el `.zip` contiene la misma `.app`).
- **Instalador de Windows (`-setup.exe`):** Instala por usuario, añade `omn.exe` al `PATH` y nunca borra tus notas al desinstalar (pulsa **Más información → Ejecutar de todas formas** si aparece SmartScreen).
- **Windows portátil (`-portable.zip`):** Descomprime y ejecuta `oh_my_notes.exe`; los ajustes y cachés se guardan al lado en `data/`.

Los binarios y `SHA256SUMS.txt` se publican en [GitHub Releases](https://github.com/retvyn/oh-my-notes/releases); la compilación desde el código fuente se detalla en [docs/BUILD_PLATFORMS.md](../../docs/BUILD_PLATFORMS.md). En el primer inicio se abre una carpeta **Oh My Notes** en Documentos con una guía interactiva **Getting started** sin modificar archivos existentes.

## Sincronización y copia de seguridad

Oh-My-Notes no tiene nube alojada oficial; elige cómo sincronizar:

1. **Sincronización en la nube integrada (`Ajustes › Sincronización`):** Conecta tu propio **bucket compatible con S3** (S3, R2, MinIO, Aliyun OSS, B2), **WebDAV** (Nextcloud, Nutstore, NAS), **Google Drive**, **OneDrive** o **Dropbox**, con cifrado opcional en cliente, políticas de conflictos, protección contra borrados masivos, sincronización automática y transferencia de configuración por QR.
2. **Cloudflare Worker autoalojado:** Sincronización privada en tiempo real en tu propia cuenta de Cloudflare (D1 + Durable Objects + R2 opcional) con E2EE e historial por bloques (`omn log`, `omn diff`, `omn blame`, `omn revert`). Despliega desde **Ajustes › Sincronización**, `omn sync deploy` o [Deploy to Cloudflare](https://deploy.workers.cloudflare.com/?url=https://github.com/retvyn/oh-my-notes/tree/main/cloud/selfhost) — consulta [cloud/selfhost/README.md](../../cloud/selfhost/README.md).
3. **Espejo Git y sincronización de carpetas:** Crea un espejo Git de cualquier carpeta con `omn sync mirror`, o sincroniza archivos planos mediante iCloud Drive, Syncthing o Git.

## Trabajo con agentes de IA

La CLI `omn` incluida comparte `fdl_core` con la aplicación de escritorio para leer y editar esquemas y bloques (`--expect-rev`, `--dry-run`), recortar páginas web (`omn clip`), configurar vistas de bases de datos (`omn table view`), editar pizarras y comentarios, ejecutar transacciones JS atómicas (`omn run`) y servir MCP por stdio (`omn mcp` / `omn mcp --app`). Los cambios se reflejan al instante en las ventanas abiertas, con instantáneas automáticas y cero telemetría.

1. **Instala la skill del agente** ([skills/oh-my-notes/SKILL.md](../../skills/oh-my-notes/SKILL.md), requiere Node.js):

   ```sh
   npx skills add retvyn/oh-my-notes -g -y -a claude-code   # o -a codex; omite -a para elegir interactivamente
   ```

2. **Añade `omn` al `PATH`:** En macOS haz clic en **Ajustes › Agent › Instalar comando** (o ejecuta `ln -sf "/Applications/Oh My Notes.app/Contents/MacOS/omn" ~/.local/bin/omn`); en Windows el instalador añade `omn.exe` automáticamente.
3. **Comprueba:** Ejecuta `omn ls` para listar las carpetas abiertas. Los agentes pueden autoinstalarse mediante [docs/AGENT_INSTALL.md](../../docs/AGENT_INSTALL.md) (referencia completa: [skills/oh-my-notes/references/guide.md](../../skills/oh-my-notes/references/guide.md)).

### Plugins MCP para Codex y Claude

Exponen las herramientas `omn` y `omn_run` (y MCP Apps en panel lateral donde sea compatible):

```sh
# Codex
codex plugin marketplace add retvyn/oh-my-notes
codex plugin add oh-my-notes@oh-my-notes

# Claude Code
claude plugin marketplace add retvyn/oh-my-notes
claude plugin install oh-my-notes@oh-my-notes
```

Consulta [integrations/codex/README.md](../../integrations/codex/README.md) e [integrations/claude/README.md](../../integrations/claude/README.md) (incluida la configuración de `omn.exe` en Windows).

## Rendimiento y arquitectura

Tiempo de fotograma en 100 operaciones consecutivas sobre un documento mixto de **1 001 307 caracteres** y 549 capítulos (margen a 120 Hz: `8.3 ms`):

| Operación | P50 | P95 |
|---|---:|---:|
| Escritura | **5.06 ms** | 5.78 ms |
| Retroceso | **4.99 ms** | 5.55 ms |
| Desplazamiento | **2.08 ms** | 4.14 ms |

**Tamaño y entorno:** paquete macOS de ~18 MB · instalador Windows de ~14 MB · Rust + GPUI puro (sin Electron, WebView ni demonio en segundo plano).

<sub>Medido en Apple M5 Pro / 48 GiB, macOS 26.5, compilación release. Scripts de reproducción, puerta de presupuesto de asignaciones (`tools/perf/check_core_budget.py`) y benchmark GUI de 5 escenarios (`tools/perf/oh_my_notes_bench.py`): [docs/PERFORMANCE.md](../../docs/PERFORMANCE.md).</sub>

### Crates del espacio de trabajo

| Crate | Ruta | Propósito |
|---|---|---|
| `oh_my_notes` | `.` | Aplicación de escritorio GPUI (también sirve la CLI mediante enlace simbólico `omn` / `--cli`) |
| `fdl_core` | `crates/core` | Núcleo sin GPUI para documentos, Markdown/DocxXML, bases de datos SQLite, pizarras, Mermaid, Web Clipper y sincronización |
| `oh_my_notes_cli` | `crates/cli` | CLI `omn` independiente, motor de scripts JS y servidor MCP |
| `oh_my_notes_cli_shim` | `crates/cli-shim` | Adaptador de consola de Windows empaquetado como `omn.exe` |

## Hoja de ruta

- [x] Documentos enriquecidos, Markdown en vivo, bloques de código inteligentes (vista previa de Markdown en vivo, resaltado GFM, valores predeterminados recordados, detección automática de lenguaje), 12 anotaciones a mano alzada, KaTeX y Mermaid sin conexión
- [x] Pizarras Excalidraw incrustadas e independientes (más de 10 000 formas con `vello_cpu`)
- [x] Bases de datos SQLite multivista y carpeta como base de datos (23 tipos de campo; Cuadrícula, Kanban, Calendario, Gantt y Formulario con ViewConfig compartido y `omn table view`)
- [x] Web Clipper (diálogo integrado, extracción Readability, caché local de imágenes, `omn clip`, `ohmynotes://clip`, extensión MV3 sin compilación)
- [x] Espacios con color, Favoritos globales, multiventana, pestañas, paneles divididos, modos de escritura y Vim, y corrección ortográfica y gramatical nativa del SO
- [x] Liquid Glass nativo, 4 temas, 5 tonos de papel, CSS en vivo, 10 idiomas de interfaz e importación no destructiva (Obsidian, Logseq, SiYuan, Typora, iA Writer)
- [x] CLI `omn`, transacciones JS atómicas, skill de agente y plugins MCP para Codex / Claude
- [x] Sincronización autoalojada (S3, WebDAV, Google Drive, OneDrive, Dropbox, Cloudflare Worker E2EE, espejo Git)
- [x] Cuatro objetivos nativos de escritorio: macOS Apple Silicon, macOS Intel, Windows x64 y Windows ARM64

## Contribuir

Los reportes de errores y solicitudes de funciones corresponden en [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues). Las instrucciones de compilación, niveles de pruebas, comprobaciones de lint estático (`python3 scripts/lint.py`) y convenciones están en [CONTRIBUTING.md](../../CONTRIBUTING.md) y [docs/BUILD_PLATFORMS.md](../../docs/BUILD_PLATFORMS.md). Consulta todos los [Contribuidores](https://github.com/retvyn/oh-my-notes/graphs/contributors).

## Licencia

El código fuente está bajo licencia [MIT](../../LICENSE); los iconos incluidos en `assets/icons/` (MIT) y `assets/editor-icons/` (MIT / Lucide ISC) conservan sus licencias originales. El nombre **Oh-My-Notes** y el icono de la aplicación quedan excluidos de la licencia MIT y deben reemplazarse en forks.

## Star History

<a href="https://www.star-history.com/#retvyn/oh-my-notes&type=date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date&theme=dark" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date" />
  </picture>
</a>

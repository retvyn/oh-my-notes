<p align="center">
  <img src="../../assets/branding/app-icon-352.png" width="76" alt="Icono de Oh-My-Notes">
</p>

<h1 align="center">Oh-My-Notes</h1>

<p align="center">
  <b>Notas rápidas y locales que viven como archivos reales en tu dispositivo.</b><br>
  Un espacio de trabajo nativo en Rust + GPUI para macOS y Windows, acompañado de un estudio ligero para teléfonos y tabletas Android impulsado por el mismo núcleo Rust: Markdown enriquecido, anotaciones a mano alzada, pizarras Excalidraw, bases de datos SQLite multivista, Web Clipper y herramientas para agentes de IA. Gratis, de código abierto y sin telemetría.
</p>

<p align="center">
  <a href="../../README.md">English</a> · <a href="../../README.zh-CN.md">简体中文</a> · <a href="README.zh-TW.md">繁體中文</a> · <a href="README.ja.md">日本語</a> · <a href="README.ko.md">한국어</a> · Español · <a href="README.fr.md">Français</a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="https://img.shields.io/github/v/release/retvyn/oh-my-notes?label=release&color=2f6feb" alt="Última versión"></a>
  <a href="https://github.com/retvyn/oh-my-notes/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/retvyn/oh-my-notes/ci.yml?branch=main&label=CI" alt="Estado de CI"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20arm64%20%26%20Intel%20%7C%20Windows%20x64%20%26%20ARM64%20%7C%20Android%20arm64--v8a%20%26%20Universal-lightgrey" alt="macOS arm64 e Intel, Windows x64 y ARM64, Android arm64-v8a y Universal">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20GPUI-dea584?logo=rust" alt="Construido con Rust y GPUI">
  <a href="../../LICENSE"><img src="https://img.shields.io/github/license/retvyn/oh-my-notes?color=green" alt="Licencia MIT"></a>
</p>

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-macos.svg" height="54" alt="Descargar para macOS — Apple Silicon e Intel"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-windows.svg" height="54" alt="Descargar para Windows — x64 y ARM64"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-android.svg" height="54" alt="Descargar para Android — arm64-v8a y Universal"></a>
</p>

<p align="center">
  <a href="#descargas"><b>Descargas</b></a> ·
  <a href="#funciones">Funciones</a> ·
  <a href="#sincronización-y-copia-de-seguridad">Sincronización</a> ·
  <a href="#trabajo-con-agentes-de-ia">Agentes IA</a> ·
  <a href="#rendimiento-y-arquitectura">Rendimiento</a> ·
  <a href="#contribuir">Contribuir</a>
</p>

<p align="center">
  <img src="../../docs/images/readme-home.webp" width="100%" alt="Ventana de escritorio de Oh-My-Notes con barra lateral translúcida y vista de carpetas en pilas de tarjetas con miniaturas de portada.">
</p>

> [!NOTE]
> Oh-My-Notes está en **beta** y evoluciona rápidamente. Por favor, reporta errores o ideas en [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues) en lugar de abrir pull requests sin discusión previa.

## Por qué Oh-My-Notes

- **Archivos reales, cero encierro.** Cada carpeta es un directorio real en disco (`.md`, `.mdz`, `.xml`, `.excalidraw`, `.sqlite`): abre carpetas existentes directamente junto a Obsidian, VS Code o Git.
- **Velocidad GPU nativa a 120 Hz.** Construido directamente con Rust y [GPUI](https://www.gpui.rs/), sin Electron ni WebView: escritura en una nota de un millón de caracteres en `5.06 ms` P50 por fotograma (margen de `8.3 ms` a 120 Hz).
- **Privado por defecto.** Sin cuenta, sin nube alojada, registros de fallos solo en local, cifrado opcional XChaCha20-Poly1305 para documentos/carpetas y cero telemetría: la sincronización autoalojada, la reescritura con IA y la descarga de fuentes permanecen desactivadas hasta que las actives, y las actualizaciones integradas desde GitHub Releases pueden activarse o desactivarse en Ajustes sin reiniciarse nunca automáticamente.

## Funciones

### Escribir, anotar y programar

<p align="center">
  <img src="../../docs/images/readme-write.webp" width="100%" alt="Nota abierta en Oh-My-Notes con encabezados, una ilustración incrustada y ecuaciones matemáticas KaTeX en línea y en bloque.">
</p>

- **Markdown en vivo y documentos enriquecidos:** Atajos en línea `#`, `-`, `[]`, `>` y menú `/` (`H1`–`H9`, listas, tareas, bloques destacados, columnas, tablas con celdas combinadas, portadas, propiedades, índice, subpáginas, recordatorios, cuentas regresivas y comentarios en línea), además de `@menciones`, `[[wikilinks]]` con enlaces inversos, **documentos incrustados `![[página]]`** (tarjeta o vista previa/edición en línea), **filas multi-imagen en paralelo y anotación de imágenes**, **copiar formato (format painter)**, **edición multicursor** (`⌘D` / `Ctrl+D`, `⌥+clic`) y almacenamiento DocxXML que conserva el pegado desde HTML/Feishu.
- **Bloques de código inteligentes:** Resaltado de sintaxis, resaltado GFM en línea completo, cambio en el lugar entre vista previa GFM y código fuente, selección horizontal y copia completa en bloques sin ajuste de línea, además de recordar el lenguaje/ajuste por defecto y detectar el lenguaje automáticamente al pegar.
- **Anotaciones a mano alzada, matemáticas y diagramas sin conexión:** 12 trazos de lápiz/resaltador en 7 colores (respetando Reducir movimiento), además de ecuaciones KaTeX sin conexión (`katex-rs`) y diagramas Mermaid nativos en Rust (`pele-rs`) que se adaptan a temas claros y oscuros.
- **Modos de escritura, Vim, corrección y reescritura IA opcional:** Concentración, Máquina de escribir, Enfoque de párrafo (`⌘⇧F`), Lectura, cursor suave, **modo Vim** (`⌘⇧J` / `Ctrl+Shift+J` con Normal/Insertar/Visual, saltos Flash, Which-Key y desactivación automática de IME), corrección ortográfica y gramatical opcional de macOS/Windows y **reescritura IA en línea opcional** (OpenAI / Anthropic / Gemini / Ollama, BYOK, vista diff en línea y deshacer en un paso, desactivada por defecto).

### Pizarras infinitas

<p align="center">
  <img src="../../docs/images/readme-board.webp" width="100%" alt="Pizarra de Oh-My-Notes con diagramas, gráficos, fotografías, etiquetas manuscritas, marcos, flechas conectadas y notas adhesivas.">
</p>

Inserta pizarras compatibles con Excalidraw en cualquier nota o guarda archivos `.excalidraw` independientes interoperables con excalidraw.com. Incluye **tarjetas de notas estilo Heptabase** (coloca notas en el lienzo, conéctalas con flechas, diseño automático, edición en vivo desde panel deslizable y extracción de selecciones a tarjetas vinculadas), formas, AutoShape, flechas inteligentes, dibujo a mano alzada, notas adhesivas, marcos, recorte de imágenes, lazo, relleno, puntero láser, cuentagotas, atajos de diagramas de flujo, conversión de Mermaid a pizarra y bibliotecas de formas, renderizados con GPUI híbrido + `vello_cpu` para pizarras fluidas de más de 10 000 formas con zoom táctil (pinch-to-zoom).

### Bases de datos SQLite multivista

- **23 tipos de campo, cuerpo en detalle y subbases de datos:** Guarda registros en archivos `.sqlite` locales o abre cualquier carpeta directamente como base de datos, con columnas de fórmula, búsqueda, relación, progreso, valoración, **Nota** (cada celda es una nota real), **editor de cuerpo enriquecido en el panel de detalle de registro**, **bases de datos secundarias incrustadas** en documentos e importación CSV.
- **5 vistas nativas:** **Cuadrícula**, **Kanban**, **Calendario**, **Gantt** y **Formulario** comparten un **ViewConfig** unificado (filtros, ordenación, agrupación, estadísticas de columna, visibilidad/orden de campos y diseño de vista), también automatizable mediante `omn table view`.

### Web Clipper

- **Integrado (`⌘⇧U` / `Ctrl+Shift+U`):** Extracción basada en Readability en modo **Artículo**, **Página completa** o **Marcador**, guardando propiedades de origen (`source`, `clipped`, `author`, `published`, `site`, `tags`) y almacenando en caché local las imágenes remotas dentro de `.assets/`.
- **CLI y enlace profundo:** Recorta URL o HTML por tubería con `omn clip <url>` (`--mode`, `--in`, `--tag`, `--no-images`, `--kind doc|md`, `--html -`), o envía páginas desde herramientas externas mediante `ohmynotes://clip`.
- **Extensión de navegador sin compilación:** Carga la extensión Manifest V3 desde [integrations/web-clipper/](../../integrations/web-clipper/README.md) en Chrome, Edge, Brave, Arc o Firefox (`Alt+Shift+C`): sin workers en segundo plano, sin demonio HTTP local y sin telemetría.

### Espacios, apariencia y herramientas de biblioteca

- **Espacios, pestañas, esquema y posición de lectura:** **Espacios** con color (`⌃⌘1`–`⌃⌘9` / `Alt+1`–`Alt+9`) y **Favoritos globales**, pestañas fijadas (`⌘T` / `⌘⇧T`), división horizontal y vertical ajustable, multiventana, Siempre visible (Always-on-Top), Notas rápidas en macOS (`⌥ Space`), **restauración de la última posición de lectura por documento** en escritorio y Android (o inicio limpio desde arriba en la primera apertura, incluso en archivos Markdown extensos con carga progresiva) y **esquema de documento** desplegado junto al texto cuando hay espacio, contraído automáticamente en ventanas estrechas o divididas para no tapar el contenido (con vista flotante bajo demanda), con estado recordado y ajuste global (**Último usado** / **Desplegado** / **Contraído**).
- **Carpetas reales, búsqueda y protección:** Pilas de tarjetas o listas ordenables, carpetas anidadas con arrastre reversible, edición directa de `.md` y `.mdz`, búsqueda de texto completo en el espacio activo (`⌘J`) con revelación automática en la barra lateral, buscar y reemplazar con expresiones regulares, **bloqueo de documentos y carpetas** (protección de solo lectura del sistema), **cifrado XChaCha20-Poly1305 para documentos y carpetas** (ocultos en búsquedas y vistas previas mientras estén bloqueados, con autobloqueo por inactividad) y retención configurable de la papelera.
- **Cristal nativo, ambientes, temas y 10 idiomas:** Translucidez nativa de macOS Liquid Glass / Vibrancy y Windows DWM, 6 **ambientes del espacio** (**Pradera soleada**, **Niebla celadón**, **Papel cálido**, **Estudio limpio**, **Noche obsidiana**, **Cresta nocturna**) con paisajes fotorrealistas en escritorio y Android, 4 temas de documento (**Feishu**, **Craft**, **Notion**, **Obsidian**), 5 **tonos de papel**, modo oscuro adaptativo (`⌃⌘D`), CSS personalizado con recarga en vivo ([docs/THEMES.md](../../docs/THEMES.md)), 10 idiomas de interfaz (incluido árabe RTL) y atajos reasignables (`⌘ /`).
- **Importación, exportación e historial:** Importación no destructiva desde **Obsidian**, **Logseq**, **iA Writer**, **Typora**, **SiYuan** o cualquier carpeta Markdown; exportación a **Word (`.docx`)**, **EPUB (`.epub`)**, paquetes autocontenidos **`.mdz`**, Markdown, HTML, SVG, PDF o impresión; instantáneas locales automáticas con retención configurable (conservadas indefinidamente por defecto), historial opcional con prioridad en el destino de almacenamiento (copias locales configurables sin conexión, vista de diferencias, restauración y renombrado) y `omn assets clean`.

## Descargas

| Plataforma | Arquitectura | Paquetes (`oh-my-notes-<version>-*`) | Requisitos |
|---|---|---|---|
| **macOS** | Apple Silicon (`arm64`) | `macos-arm64.dmg` · `macos-arm64.zip` | macOS 13+ |
| **macOS** | Intel (`x86_64`) | `macos-x86_64.dmg` · `macos-x86_64.zip` | macOS 13+ |
| **Windows** | `x64` | `windows-x64-setup.exe` · `windows-x64-portable.zip` | Windows 10 (1809)+ |
| **Windows** | `ARM64` | `windows-arm64-setup.exe` · `windows-arm64-portable.zip` | Windows 10/11 ARM64 |
| **Android** | `arm64-v8a` *(Recomendado)* | `android-arm64-v8a.apk` | Android 8.0+ (API 26+) |
| **Android** | Universal (`arm64-v8a`, `armeabi-v7a`, `x86_64`) | `android-universal.apk` | Android 8.0+ (API 26+) |

- **macOS:** Abre el `.dmg` correspondiente y arrastra **Oh My Notes** a Aplicaciones (el `.zip` contiene la misma `.app`).
- **Instalador de Windows (`-setup.exe`):** Instala por usuario, añade `omn.exe` al `PATH` y nunca borra tus notas al desinstalar (pulsa **Más información → Ejecutar de todas formas** si aparece SmartScreen).
- **Windows portátil (`-portable.zip`):** Descomprime y ejecuta `oh_my_notes.exe`; los ajustes y cachés se guardan al lado en `data/`.
- **Android (`.apk`):** Instala `android-arm64-v8a.apk` (~8.7 MB) en teléfonos y tabletas ARM de 64 bits modernos, o `android-universal.apk` (~21 MB) en dispositivos ARM de 32 bits o `x86_64` y emuladores. Comparte el mismo motor Rust `fdl_core` con diseño adaptable automático para tableta/móvil, tarjetas de carpeta estilo bolsillo, controles segmentados acelerados por GPU, paneles deslizables con inercia y cajón lateral desde el borde, pila LIFO de Retroceso/Escape, pizarras adaptativas a 120 Hz en modo oscuro, edición enriquecida que preserva metadatos de escritorio, bases de datos SQLite, sincronización WebDAV/S3/Cloudflare y copia local Zip64.

Los binarios y `SHA256SUMS.txt` se publican en [GitHub Releases](https://github.com/retvyn/oh-my-notes/releases). Las versiones de escritorio (macOS `.app`, instalador y versión portátil de Windows) admiten **actualizaciones integradas verificadas con SHA-256** directamente desde GitHub Releases, con interruptor de **Actualizaciones automáticas** en Ajustes (`Ajustes › Acerca de` y `Ajustes › Red y privacidad`), esperando siempre a que hagas clic en **Reiniciar para actualizar** (guardando primero los documentos abiertos y sin reiniciar nunca automáticamente). En el primer inicio se abre una carpeta **Oh My Notes** en Documentos con una guía interactiva **Getting started** sin modificar archivos existentes.

## Sincronización y copia de seguridad

Elige cómo sincronizar y respaldar, sin nube alojada oficial:

1. **Sincronización en la nube integrada (`Ajustes › Sincronización y copias`):** Conecta tu propio **bucket compatible con S3** (S3, R2, MinIO, Aliyun OSS, B2), **WebDAV** (Nextcloud, Nutstore, NAS), **Google Drive** (Mi unidad, Unidades compartidas o `appDataFolder` oculto, con explorador/creación de carpetas remotas y pegado de enlaces o IDs), **OneDrive** o **Dropbox**, con sincronización en segundo plano no bloqueante con cancelación cooperativa y progreso en vivo, sincronización incremental O(cambios) en una sola petición (Google Drive `/changes`, OneDrive `/delta`, cursores de Dropbox y WebDAV RFC 6578 `sync-collection`), transferencias paralelas de 6 hilos y sincronización en flujo carpeta por carpeta dando prioridad a los documentos, transferencias en flujo de bytes de memoria constante y cifrado E2EE por bloques para adjuntos de cientos de MB a GB (con S3 Multipart Upload y reintentos en conexión limpia ante EOF/TLS `close_notify`), comprobaciones condicionales `If-Match` contra sobrescrituras concurrentes, verificación de integridad y hashes nativos sin descargas cuando el proveedor los expone (ETag multipart de S3 y `quickXorHash` de OneDrive, con respaldo controlado por flujo en el resto), protección de marcadores de iCloud e instantáneas SQLite coherentes con WAL, vínculos de espacio unificados entre escritorio y CLI, sincronización automática programada/al guardar y restauración de historial remoto en Android, historial opcional priorizado en el destino de almacenamiento con recorte local tras subir y respaldo sin conexión, políticas de conflictos, protección contra borrados masivos y transferencia por QR.
2. **Copia local completa (`Ajustes › Sincronización y copias`):** Empaqueta todos los espacios de notas y ajustes no sensibles como instantáneas Zip64 atómicas en cualquier carpeta local (ideal para iCloud Drive, OneDrive montado localmente o un NAS sin configurar un servidor remoto), con copias automáticas programadas, retención máxima configurable (Sin límite por defecto, eliminando los archivos más antiguos al superarse) y **Gestionar copias** para borrar o restaurar con instantáneas de seguridad previas y reubicación de rutas entre equipos.
3. **Cloudflare Worker autoalojado:** Sincronización privada en tiempo real en tu propia cuenta de Cloudflare (D1 + Durable Objects + R2 opcional) con E2EE e historial por bloques (`omn log`, `omn diff`, `omn blame`, `omn revert`). Despliega desde **Ajustes › Sincronización y copias**, `omn sync deploy` o [Deploy to Cloudflare](https://deploy.workers.cloudflare.com/?url=https://github.com/retvyn/oh-my-notes/tree/main/cloud/selfhost) — consulta [cloud/selfhost/README.md](../../cloud/selfhost/README.md).
4. **Espejo Git y sincronización de carpetas:** Crea un espejo Git de cualquier carpeta con `omn sync mirror`, o sincroniza archivos planos mediante iCloud Drive, Syncthing o Git.

## Trabajo con agentes de IA

La CLI `omn` incluida comparte `fdl_core` con la aplicación de escritorio para leer y editar esquemas y bloques (`--expect-rev`, `--dry-run`), recortar páginas web, configurar vistas de bases de datos, editar pizarras y comentarios, ejecutar transacciones JS atómicas (`omn run`) y servir MCP por stdio (`omn mcp`), reflejando los cambios al instante en las ventanas abiertas con instantáneas automáticas.

1. **Instala la skill del agente** ([skills/oh-my-notes/SKILL.md](../../skills/oh-my-notes/SKILL.md), requiere Node.js):

   ```sh
   npx skills add retvyn/oh-my-notes -g -y -a claude-code   # o -a codex; omite -a para elegir interactivamente
   ```

2. **Añade `omn` al `PATH`:** En macOS haz clic en **Ajustes › Agent › Instalar comando** (o ejecuta `ln -sf "/Applications/Oh My Notes.app/Contents/MacOS/omn" ~/.local/bin/omn`); en Windows el instalador añade `omn.exe` automáticamente.
3. **Comprueba:** Ejecuta `omn ls` para listar las carpetas abiertas. Los agentes pueden autoinstalarse mediante [docs/AGENT_INSTALL.md](../../docs/AGENT_INSTALL.md) (referencia completa: [skills/oh-my-notes/references/guide.md](../../skills/oh-my-notes/references/guide.md)).

### Plugins MCP para Codex y Claude

Exponen directamente las herramientas MCP por stdio `omn` y `omn_run` a Codex y Claude:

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

**Tamaño:** DMG macOS `arm64` de ~26 MB · instalador Windows `x64` de ~27 MB · APK Android `arm64-v8a` de ~8.7 MB · sin demonio en segundo plano.

**Motor central y verificación:** Búsqueda SIMD sin asignaciones (~0.09–0.11 ms en documentos de 1.35 MB; 26× más rápida en CJK / 5× en ASCII), Myers diff (hasta 35× más rápido), alternancia de marcas en un bloque (>1 000× más rápida), copias locales Zip64 a ~1.3 GB/s con contención de rutas/enlaces simbólicos y limpieza de archivos WAL de SQLite, análisis XML acotado en profundidad y expansión de tablas, aislamiento no bloqueante de stdin y biblioteca fijada en MCP, protecciones de escritorio para actualizaciones firmadas y enlaces/paquetes externos, CSP estricta y saneamiento XSS/SVG por lista blanca en Android WebView con aislamiento de origen y rutas de edición/restauración seguras ante condiciones de carrera, además de **115 pruebas formales de invariantes en Z3** (`formal/z3/verify.sh`), pruebas de idempotencia y propiedades del historial de errores y 15 puertas de higiene estática (`python3 scripts/lint.py`).

<sub>Medido en Apple M5 Pro / 48 GiB, macOS 26.5, compilación release. Puerta determinista de presupuesto de asignaciones y latencia: `python3 tools/perf/check_core_budget.py`; suite completa de verificación: `python3 scripts/check.py --full`.</sub>

### Crates del espacio de trabajo

| Crate | Ruta | Propósito |
|---|---|---|
| `oh_my_notes` | `.` | Aplicación de escritorio GPUI (también sirve la CLI mediante enlace simbólico `omn` / `--cli`) |
| `fdl_core` | `crates/core` | Núcleo sin GPUI para documentos, Markdown/DocxXML, bases de datos SQLite, pizarras, Mermaid, Web Clipper y sincronización/copias |
| `oh_my_notes_cli` | `crates/cli` | CLI `omn` independiente, motor de scripts JS y servidor MCP |
| `oh_my_notes_cli_shim` | `crates/cli-shim` | Adaptador de consola de Windows empaquetado como `omn.exe` |
| `oh_my_notes_android` | `crates/android` | Núcleo nativo JNI (`cdylib`) para la aplicación de teléfonos y tabletas Android (`android/` + `android-web/`) |

## Contribuir

Los reportes de errores y solicitudes de funciones corresponden en [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues). La verificación local se ejecuta mediante `python3 scripts/lint.py`, `bash formal/z3/verify.sh` y `python3 scripts/check.py --full`. Consulta todos los [Contribuidores](https://github.com/retvyn/oh-my-notes/graphs/contributors).

## Licencia

El código fuente está bajo licencia [MIT](../../LICENSE); los iconos incluidos en `assets/icons/` (MIT) y `assets/editor-icons/` (MIT / Lucide ISC) conservan sus licencias originales. El nombre **Oh-My-Notes** y el icono de la aplicación quedan excluidos de la licencia MIT y deben reemplazarse en forks.

## Star History

<a href="https://www.star-history.com/#retvyn/oh-my-notes&type=date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date&theme=dark" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date" />
  </picture>
</a>

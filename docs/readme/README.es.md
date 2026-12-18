<p align="center">
  <img src="../../assets/branding/app-icon-352.png" width="76" alt="Icono de Oh-My-Notes">
</p>

<h1 align="center">Oh-My-Notes</h1>

<p align="center">
  <b>Notas rápidas y locales que viven como archivos reales en tu equipo.</b><br>
  Espacio de trabajo nativo en Rust + GPUI para macOS y Windows: Markdown enriquecido, anotaciones a mano alzada, pizarras Excalidraw, bases de datos SQLite, Espacios con color y herramientas para agentes de IA. Gratis, de código abierto y sin telemetría.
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
  <a href="../../docs/BUILD_PLATFORMS.md">Compilación</a> ·
  <a href="../../CONTRIBUTING.md">Contribuir</a>
</p>

<p align="center">
  <img src="../../docs/images/readme-home.webp" width="100%" alt="Ventana de escritorio de Oh-My-Notes con barra lateral translúcida y vista de carpetas como pilas de tarjetas con miniaturas.">
</p>

> [!NOTE]
> Oh-My-Notes está en **beta** y evoluciona rápidamente. Si encuentras un error o tienes una propuesta, [abre un issue](https://github.com/retvyn/oh-my-notes/issues). Por ahora preferimos issues antes que PR sin discusión previa para mantener las revisiones enfocadas.

## Por qué Oh-My-Notes

- **Archivos reales, cero encierro.** Cada carpeta de la barra lateral es un directorio real en tu disco: `.md` para Markdown, `.xml` para documentos enriquecidos DocxXML, `.excalidraw` para pizarras y `.sqlite` para bases de datos. Úsalo junto a Obsidian, VS Code o Git sin duplicar archivos.
- **Velocidad GPU nativa a 120 Hz.** Toda la interfaz se dibuja directamente en la GPU con Rust y [GPUI](https://www.gpui.rs/), sin Electron ni envoltorio WebView. En un documento de un millón de caracteres, escribir promedia `5.06 ms` por fotograma (dentro del margen de `8.3 ms` a 120 Hz).
- **Espacios, pestañas y paneles divididos.** Organiza carpetas principales en **Espacios** con color y **Favoritos globales**, trabaja en varias ventanas, pestañas fijables y paneles divididos horizontal o verticalmente, o cambia a modo Concentración, Máquina de escribir, Lectura o **Vim**.
- **Escribe, anota, dibuja y consulta en un solo lugar.** Markdown en vivo, 12 estilos de anotación a mano alzada, fórmulas KaTeX y diagramas Mermaid sin conexión, pizarras Excalidraw integradas y bases de datos SQLite en un único binario ligero.
- **Privado por defecto, cero telemetría.** Sin cuenta, sin nube oficial alojada, registros de fallos solo en disco y sin conexiones en segundo plano salvo lo que tú configures.

## Funciones

### Escribir y anotar

<p align="center">
  <img src="../../docs/images/readme-write.webp" width="100%" alt="Nota abierta en Oh-My-Notes con encabezados, una ilustración incrustada y ecuaciones matemáticas KaTeX en línea y en bloque.">
</p>

- **Markdown en vivo y documentos enriquecidos:** Escribe `#`, `-`, `[]` o `>` para dar formato al instante, o abre el menú `/` para encabezados (`H1`–`H9`), listas, tareas, citas, bloques destacados, columnas, tablas con celdas combinadas, código con resaltado, portadas, propiedades, esquema/índice, subpáginas, recordatorios, cuentas regresivas y comentarios en línea. Admite `@menciones` y `[[wikilinks]]` con enlaces inversos, y conserva la estructura al pegar desde HTML o DocxXML.
- **12 anotaciones a mano alzada:** Marca texto con trazo ondulado, círculo, resaltador, subrayado, línea, punteado, doble, tachado, cruz, flecha, corchete o recuadro en 7 colores de paleta, con animación suave que respeta Reducir movimiento.
- **KaTeX y Mermaid sin conexión:** Ecuaciones LaTeX (`katex-rs`) y diagramas Mermaid nativos en Rust (`pele-rs`) renderizados localmente y adaptados automáticamente a temas claros y oscuros.
- **Modos de escritura, Vim y corrección nativa:** Modo Concentración, Máquina de escribir, Enfoque de párrafo (`⌘⇧F`), Lectura, cursor suave y zoom solo de texto. Pulsa `⌘⇧J` (`Ctrl+Shift+J`) para activar el **modo Vim** (Normal, Insertar, Visual, cursor de bloque, saltos Flash, ayudas Which-Key y desactivación automática de IME). Incluye **corrección ortográfica y gramatical nativa de macOS y Windows** opcional con diccionario local.

### Dibujar en pizarras infinitas

<p align="center">
  <img src="../../docs/images/readme-board.webp" width="100%" alt="Pizarra de Oh-My-Notes con diagramas, gráficos, fotografías, etiquetas manuscritas, marcos, flechas conectadas y notas adhesivas.">
</p>

Inserta una pizarra compatible con Excalidraw en cualquier nota o guárdala como archivo `.excalidraw` independiente compatible con excalidraw.com. Incluye formas, AutoShape, flechas conectadas, dibujo a mano alzada, texto, notas adhesivas, marcos, imágenes, recorte, lazo, relleno, puntero láser, cuentagotas, atajos de diagrama de flujo, conversión de Mermaid a pizarra y bibliotecas de formas. El renderizador híbrido GPUI + `vello_cpu` mantiene la fluidez con más de 10 000 formas.

### Espacios, pestañas, división de paneles y carpetas reales

- **Espacios con color y Favoritos globales:** Asigna color, intensidad e icono/emoji a cada carpeta principal, cambia con `⌃⌘1`–`⌃⌘9` (macOS) o `Alt+1`–`Alt+9` (Windows) y fija **Favoritos globales** entre Espacios.
- **Pestañas, paneles divididos y ventanas:** Pestañas fijadas (`⌘T`, `⌘⇧T`, `⌘1`–`⌘9`), división horizontal y vertical con separadores ajustables, múltiples ventanas, Siempre visible (Always-on-Top) y Notas rápidas globales en macOS (`⌥ Space`).
- **Carpetas reales y búsqueda:** Vista de tarjetas apiladas o lista ordenable, subcarpetas anidadas con arrastre reversible, edición directa de archivos `.md` sueltos, búsqueda global (`⌘J`), buscar y reemplazar con expresiones regulares y papelera con retención configurable.

### Bases de datos SQLite estructuradas

Crea bases de datos locales `.sqlite` o abre cualquier carpeta como **base de datos de carpeta**. Admite **23 tipos de campo** (texto, selección simple/múltiple, persona, fecha, adjunto, número, casilla, URL, fórmula, búsqueda, autonumeración, teléfono, correo, ubicación, código de barras, progreso, moneda, valoración, relación, fecha de creación/modificación y **Nota**, donde cada celda es una nota real), con filtros, ordenación, agrupación, resúmenes e importación CSV.

### Cristal nativo, temas y 10 idiomas

- **Liquid Glass y translucidez nativa:** Respaldo nativo de macOS Liquid Glass / Vibrancy y Windows DWM con control deslizante de opacidad y opción de translucidez en toda la aplicación (opaca automáticamente en pantalla completa).
- **Temas, tonos de papel y CSS:** 4 estilos integrados (**Feishu**, **Craft**, **Notion**, **Obsidian**), 5 **tonos de papel** (**Default**, **Warm**, **Sepia**, **Sage**, **Slate**), modo oscuro adaptativo (`⌃⌘D`), fuentes personalizadas para interfaz/texto/código y CSS personalizado con recarga en vivo ([docs/THEMES.md](../../docs/THEMES.md)).
- **10 idiomas de interfaz y atajos editables:** Inglés, chino simplificado, chino tradicional, japonés, coreano, francés, español, árabe (RTL completo), turco y vietnamita. Pulsa `⌘ /` (`Ctrl + /`) para ver, reasignar o borrar cualquier atajo.

### Importación, exportación e historial de versiones

- **Importación sin modificar originales:** **Archivo › Importar de otra app…** detecta espacios locales de **Obsidian** (conservando `[[wikilinks]]`), **Logseq**, **iA Writer**, **Typora** y **SiYuan** (convirtiendo bases de datos en tablas), o importa cualquier carpeta Markdown.
- **Exportación:** Markdown, HTML, SVG (pizarras), PDF o impresión directa.
- **Historial local y limpieza:** Cada guardado conserva instantáneas automáticas (20 por defecto, hasta 30) con vista de diferencias, nombres personalizados y restauración en un clic; limpia archivos sin usar desde Ajustes › Sincronización o `omn assets clean`.

## Descargas

<p align="center">
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-macos.svg" height="54" alt="Descargar para macOS — Apple Silicon e Intel"></a>
  &nbsp;
  <a href="https://github.com/retvyn/oh-my-notes/releases/latest"><img src="../../docs/images/download-windows.svg" height="54" alt="Descargar para Windows — x64 y ARM64"></a>
</p>

| Plataforma | Arquitectura | Paquetes | Requisitos |
|---|---|---|---|
| **macOS** | Apple Silicon (`arm64`) | `oh-my-notes-<version>-macos-arm64.dmg` · `oh-my-notes-<version>-macos-arm64.zip` | macOS 13 o posterior |
| **macOS** | Intel (`x86_64`) | `oh-my-notes-<version>-macos-x86_64.dmg` · `oh-my-notes-<version>-macos-x86_64.zip` | macOS 13 o posterior |
| **Windows** | `x64` | `oh-my-notes-<version>-windows-x64-setup.exe` · `oh-my-notes-<version>-windows-x64-portable.zip` | Windows 10 (1809) o posterior |
| **Windows** | `ARM64` | `oh-my-notes-<version>-windows-arm64-setup.exe` · `oh-my-notes-<version>-windows-arm64-portable.zip` | Windows 10/11 ARM64 |

- **macOS (Apple Silicon e Intel):** Abre el `.dmg` correspondiente y arrastra **Oh My Notes** a Aplicaciones. El `.zip` contiene el mismo paquete `.app`.
- **Windows (instalador `x64` y `ARM64`):** Ejecuta `-setup.exe`. Se instala solo para el usuario actual, añade `omn.exe` al `PATH` y desinstalar nunca borra tus notas. Si aparece SmartScreen, pulsa **Más información → Ejecutar de todas formas**.
- **Windows (portátil `x64` y `ARM64`):** Descomprime `-portable.zip` y ejecuta `oh_my_notes.exe`; ajustes, registros y cachés se guardan en una carpeta `data/` contigua.

Todos los lanzamientos y `SHA256SUMS.txt` se publican en [GitHub Releases](https://github.com/retvyn/oh-my-notes/releases). Para compilar desde código fuente, consulta [docs/BUILD_PLATFORMS.md](../../docs/BUILD_PLATFORMS.md).

En el primer inicio, Oh-My-Notes abre la carpeta **Oh My Notes** en Documentos con una guía interactiva **Getting started** sin sobrescribir notas existentes.

## Sincronización y copia de seguridad

Oh-My-Notes no ofrece nube alojada oficial; tú controlas tu almacenamiento:

1. **Sincronización integrada (`Ajustes › Sincronización`):** Conecta tus propios **buckets S3** (AWS S3, Cloudflare R2, MinIO, OSS, Backblaze B2), **WebDAV** (Nextcloud, Nutstore, NAS), **Google Drive**, **OneDrive** o **Dropbox**, con cifrado en cliente, resolución de conflictos, protección contra borrados masivos y transferencia de ajustes por código QR.
2. **Cloudflare Worker autoalojado:** Despliega tu servidor de sincronización en tiempo real en tu cuenta de Cloudflare (D1 + Durable Objects + R2 opcional) con cifrado de extremo a extremo (E2EE) e historial por bloques (`omn log`, `omn diff`, `omn blame`, `omn revert`). Despliega desde la app, con `omn sync deploy` o mediante [Deploy to Cloudflare](https://deploy.workers.cloudflare.com/?url=https://github.com/retvyn/oh-my-notes/tree/main/cloud/selfhost). Guía: [cloud/selfhost/README.md](../../cloud/selfhost/README.md).
3. **Espejo Git y sincronización de carpetas:** Usa `omn sync mirror` o sincroniza directamente con iCloud Drive, Syncthing o Git.

## Trabajo con agentes de IA

La CLI `omn` viene incluida en la aplicación y edita tu biblioteca mediante el mismo motor `fdl_core`. Ofrece lectura de esquemas y bloques, bloqueo optimista (`--expect-rev`) y `--dry-run`, actualización automática de enlaces al mover notas, edición de tablas, pizarras y comentarios, transacciones JavaScript (`omn run`) y servidor MCP stdio (`omn mcp` / `omn mcp --app`), sin telemetría.

1. **Instala la skill** ([skills/oh-my-notes/SKILL.md](../../skills/oh-my-notes/SKILL.md), requiere Node.js):

   ```sh
   npx skills add retvyn/oh-my-notes -g -y -a claude-code   # o -a codex
   ```

2. **Añade `omn` al `PATH`:** en macOS usa **Ajustes › Agent › Instalar comando** (`~/.local/bin`); en Windows el instalador añade `omn.exe` automáticamente.
3. **Comprueba:** `omn ls` lista las carpetas abiertas. Más detalles en [docs/AGENT_INSTALL.md](../../docs/AGENT_INSTALL.md) y [skills/oh-my-notes/references/guide.md](../../skills/oh-my-notes/references/guide.md).

### Plugins MCP para Codex y Claude

```sh
# Codex
codex plugin marketplace add retvyn/oh-my-notes
codex plugin add oh-my-notes@oh-my-notes

# Claude Code
claude plugin marketplace add retvyn/oh-my-notes
claude plugin install oh-my-notes@oh-my-notes
```

Consulta [integrations/codex/README.md](../../integrations/codex/README.md) e [integrations/claude/README.md](../../integrations/claude/README.md).

## Rendimiento y arquitectura

Tiempo de fotograma en 100 operaciones consecutivas sobre un documento mixto de **1 001 307 caracteres** y 549 capítulos:

| Operación | P50 | P95 |
|---|---:|---:|
| Escritura | **5.06 ms** | 5.78 ms |
| Retroceso | **4.99 ms** | 5.55 ms |
| Desplazamiento | **2.08 ms** | 4.14 ms |

Una pantalla de 120 Hz concede `8.3 ms` por fotograma; incluso en el P95 sobra margen.

| Métrica | Valor |
|---|---|
| Paquete macOS | ~18 MB |
| Instalador Windows | ~14 MB |
| Entorno | Rust + GPUI nativo puro — sin Electron, sin WebView, sin servicios en segundo plano |

<sub>Medido en Apple M5 Pro / 48 GiB, macOS 26.5, compilación release. Metodología y scripts: [docs/PERFORMANCE.md](../../docs/PERFORMANCE.md).</sub>

| Crate | Ruta | Propósito |
|---|---|---|
| `oh_my_notes` | `.` | Aplicación de escritorio GPUI (también actúa como CLI vía `omn` / `--cli`) |
| `fdl_core` | `crates/core` | Núcleo sin GPUI para documentos, Markdown/DocxXML, SQLite, pizarras, Mermaid y sincronización |
| `oh_my_notes_cli` | `crates/cli` | CLI `omn`, motor de scripts JS y servidor MCP |
| `oh_my_notes_cli_shim` | `crates/cli-shim` | Adaptador de consola Windows (`omn.exe`) |

## Hoja de ruta

- [x] Documentos enriquecidos y edición Markdown directa (encabezados, bloques destacados, tablas, columnas, código, propiedades, comentarios, enlaces inversos)
- [x] 12 anotaciones a mano alzada, KaTeX sin conexión y Mermaid nativo en Rust
- [x] Pizarras Excalidraw incrustadas e independientes (10 000+ formas con `vello_cpu`)
- [x] Espacios con color, Favoritos globales, multiventana, pestañas y paneles divididos
- [x] Bases de datos SQLite (23 tipos de campo, vista de cuadrícula y base de datos de carpeta)
- [x] Modos de escritura (Concentración, Máquina de escribir, Enfoque de párrafo, Lectura), Vim y corrección nativa del SO
- [x] Liquid Glass nativo, 4 temas, 5 tonos de papel, CSS en vivo y 10 idiomas de interfaz
- [x] Importación desde Obsidian, Logseq, SiYuan, Typora, iA Writer y carpetas Markdown
- [x] CLI `omn`, scripts JS atómicos, skill de agente y plugins MCP para Codex / Claude
- [x] Sincronización autoalojada (S3, WebDAV, Google Drive, OneDrive, Dropbox, Cloudflare Worker con E2EE y espejo Git)
- [x] Cuatro objetivos de escritorio de primer nivel: macOS Apple Silicon, macOS Intel, Windows x64, Windows ARM64
- [ ] Vistas adicionales de base de datos (Kanban, Calendario, Gantt, Formulario)
- [ ] Recortador web

## Contribuir

Los reportes y sugerencias son bienvenidos en [GitHub Issues](https://github.com/retvyn/oh-my-notes/issues). Consulta [CONTRIBUTING.md](../../CONTRIBUTING.md), [docs/BUILD_PLATFORMS.md](../../docs/BUILD_PLATFORMS.md) y la página de [Contribuidores](https://github.com/retvyn/oh-my-notes/graphs/contributors).

## Licencia

El código fuente está bajo licencia [MIT](../../LICENSE).

El nombre **Oh-My-Notes** y el icono de la aplicación no están cubiertos por la licencia MIT y deben reemplazarse en forks.

## Star History

<a href="https://www.star-history.com/#retvyn/oh-my-notes&type=date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date&theme=dark" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=retvyn/oh-my-notes&type=date" />
  </picture>
</a>

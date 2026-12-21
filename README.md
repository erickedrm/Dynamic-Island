# Dynamic Island para Windows

Una cápsula flotante estilo **Liquid Glass** para Windows 10/11 hecha con **Tauri 2 (Rust + WebView2)** y HTML/CSS/JS puro, diseñada para estar siempre activa sin estorbar ni gastar recursos.

![Windows 10/11 x64](https://img.shields.io/badge/Windows-10%20%2F%2011%20(x64)-0a84ff?style=flat-square&logo=windows)
[![Última versión](https://img.shields.io/github/v/release/erickedrm/Dynamic-Island?style=flat-square&color=30d158&label=Release)](https://github.com/erickedrm/Dynamic-Island/releases/latest)
![Tauri 2](https://img.shields.io/badge/Tauri-2-ffc131?style=flat-square&logo=tauri)
![Licencia MIT](https://img.shields.io/badge/Licencia-MIT-lightgrey?style=flat-square)

![Vista general y controles de Dynamic Island](docs/images/guia-inicio.png)

---

## Instalación rápida

1. Entra a [GitHub Releases](https://github.com/erickedrm/Dynamic-Island/releases/latest) y descarga **`Dynamic-Island_x.x.x_x64-setup.exe`** (~1.4 MB).
2. Ejecútalo y sigue el asistente (si falta WebView2 en tu PC, el instalador lo descarga automáticamente).
3. Busca el ícono de Dynamic Island en la **bandeja del sistema** (junto al reloj) para elegir tu monitor, activar *Arrancar con Windows* o ajustar cómo se abre.

> [!NOTE]
> **¿Te salió *"Windows protegió su PC"*?** Es normal en proyectos open-source sin certificado comercial de pago. Haz clic en **Más información → Ejecutar de todas formas**. Si quieres verificar el archivo, puedes comparar su hash con `SHA256SUMS.txt` del Release o revisar los workflows públicos de compilación.
>
> **Actualizaciones:** solo tienes que instalar el `.exe` la primera vez. Después, la app se actualiza sola en segundo plano con firma criptográfica **Ed25519** (o al instante desde *"Buscar actualizaciones"* en la bandeja).

---

## ¿Dónde está cada cosa?

### Estante de imágenes y notas del portapapeles
![Estante de imágenes e historial del portapapeles](docs/images/guia-estante-notas.png)

- **Imágenes (`Estante rápido`):** guarda automáticamente tus últimos **5 recortes de pantalla** (`Win + Shift + S`) e imágenes copiadas o arrastradas desde internet/PC, listas para volverlas a arrastrar hacia otra app o copiarlas con `📋` (`Ctrl + V`).
- **Notas (`Historial del portapapeles`):** guarda los últimos **6 textos copiados** solo en memoria RAM (un clic para volver a copiar). Respeta las banderas de Windows para **ignorar contraseñas**.

### Menú en la bandeja del sistema y selector de monitor
![Menú en la bandeja del sistema y selector de monitor](docs/images/guia-bandeja.png)

- Haz **clic derecho** en el ícono junto al reloj para alternar entre *Abrir al pasar el mouse* / *Abrir al dar clic*, *Modo delgado*, *Monitor* (la detección de pantalla completa funciona **por monitor**), *Modo juego*, *Arrancar con Windows* y *Buscar actualizaciones*.
- Al pasar el mouse sobre el ícono, el **tooltip** te muestra la versión instalada.

---

## Atajos y controles

| Acción | Cómo usarla |
| :--- | :--- |
| **Mostrar / ocultar la isla** | `Ctrl + Alt + I` |
| **Modo Fantasma (clic a través)** | Mantén `Alt` o haz **clic derecho** sobre la cápsula (4 s) |
| **Adelantar / retroceder música** | Clic o arrastre sobre la barra ondulada verde |
| **Guardar recorte al instante** | `Win + Shift + S` (aparece en la pestaña *Imágenes*) |
| **Cambiar monitor / ajustes / actualizar** | Clic derecho en el ícono junto al reloj (bandeja) |

---

## Características
- **Ultraligera:** ~35–52 MB de RAM promedio total (incluyendo WebView2) y `< 0.2 %` de CPU en reposo.
- **Modo Delgado (*Peek*, activo por defecto):** se acopla arriba en `y = 0` (`8 px` en reposo, `18 px` con música/timer) para no tapar pestañas de Chrome, Edge o VS Code.
- **Control de música del sistema (SMTC):** Spotify, YouTube en Chrome/Edge, VLC, Apple Music, etc., con portada, ecualizador animado, **barra de progreso ondulada estilo Android** interactiva y botones `⏮ ⏯ ⏭`.
- **Temporizador y Pomodoro:** presets de 5, 15 y 25 min y ciclo 25+5 basados en reloj del sistema (sin desfase aunque ocultes la isla o suspendas la PC).
- **Privacidad de Micrófono / Cámara + Mute global:** indicador cuando alguna app usa micrófono o cámara y botón `🎙️ / 🔇` en 1 clic a nivel sistema.
- **Modo Café (`☕`):** evita que la pantalla se suspenda durante descargas o presentaciones.
- **Multi-monitor y no estorba en juegos:** elige pantalla desde la bandeja; oculta y suspende WebView2 automáticamente cuando hay un juego o video en pantalla completa en ese monitor.
- **Actualizaciones automáticas firmadas:** comprueba `latest.json` en GitHub Releases al iniciar y cada 6 horas (`tauri-plugin-updater` con firma Ed25519), difiriendo si estás jugando o en pantalla completa.

---

## Privacidad y seguridad
- **Sin telemetría ni servidores externos:** el CSP bloquea scripts/estilos en línea y conexiones salientes desde la interfaz (`connect-src 'none'`). La única petición de red automática ocurre en Rust (HTTPS hacia GitHub Releases) para comprobar e instalar actualizaciones firmadas criptográficamente (Ed25519).
- El historial del portapapeles vive **solo en RAM** (máximo 6 textos) y respeta `ExcludeClipboardContentFromMonitorProcessing` y `CanIncludeInClipboardHistory` para no capturar contraseñas.

---

## Desarrollo local y compilación

Requisitos: Windows 10/11, Node.js 22+, Rust (`rustup`) y Visual Studio Build Tools (C++).

```powershell
npm install
npm run dev       # ejecutar en modo desarrollo
npm run build     # compilar binario release e instalador NSIS
```

### Pruebas y medición de consumo
```powershell
cargo fmt --check --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml
powershell -ExecutionPolicy Bypass -File scripts/measure.ps1 -Seconds 30
```

### Publicar una nueva versión en GitHub
Actualiza la versión en `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock` y `src-tauri/tauri.conf.json`, y sube un tag:
```powershell
git tag v0.2.2
git push origin v0.2.2
```
GitHub Actions ejecutará pruebas, compilará y firmará el instalador NSIS usando el secret `TAURI_SIGNING_PRIVATE_KEY` (y opcionalmente `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`), y publicará el Release automáticamente con su `.sig`, `latest.json` y `SHA256SUMS.txt`.

## Licencia
[MIT](LICENSE)

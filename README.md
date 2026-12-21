# Dynamic Island para Windows

Una cápsula flotante estilo **Liquid Glass** para Windows 10/11 hecha con **Tauri 2 (Rust + WebView2)** y HTML/CSS/JS puro, diseñada para estar siempre activa sin estorbar ni gastar recursos.

## Características
- **Ultraligera:** ~35–52 MB de RAM promedio total (incluyendo subprocesos de WebView2) y < 0.2 % de CPU en reposo.
- **Modo Delgado (*Peek*, activo por defecto):** se integra arriba al borde (`y = 0`) con `8 px` en reposo o `18 px` con música/timer, sin tapar las pestañas de Chrome, Edge o VS Code. Puedes alternar al modo flotante desde la bandeja.
- **Modo Fantasma (clic a través):** mantén presionada la tecla **`Alt`** o haz **clic derecho** sobre la cápsula (4 segundos) para hacer clic directo en pestañas o botones detrás de ella.
- **Control de música del sistema (SMTC):** Spotify, YouTube en Chrome/Edge, VLC, Apple Music, etc., por eventos, con portada, ecualizador verde animado, barra de progreso ondulada estilo Android interactiva (para adelantar/retroceder) y botones ⏮ ⏯ ⏭.
- **Temporizador y Pomodoro:** presets de 5, 15, 25 min y Pomodoro 25+5 basados en reloj del sistema (sin desfase aunque ocultes la isla o suspendas la PC).
- **Estante rápido de imágenes y recortes (*Shelf*):** guarda automáticamente tus últimos 5 recortes de pantalla (`Win+Shift+S`) e imágenes copiadas o arrastradas desde internet/PC, listas para volverlas a arrastrar hacia otra app o copiarlas con `📋` (`Ctrl+V`).
- **Historial corto del portapapeles (*Notas*):** guarda los últimos 6 textos copiados en memoria (con `0 %` CPU por evento `WM_CLIPBOARDUPDATE` e ignorando contenido sensible de gestores de contraseñas).
- **Privacidad de Micrófono / Cámara + Mute global:** indicador cuando alguna app usa micrófono o cámara y botón `🎙️ / 🔇` en 1 clic a nivel sistema.
- **Modo Café (`☕`):** evita que la pantalla se suspenda durante descargas o presentaciones.
- **No estorba en juegos:** detecta juegos D3D, aplicaciones *borderless* y video en pantalla completa y oculta + suspende WebView2 automáticamente.
- **Actualizaciones automáticas firmadas:** comprueba `latest.json` en GitHub Releases al iniciar y cada 6 horas (`tauri-plugin-updater` con firma Ed25519), descarga e instala en segundo plano cuando no estás jugando ni en pantalla completa, y reinicia la app automáticamente.

---

## Instalación (para usuarios)
1. Descarga el instalador **`Dynamic Island_x.x.x_x64-setup.exe`** (~1.4 MB) desde [GitHub Releases](https://github.com/erickedrm/Dynamic-Island/releases/latest).
2. **Aviso de Windows SmartScreen:** como es un proyecto abierto sin firma digital comercial, la primera vez Windows puede mostrar *"Windows protegió su PC"*. Haz clic en **Más información → Ejecutar de todas formas** (puedes verificar el hash en `SHA256SUMS.txt` del Release o revisar los workflows públicos de compilación).
3. En Windows 10/11 funciona directo; si falta WebView2, el instalador lo descarga automáticamente.

### Atajos y controles
- **`Ctrl + Alt + I`:** mostrar u ocultar la isla manualmente.
- **Mantener `Alt` o clic derecho en la cápsula:** Modo Fantasma (deja pasar los clics).
- **Ícono junto al reloj (bandeja):** cambiar entre *Abrir al pasar el mouse* / *Abrir al dar clic*, *Modo delgado*, *Monitor* (elige en qué pantalla mostrarla), *Modo juego*, *Arrancar con Windows* (desactivado por defecto) y *Buscar actualizaciones*.

---

## Privacidad y seguridad
- **Sin telemetría ni servidores externos:** el CSP bloquea conexiones salientes (`connect-src 'none'`). La única petición de red automática ocurre en Rust (HTTPS hacia GitHub Releases) para comprobar e instalar actualizaciones firmadas criptográficamente (Ed25519).
- El historial del portapapeles vive **solo en RAM** (máximo 6 textos) y respeta las banderas de Windows `ExcludeClipboardContentFromMonitorProcessing` y `CanIncludeInClipboardHistory` para no capturar contraseñas.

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
Actualiza la versión en `package.json`, `src-tauri/Cargo.toml` y `src-tauri/tauri.conf.json`, y sube un tag:
```powershell
git tag v0.1.0
git push origin v0.1.0
```
GitHub Actions ejecutará pruebas, compilará y firmará el instalador NSIS usando el secret `TAURI_SIGNING_PRIVATE_KEY` (y opcionalmente `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`), y publicará el Release automáticamente con su `.sig`, `latest.json` y `SHA256SUMS.txt`.

## Licencia
[MIT](LICENSE)

# Dynamic Island para Windows (v1)

Cápsula flotante ligera para Windows 11 hecha con **Tauri 2** (Rust + WebView2) y HTML/CSS/JS puro.

## Qué incluye la v1
- **Cápsula inteligente en reposo:** minimalista cuando no hay nada activo; muestra portada + ecualizador cuando hay música, anillo + cuenta regresiva cuando hay temporizador, o ambos lado a lado.
- **Control de música del sistema (SMTC):** lee Spotify, YouTube (Chrome/Edge), VLC, etc. por eventos, con portada, ⏮ ⏯ ⏭ y alerta breve al cambiar de canción.
- **Temporizador y Pomodoro:** presets de 5, 15, 25 min y Pomodoro 25+5, basados en reloj del sistema (no se desfasan si se oculta o suspende).
- **Sin estorbar:** los clics atraviesan la zona transparente, no roba el foco (`WS_EX_NOACTIVATE`) y se oculta automáticamente al detectar juegos o video en pantalla completa (suspendiendo WebView2 para liberar GPU y RAM).
- **Menú en la bandeja:** cambia al instante entre *Abrir al pasar el mouse* o *Abrir al dar clic*, *Modo juego*, *Arrancar con Windows* y *Mostrar / Ocultar* (`Ctrl + Alt + I`).

## Comandos

```powershell
npm install
npm run dev       # modo desarrollo
npm run build     # compila release + instalador NSIS
```

## Pruebas y medición de consumo

```powershell
cargo test --manifest-path src-tauri/Cargo.toml
powershell -ExecutionPolicy Bypass -File scripts/measure.ps1 -Seconds 60
```

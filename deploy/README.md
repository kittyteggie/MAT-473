# Despliegue de TagBot en Linux Mint y Ubuntu

El servicio usa la cuenta `discord-tagbot`, el directorio de trabajo `/opt/discord-tagbot` y la base de datos `data/tags.sqlite3`. El instalador mantiene el archivo `.env`, los archivos de datos, los adjuntos de la web, las cookies y el entorno de Python de la versión anterior. El binario Rust incorpora los recursos estáticos. La unidad limita las escrituras a `data/` y al directorio temporal privado.

## Preparación

Instala Rust estable compatible con la edición 2024 (probado con 1.100), las herramientas de compilación de C y C++ y CMake. Activa **Message Content Intent** en Discord Developer Portal. Antes de actualizar, guarda una copia de la unidad anterior, la configuración y los datos. Para copiar SQLite detén primero el servicio o usa una copia consistente realizada por SQLite. Mantén protegido el token.

Compila desde la raíz del proyecto como usuario normal.

```bash
bash deploy/build-release.sh
```

El script usa las versiones de Cargo.lock, ejecuta las pruebas sin conexión y compila un solo ejecutable de producción con mimalloc y los siete módulos. El montaje verifica el catálogo antes de sustituir los comandos de Discord. Si cambiaste `CARGO_TARGET_DIR`, pasa la ruta del ejecutable indicada al terminar la compilación como argumento del instalador.

## Instalación y actualizaciones

Ejecuta el instalador únicamente en el destino autorizado y dentro de la ventana de cambio. El script detiene el servicio activo y arranca la nueva versión.

```bash
sudo bash deploy/install-mint.sh
```

Se instalan ffmpeg, ffprobe e ImageMagick desde apt. El servidor necesita Python 3.11 o posterior para el entorno auxiliar `.yt-dlp`. Allí se instalan yt-dlp y python-dotenv. El instalador solicita el token sin mostrarlo cuando falta. Para modificar otras opciones usa `sudoedit /opt/discord-tagbot/.env`. Revisa los límites de gasto y el proveedor antes del arranque. El sitio web, cuando está habilitado, necesita un servidor de Discord configurado y un puerto disponible. El puerto predeterminado es 8740 en la interfaz local.

Comprueba el mensaje «Bot conectado como» con `sudo journalctl -u tagbot.service -n 50 --no-pager`. Revisa también el registro de copias de seguridad y el sitio web si procede. Para volver a la versión anterior, detén el servicio, restaura la unidad y los archivos guardados, ejecuta `sudo systemctl daemon-reload` e inicia `tagbot.service`. Ejecuta siempre una sola versión a la vez.

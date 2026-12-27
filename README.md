# Instalador para Switch

Programa con ventana para instalar juegos (`.nsp`, `.nsz`, `.xci`, `.xcz`) en una
Nintendo Switch con **DBI**, por cable USB y el modo **MTP responder**.
Funciona en **Arch Linux** y **Windows**.

> Proyecto no oficial, sin relación con Nintendo. Úsalo para instalar copias de
> seguridad de tus propios juegos y homebrew.

## Qué hace

- **Estado de la conexión:** indica si el Switch está conectado en modo DBI y si
  se encuentra la carpeta de juegos.
- **Espacio en el Switch:** una barra para la microSD y otra para la memoria
  interna. Al marcar juegos muestra cuánto quedará libre y cambia de color:
  verde si cabe, ámbar si queda casi lleno, rojo si no cabe (con cuántos GB faltan).
- **Lista de juegos:** busca en la carpeta que elijas, incluidas sus subcarpetas.
  Tiene buscador y muestra tamaño y tipo de cada archivo. Los `.nsz` y `.xcz`
  salen marcados porque están comprimidos y su tamaño final es una estimación.
- **Instalación en cola:** los juegos se copian uno tras otro, con una barra para
  el archivo actual y otra para el total, velocidad, tiempo transcurrido, tiempo
  restante, estado de cada juego y botón para cancelar.
- **Avisos:** el botón **Instalar** se bloquea y explica por qué si no hay
  conexión, si no cabe o si ya hay una instalación en curso.

## Antes de empezar (en el Switch)

1. Abre **DBI**.
2. Conecta el cable USB a la computadora.
3. En DBI elige **Run MTP responder**.

## Arch Linux

Necesitas `gvfs` y `gvfs-mtp`, porque Linux habla con el Switch a través de GVfs.

### Instalar con PKGBUILD

```sh
git clone <url-del-repo> switch-install
cd switch-install/packaging/arch
makepkg -si
```

Esto instala `switch-install` y lo agrega al lanzador de aplicaciones como
**Instalador para Switch**.

### Compilar a mano

```sh
sudo pacman -S --needed rust gvfs gvfs-mtp
cargo build --release
./target/release/switch-install
```

### Opcional: montar el Switch solo al conectarlo

El programa monta el Switch por su cuenta cuando lo necesita. Si además quieres
que aparezca en tu gestor de archivos en cuanto lo conectas, agrega esta regla
de udev:

```sh
# /etc/udev/rules.d/70-switch-dbi.rules
ACTION=="add", SUBSYSTEM=="usb", ENV{DEVTYPE}=="usb_device", ATTR{idVendor}=="057e", ATTR{idProduct}=="201d", TAG+="systemd", ENV{SYSTEMD_USER_WANTS}+="switch-mount.service"
```

Necesitas también un servicio de usuario `switch-mount.service` que ejecute
`gio mount` con la dirección MTP de tu Switch. Esa dirección sale con
`gio mount -li`.

## Windows

En Windows no hace falta instalar nada más: el programa usa la API de Windows
para dispositivos MTP (WPD).

### Descargar

Baja `switch-install-windows-x86_64.exe` de la página **Releases** del repo y
ábrelo.

### Compilar

Instala Rust desde <https://rustup.rs> y ejecuta:

```powershell
cargo build --release
.\target\release\switch-install.exe
```

## Uso

1. Abre el programa.
2. Pulsa **Cambiar…** y elige la carpeta donde están tus juegos. Queda guardada
   para la próxima vez.
3. Marca los juegos que quieras instalar.
4. Elige el destino: **microSD** o **Memoria interna**.
5. Pulsa **Instalar**.

Mientras se instala, no desconectes el cable ni salgas de DBI.

### Desde la terminal

```sh
switch-install                       # abre la ventana
switch-install --cli                 # menú en la terminal
switch-install sd   juego1.xci ...   # instala directo en la microSD
switch-install nand juego.nsp        # instala directo en la memoria interna
```

## Problemas comunes

| Problema | Qué hacer |
|---|---|
| "Switch no conectado" | Revisa que DBI esté en **Run MTP responder** y prueba otro cable o puerto USB. |
| La copia falla al empezar | Mira la pantalla del Switch. Si DBI habla de *keys*, *firmware* o *system version*, el juego necesita una versión de firmware más nueva. |
| La copia se corta a mitad | Cierra otros programas que estén usando el Switch, como el explorador de archivos, y vuelve a intentarlo. |
| El espacio sale "Sin datos" | El Switch está ocupado con otra copia. Espera a que termine y pulsa **Actualizar**. |

## Cómo está hecho

Está escrito en Rust. La ventana usa [egui](https://github.com/emilk/egui).

| Archivo | Contenido |
|---|---|
| `src/main.rs` | Punto de entrada y modo terminal. |
| `src/gui.rs` | La ventana. |
| `src/core.rs` | Lista de juegos, tamaños y configuración. |
| `src/mtp_linux.rs` | Conexión con el Switch en Linux, a través de GVfs (`gio`). |
| `src/mtp_windows.rs` | Conexión con el Switch en Windows, a través de WPD. |

Pruebas: `cargo test`.

Al publicar una etiqueta `v*` en GitHub, el workflow
`.github/workflows/release.yml` compila los ejecutables de Linux y Windows y
los sube a **Releases**.

## Licencia

MIT. Ver [LICENSE](LICENSE).

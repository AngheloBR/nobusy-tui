<div align="center">

# nobusy

**¿«Address already in use»? Mira quién tiene el puerto y ciérralo.**

Una app de terminal que muestra qué proceso escucha en cada puerto, con su programa, carpeta,
usuario y CPU/RAM en vivo, y te deja cerrarlo con seguridad. Lee `/proc` directamente: sin
`ss`, sin `lsof` y sin necesitar root.

[![crates.io](https://img.shields.io/crates/v/nobusy-tui?logo=rust&color=a78bfa&label=crates.io)](https://crates.io/crates/nobusy-tui)
[![CI](https://github.com/AngheloBR/nobusy-tui/actions/workflows/ci.yml/badge.svg)](https://github.com/AngheloBR/nobusy-tui/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-22d3ee)](#licencia)

Español · [English](README.md)

![TUI de nobusy a 140×40: node con el puerto 3000 y su historial de CPU y RAM](docs/tui.svg)

</div>

## Lo destacado

- **Quién tiene el puerto.** Todos los sockets TCP/UDP en escucha con su programa, comando,
  carpeta, usuario, hora de inicio y conexiones abiertas. Los servicios tienen nombre (`SSH`,
  `PostgreSQL`, `Vite`…).
- **Cerrar con seguridad.** `k` pregunta, envía SIGTERM y espera hasta 5 s; solo si el
  proceso lo ignora ofrece SIGKILL, otra vez con confirmación. Nunca toca el PID 1 ni a sí
  mismo.
- **Reconoce servicios y contenedores.** Si el puerto es de un servicio de systemd
  (`nginx.service`) o de un contenedor de Docker/Podman, nobusy lo dice y sugiere el comando
  correcto (`sudo systemctl stop nginx.service`, `docker stop 3f2a1b9c0d4e`…). Cerrarlo a
  mano no serviría: systemd puede volver a arrancarlo.
- **CPU y RAM en vivo** del proceso seleccionado, como gráficas de barras.
- **Local o expuesto de un vistazo.** `● LOCAL` para loopback, `▲ RED` para sockets alcanzables
  desde la red, y un mapa de los 65 535 puertos con los ocupados marcados.
- **Filtros y búsqueda.** Todos · tuyos · sistema · expuestos, y `/` para buscar por puerto o
  programa.
- **Esperar a que se libere.** `w` vigila un puerto y te avisa (también con una notificación
  de escritorio) cuando queda libre.
- **CLI para scripts.** `nobusy kill 3000` libera un puerto sin abrir la TUI; `nobusy 3000`
  sale con 0 si el puerto está libre y con 1 si está ocupado; `nobusy --json` lo lista todo.
- **Un único binario estático.** No hace falta Rust, `ss` ni `lsof` para ejecutarlo. Solo Linux.

## Instalación

### Binario precompilado (recomendado)

Descargas un archivo y ya. No necesitas Rust ni paquetes extra:

```sh
curl -fsSL https://github.com/AngheloBR/nobusy-tui/releases/latest/download/nobusy-x86_64-unknown-linux-musl.tar.gz \
  | tar xz --strip-components=1 -C ~/.local/bin nobusy-x86_64-unknown-linux-musl/nobusy
```

En ARM (Raspberry Pi, laptops ARM) usa `aarch64-unknown-linux-musl`.
Cada versión trae también su checksum `.sha256`.

### Fedora / RHEL / openSUSE (.rpm) · Debian / Ubuntu / Mint (.deb)

Descarga el paquete para tu sistema desde la
[última versión](https://github.com/AngheloBR/nobusy-tui/releases/latest) e instálalo con tu
gestor de paquetes:

```sh
sudo dnf install ./nobusy-tui-*.x86_64.rpm     # Fedora, RHEL
sudo apt install ./nobusy-tui_*_amd64.deb      # Debian, Ubuntu, Mint
```

El binario de dentro es estático, así que el mismo paquete funciona en versiones viejas y
nuevas. Para desinstalar: `sudo dnf remove nobusy-tui` / `sudo apt remove nobusy-tui`.

### Con Cargo (crates.io)

Si ya tienes Rust (1.88+):

```sh
cargo install nobusy-tui --locked     # instala el comando `nobusy`
```

Para actualizar, repite el mismo comando; para desinstalar, `cargo uninstall nobusy-tui`.
Cargo deja el binario en `~/.cargo/bin`; si la terminal no encuentra `nobusy`, agrega esa
carpeta a tu `PATH`.

### Requisitos

- Linux y una terminal con color (truecolor para ver el degradado). Tamaño mínimo 60×15.
- Opcional: `notify-send` (paquete `libnotify`) para el aviso de escritorio de «puerto libre».

## La TUI

```sh
nobusy
```

La lista muestra todos los puertos en escucha, ordenados por número. Los paneles de arriba
siguen la selección: el número de puerto en grande con su protocolo, alcance y el historial
de CPU/RAM, y una tarjeta con el programa, comando, carpeta, pid, usuario, hora de inicio y
conexiones.

| Columna | Qué muestra |
|---------|-------------|
| **PUERTO** | Número de puerto. |
| **SERVICIO** | Servicio conocido de ese puerto (`SSH`, `PostgreSQL`, `dev server`…). |
| **PROGRAMA** | Programa que escucha. `de sistema 🔒` si su dueño no es visible para ti (ver [Permisos](#permisos)). |
| **PID** | Id del proceso; `—` si no se ve. |
| **ALCANCE** | `● LOCAL` (solo loopback) o `▲ RED` (alcanzable desde la red). |
| **DESDE** | Cuándo arrancó el proceso. |

El filtro del título de la lista rota con `tab`: **todos**, **tuyos**, **sistema** y
**expuestos** (a la red).

### Atajos

| Tecla | Acción |
|-------|--------|
| `↑` `↓` | mover la selección |
| `RePág` `AvPág` (`PgUp` `PgDn`) | saltar 10 filas |
| `Inicio` `Fin` (`Home` `End`) | primera · última |
| `⏎` | detalles del proceso (comando completo, carpeta, puertos que tiene) |
| `/` | buscar por puerto o programa (`⏎` la fija, `esc` la borra) |
| `tab` | siguiente filtro: todos · tuyos · sistema · expuestos |
| `k` | cerrar el proceso (pide confirmar) |
| `K` | forzar con SIGKILL (pide confirmar) |
| `w` | vigilar el puerto y avisar cuando se libere |
| `?` | ayuda |
| `q` / `esc` | salir |
| `Ctrl+C` | salir ya |

`j` y `k` **no** sirven para moverse, a propósito: `k` cierra, y navegar con ella sería una
trampa. Usa las flechas.

![Cerrando node: SIGTERM enviado, 2 s de 5 s](docs/tui-cerrar.svg)

![La disposición compacta a 70×18](docs/tui-compacto.svg)

Desde 80×24 se ve todo: tarjetas, lista, mapa de puertos y gráficas de CPU/RAM. Por debajo
desaparecen el mapa y las gráficas, y con menos de 20 filas solo queda la lista. Mínimo 60×15.

## La CLI

```sh
nobusy                          # la TUI
nobusy 3000                     # ¿está libre el 3000? sale 0 libre · 1 ocupado
nobusy 3000 && npm run dev      # arranca solo si el puerto está libre
nobusy kill 3000                # cierra lo que ocupa el 3000 (pregunta antes)
nobusy kill 3000 --yes --force  # sin preguntar; SIGKILL si ignora SIGTERM
nobusy --json | jq              # todos los puertos en escucha como JSON
nobusy --help | --version
```

![nobusy 3000 y nobusy 3001 en una terminal](docs/cli.svg)

![nobusy kill 3000 --yes cerrando node y liberando el puerto](docs/cli-kill.svg)

- `nobusy <puerto>` imprime una línea y sale con **0** si nada escucha en ese puerto, o con
  **1** si está ocupado. Un puerto inválido (0 o mayor de 65535) sale con código 2.
- Códigos de salida: **0** libre (o todo bien), **1** ocupado, **2** uso incorrecto (incluye
  `nobusy 3000 --json`, que no se pueden combinar), **3** error (el mensaje va a stderr). Un
  error nunca sale con 1, así que `nobusy 3000 && …` no confunde un fallo con un puerto ocupado.
- `nobusy kill <puerto>` muestra quién tiene el puerto, pregunta `¿Cerrarlo? [s/N]`, envía
  SIGTERM y espera hasta 5 s. `--yes` (`-y`) no pregunta (hace falta si no hay terminal para
  preguntar) y `--force` (`-f`) envía SIGKILL si el proceso ignora SIGTERM. Códigos de salida:
  **0** el puerto queda libre (o ya lo estaba), **1** sigue ocupado, sin permiso o cancelado,
  **2** uso incorrecto, **3** error.
- `nobusy --json` imprime una lista de objetos con `proto`, `address`, `port`, `scope`
  (`local` o `network`), `service`, `pid`, `program`, `command`, `cwd`, `user`, `uid` y
  `origin` (`{"kind": "service", "unit": "nginx.service", "user": false}`,
  `{"kind": "container", "engine": "docker", "id": "…"}`, `{"kind": "published", "engine":
  "docker"}` para `docker-proxy`, o `null`). Lo que nobusy no puede ver va como `null`:

  ```sh
  nobusy --json | jq -r '.[] | select(.scope == "network") | "\(.port)\t\(.program)"'
  ```

- La TUI necesita una terminal interactiva; `nobusy <puerto>` y `--json` no.

## Cómo se cierra un proceso

1. `k` muestra a quién vas a cerrar y qué puertos libera: `¿Cerrar node (pid 4242)? Libera: 3000`.
2. Al pulsar `⏎`, nobusy envía **SIGTERM** y muestra una barra de 5 s mientras el proceso sale.
3. Si sigue vivo tras **5 s**, nobusy ofrece **SIGKILL**. Nada se fuerza sin tu confirmación;
   `K` salta directo a esa confirmación.
4. Antes de cada señal comprueba que el pid **sigue siendo el mismo proceso** que viste (misma
   hora de inicio) y envía la señal por un **pidfd**, un asa a ese proceso exacto, así que un
   pid reutilizado por otro programa tras salir el original nunca recibe nada.
5. Nunca envía señales al **PID 1** ni a **sí mismo**.
6. Si el proceso es de un **servicio de systemd** o de un **contenedor**, la confirmación te
   avisa y muestra el comando más adecuado.

Si varios procesos comparten el socket (heredado por fork o activación por socket), nobusy
muestra el de PID más bajo y el diálogo de confirmación siempre dice qué proceso y PID se
cerrará.

Al terminar, el pie te dice qué quedó libre, o que un puerto sigue ocupado (puede que otro
proceso lo tenga también).

## Permisos

Linux solo deja inspeccionar los descriptores de archivo de tus propios procesos. Un socket de
otro usuario (`sshd`, `postgres`…) sí aparece, porque el kernel lista todos los sockets en
`/proc/net`, pero nobusy no puede saber qué proceso lo tiene y lo muestra como
**de sistema 🔒**, con el nombre de usuario. El pie sugiere entonces `sudo nobusy para ver todo`.

```sh
sudo nobusy        # muestra también los procesos de otros usuarios
```

Si instalaste el binario en `~/.local/bin`, `sudo nobusy` responde `command not found`: sudo
solo busca en las carpetas del sistema. Usa la ruta completa o copia el binario una vez a
`/usr/local/bin` (los paquetes `.deb` y `.rpm` ya lo instalan en `/usr/bin`):

```sh
sudo ~/.local/bin/nobusy
sudo install -m 755 ~/.local/bin/nobusy /usr/local/bin/nobusy
```

nobusy nunca escala privilegios por su cuenta: no llama a `sudo`, y solo puedes cerrar los
procesos a los que tu usuario puede enviar señales.

## Cómo funciona

- Lee `/proc` directamente (`/proc/net/tcp*`, `/proc/net/udp*`, `/proc/<pid>/…`). Nunca ejecuta
  `ss`, `lsof`, `netstat`, `fuser`, `systemctl` ni `docker`: servicios y contenedores salen de
  `/proc/<pid>/cgroup`.
- Se refresca cada segundo; la selección sigue al puerto, no a la fila.
- La CPU sale de la diferencia de ticks de reloj entre dos muestras, la RAM es el conjunto
  residente; cada serie guarda los últimos 60 puntos.
- Terminal siempre restaurada: al salir de forma normal, con `Ctrl+C`, con
  SIGTERM/SIGHUP/SIGINT y también si el programa entra en pánico.
- El aviso de escritorio usa `notify-send` con argumentos separados, sin pasar por una shell.
  Sin él, el aviso en pantalla basta.

## Limitaciones

Solo Linux (necesita `/proc`). Sin `sudo` no verás qué proceso tiene los sockets de otros
usuarios. Desarrollado y probado en Linux (Fedora, X11).

## Desarrollo

```sh
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
cargo test snapshots -- --ignored   # regenera las capturas de docs/
```

Las capturas salen del mismo código que dibuja la TUI, con datos inventados, así que se
regeneran desde el mismo código.

## Licencia

Doble licencia [MIT](LICENSE-MIT) o [Apache-2.0](LICENSE-APACHE), a tu elección.

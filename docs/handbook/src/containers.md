<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Containers

Dukovo runs OCI containers, the kind Docker and Podman run, without needing
root. You use Podman: it pulls images from a registry, builds them from a
Containerfile, runs containers, and keeps their volumes and networks. It
takes Docker's commands, so most scripts and guides written for Docker work
as they are. Docker Compose, run through Podman, brings up the application
that a compose file describes. Under Podman, Hull runs each container; it is
described [after Podman and Compose](#hull).

A container is a Linux program, or several, run by Dukovo's Linux layer
(see [Linux programs](linux-programs.md)) with a narrower view of the
machine than your own. Podman makes the container's files from an image,
Hull makes the view, puts the program in it, and starts it as process 1.

<!-- guide: io.podman.podman -->

## Podman

Podman is the command to pull, build and run containers with. It is the
same Podman that runs on Linux, built for Dukovo: it needs no daemon and no root, and it
runs each container on Hull. Install it from the catalog for yourself, or,
as an administrator, for everyone, which a container that runs as a service
needs (see [A container as a service](#a-container-as-a-service)):

```
$ bundle install io.podman.podman
$ elevate bundle install --for-everyone io.podman.podman
```

A `.dkv` file installs too, as for any bundle (see [Bundles](bundles.md)).
The first time you run `podman`, Dukovo asks whether it may run with your
access, as for any command of the catalog's that does; answer `A` to allow
it always. Then run a first container:

```
$ podman run --rm alpine cat /etc/os-release
```

The first time, Podman pulls `alpine` from Docker Hub, which needs the
machine's network, keeps the image, and runs the command in a container
that goes away when the command ends. The programs in a container run as
the user the image names, often root, and the container sees root and the
other owners its image gave its files. To the machine they are all you: a
container reaches nothing you could not reach, and an image you pull or a
container you remove needs no root.

Your images, containers and volumes are in `~/.local/share/containers/storage`,
on Btrfs as your home is, where each layer of an image is a snapshot of
the one below it and a second container of an image costs the files it
changes. Root's are in `/system/state/containers/storage`. Podman reads its
settings from `~/.config/containers`, then the administrator's
`/etc/containers` (a link to `/system/settings/containers`), then the
bundle's own `share/containers` folder, whose files make Hull the runtime
and hull-network and hull-dns the network. Podman's manual pages come in
the bundle, with the pages of the files it reads (podman(1),
containers.conf(5), containers-registries.conf(5) and
containers-policy.json(5)).

### Running a container

Podman's commands and options are the ones you know from Podman or Docker:

```
$ podman run -d --name web -p 8080:80 nginx
$ podman ps
$ podman logs -f web
$ podman exec -it web sh
$ podman stop web
$ podman rm web
```

`run` takes `-e` for the environment, `-w` for the working folder, `--user`,
`--restart`, `-it` for a terminal and `--rm`. `podman stats`, `top`,
`inspect`, `cp`, `pull`, `push`, `save`, `load`, `commit` and `images` are
there too. A name with no registry, such as `nginx`, is searched on Docker
Hub, or is what the short-name list says it is (see
[Registries and signatures](#registries-and-signatures)).

A published port, `-p 8080:80`, is reached from the machine at 127.0.0.1:8080
or at the machine's own address. Other machines do not reach it until a
firewall rule allows them, as with any port your own programs listen on:

```
$ elevate firewall allow tcp 8080
```

You may publish the ports your own programs may listen on: a port below that
range is refused. A container publishes at most 64 ports.

`--memory 64m` limits the container's memory, and a program that passes it
is ended; `--pids-limit 16` limits its threads; `--cpus 1.5` caps its CPU
time at one and a half CPUs' worth; `--cpuset-cpus 0,1` keeps it on those
CPUs; `--cpu-shares` and `--blkio-weight` weigh it against others. They are
the limits of [Limits](#limits) below.

A container with `--restart on-failure:2` that keeps failing runs three
times and then stays stopped. A directory of yours mounted in a container
with `-v ~/data:/data` is yours outside, whoever the container's programs
make their files belong to; the container sees the owners they gave.

`--device` gives a container a node of `/devices`. A container of root's with
`--device` that an older Dukovo made does not start: "linux.devices" in the
message names the device by the number 0:0, which most nodes show. Remove
the container and make it again with the same options; what it keeps in
volumes stays.

### Building an image

`podman build` reads a Containerfile, or a Dockerfile, and makes an image:

```
$ cat Containerfile
FROM alpine
RUN echo hi > /x
$ podman build -t hello .
$ podman run --rm hello cat /x
hi
```

Each `RUN` step runs in a container of Hull's, on your `default` network,
which reaches out through the machine, so `RUN apk add curl` finds its
packages. `podman build --network none` gives the steps no network, and `COPY` takes
files from the folder you build in. A step
cannot have a terminal or devices, run with chroot isolation, mount an
overlay or a cache (`RUN --mount=type=cache`), or take a CPU quota or a
CPU set; Podman
refuses each with a line that says "on Dukovo".

`podman save -o hello.tar hello` writes an image as an archive, `podman load
-i hello.tar` reads one back, and `podman commit` makes an image of a
container's changes.

### Networks and names

A container is on a network of its own with a loopback, an address and ports
of its own. `podman network create` makes another, and containers on it
find each other by name and by alias:

```
$ podman network create net1
$ podman run -d --name n1 --network net1 --network-alias n1alias busybox sleep 3600
$ podman run --rm --network net1 busybox ping -c 1 n1
$ podman run --rm --network net1 busybox nslookup n1alias
```

A container on the default network does not find the containers of
`net1`. Containers on a network reach one another by address, on any port,
directly. Each network is yours alone: another person's containers cannot reach yours,
and cannot open a network of the same name.

Each network is one of the kernel's *segments* (see
[A container's network](#a-containers-network)), and the commands Podman
uses to make and join it are `hull-network` and `hull-dns` (hull-network(8)
and hull-dns(8)), which take the places of netavark and aardvark-dns. A
network's name server answers at its gateway, port 53; every other name goes
on to the machine's resolver, so a container finds the machine's names as
you do.

A container may be on several networks. The containers of an `--internal`
network reach nothing beyond it. One that is on internal networks alone
finds the names of their containers and no others, and runs without the
ports it publishes, as such a network has no way in; connected to another
network, it has both. A `macvlan` or `ipvlan` network, which root
makes, gives its containers addresses of their own on the machine's LAN;
hull-network(8) says which options each takes and what is refused, such as a
second subnet of a family. On a bridge network no frame carries a hardware
address, so the one `podman inspect` shows is made from the container's
address, and a fixed one is refused.

### Volumes

A named volume is a folder Podman keeps for you in its storage, which
outlives the container that made it:

```
$ podman run --rm -v vol1:/v alpine sh -c 'echo kept > /v/f'
$ podman run --rm -v vol1:/v alpine cat /v/f
kept
$ podman volume ls
$ podman volume rm vol1
```

`-v ~/data:/data` mounts a folder of yours, and `:ro` mounts it read-only.
A container sees only the folders it is given.

### The docker command

`docker` is another name for the same Podman, so `docker run`, `docker ps`
and `docker build` do what the `podman` commands do, as your user, with no
daemon and no root. There is no Docker in the system and nothing
listens at `/var/run/docker.sock`: a program that wants Docker's API needs
Podman's, which `podman system service` serves on a socket (see
[Docker Compose](#docker-compose)).

### Registries and signatures

Two files say what Podman pulls: `registries.conf` says where a name with no
registry is looked for, and `policy.json` says which images are accepted.
Both come in the bundle's `share/containers` folder; your own copies in
`~/.config/containers`, and the administrator's in `/etc/containers`,
are read first, and the first `policy.json` found is the one that counts.

The bundle's `registries.conf` searches Docker Hub alone for a name with no
registry, and has the list of short names that the containers project keeps,
such as `alpine` for `docker.io/library/alpine` and `fedora` for
`registry.fedoraproject.org/fedora` (`registries.conf.d/00-shortnames.conf`).
With one registry to search, a short name needs no answer from you; if you
add a second to `unqualified-search-registries`, Podman asks which one in a
terminal and refuses where there is none, for a name that is not in the
list. Mirrors, blocked registries and your own aliases go in the same files
(containers-registries.conf(5)).

The bundle's `policy.json` accepts every image, as Podman's own default
does. To require a signature, add a rule for a registry or a repository, and
Podman refuses what is not signed by the key. A key made with sigstore's
tools, for one repository:

```json
{
	"default": [{ "type": "insecureAcceptAnything" }],
	"transports": {
		"docker": {
			"registry.example.com/team": [
				{
					"type": "sigstoreSigned",
					"keyPath": "/users/alice/.config/containers/team.pub",
					"signedIdentity": { "type": "matchRepository" }
				}
			]
		}
	}
}
```

Put it in `~/.config/containers/policy.json` for yourself, or in
`/etc/containers/policy.json` for everyone (`elevate`). A `signedBy`
requirement with `"keyType": "GPGKeys"` and a `keyPath` asks for a GPG
signature instead, and a `reject` requirement refuses a registry's images, or, as the
`default`, every image that no other rule accepts. `podman image trust set` writes the same
rules. Podman checks GPG signatures with Go's own OpenPGP code and sigstore
signatures in Go, so no other program is needed. containers-policy.json(5)
has every field.

### Known flaws in an image

`hull image flaws` says which known flaws the packages inside an image have:

```
$ hull image flaws alpine
$ hull image flaws ./rootfs
```

An image's name or ID is one Podman knows (for that, Hull asks Podman for
the image's top layer); a folder, which starts with `/`, `./` or `../`, is an
image's or a container's root. The command reads the package databases it
finds (Alpine's, Debian's and Ubuntu's; not rpm's) and the release in
`etc/os-release`, and matches each package and version against OSV's
advisories for that release. It prints each package that has any, with its
version, the version that fixes it, how bad it is and the advisories, and
exits with 3 if it found any, 0 if none and 1 if it could not look; `--json`
prints the same as one line of JSON.

Nothing about the image leaves the machine. The command downloads OSV's
whole export for the distribution (Ubuntu's is about 1 GB), keeps it in
`~/.cache/hull/osv` (`/system/state/hull/osv` for root), and matches there.
A copy under a day old is used as it is, `--refresh` fetches a new one, and
with no network the older copy is used and the output says its date. `--kept`
downloads nothing and uses the copy there is, whatever its age. An image of
Fedora, Red Hat, SUSE or Amazon Linux is refused by name, since its packages are
kept in a database the check does not read.

### A container as a service

A container that runs for as long as the machine does is a Spark service,
with the same file, permissions and commands as any other (see
[Running services](services.md)), and it starts at boot with no one signed
in. A service file with a `[container]` table (service_version 3) runs
Podman for it:

```toml
service_version = 3
description = "Website"
account = "web"

[container]
image = "docker.io/library/nginx:1.29.3"
publish = ["8080:80"]
volumes = ["/shared/www:/usr/share/nginx/html:ro"]
environment = { NGINX_PORT = "80" }

[permissions]
network.listen = [8080]
files.read = ["/shared/www"]
network.outbound = true
```

Install Podman for everyone, as an administrator, then write the file as
`/system/settings/spark/services/web.toml` (`elevate service new web`
starts one, and `elevate service edit web` changes it), check it and start
it:

```
$ elevate bundle install --for-everyone io.podman.podman
$ elevate service check web
$ elevate service web start
$ elevate service web enable
```

`service check` refuses a file whose image is a short name (a service names
its image in full, since a short name can ask a question and no service can
answer one) or names neither a tag nor a digest, whose `publish` port
`network.listen` does not name, or whose volume's source is not itself a
place of `files` (a folder below a place is refused, since Hull follows
links in a mount's source: name the folder itself), each with the setting,
the value and what to change. A container service cannot run with your
access or name `secrets` either (service.toml(5) says why and what to do
instead), and the places `files` names may not lie within the places the
container's view holds, or hold one. `network.outbound` lets the service
pull its image and the container connect out; with `pull = "never"` it
runs an image that is on the machine already. `service web status` shows
the Podman command line it runs, the container is named `service-web`, and
its output is the service's log (`service web logs`).

Spark opens each volume's folder anew at every start and follows no link on
the way to it, so a folder that was swapped for a link keeps the service from
starting, and `service web status` names it. With `asker = "alice"` in
`[container]`, which `service add` writes, the way also goes only through
folders that are root's or alice's and that nobody else may write.

Podman runs as the service's account, rootless, and keeps its images in the
service's own state folder, `/system/state/services/web`, and what goes at
shutdown in a live folder of its own,
`/system/live/services/web/containers/web` (for a service with no account,
`/system/live/containers/services/web`). An image for a service with no
account is loaded as root, with the options of its `Runs` line before
`load` (spark(8)), and the same options before `ps` list its container,
which a plain `podman ps` does not show (`STATE` and `LIVE` are the folders
of the `Runs` line):

```
$ elevate podman --root STATE/storage --runroot LIVE/storage --tmpdir LIVE/libpod ps
```

`service web stop` gives the container the service's `stop.timeout`, and
Spark waits ten seconds more for Podman to take a container that has ended
off its network and remove it. A container that ignores its signal is ended
with the service after the whole wait, and the next start removes what
remained. service.toml(5) has every setting of `[container]`, and spark(8)
says what the service's view holds.

To make such a file from one description of the container, and remove it
again, use `service add` and `service remove` (see [A container as a service
with service add](services.md#a-container-as-a-service-with-service-add)).

### What is left out

- **Pods.** A pod holds its containers' shared namespaces in a pause
  container, and Podman pulls `registry.k8s.io/pause:3.10` for it on the
  first use of a pod.
- **`podman machine`, `podman farm`,** which run virtual machines for other
  systems, are not built. **Restoring a pod** is refused by Podman itself.
- **SELinux and AppArmor labels, and GPUs.** Hull refuses the labels by
  name.
- **Signatures.** The signature policy works as Podman's does.
- **Images of rpm distributions in `hull image flaws`.**

<!-- guide: com.docker.compose -->

## Docker Compose

Docker Compose reads a compose file and brings up the containers, networks
and volumes it names. On Dukovo it runs through Podman: `podman compose` and
`docker compose` run the `docker-compose` command against Podman's API, so
the containers are Podman's, as your user. Install it beside Podman:

```
$ bundle install com.docker.compose
```

The first time `docker-compose` runs, Dukovo asks whether it may run with
your access, as for Podman. Run `docker-compose --version` once and answer
it, then bring up an application, with a `compose.yaml` such as:

```yaml
services:
  web:
    image: docker.io/library/nginx
    ports:
      - "8081:80"
    depends_on:
      - db
  db:
    image: docker.io/library/postgres:alpine
    environment:
      POSTGRES_PASSWORD: secret
    volumes:
      - dbdata:/var/lib/postgresql
volumes:
  dbdata: {}
```

```
$ podman compose up -d
$ podman compose ps
$ podman compose logs
$ podman compose down -v
```

`docker compose` does the same. The containers of the project are on a
network of its own, where `web` finds `db` by name, and `web` is reached at
127.0.0.1:8081. `down -v` removes the containers and the volume.

Compose speaks the Docker API, which Podman answers on a socket from
`podman system service`, and no service starts it at boot. `podman compose`
starts it, and so does a connection over SSH (see [Dev
Containers](#dev-containers)). `podman compose` does it so: if the socket, `$XDG_RUNTIME_DIR/podman/podman.sock`
(`/system/live/podman/podman-alice.sock` for root when alice asks with
`elevate`), refuses a connection, it
starts `podman system service --time 120` on it in the background, with its
output in `service.log` beside the socket, and waits up to 10 seconds. The
service ends after two minutes with no request, so the next `compose` after
a short pause finds it still there. A `DOCKER_HOST` you set is left as it
is. Podman says on its standard error that it runs an external compose
provider; `PODMAN_COMPOSE_WARNING_LOGS=false` silences that.

A `build:` section goes to Podman's builder, so its `RUN` steps run as in
[Building an image](#building-an-image). `docker-compose watch` does not
work: Compose watches files with fsnotify, which has no backend for Radix
(ADR 0644).

## Containers in the web console

The web console's **Containers** page shows your containers, the machine's and
the services' in one list, and does there what the `containers` command does:
it starts and stops them, runs new ones, shows their logs and figures, opens a
shell in one, saves and restores checkpoints, and works on images, networks,
volumes and secrets. Each button shows the command it runs. Your own
containers need no unlock; the machine's need an administrator with the console
unlocked. The console cannot ask you to let Podman run with your access, so do
that once at the machine's own console (CTR-102 says how). See
[Containers](web-console.md#containers) in the web console's chapter.

## Containers from the command line

The `containers` command is one command for every container on the machine
that you may reach: your own, the machine's and the services'. It is for a
terminal and for scripts, and it is what [the web
console](#containers-in-the-web-console) runs. It runs
Podman for you, so Podman must be installed for everyone (CTR-101) and
allowed to run with your access (CTR-102).

```
$ containers list
$ containers stop web
$ containers logs web --lines 50
$ elevate containers list
$ elevate containers --service web list
```

The first line lists your own containers; `elevate` lists the machine's, which
are root's, and `--service NAME` lists the container service NAME's, which
you can only read: change a service with `service`. Other people's containers
are not reached.

A change says whether it changed anything, so a script can act on it. With
`--json`, `stop` on a stopped container prints `{"changed": false}`, and
every read prints JSON. In Ansible, take `changed_when` from it:

```yaml
- ansible.builtin.command: containers stop web --json
  register: stop
  changed_when: (stop.stdout | from_json).changed
```

`containers run` makes a container from one JSON description of the image,
ports, folders, environment and network:

```
$ containers run --spec '{"image":"docker.io/library/nginx:1.29.3","name":"web","ports":[{"host":8080,"container":80,"protocol":"tcp"}]}'
```

It is stricter than `podman run`. An image is named in full (CTR-104). A
folder you give a container is a real folder, reached through no symbolic
link, and not a system folder, the top of `/users` or `/shared`, or another
person's (CTR-110). A secret's value is read from standard input, never from
the command line, and kept as a Podman secret.

`containers image prune` removes images that no container uses.
`containers volume prune` removes every volume that no container uses, named
ones too, with what is in them.

`containers checkpoint web --to-file` saves a running container's state to
`~/checkpoints` (`/shared/checkpoints` for root), and `containers restore
--from-file` starts it again, also on another machine. The file holds the
container's memory, with any passwords in it, so only you can read it. A file
that asks for more than `containers run` would give you is refused (CTR-111).
A container with secrets needs the same secrets to be there still, so it is
restored on the machine it came from.

A root container that you make with `elevate`, with `containers` or `podman`,
has its folders checked by Hull each time it starts: every part of each path
belongs to root or to you and is writable by no one else, with no symbolic
link. In a folder of yours such a container reads what everyone may read and
writes only what everyone may write: give it a folder of root's in `/shared`
for data it keeps. containers(1) has every command.

## Devboxes

A devbox is a container for development work: an Ubuntu, Fedora, Arch, Debian
or Alpine system with your own home folder in it. You install its packages
with its own package manager, and build and run your code there, without
installing anything into Dukovo.

```
$ devbox create work --image ubuntu
$ devbox enter work
alice@work:~$ sudo apt-get update
alice@work:~$ sudo apt-get install gcc
alice@work:~$ gcc hello.c -o hello
```

The first start takes a while, as it pulls the image and sets it up. Inside,
you have your own name and user id, your home folder at the same path, and a
`sudo` that asks no password, where the image lets it be installed. A file you
make there is yours outside, with the mode you made it with. `devbox run work
-- make` runs one command, `devbox list` shows what you have, `devbox stop`
stops one and `devbox remove` takes it away; your home folder is never
touched.

A Fedora devbox has the programs of its image, but `dnf` and `rpm` do not work
in a container yet: they end with "disk I/O error", as their package database
needs memory that programs share through a file. The same holds for the
containers of Red Hat's systems. Take another image where you need more
packages.

A devbox shares the machine's network and your home folder, so it reaches
what your own terminal reaches. It keeps the distribution's programs apart
from Dukovo's; it is not a place for code you do not trust. It cannot be
checkpointed. In the web console, a devbox has a **Devbox** mark on the
Containers page, and **Open in Terminal** opens a shell in it. devbox(1) has the
images' full names.

## Dev Containers

VS Code's Dev Containers extension, `@devcontainers/cli`, `docker -H ssh://`
and `podman --url ssh://` reach Dukovo's containers over SSH. Turn on SSH (see
[SSH](ssh.md)), install Podman for everyone and allow it at the machine's own
console (CTR-102 says how), then, on your own computer, point VS Code at the
machine in its settings:

```json
{ "docker.host": "ssh://alice@duke-nas" }
```

The `docker` command on Dukovo is Podman, and the Docker API starts when a
connection asks for it and ends after two minutes with no request. The
containers are yours, in your own store.

The command line of Dev Containers, `@devcontainers/cli`, does not run on
Dukovo itself: Node.js runs there as a Linux program, in a view that holds no
Podman.

A dev container that needs Docker inside Docker, or privileged features, does
not work.

## Hull

Hull is what Podman drives. It takes the command line of runc, the usual
OCI runtime, so a tool that can be told which runtime to use can be told
`hull`; Podman is told it by the bundle's settings. This part is about Hull
itself: what it makes of a container, and the commands you can run
without Podman.

Hull is the command `hull`, and beside it `hull-monitor`, which Podman
starts in place of conmon to watch each container, keep its log and answer
its attach socket, and `hull-network` and `hull-dns`, which Podman starts in
place of netavark and aardvark-dns to give a container its network and the
names of its neighbors. You do not run those three yourself. The manual
pages are hull(1), hull-monitor(8), hull-network(8) and hull-dns(8), and
radix-containers(7) is for programmers.

Hull's commands are runc's:

```
hull create [--bundle DIR] [--pid-file FILE] [--console-socket SOCK] ID
hull start ID
hull state ID
hull kill [--all] ID [SIGNAL]
hull delete [--force] ID
hull exec [--process FILE | ARGS...] [--detach] [--tty] ID
hull run [create's options] ID
hull list [--format table|json] [--quiet]
hull pause ID
hull resume ID
hull ps [--format table|json|figures] ID
hull update [--resources FILE | --memory N --pids-limit N ...] ID
hull events --stats ID
hull features
hull spec [--rootless] [--bundle DIR]
hull checkpoint [--image-path DIR] [--leave-running] [...] ID
hull restore [--image-path DIR] [--bundle DIR] [--detach] [...] ID
hull image unpack LAYOUT[:TAG] DIR
hull image flaws IMAGE|FOLDER
hull layer create|apply|remove ...
```

and `hull network`, Hull's own, for the networks of containers (see [A
container's network](#a-containers-network)). `hull layer` is what Podman's
storage driver runs to keep an image's layers, and `hull events --stats`
gives Podman a container's statistics; `hull image flaws` is described under
[Known flaws in an image](#known-flaws-in-an-image).

A container lives in a *bundle*: a folder with a `config.json` that says
what to run and how, and a root folder that holds its files. `hull spec`
writes a `config.json` to start from, the one runc writes for a person
without root.

## Unpacking an image

An image is a stack of layers. `hull image unpack` reads an image in the
OCI layout, a folder with an `index.json` and a `blobs` folder, and makes
one folder for each layer:

```
$ hull image unpack ./busybox:latest /users/alice/containers
```

The word after the colon is the image's tag; leave it out when the layout
has only one image. Each layer becomes a read-only folder in `layers` named
by its chain id, a snapshot of the layer below it with the layer's files
unpacked on top. A second image that starts with the same layers shares
their folders and unpacks only what differs. A container then gets a
writable snapshot of the top layer in `containers`, which is what its
`config.json` names as its `root.path`.

This needs the folder to be on Btrfs, which your home is by default. On
another filesystem Hull says so and stops.

The files in a layer keep their owner and mode in a record, not in the
file: every file really belongs to you, so you can unpack and delete an
image without root, and the container still sees root, `www-data` and the
other owners the image gave its files (see below). Hull checks every
digest and size in the layout, refuses a layer whose files would reach
outside its folder, and removes a layer that fails halfway, so that the
next run starts it again.

Hull has no command to list images or remove one. Podman keeps its images
through `hull layer`, which makes a layer's subvolume (`create`, empty or as
a snapshot of its parent), unpacks a tar into it with the same rules
(`apply`) and takes it away (`remove`).

## Running one

`hull run` makes the container, starts it, and ends when the container
does. `create` and `start` do the two steps apart, so that you can look at
the container between them with `hull state`. `hull exec` runs another
program in a running container, `hull kill` sends it a signal and `hull
delete` removes it. The container's name is the ID you give.

Hull refuses a `config.json` that asks for something it cannot do, by
name, in a line that starts `config.json:` and names the field, rather than
starting the container with less than the file asked for. A field it can
only take and ignore, such as the root's mount propagation, is accepted and
noted in Hull's log. `hull features` lists what Hull accepts.

## What a container sees

- **Process 1 and numbers of its own.** The container's first program is
  process 1, and the processes in it are numbered from 1. It sees only its
  own processes. When process 1 ends, so does everything else in the
  container.
- **Root and the other users.** The user and group maps in the
  `config.json` give the container its ids. Its files show the owners
  and modes the image gave them, and root in the container may change
  them, but nothing in the container can read or change what you could not.
- **A host name of its own,** which its programs may change, and System V
  shared memory and semaphores of their own.
- **Its own mounts.** A root folder, `/proc` and `/sys` that show the
  container's processes and limits, memory filesystems,
  pseudo-terminals, and the devices every container has (`null`, `zero`,
  `full`, `random`, `urandom`, `tty` and `ptmx`) and any more that its file
  lists, plus the files and folders it was given.
- **Its own limits.** `/sys/fs/cgroup` shows the container's memory,
  threads, CPU and disk limits as Linux's version 2 control group
  files do, and `/proc/self/ns` links tell its spaces from the machine's.
  They are read-only: limits change from outside, with `hull update`.
- **Its own seccomp profile.** A `linux.seccomp` object in the
  `config.json` is compiled to the filter the Linux layer takes and is in
  force before the container's first instruction. Podman's default profile
  works.
- **A network of its own, or yours.** A container whose file has a network
  namespace with no path, as `hull spec --rootless` writes it, has a
  loopback and ports of its own and an address on a network it shares with
  the other containers on it (see
  [A container's network](#a-containers-network)). One with no network
  namespace in its file shares your network.
- **Namespaces it makes itself.** A program in a container may make user,
  mount, host name, System V, process number, control group and network
  namespaces with `unshare`, join them with `setns`, and change its own
  mounts with `mount`, `umount2`, `pivot_root` and `chroot`, as on Linux,
  within what its capabilities in the container allow (see
  [Containers in a container](#containers-in-a-container)).

## A container's network

A container with a network namespace in its `config.json` and no `path` on
it, which is what `hull spec --rootless` writes, gets a *network space*: a
network of its own that the kernel makes for it. It has:

- a loopback, `lo`, with 127.0.0.1 and ::1, that no other container and
  not the machine shares, and ports of its own, so that two containers
  each listen on port 80;
- an address on a *network*, a small network of yours that the containers on
  it share, as `eth0`. The network called `default` is 10.88.0.0/16 and
  fd00:88::/64, its gateway is the first address of each (10.88.0.1), and a
  container takes the next free one (10.88.0.2, then 10.88.0.3). Containers
  on one network reach one another by those addresses, directly and not
  through the machine's cards or its firewall;
- the machine, at the gateway (see below), and the rest of the network
  through the machine, as your own programs reach it.

A network is yours alone: another person's containers cannot reach yours,
and cannot open a network of the same name, which is theirs. A network's
addresses are free again when its last container goes.

`hull network create` makes another network, with prefixes of its own if
you give them, and `hull network list` shows them:

```
$ hull network create --subnet 10.89.0.0/24 lab
$ hull network list
NAME        SUBNET         SUBNET6
default     10.88.0.0/16   fd00:88::/64
lab         10.89.0.0/24   fd00:88::/64
```

A container joins the network that the annotation
`org.dukovo.hull.network` in its `config.json` names, and `default` if
there is none:

```json
"annotations": {
	"org.dukovo.hull.network": "lab"
}
```

The value `none` makes the container's space with its loopback alone, on no
network until `hull network connect` puts it on one. Podman asks for that,
and then joins the container to its own network, so `none` is no name a
network may have.

`hull state` says where a container is, in a `network` object with the
network's name and the container's IPv4 and IPv6 addresses, and `hull
network inspect lab` lists the containers on a network with theirs.
`hull network connect lab web` puts a container on a network, as
`hull network disconnect lab web` takes it off, and
`hull network connect --ip 10.89.0.10 lab web` picks the address. A
container is on one network at a time: connect it to another after
disconnecting it from the one it is on. `hull network remove lab` removes a
network no container is on.

The program in the container sees it as it would on Linux: `ip addr`
lists `lo` and `eth0` with the addresses above, `/proc/net/tcp` lists its
own sockets and no other's, and `/proc/self/ns/net` names a network space
that differs from the machine's and from every other container's.

A container's `linux.sysctl` may set `net.ipv4.ip_forward`,
`net.ipv4.ip_local_port_range`, `net.ipv4.ip_unprivileged_port_start` and
`net.ipv4.ping_group_range` for its own network, whose files in
`/proc/sys/net/ipv4` the container's root may write too. Hull refuses any
other key by name.

### Publishing a port

A container's port is reached from outside by *publishing* it: the
machine's port takes what comes to it and gives it to the container's, and
the program in the container sees the address of whoever connected, not the
machine's. In the bundle, in the annotation `org.dukovo.hull.ports`, a
comma-separated list of `HOST:CONTAINER`, with `/udp` for UDP and TCP
otherwise:

```json
"annotations": {
	"org.dukovo.hull.ports": "8080:80,8053:53/udp"
}
```

or for a container that exists, with `hull network publish`, and `hull
network unpublish` to stop:

```
$ hull network publish web 8080:80
$ hull network unpublish web 8080
```

A publish made before the program listens takes effect when it does.
A program on the machine reaches the port at once, at 127.0.0.1:8080 or at
the machine's own address. Other machines do not: a published port is as
closed to them as any port your own programs listen on, until a firewall
rule allows it, and one command does:

```
$ elevate firewall allow tcp 8080
```

You may publish the ports your own programs may listen on: a port below
that range is refused. A container publishes at most 64 ports, and a port of
the machine goes to one container at a time.

### Reaching the machine

The gateway of a network is the machine. A container that connects to the
gateway's address, 10.88.0.1 on `default`, reaches:

- the machine's resolver, at port 53, TCP and UDP, so that a
  `nameserver 10.88.0.1` in the container's `resolv.conf` finds names as
  the machine does;
- any other port on the machine's own address, the first card's: a service
  that listens on every address or on that card answers, and one that
  listens on 127.0.0.1 alone does not (the connection is refused).

Everything else that is not on the network goes out through the machine's
own interface, with its address, routes and firewall rules: a server on the
machine's network sees the machine's address as the peer, and the container
sees its own address in `getsockname`. Nothing is copied on the way, so a
container's connection is one connection, as your own program's would be.
A container has no multicast and no broadcast.

### Containers in a container

A program in a container may make namespaces of its own, as it could on
Linux. `unshare -r` makes a user namespace in which it is root with every
capability, and in it `unshare -m`, `-n`, `-p`, `-i`, `-u` and `-C` make
mount, network, process number, System V, host name and control group
namespaces; without a user namespace, they need CAP_SYS_ADMIN in the
container's own, which a container's usual capabilities leave out. A nested
sandbox such as

```
$ unshare -Urmnpf --mount-proc sh
```

has a process 1 of its own and sees only its own processes in `/proc`; a
loopback of its own, which is down until `ip link set lo up` brings it up,
and no other network; and a view of its own, in which it may `mount --bind`
a folder, mount a `tmpfs` (or `proc`, `sysfs` and `cgroup2`, which show the
container's own), `umount` them, and `pivot_root` or `chroot` into one,
without any change to the container's view. Its `/proc/self/ns/*` links
differ from the container's.

Nothing a container's program does this way reaches more than the
container has. A nested namespace is made below the container's own, and
joining one needs the capability over its owner, which a container's
program has only for its own namespaces and those below them. So `nsenter`
into another container's network space is refused (EPERM), and so is
joining a descriptor of another container's namespace that leaked into
this one. A place that the container's file masks or makes read-only stays
masked or read-only after any mount, bind or `unshare`: `umount` of it is
EINVAL, and a plain `mount --bind` of a folder with such a place beneath it
is too. Hull marks every mount it makes locked for this, as Linux marks the
mounts of a mount namespace copied into a user namespace.

### Joining a process's namespaces

A namespace in `linux.namespaces` may have a `path` of one of your
processes, `/proc/PID/ns/NAME` (`/proc/self/ns/NAME` for hull's own), for
the types `network` (`net`), `pid`, `user`, `uts`, `ipc` and `cgroup`. The
container is then in that process's namespace, as runc does it. A process of
yours that has a network of its own, and its number, are

```
$ unshare --user --net --fork sleep 600 &
$ echo $!
```

and `{"type": "network", "path": "/proc/PID/ns/net"}`, with that number for
`PID`, in `linux.namespaces` puts the container in its network. The network
is then the other process's, so the annotations `org.dukovo.hull.network`
and `org.dukovo.hull.ports` are refused for the container, and `hull
network connect`, `disconnect`, `publish` and `unpublish` refuse it ("the
container shares the network of process PID; change that one's"). The path
must be of a process of yours: another person's is refused. A `mount` path
is refused, with the reason that Hull builds the container's root in the
mount namespace it has and cannot do that inside another process's.

## Checkpoint and restore

A container can be saved to an image and made again: on the same machine,
after a restart, or on another Dukovo machine whose processor has the
features the image names. Its processes come back at the same numbers with
the same memory and open files, its listening sockets and (with
`--tcp-established`) its TCP connections, and its clocks carry on from
where they were stopped.

```
podman container checkpoint --export web.tar.gz web
podman container restore --import web.tar.gz
```

`podman container checkpoint` stops the container unless you give
`--leave-running`. `--pre-checkpoint` writes most of the memory ahead,
freezing the container only while it writes and then letting it run on,
and a later checkpoint `--with-previous` writes only the pages written
since, so that a move stops the container only for a short last dump.
`--tcp-established` and `--file-locks` carry the connections and file
locks the container holds; without them a container that holds either is
refused, with a message that names it. Podman takes no `--tcp-established`
with `--name`, as a container restored under a new name gets a new
address: a container you mean to import under another name must hold no
TCP connection when it is exported. Without Podman, `hull checkpoint`
and `hull restore` take most of runc's options; hull(1) lists which it
takes, which it takes and ignores, which it refuses, and the image's
layout.

An image holds the container's whole memory, so it is private to you
(mode 0700), and you should restore only images you trust. What is
refused (a debugged process, a process that holds a window or a device,
raw sockets, a process `podman exec` started, a System V shared memory
segment no process attaches, a shared mapping of a file that was removed or
renamed) is named in the message and listed in
hull(1). The files in `/dev/shm` and other `tmpfs` mounts are not carried:
a restore makes those filesystems empty, and a container with a file open
or mapped there does not restore. The addresses and routes a container's
programs added to its network are not carried: Podman makes the network
again. An administrator's `podman container restore --import` for root
refuses a container with `--device`: make it again there instead.

## Limits

A container runs in a resource domain below your own, so what it uses is
counted apart from your other programs (see radix-scheduling(7)). The
fields of `linux.resources` that Hull takes:

| `config.json` | Limit |
| --- | --- |
| `memory.limit` | the most memory the container may use; a process that passes it is ended by the out-of-memory policy; linuxd, which serves them, may go on up to 16 MiB past it |
| `pids.limit` | the most threads of the container's programs; linuxd's own threads, which serve them, are not counted |
| `cpu.shares` | the container's CPU weight against other domains, which only matters while the CPUs are busy |
| `cpu.quota`, `cpu.period`, `cpu.burst` | the most CPU time the container may use in each period, on all CPUs together, and how much unused quota it keeps for later periods; real-time threads are not held to it |
| `cpu.idle` | 1 weighs the container as Linux's idle class is weighed, far below other work |
| `cpu.cpus`, `cpu.mems` | the CPUs the container's threads run on, and the memory nodes its programs' memory comes from; a CPU or node the machine does not have is refused |
| `blockIO.weight` and `throttle*` | the container's share of disks, and the bytes and requests a second it may read and write |

`hull update` changes them for a running container.

## What Hull leaves out

- **More than one network for a container, and rules between containers.**
  A container is on one network at a time, and the firewall's rules do not
  apply between the containers of a network.
- **Mount propagation and block devices.** A mount a container makes
  stays where it is made: `MS_SHARED` and `MS_SLAVE` are taken and do
  nothing, and a container cannot mount a disk or a filesystem but
  `tmpfs`, `proc`, `sysfs` and `cgroup2`.
- **`noexec`, `nosuid`, `nodev` and `nosymfollow` on a mount.** They are
  taken and do nothing, and `hull create` notes them in its log. To keep
  set-ID programs from gaining rights, run the container with
  `--security-opt no-new-privileges`.
- **A container without a `pid` namespace.** It is refused, as its
  processes are numbered in a space of their own. Joining another process's
  `mount` namespace by its path is refused too.
- **Real-time CPU budgets and some other limits.**
  `linux.resources.cpu.realtimeRuntime` and `realtimePeriod` are refused by
  name; so are huge page limits, a limit that turns the out-of-memory killer
  off, RDMA, network classes and priorities, and `linux.resources.unified`.
- **A time namespace.** Only a restore moves a container's clocks.
  **SELinux and AppArmor labels,** which Dukovo has no counterpart of.
- **Lazy pages and page servers,** `--ext-unix-sk`, `--shell-job`,
  `--tcp-close` and the other checkpoint and restore options hull(1)
  lists as refused.
- **Logs in the journal.** `hull-monitor` keeps a container's log in a
  file; the `journald` driver is refused until Dukovo has a journal for it.
- **Linux bundles with services.** A bundle of Linux programs may not
  have a service: its manifest is refused.
- **Some of the OCI runtime-tools' tests.** Hull is checked against the
  Open Container Initiative's own validation tests of a runtime. 26 of the
  58 run and must pass. 32 wait, each for a reason in
  `tools/xtask/src/test/containers-validation.txt`: huge pages (two), device rules and `net_cls`, which Dukovo has no
  counterpart of (four), the two tests of joining a namespace by its path
  that remain (one makes `unshare` calls without a user namespace, which
  Linux allows only to root, and waits for a run as root; the other removes
  the pid and user namespaces too), AppArmor and SELinux labels
  (two), the root's propagation, which Hull takes and ignores (one),
  Linux's control group files of the machine itself, which the tests read
  in `/proc` and `/sys` and a Linux program outside `linux run` does not
  have (ten), device nodes,
  which only root may make (three), and tests that cannot pass as they
  are written or that hold an older version of the runtime specification
  (eight). The list also names the skips that a test may say and still
  pass: the checks runtimetest skips with any runtime (a setting the
  configuration leaves out, a default device's mode and owner, and
  seccomp rules other than the one it checks).

See radix-containers(7) for how the kernel makes each part, and
[Linux programs](linux-programs.md) for the layer the container's programs
run on.

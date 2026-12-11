# 🧊 ISOlate

**Get in the ISO.**

ISOlate is a Cubic remake that isn't stuck on Ubuntu. Open a distro ISO, chroot
straight into its root filesystem, change whatever you want, then get a new
bootable ISO out.

Or skip the ISO entirely and **build a distro from the void** 🕳️: start from an
empty folder, a recipe + script fills it, and ISOlate builds its very first
ISO (BIOS + UEFI, CD + USB).

## 🖥️ GUI

`isolate-gui` is a GTK4 + libadwaita app that walks you through it Cubic-style:
**Open an ISO** or **Build from the void** → a real terminal inside your
system → **Build ISO** → **Test it in a VM**.

![ISOlate GUI home](docs/gui-home.png)
![Chroot terminal inside a from-the-void Ubuntu 26.04](docs/gui-chroot.png)

It runs as you. The root steps run the `isolate` CLI through `pkexec` (you get
a password popup once, the polkit policy keeps you authorized for a few
minutes), falling back to `sudo`/`doas` inside the built-in terminal.

## Install

### 🛠️ make (any distro)

```sh
make                 # CLI + GUI
sudo make install    # to /usr/local (PREFIX=/usr to change)
sudo make uninstall
```

`make cli` / `sudo make install-cli` for just the CLI. The GUI needs GTK4,
libadwaita (1.4+) and VTE for GTK4 dev packages:

- Debian/Ubuntu: `libgtk-4-dev libadwaita-1-dev libvte-2.91-gtk4-dev`
- Arch: `gtk4 libadwaita vte4`
- Fedora: `gtk4-devel libadwaita-devel vte291-gtk4-devel`

### ❄️ Nix / NixOS

Try it without installing:

```sh
nix run github:clrealy/ISOlate -- distros     # CLI
nix run github:clrealy/ISOlate#gui            # GUI
```

Install to your profile, then run it with sudo:

```sh
nix profile install github:clrealy/ISOlate
sudo ~/.nix-profile/bin/isolate open distro.iso ./work
```

(This repo uses SHA-256 git, which Nix's git library can't open yet, so
inside a clone use `nix build 'path:.'` instead of `nix build .`)

Or put it in your NixOS config. Add the input to your system `flake.nix`:

```nix
inputs.isolate.url = "github:clrealy/ISOlate";
```

then in your config:

```nix
environment.systemPackages = [
  inputs.isolate.packages.${pkgs.system}.default      # CLI
  inputs.isolate.packages.${pkgs.system}.isolate-gui  # GUI (+ polkit policy)
];
security.polkit.enable = true;  # KDE/GNOME already turn this on
```

All the tools ISOlate needs (xorriso, squashfs-tools, e2fsprogs...) are baked
into the package, so `sudo isolate` just works.

Hacking on it: `nix develop`

### 🐧 Other distros

Install `cargo`, `xorriso`, `squashfs-tools`, `e2fsprogs`. For building
from the void also: GRUB with BIOS + UEFI files (Debian/Ubuntu:
`grub-pc-bin grub-efi-amd64-bin`), `mtools`, `dosfstools`, `curl`, `zstd`,
plus the bootstrapper for your base (`debootstrap`, `dnf`, `zypper`). Then:

```sh
cargo build --release
sudo install -m755 target/release/isolate /usr/local/bin/
```

## From the void 🕳️

```sh
isolate init --base ubuntu myos              # starter recipe + build.sh + overlay/
# edit myos/isolate.toml and myos/build.sh
sudo isolate new myos/isolate.toml ./work    # builds the system from nothing
sudo isolate chroot ./work                   # tweak it like any other ISO
sudo isolate build ./work myos.iso           # its first ISO
```

`isolate.toml`:

```toml
name = "QuackOS"
label = "QUACKOS"          # ISO volume label: max 32 chars, no spaces
base = "ubuntu"            # ubuntu | debian | arch | fedora | opensuse | freebsd | empty
release = "resolute"
packages = ["sudo", "nano", "network-manager"]
files = "overlay"          # copied over / of your system
script = "build.sh"        # runs inside your system (chroot)
cmdline = "quiet splash"   # extra kernel args
compression = "zstd"
```

| base | how it's bootstrapped | needs on the host | tested |
|---|---|---|---|
| ubuntu | debootstrap | debootstrap | ✅ 26.04 booted (BIOS CD + UEFI USB) |
| debian | debootstrap + live-boot | debootstrap | ✅ trixie built + booted |
| arch | official bootstrap tarball (sha256 checked) | curl, zstd | ✅ built + booted |
| fedora | host dnf, Fedora's signing keys | dnf / dnf5 | written, not tested yet |
| opensuse | host zypper | zypper | written, not tested yet |
| freebsd | base.txz + kernel.txz (MANIFEST sha256 checked) | curl, xz | ✅ 15.1 booted to login |
| empty | nothing. LFS style, your script does it all | | |

For `freebsd` and `empty`, `build.sh` runs on the **host** with `$ROOTFS`
pointing at your system (FreeBSD binaries can't run on Linux, and the void
has no shell yet).

## Usage (from an ISO)

```sh
isolate detect distro.iso              # what distro is this? (no root needed)
sudo isolate open distro.iso ./work    # extract ISO + unpack rootfs
sudo isolate chroot ./work             # get in the ISO 😤
sudo isolate chroot ./work -c "apt install -y fastfetch"   # or one-shot
sudo isolate build ./work custom.iso   # repack + rebuild
isolate distros                        # support table
isolate doctor                         # what's installed, what's missing
```

Layered Ubuntu ISOs: `--layer <name>` on `open` picks which layer you edit
(default `minimal.standard`).

Needs: `xorriso`, `squashfs-tools`, `e2fsprogs`, root.
Optional: `isomd5sum` (Fedora media check), `checkmedia` (SUSE media check).

## Support

| Distro | Live (chroot) | Installer (edit tree) | Notes |
|---|---|---|---|
| Ubuntu classic | ✅ | | `casper/filesystem.squashfs` |
| Ubuntu layered (23.10+) | ✅ | | overlay-mounted layer stack |
| Debian Live | ✅ | | |
| Arch | ✅ | | experimental |
| Fedora | ✅ | ✅ netinst/DVD | lorax or KIWI built; nested `rootfs.img` or flat |
| openSUSE | ✅ live + Agama | ✅ DVD/NET | |
| SLES | ✅ | ✅ | registration leak guard |
| FreeBSD | ✏️ edit from host | | no chroot on Linux, binaries can't run |

**Tested so far:** fake ISOs shaped like each distro in a sandbox, plus the
from-the-void builds in the table below. Not real hardware yet. Boot-test your
output in a VM 🙏

## How it works

1. `xorriso` extracts the ISO.
2. The distro module says how the rootfs is stored (`Layout`):
   - **Flat:** one squashfs = whole rootfs
   - **Layered:** Ubuntu's stacked layers. Lower layers become overlayfs
     lowerdirs and the layer you edit IS the upperdir, so the kernel writes
     proper whiteouts (deleted files) straight into it.
   - **LiveOS:** `LiveOS/squashfs.img`, either the rootfs itself or an ext4
     `rootfs.img` inside it, which gets loop mounted and grown by 4G (sparse)
     so you have room to install stuff.
   - **Installer:** no rootfs, just edit `work/iso/`.
3. `chroot` with `/dev /proc /sys /run` bind mounted and a working
   `resolv.conf`. Everything unmounts itself when you leave.
4. On build, distro hooks fix everything up: new kernel + initrd copied out,
   package manifests, size files, `install-sources.yaml`, SELinux relabel,
   checksums, Arch's sha512. Stale `.gpg`/`.sig` signatures get removed.
5. Repack with the original compression, then build a **fresh** ISO using the
   original's exact boot arguments (`xorriso -report_el_torito as_mkisofs`) +
   volume label. Boot works like the original and deleted files stay deleted.

## Gotchas

- **Layered Ubuntu:** the layer stack above yours (e.g. `.live`) still sits
  on top in the live session and can shadow your changes there. The installed
  system gets them for real.
- **Fedora/SUSE new kernel:** needs the live dracut module in the chroot
  (`dracut-live` / `dracut-kiwi-live`). ISOlate tells you if it's missing.
- **SLES:** `SUSEConnect -r <code>` to install stuff, then
  `SUSEConnect --cleanup` before building. ISOlate refuses to build while
  your credentials are in the image.
- **Arch:** `pacman-key --init && pacman-key --populate` first.

## Adding a distro

Make `src/distro/<name>.rs`, implement the `Distro` trait (usually just
`matches` + `layout` + a hook or two), add it to `all()` in
`src/distro/mod.rs`.

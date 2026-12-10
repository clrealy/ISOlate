{
  description = "ISOlate — get in the ISO. A distro-agnostic Cubic remake.";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forAll = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});

      # Everything ISOlate shells out to. Baked into the wrapper's PATH so
      # `sudo isolate` works even though sudo drops your user PATH on NixOS.
      runtimeDeps = pkgs: with pkgs; [
        xorriso
        squashfsTools
        e2fsprogs
        isomd5sum
        util-linux # mount, umount
        coreutils # chroot, du, md5sum...
        findutils
        bash # sh -c for checksums + ISO rebuild
        # from the void 🕳️
        debootstrap # ubuntu / debian bases
        curl
        gnutar
        xz
        zstd
        mtools # EFI boot images
        dosfstools
        grub2
        dnf5 # fedora base
      ];

      # Nix ships BIOS and UEFI GRUB as separate packages, so point ISOlate
      # at both module dirs (it builds the boot images itself).
      grubEnv = pkgs: [
        "--set" "ISOLATE_GRUB_I386_PC" "${pkgs.grub2}/lib/grub/i386-pc"
        "--set" "ISOLATE_GRUB_X86_64_EFI" "${pkgs.grub2_efi}/lib/grub/x86_64-efi"
        "--set" "ISOLATE_GRUB_MKIMAGE" "${pkgs.grub2}/bin/grub-mkimage"
      ];
    in
    {
      packages = forAll (pkgs: rec {
        isolate = pkgs.rustPlatform.buildRustPackage {
          pname = "isolate";
          version = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).package.version;
          src = pkgs.lib.cleanSource self;
          cargoLock.lockFile = ./Cargo.lock;
          # just the CLI, so it doesn't drag GTK in
          cargoBuildFlags = [ "-p" "isolate" ];
          cargoTestFlags = [ "-p" "isolate" ];

          nativeBuildInputs = [ pkgs.makeWrapper ];
          postInstall = ''
            wrapProgram $out/bin/isolate \
              --prefix PATH : ${pkgs.lib.makeBinPath (runtimeDeps pkgs)} \
              ${pkgs.lib.escapeShellArgs (grubEnv pkgs)}
          '';

          meta = {
            description = "Get in the ISO: customize Linux + FreeBSD ISOs, or build one from the void";
            homepage = "https://github.com/clrealy/ISOlate";
            mainProgram = "isolate";
            platforms = pkgs.lib.platforms.linux;
          };
        };

        isolate-gui = pkgs.rustPlatform.buildRustPackage {
          pname = "isolate-gui";
          version = (builtins.fromTOML (builtins.readFile ./gui/Cargo.toml)).package.version;
          src = pkgs.lib.cleanSource self;
          cargoLock.lockFile = ./Cargo.lock;
          cargoBuildFlags = [ "-p" "isolate-gui" ];
          cargoTestFlags = [ "-p" "isolate-gui" ];

          nativeBuildInputs = with pkgs; [ pkg-config wrapGAppsHook4 ];
          buildInputs = with pkgs; [ gtk4 libadwaita vte-gtk4 ];

          postInstall = ''
            install -Dm644 gui/data/dev.clrealy.ISOlate.desktop \
              $out/share/applications/dev.clrealy.ISOlate.desktop
            install -Dm644 gui/data/icons/hicolor/scalable/apps/dev.clrealy.ISOlate.svg \
              $out/share/icons/hicolor/scalable/apps/dev.clrealy.ISOlate.svg
            # pkexec matches this exact path, so password is asked once, not every step
            install -d $out/share/polkit-1/actions
            sed 's|@ISOLATE_BIN@|${isolate}/bin/isolate|' gui/data/dev.clrealy.isolate.policy.in \
              > $out/share/polkit-1/actions/dev.clrealy.isolate.policy
          '';
          preFixup = ''
            gappsWrapperArgs+=(--set ISOLATE_BIN ${isolate}/bin/isolate)
          '';

          meta = {
            description = "ISOlate GUI: get in the ISO, but with buttons";
            homepage = "https://github.com/clrealy/ISOlate";
            mainProgram = "isolate-gui";
            platforms = pkgs.lib.platforms.linux;
          };
        };

        default = isolate;
      });

      apps = forAll (pkgs: {
        default = {
          type = "app";
          program = "${self.packages.${pkgs.system}.isolate}/bin/isolate";
        };
        gui = {
          type = "app";
          program = "${self.packages.${pkgs.system}.isolate-gui}/bin/isolate-gui";
        };
      });

      devShells = forAll (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [ cargo rustc rustfmt clippy rust-analyzer pkg-config gtk4 libadwaita vte-gtk4 ]
            ++ runtimeDeps pkgs;
        };
      });

      overlays.default = final: _prev: {
        isolate = self.packages.${final.system}.isolate;
      };
    };
}

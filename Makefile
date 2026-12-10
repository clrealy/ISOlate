# ISOlate 🧊
#
#   make                 build the CLI + GUI
#   sudo make install    install both (PREFIX=/usr/local by default)
#   make cli             just the CLI (no GTK needed)
#   sudo make install-cli
#   sudo make uninstall
#
# Packagers: DESTDIR and PREFIX work like you'd expect.
# GUI build needs: gtk4, libadwaita (>= 1.4), vte (gtk4 flavor) dev packages.

PREFIX     ?= /usr/local
BINDIR     ?= $(PREFIX)/bin
DATADIR    ?= $(PREFIX)/share
# polkit only reads /usr/share, even when everything else goes in /usr/local
POLKITDIR  ?= /usr/share/polkit-1/actions
CARGO      ?= cargo
CARGOFLAGS ?= --release --locked

APP_ID  = dev.clrealy.ISOlate
RELEASE = target/release

.PHONY: all cli gui install install-cli install-gui uninstall clean check

all: cli gui

cli:
	$(CARGO) build $(CARGOFLAGS) -p isolate

gui:
	$(CARGO) build $(CARGOFLAGS) -p isolate-gui

check:
	$(CARGO) clippy --workspace -- -D warnings

install: install-cli install-gui

install-cli:
	@test -f $(RELEASE)/isolate || { echo "run 'make' first (not as root) 🙏"; exit 1; }
	install -Dm755 $(RELEASE)/isolate $(DESTDIR)$(BINDIR)/isolate

install-gui: install-cli
	@test -f $(RELEASE)/isolate-gui || { echo "run 'make' first (not as root) 🙏"; exit 1; }
	install -Dm755 $(RELEASE)/isolate-gui $(DESTDIR)$(BINDIR)/isolate-gui
	install -Dm644 gui/data/$(APP_ID).desktop $(DESTDIR)$(DATADIR)/applications/$(APP_ID).desktop
	install -Dm644 gui/data/icons/hicolor/scalable/apps/$(APP_ID).svg \
		$(DESTDIR)$(DATADIR)/icons/hicolor/scalable/apps/$(APP_ID).svg
	install -d $(DESTDIR)$(POLKITDIR)
	sed 's|@ISOLATE_BIN@|$(BINDIR)/isolate|' gui/data/dev.clrealy.isolate.policy.in \
		> $(DESTDIR)$(POLKITDIR)/dev.clrealy.isolate.policy
	@# refresh caches on real installs only (packages do this in their hooks)
	@if [ -z "$(DESTDIR)" ]; then \
		command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t $(DATADIR)/icons/hicolor || true; \
		command -v update-desktop-database >/dev/null && update-desktop-database -q $(DATADIR)/applications || true; \
	fi
	@echo "✅ installed. find ISOlate in your app menu 🧊"

uninstall:
	rm -f $(DESTDIR)$(BINDIR)/isolate $(DESTDIR)$(BINDIR)/isolate-gui
	rm -f $(DESTDIR)$(DATADIR)/applications/$(APP_ID).desktop
	rm -f $(DESTDIR)$(DATADIR)/icons/hicolor/scalable/apps/$(APP_ID).svg
	rm -f $(DESTDIR)$(POLKITDIR)/dev.clrealy.isolate.policy

clean:
	$(CARGO) clean

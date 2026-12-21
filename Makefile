# Build and install wrapper around Cargo.
#   make && sudo make install                 PREFIX defaults to /usr/local
#   make install PREFIX=$HOME/.local          user install, no sudo
#   make uninstall PREFIX=...                 same PREFIX as the install
#   make check                                run the test suite
# Translations: scripts/translations.sh (see po/README.md)

PREFIX ?= /usr/local
BINDIR ?= $(PREFIX)/bin
DATADIR ?= $(PREFIX)/share
CARGO ?= cargo
CARGO_FLAGS ?=
TARGET ?= $(or $(CARGO_TARGET_DIR),target)

NAME = kiwi-calendar
APP_ID = io.github.kem_a.kiwicalendar
# Languages in LINGUAS that have a .po file
LANGS := $(filter $(shell sed 's/#.*//' po/LINGUAS),$(basename $(notdir $(wildcard po/*.po))))
MO = $(LANGS:%=$(TARGET)/share/locale/%/LC_MESSAGES/$(NAME).mo)
GEN = $(TARGET)/data
DESKTOP = $(GEN)/$(APP_ID).desktop
METAINFO = $(GEN)/$(APP_ID).metainfo.xml
SCHEMA = $(GEN)/$(APP_ID).gschema.xml
THIRD_PARTY = $(TARGET)/THIRD-PARTY-LICENSES.txt
ICONS := $(shell cd data/icons && find hicolor -type f)
SCHEMAS = $(DESTDIR)$(DATADIR)/glib-2.0/schemas
LICENSEDIR = $(DESTDIR)$(DATADIR)/licenses/$(NAME)

# The .mo files sit next to the binary's ../share/locale, so translations also work from
# the build tree; a build-tree run finds its GSettings schema on its own.
all: $(MO) $(DESKTOP) $(METAINFO) $(SCHEMA) $(THIRD_PARTY)
	KIWI_METAINFO=$(abspath $(METAINFO)) $(CARGO) build --release --locked $(CARGO_FLAGS)

$(TARGET)/share/locale/%/LC_MESSAGES/$(NAME).mo: po/%.po
	mkdir -p $(@D) && msgfmt -o $@ $<

$(DESKTOP): data/$(APP_ID).desktop.in.in $(wildcard po/*.po)
	mkdir -p $(@D)
	sed 's|@icon@|$(APP_ID)|' $< > $@.in
	msgfmt --desktop --template=$@.in -d po -o $@

# Translated, also embedded in the binary for the about dialog
$(METAINFO): src/appdata/$(APP_ID).metainfo.xml.in.in $(wildcard po/*.po)
	mkdir -p $(@D)
	sed 's|@appid@|$(APP_ID)|' $< > $@.in
	msgfmt --xml --template=$@.in -d po -o $@

$(SCHEMA): data/$(APP_ID).gschema.xml.in
	mkdir -p $(@D) && sed 's|@GETTEXT_PACKAGE@|$(NAME)|' $< > $@

# License files of the crates in the binary, shipped next to COPYING
$(THIRD_PARTY): Cargo.lock scripts/third-party-licenses.sh
	mkdir -p $(@D) && CARGO="$(CARGO)" bash scripts/third-party-licenses.sh $@

check:
	$(CARGO) test --locked $(CARGO_FLAGS) -- --test-threads=1

# Copies only, so `sudo make install` never runs cargo as root
install:
	install -Dm755 $(TARGET)/release/$(NAME) $(DESTDIR)$(BINDIR)/$(NAME)
	install -Dm644 $(DESKTOP) $(DESTDIR)$(DATADIR)/applications/$(APP_ID).desktop
	install -Dm644 $(METAINFO) $(DESTDIR)$(DATADIR)/metainfo/$(APP_ID).metainfo.xml
	install -Dm644 $(SCHEMA) $(SCHEMAS)/$(APP_ID).gschema.xml
	install -Dm644 data/$(APP_ID).enums.xml $(SCHEMAS)/$(APP_ID).enums.xml
	install -d $(DESTDIR)$(DATADIR)/dbus-1/services
	sed -e 's|@appid@|$(APP_ID)|' -e 's|@bindir@|$(BINDIR)|' data/$(APP_ID).service.in \
	  > $(DESTDIR)$(DATADIR)/dbus-1/services/$(APP_ID).service
	chmod 644 $(DESTDIR)$(DATADIR)/dbus-1/services/$(APP_ID).service
	for i in $(ICONS); do install -Dm644 data/icons/$$i $(DESTDIR)$(DATADIR)/icons/$$i; done
	for l in $(LANGS); do \
	  install -Dm644 $(TARGET)/share/locale/$$l/LC_MESSAGES/$(NAME).mo \
	    $(DESTDIR)$(DATADIR)/locale/$$l/LC_MESSAGES/$(NAME).mo; done
	install -Dm644 COPYING $(LICENSEDIR)/COPYING
	install -Dm644 $(THIRD_PARTY) $(LICENSEDIR)/THIRD-PARTY-LICENSES.txt
	install -Dm644 data/icons/ICONS-NOTICE.txt $(LICENSEDIR)/ICONS-NOTICE.txt
	[ -n "$(DESTDIR)" ] || glib-compile-schemas $(SCHEMAS)
	[ -n "$(DESTDIR)" ] || gtk-update-icon-cache -qtf $(DATADIR)/icons/hicolor || true

uninstall:
	rm -f $(DESTDIR)$(BINDIR)/$(NAME) \
	  $(DESTDIR)$(DATADIR)/applications/$(APP_ID).desktop \
	  $(DESTDIR)$(DATADIR)/metainfo/$(APP_ID).metainfo.xml \
	  $(SCHEMAS)/$(APP_ID).gschema.xml $(SCHEMAS)/$(APP_ID).enums.xml \
	  $(DESTDIR)$(DATADIR)/dbus-1/services/$(APP_ID).service \
	  $(ICONS:%=$(DESTDIR)$(DATADIR)/icons/%) \
	  $(LANGS:%=$(DESTDIR)$(DATADIR)/locale/%/LC_MESSAGES/$(NAME).mo) \
	  $(LICENSEDIR)/COPYING $(LICENSEDIR)/THIRD-PARTY-LICENSES.txt $(LICENSEDIR)/ICONS-NOTICE.txt
	-rmdir $(LICENSEDIR)
	[ -n "$(DESTDIR)" ] || glib-compile-schemas $(SCHEMAS)
	[ -n "$(DESTDIR)" ] || gtk-update-icon-cache -qtf $(DATADIR)/icons/hicolor || true

clean:
	$(CARGO) clean

.PHONY: all check install uninstall clean

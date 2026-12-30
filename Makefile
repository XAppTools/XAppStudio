ID := xapp-gui
ifeq ($(OS),Windows_NT)
OS := windows
ARCH ?= x86_64
else
ARCH = $(shell uname -m)
ifeq ($(shell uname -s),Linux)
OS := linux
endif
endif
PROFILE ?= debug
PREFIX ?= /usr/local
SUFFIX ?= $(OS)-$(ARCH)

APPIMAGE ?= 0
APPIMAGE_APPDIR ?= $(CURDIR)/target/AppDir-$(ARCH)

.PHONY: linux windows install clean

clean:
	@rm -rf ./dist

linux:
	@cargo build --locked --bins -p xapp-signer $(if $(filter debug,$(PROFILE)),,--profile $(PROFILE))
	@mkdir -p dist
	@cp LICENSE dist/LICENSE
	@cp target/$(PROFILE)/xapp-signer dist/xapp-signer-$(SUFFIX)
	@cp target/$(PROFILE)/xapp-gui dist/xapp-gui-$(SUFFIX)
ifeq ($(APPIMAGE),1)
	@mkdir -p target
	@wget https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-$(ARCH).AppImage -O target/linuxdeploy-$(ARCH).AppImage
	@chmod +x target/linuxdeploy-$(ARCH).AppImage
	@$(MAKE) install PREFIX="$(APPIMAGE_APPDIR)/usr"
	@install -Dm755 package/linux/AppRun target/AppRun
	@OUTPUT="dist/XApp-Signer-$(SUFFIX).AppImage" NO_STRIP=true \
		target/linuxdeploy-$(ARCH).AppImage --appimage-extract-and-run \
			--appdir "$(APPIMAGE_APPDIR)" \
			--executable target/$(PROFILE)/xapp-gui \
			--custom-apprun target/AppRun \
			--desktop-file package/linux/$(ID).desktop \
			--output appimage
endif

windows:
	@pwsh -NoProfile -File ./build.ps1

install:
ifeq ($(OS),linux)
	@install -Dm755 target/$(PROFILE)/xapp-signer "$(PREFIX)/bin/xapp-signer"
	@install -Dm755 target/$(PROFILE)/xapp-gui "$(PREFIX)/bin/xapp-gui"
	@install -Dm644 LICENSE "$(PREFIX)/share/xapp-signer/LICENSE"
	@install -Dm644 install.ps1 "$(PREFIX)/share/xapp-signer/install.ps1"
	@install -Dm644 package/linux/renewals.ps1 "$(PREFIX)/share/xapp-signer/package/linux/renewals.ps1"
	@install -Dm644 package/linux/$(ID).desktop "$(PREFIX)/share/applications/$(ID).desktop"
	@install -Dm644 package/linux/$(ID).png "$(PREFIX)/share/icons/hicolor/192x192/apps/$(ID).png"
endif

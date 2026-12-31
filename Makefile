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
APPIMAGE_APPDIR ?= $(CURDIR)/dist/target/AppDir-$(ARCH)

.PHONY: linux windows install clean

clean:
	@rm -f dist/linux/xapp-signer-* dist/linux/xapp-gui-* dist/linux/XApp-Signer-*.AppImage dist/linux/LICENSE
	@rm -f dist/windows/xapp-gui.exe dist/windows/xapp-signer.exe

linux:
	@cargo build --locked --bins -p xapp-signer $(if $(filter debug,$(PROFILE)),,--profile $(PROFILE))
	@mkdir -p "dist/linux"
	@cp LICENSE "dist/linux/LICENSE"
	@cp dist/target/$(PROFILE)/xapp-signer dist/linux/xapp-signer-$(SUFFIX)
	@cp dist/target/$(PROFILE)/xapp-gui dist/linux/xapp-gui-$(SUFFIX)
ifeq ($(APPIMAGE),1)
	@mkdir -p dist/target
	@wget https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-$(ARCH).AppImage -O dist/target/linuxdeploy-$(ARCH).AppImage
	@chmod +x dist/target/linuxdeploy-$(ARCH).AppImage
	@$(MAKE) install PREFIX="$(APPIMAGE_APPDIR)/usr"
	@install -Dm755 package/linux/AppRun dist/target/AppRun
	@OUTPUT="dist/linux/XApp-Signer-$(SUFFIX).AppImage" NO_STRIP=true \
		dist/target/linuxdeploy-$(ARCH).AppImage --appimage-extract-and-run \
			--appdir "$(APPIMAGE_APPDIR)" \
			--executable dist/target/$(PROFILE)/xapp-gui \
			--custom-apprun dist/target/AppRun \
			--desktop-file package/linux/$(ID).desktop \
			--output appimage
endif

windows:
	@pwsh -NoProfile -File ./build.ps1

install:
ifeq ($(OS),linux)
	@pwsh -NoProfile -File ./setup-assets.ps1
	@pwsh -NoProfile -File ./setup-xibtool.ps1
	@install -Dm755 dist/linux/toolchain/assetkit/xactool "$(PREFIX)/toolchain/assetkit/xactool"
	@install -Dm644 ../xactool/THIRD-PARTY.txt "$(PREFIX)/toolchain/assetkit/THIRD-PARTY.txt"
	@install -Dm755 dist/linux/toolchain/xibtool/xibtool "$(PREFIX)/toolchain/xibtool/xibtool"
	@install -Dm644 ../xibtool/LICENSE-Paron "$(PREFIX)/toolchain/xibtool/LICENSE-Paron"
	@install -Dm755 dist/target/$(PROFILE)/xapp-signer "$(PREFIX)/bin/xapp-signer"
	@install -Dm755 dist/target/$(PROFILE)/xapp-gui "$(PREFIX)/bin/xapp-gui"
	@install -Dm644 LICENSE "$(PREFIX)/share/xapp-signer/LICENSE"
	@install -Dm644 install.ps1 "$(PREFIX)/share/xapp-signer/install.ps1"
	@install -Dm644 package/linux/$(ID).desktop "$(PREFIX)/share/applications/$(ID).desktop"
	@install -Dm644 package/linux/$(ID).png "$(PREFIX)/share/icons/hicolor/192x192/apps/$(ID).png"
endif

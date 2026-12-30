# Contributing

XAppStudio supports Windows x64 and Linux hosts. Keep devices compatible with stock iOS.

## Rules

> [!WARNING]
> **Warning for AI Usage**
>
> Using AI to generate your pull request will result in your pull request automatically closed, and "vibecoded" contributions will lead to same results. Pull requests are also reviewed by an actual human and not an AI, so avoid wasting peoples time by actually following this rule.

- **No usage of any exploits of any kind**.
- **No contributions related to retrieving any signing certificates owned by companies**.
- **Modifying any hardcoded links should be discussed before changing**.
- **If you're planning on making a large contribution, please [make an issue](../../issues) beforehand**.
- **Your contributions should be licensed appropriately**.
- **Typo contributions are okay**, just make sure they are appropriate.
- **Code cleaning contributions are okay**.

## Contributing to XAppStudio

Run `pwsh -File ./components.ps1` from XAppStudio to prepare the sibling repositories. Edit each component in its own repository.

| Module | Description |
| --- | --- |
| `crates/gui` | Selection fields and scrolling menus. Cargo resolves Iced and its renderer from crates.io. |
| `crates/studio` | XAppStudio CLI, GUI and project builds. |
| `../xsigner` | Apple authentication, signing, provisioning and packages. |
| `../xstore` | Stores accounts and protects local secrets. |
| `../xdevice` | Handles device images and USB screen mirroring. |
| `../xsigner/toolchain/vendor/decompress` | Handles archive extraction with a modified version of `decompress`. |

### Building

Building is going to be a bit convoluted for each platform, each having their own unique specifications, but the best reference for building should be looking at how [GitHub actions](workflows/ci.yml) does it.

You need:
- [Rust](https://rustup.rs/).
- [CMake](https://cmake.org/download/) (and a c++ compiler).

```sh
# Building / testing GUI
cargo run -p xapp-signer --bin xapp-gui
# Building / testing CLI
cargo run -p xapp-signer --bin xapp-signer -- <args>
```

Extra requirements are shown below for building if you don't have these already, and trust me, it is convoluted.

#### Linux Requirements

```sh
# Ubuntu/Debian
sudo apt-get install libclang-dev pkg-config libpng-dev libjpeg-dev libgl1-mesa-dev libglu1-mesa-dev libxkbcommon-dev libexpat1-dev libtiff-dev

# Fedora/RHEL
sudo dnf install clang-devel pkg-config libpng-devel libjpeg-devel mesa-libGL-devel mesa-libGLU-devel libxkbcommon-devel expat-devel libtiff-devel
```

#### Windows Requirements

- [Visual Studio 2022 Build Tools](https://visualstudio.microsoft.com/downloads/#build-tools-for-visual-studio-2022).
- Windows 10/11 SDK.

### Contributing

- Make sure your contributions stay isolated in their own branch, and not `main`.
- When contributing don't be afraid of any reviewers requesting changes or judging how you wrote something, it's all to keep the project clean and tidy.

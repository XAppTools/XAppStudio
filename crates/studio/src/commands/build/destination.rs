use super::BuildArgs;
use anyhow::{Context, Result, bail, ensure};
use goblin::mach::{cputype, load_command};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Destination {
    Device,
    ArmSimulator,
    IntelSimulator,
    ArmMac,
    IntelMac,
}

impl BuildArgs {
    pub fn is_macos(&self) -> bool {
        self.triple
            .as_deref()
            .is_some_and(|triple| triple.contains("-apple-macos"))
    }
    pub(super) fn architecture_requests(&self) -> Vec<Self> {
        if let Some(suffix) = self
            .triple
            .as_deref()
            .and_then(|s| s.strip_prefix("universal-apple-macos"))
        {
            ["arm64", "x86_64"]
                .into_iter()
                .map(|arch| {
                    let mut request = self.clone();
                    request.triple = Some(format!("{arch}-apple-macos{suffix}"));
                    request
                })
                .collect()
        } else {
            vec![self.clone()]
        }
    }
    /// Non-device targets must export an application instead of a signed IPA.
    pub fn requires_app_output(&self) -> bool {
        self.is_macos()
            || self
                .destination()
                .is_ok_and(|(d, _)| d != Destination::Device)
    }

    pub(super) fn destination(&self) -> Result<(Destination, Option<&str>)> {
        let Some(triple) = self.triple.as_deref() else {
            ensure!(
                self.macos_version.is_none(),
                "--macos-version requires a macOS target triple"
            );
            return Ok((Destination::Device, self.ios_version.as_deref()));
        };
        if let Some((arch, os)) = triple.split_once("-apple-macos") {
            ensure!(
                self.ios_version.is_none(),
                "Do not use --ios-version for a macOS build"
            );
            let destination = match arch {
                "arm64" | "universal" => Destination::ArmMac,
                "x86_64" => Destination::IntelMac,
                _ => bail!("Use arm64 or x86_64 for macOS"),
            };
            let version = os.strip_prefix('x').unwrap_or(os);
            if version.is_empty() {
                if let Some(minimum) = &self.macos_version {
                    super::sdk::version(minimum)?;
                }
                return Ok((destination, self.macos_version.as_deref()));
            }
            let parsed = super::sdk::version(version)?;
            if let Some(minimum) = &self.macos_version {
                ensure!(
                    parsed == super::sdk::version(minimum)?,
                    "The deployment versions in --triple and --macos-version must agree"
                );
            }
            return Ok((destination, Some(version)));
        }
        ensure!(
            self.macos_version.is_none(),
            "--macos-version requires a macOS target triple"
        );
        let (arch, os) = triple
            .split_once("-apple-ios")
            .ok_or_else(|| anyhow::anyhow!("Expected an Apple iOS target triple"))?;
        let (version, sim) = os
            .strip_suffix("-simulator")
            .map_or((os, false), |v| (v, true));
        let destination = match (arch, sim) {
            ("arm64", false) => Destination::Device,
            ("arm64", true) => Destination::ArmSimulator,
            ("x86_64", true) => Destination::IntelSimulator,
            _ => bail!("Use arm64-apple-ios or arm64/x86_64-apple-ios-simulator"),
        };
        if version.is_empty() {
            return Ok((destination, self.ios_version.as_deref()));
        }
        let parsed = super::sdk::version(version)?;
        if let Some(v) = &self.ios_version {
            ensure!(
                parsed == super::sdk::version(v)?,
                "The deployment versions in --triple and --ios-version must agree"
            );
        }
        Ok((destination, Some(version)))
    }
}
impl Destination {
    /// Select a thin Mach-O or archive member from a FAT32 or FAT64 container.
    pub fn select_slice(self, data: &[u8]) -> Result<&[u8]> {
        let Some(slices) = apple_codesign::universal_slices(data)? else {
            return Ok(data);
        };
        let mut selected = None;
        let subtype = if self.arch() == "arm64" { 0 } else { 3 };
        for arch in slices {
            if arch.cputype == self.cpu() && arch.cpusubtype & 0x00ff_ffff == subtype {
                ensure!(
                    selected.is_none(),
                    "Multiple {} slices in universal binary",
                    self.arch()
                );
                selected = Some(arch.data);
            }
        }
        let selected =
            selected.with_context(|| format!("Universal binary has no {} slice", self.arch()))?;
        ensure!(!selected.is_empty(), "Invalid universal slice bounds");
        Ok(selected)
    }
    pub fn simulator(self) -> bool {
        matches!(self, Self::ArmSimulator | Self::IntelSimulator)
    }
    pub fn mac(self) -> bool {
        matches!(self, Self::ArmMac | Self::IntelMac)
    }
    pub fn family(self) -> &'static str {
        if self.mac() { "macos" } else { "ios" }
    }
    pub fn deployment(self) -> &'static str {
        if self.mac() {
            "MACOSX_DEPLOYMENT_TARGET"
        } else {
            "IPHONEOS_DEPLOYMENT_TARGET"
        }
    }
    pub fn arch(self) -> &'static str {
        if matches!(self, Self::IntelSimulator | Self::IntelMac) {
            "x86_64"
        } else {
            "arm64"
        }
    }
    pub fn cpu(self) -> u32 {
        if matches!(self, Self::IntelSimulator | Self::IntelMac) {
            cputype::CPU_TYPE_X86_64
        } else {
            cputype::CPU_TYPE_ARM64
        }
    }
    pub fn sdk(self) -> &'static str {
        if self.mac() {
            "macosx"
        } else if self.simulator() {
            "iphonesimulator"
        } else {
            "iphoneos"
        }
    }
    pub fn platform(self) -> u32 {
        if self.mac() {
            load_command::PLATFORM_MACOS
        } else if self.simulator() {
            load_command::PLATFORM_IOSSIMULATOR
        } else {
            load_command::PLATFORM_IOS
        }
    }
    pub fn linker(self) -> &'static str {
        if self.mac() {
            "macos"
        } else if self.simulator() {
            "ios-simulator"
        } else {
            "ios"
        }
    }
    pub fn triple(self, minimum: &str) -> String {
        format!(
            "{}-apple-{}{}{}",
            self.arch(),
            if self.mac() { "macosx" } else { "ios" },
            minimum,
            if self.simulator() { "-simulator" } else { "" }
        )
    }

    pub fn metal_triple(self, minimum: &str) -> String {
        format!("air64{}", &self.triple(minimum)[self.arch().len()..])
    }

    pub fn framework_runpaths(self, extension: bool) -> impl Iterator<Item = &'static str> {
        let paths = if self.mac() {
            [
                "@executable_path/../Frameworks",
                "@executable_path/../../../../Frameworks",
            ]
        } else {
            [
                "@executable_path/Frameworks",
                "@executable_path/../../Frameworks",
            ]
        };
        paths.into_iter().take(if extension { 2 } else { 1 })
    }
}

#[test]
fn resource_and_runtime_destinations() {
    assert_eq!(
        Destination::ArmMac.metal_triple("13.0"),
        "air64-apple-macosx13.0"
    );
    assert_eq!(
        Destination::IntelSimulator.metal_triple("17.0"),
        "air64-apple-ios17.0-simulator"
    );
    assert_eq!(
        Destination::Device.metal_triple("17.0"),
        "air64-apple-ios17.0"
    );
    assert_eq!(
        Destination::ArmMac
            .framework_runpaths(true)
            .collect::<Vec<_>>(),
        [
            "@executable_path/../Frameworks",
            "@executable_path/../../../../Frameworks"
        ]
    );
    assert_eq!(
        Destination::Device
            .framework_runpaths(true)
            .collect::<Vec<_>>(),
        [
            "@executable_path/Frameworks",
            "@executable_path/../../Frameworks"
        ]
    );
}

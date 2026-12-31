//! Synthetic archives exercise extraction, path checks and persistence offline.
use super::*;
use sha2::{Digest, Sha256};
use std::io::{Seek, SeekFrom};

fn entry(buf: &mut Vec<u8>, name: &str, inode: u32, kind: u32, data: &[u8]) {
    let links = if inode == 5 { 3 } else { 1 };
    let header = format!(
        "070707000001{inode:06o}{kind:06o}000000000000{links:06o}00000000000000000{:06o}{:011o}",
        name.len() + 1,
        data.len()
    );
    assert_eq!(header.len(), 76);
    buf.extend(header.as_bytes());
    buf.extend(name.as_bytes());
    buf.push(0);
    buf.extend(data);
}
fn archive(extra: &str) -> fs::File {
    archive_for(extra, "27.3")
}
fn archive_for(extra: &str, version: &str) -> fs::File {
    let mut stream = vec![];
    let prefix = "./Xcode.app/Contents/Developer";
    let sdk = format!("{prefix}/{SDKS}/iPhoneOS{version}.sdk");
    let swift = format!("{prefix}/{SWIFT}/iphoneos");
    let desktop = format!("{prefix}/Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk");
    let settings =
        serde_json::json!({"Version":version,"CanonicalName":format!("iphoneos{version}")})
            .to_string();
    for (id, name, data) in [
        (
            91,
            format!("{desktop}/SDKSettings.json"),
            r#"{"Version":"27.0","CanonicalName":"macosx27.0"}"#,
        ),
        (
            92,
            format!("{desktop}/usr/lib/libSystem.tbd"),
            "desktop stub",
        ),
        (
            93,
            format!("{desktop}/usr/share/man/man3/Module::Help.3pm"),
            "manual",
        ),
        (1, format!("{sdk}/SDKSettings.json"), settings.as_str()),
        (2, format!("{sdk}/usr/lib/libSystem.tbd"), "stub"),
        (
            3,
            format!("{sdk}/System/Library/Frameworks/UIKit.framework/UIKit.tbd"),
            "UIKit",
        ),
        (
            4,
            format!("{swift}/Swift.swiftmodule/arm64-apple-ios.swiftinterface"),
            "module",
        ),
        (5, format!("{prefix}/Other/Shared"), "shared bytes"),
        (5, format!("{sdk}/usr/lib/swift/libswiftCore.tbd"), ""),
        (5, format!("{sdk}/usr/lib/linked.tbd"), "NULLcanary\0\0"),
    ] {
        entry(&mut stream, &name, id, 0o100644, data.as_bytes());
    }
    entry(
        &mut stream,
        &format!("{sdk}/usr/lib/alias.tbd"),
        6,
        0o120777,
        b"libSystem.tbd",
    );
    entry(
        &mut stream,
        &format!("{prefix}/Toolchains/XcodeDefault.xctoolchain/usr/lib/clang/23/include/header.h"),
        9,
        0o100644,
        b"header",
    );
    entry(
        &mut stream,
        &format!("{prefix}/{SWIFT}/clang"),
        10,
        0o120777,
        b"../clang/23",
    );
    entry(
        &mut stream,
        &format!("{desktop}/usr/include/sample.h"),
        94,
        0o100644,
        b"header",
    );
    entry(
        &mut stream,
        &format!("{desktop}/usr/include/alias"),
        95,
        0o120777,
        b".",
    );
    if !extra.is_empty() {
        entry(&mut stream, &format!("{sdk}/{extra}"), 7, 0o100644, b"x");
    }
    entry(&mut stream, "TRAILER!!!", 8, 0o100644, b"");
    wrap("Content", &stream)
}

fn wrap(member: &str, stream: &[u8]) -> fs::File {
    let mut payload = b"pbzx".to_vec();
    payload.extend(4096u64.to_be_bytes());
    let mut enc = xz2::write::XzEncoder::new(Vec::new(), 1);
    enc.write_all(&stream[25..]).unwrap();
    let xz = enc.finish().unwrap();
    for (size, chunk) in [(25, &stream[..25]), (stream.len() - 25, xz.as_slice())] {
        payload.extend((size as u64).to_be_bytes());
        payload.extend((chunk.len() as u64).to_be_bytes());
        payload.extend(chunk);
    }
    let xml = format!(
        r#"<xar><toc><checksum style="sha256"><offset>0</offset><size>32</size></checksum><file><name>{member}</name><data><offset>32</offset><length>{}</length><archived-checksum style="sha256">{}</archived-checksum></data></file></toc></xar>"#,
        payload.len(),
        hex::encode(Sha256::digest(&payload))
    );
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    z.write_all(xml.as_bytes()).unwrap();
    let toc = z.finish().unwrap();
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(b"xar!\0\x1c\0\x01").unwrap();
    file.write_all(&(toc.len() as u64).to_be_bytes()).unwrap();
    file.write_all(&(xml.len() as u64).to_be_bytes()).unwrap();
    file.write_all(&3u32.to_be_bytes()).unwrap();
    file.write_all(&toc).unwrap();
    file.write_all(&Sha256::digest(&toc)).unwrap();
    file.write_all(&payload).unwrap();
    file.rewind().unwrap();
    file
}

#[test]
fn xip_ddi_only_reads_the_regular_file_from_the_resource_package() {
    let path = "./Library/Developer/CoreDevice/CandidateDDIs/iOS_DDI.dmg";
    for (app, kind, duplicate, allowed) in [
        ("./Xcode.app", 0o100644, false, true),
        ("Xcode-beta.app", 0o100644, false, true),
        ("./Xcode.app", 0o120777, false, false),
        ("./Xcode.app", 0o100644, true, false),
    ] {
        let mut inner = vec![];
        entry(&mut inner, "./other/iOS_DDI.dmg", 1, 0o100644, b"wrong");
        entry(&mut inner, path, 2, kind, b"apple image");
        if duplicate {
            entry(&mut inner, path, 3, kind, b"duplicate");
        }
        entry(&mut inner, "TRAILER!!!", 4, 0o100644, b"");
        let mut pkg = vec![];
        wrap("Payload", &inner).read_to_end(&mut pkg).unwrap();
        let mut outer = vec![];
        entry(
            &mut outer,
            &format!("{app}/Contents/Resources/Packages/XcodeSystemResources.pkg"),
            1,
            0o100644,
            &pkg,
        );
        entry(&mut outer, "TRAILER!!!", 2, 0o100644, b"");
        let mut out = tempfile::tempfile().unwrap();
        let result = xip::ddi(
            wrap("Content", &outer),
            &mut out,
            &AtomicBool::new(false),
            &|_| {},
        );
        assert_eq!(result.is_ok(), allowed);
        if allowed {
            let mut image = vec![];
            out.read_to_end(&mut image).unwrap();
            assert_eq!(image, b"apple image");
        }
    }
}

#[test]
fn desktop_sdk_is_opt_in() {
    for desktop in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let device = unpack(dir.path(), desktop, archive(""), &false.into(), &|_| {}).unwrap();
        let dev = device.root.ancestors().nth(5).unwrap();
        let sdk = locate_for(dev, Destination::ArmMac);
        assert_eq!(sdk.is_ok(), desktop);
        if desktop {
            let root = sdk.unwrap().root;
            assert_eq!(
                fs::read(root.join("usr/include/alias/sample.h")).unwrap(),
                b"header"
            );
            assert!(!root.join("usr/include/alias/alias").exists());
        }
    }
}

#[test]
fn xip_installs_device_and_swift_and_restores_selection() {
    let dir = tempfile::tempdir().unwrap();
    assert!(
        saved_for(dir.path(), Destination::Device)
            .unwrap()
            .is_none()
    );
    let sdk = unpack(
        dir.path(),
        false,
        archive(""),
        &AtomicBool::new(false),
        &|_| {},
    )
    .unwrap();
    assert_eq!(sdk.version, "27.3");
    assert_eq!(
        fs::read(sdk.root.join("usr/lib/alias.tbd")).unwrap(),
        b"stub"
    );
    assert_eq!(
        fs::read(sdk.root.join("usr/lib/swift/libswiftCore.tbd")).unwrap(),
        b"shared bytes"
    );
    assert_eq!(
        fs::read(sdk.root.join("usr/lib/linked.tbd")).unwrap(),
        b"shared bytes"
    );
    save_for(dir.path(), &sdk, Destination::Device).unwrap();
    assert_eq!(
        saved_for(dir.path(), Destination::Device)
            .unwrap()
            .unwrap()
            .root,
        sdk.root
    );
    let res = resources(&sdk.root).unwrap();
    assert_eq!(
        fs::read(res.join("clang/include/header.h")).unwrap(),
        b"header"
    );
    for pm in [true, false] {
        let mut cmd = Command::new("swift");
        configure(&mut cmd, &sdk.root, pm);
        let args = cmd.get_args().collect::<Vec<_>>();
        assert_eq!(args.last().unwrap(), &res.as_os_str());
        assert_eq!(
            args.iter().filter(|a| **a == "-Xswiftc").count(),
            if pm { 2 } else { 0 }
        );
    }
    #[cfg(windows)]
    {
        let runtime = res.join("clang/lib/darwin/libclang_rt.ios.a");
        fs::create_dir_all(runtime.parent().unwrap()).unwrap();
        fs::write(&runtime, "runtime").unwrap();
        for pm in [false, true] {
            let mut cmd = Command::new("swift");
            sdk.swift_link(
                &mut cmd,
                "26.0",
                pm,
                crate::commands::build::Destination::Device,
            )
            .unwrap();
            let args = cmd
                .get_args()
                .map(|s| s.to_string_lossy())
                .collect::<Vec<_>>();
            assert_eq!(args[0] == "-Xswiftc", pm);
            assert!(args.windows(8).any(|w| w
                == [
                    "-Xlinker",
                    "-platform_version",
                    "-Xlinker",
                    "ios",
                    "-Xlinker",
                    "26.0",
                    "-Xlinker",
                    "27.3"
                ]));
            assert_eq!(args.last().unwrap().as_ref(), runtime.to_str().unwrap());
        }
    }
    let second = unpack(
        dir.path(),
        false,
        archive("version.txt"),
        &AtomicBool::new(false),
        &|_| {},
    )
    .unwrap();
    assert_ne!(second.root, sdk.root);
    assert!(second.root.join("version.txt").is_file());
    assert_eq!(
        saved_for(dir.path(), Destination::Device)
            .unwrap()
            .unwrap()
            .root,
        sdk.root
    );
    let renamed = sdk.root.with_file_name("moved.sdk");
    fs::rename(&sdk.root, &renamed).unwrap();
    assert!(saved_for(dir.path(), Destination::Device).is_err());
    save_for(
        dir.path(),
        &DeviceSdk::read(&renamed).unwrap(),
        Destination::Device,
    )
    .unwrap();
    assert_eq!(
        saved_for(dir.path(), Destination::Device)
            .unwrap()
            .unwrap()
            .root,
        renamed
    );
}

#[test]
fn desktop_sdk_selection_checks_versions_architectures_and_swift_inputs() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let device = unpack(dir.path(), true, archive(""), &false.into(), &|_| {})?;
    let dev = device.root.ancestors().nth(5).unwrap();
    let desktop = locate_for(dev, Destination::ArmMac)?;
    let newer = dev.join(MACOS_SDKS).join("MacOSX28.0.sdk");
    fs::create_dir_all(newer.join("usr/lib/swift/Swift.swiftmodule"))?;
    fs::write(newer.join("usr/lib/libSystem.tbd"), b"stub")?;
    fs::write(newer.join("usr/lib/swift/libswiftCore.tbd"), b"stub")?;
    let metadata = serde_json::json!({"CanonicalName":"macosx28.0", "Version":"28.0", "SupportedTargets":{"macosx": {"Archs":["arm64"], "MinimumDeploymentTarget":"13.0"}}});
    fs::write(newer.join("SDKSettings.json"), metadata.to_string())?;
    let arm = locate_for(dev, Destination::ArmMac)?;
    let intel = locate_for(dev, Destination::IntelMac)?;
    assert_eq!(arm.root, newer);
    assert_eq!(intel.root, desktop.root);
    assert_eq!(
        locate_for_architectures(dev, &[Destination::ArmMac, Destination::IntelMac])?.root,
        desktop.root
    );
    assert!(locate_for(&newer, Destination::IntelMac).is_err());
    assert!(locate_for(&newer, Destination::Device).is_err());
    assert!(arm.validate_minimum(Destination::ArmMac, "12.0").is_err());
    assert!(arm.validate_minimum(Destination::ArmMac, "28.1").is_err());
    arm.validate_minimum(Destination::ArmMac, "13.0")?;
    assert!(arm.check_swift(Destination::ArmMac).is_err());
    fs::write(
        newer.join("usr/lib/swift/Swift.swiftmodule/arm64e-apple-macos.swiftinterface"),
        b"module",
    )?;
    arm.check_swift(Destination::ArmMac)?;
    assert!(arm.check_swift(Destination::IntelMac).is_err());
    #[cfg(windows)]
    for pm in [false, true] {
        let mut command = Command::new("swiftc");
        arm.swift_link(&mut command, "13.0", pm, Destination::ArmMac)?;
        let args = command
            .get_args()
            .map(|arg| arg.to_string_lossy())
            .collect::<Vec<_>>();
        let suppression = args
            .iter()
            .position(|arg| arg == "-no-stdlib-rpath")
            .unwrap();
        assert_eq!(args[suppression - 1] == "-Xswiftc", pm);
        assert!(
            args.windows(4)
                .any(|args| args == ["-Xlinker", "-rpath", "-Xlinker", "/usr/lib/swift"])
        );
        let mut device_command = Command::new("swiftc");
        device.swift_link(&mut device_command, "26.0", pm, Destination::Device)?;
        assert!(
            !device_command
                .get_args()
                .any(|arg| arg == "-no-stdlib-rpath" || arg == "/usr/lib/swift")
        );
    }
    assert!(resources(&desktop.root).is_some());
    save_for(dir.path(), &device, Destination::Device)?;
    save_for(dir.path(), &arm, Destination::ArmMac)?;
    assert_eq!(
        saved_for(dir.path(), Destination::Device)?.unwrap().root,
        device.root
    );
    assert_eq!(
        saved_for(dir.path(), Destination::ArmMac)?.unwrap().root,
        arm.root
    );
    assert!(saved_for(dir.path(), Destination::ArmSimulator)?.is_none());
    assert!(saved_for(dir.path(), Destination::IntelMac).is_err());
    let plist_sdk = dir.path().join("MacOSX25.sdk");
    fs::create_dir_all(plist_sdk.join("usr/lib"))?;
    fs::write(plist_sdk.join("usr/lib/libSystem.tbd"), b"stub")?;
    plist::to_file_xml(
        plist_sdk.join("SDKSettings.plist"),
        &serde_json::json!({"CanonicalName":"macosx25.0","Version":"25.0"}),
    )?;
    assert_eq!(
        locate_for(&plist_sdk, Destination::IntelMac)?.version,
        "25.0"
    );
    Ok(())
}
#[test]
fn invalid_or_cancelled_xip_does_not_publish() {
    let dir = tempfile::tempdir().unwrap();
    assert!(
        verify(
            XCODE[0],
            None,
            &mut archive(""),
            &AtomicBool::new(false),
            &|_| {}
        )
        .is_err()
    );
    let mut without_checksum = archive("");
    without_checksum.seek(SeekFrom::Start(24)).unwrap();
    without_checksum.write_all(&0u32.to_be_bytes()).unwrap();
    without_checksum.rewind().unwrap();
    let truncated = archive("");
    truncated.set_len(59).unwrap();
    for (file, cancel) in [
        (truncated, false),
        (without_checksum, false),
        (archive("../escape"), false),
        (archive("CON.txt"), false),
        (archive(""), true),
    ] {
        assert!(unpack(dir.path(), false, file, &AtomicBool::new(cancel), &|_| {}).is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}

#[test]
fn xip_detects_index_and_content_corruption_before_extraction() {
    let dir = tempfile::tempdir().unwrap();
    for (offset, message) in [
        (0, "Indice XAR alterato"),
        (32 + 28 + 12, "Contenuto XIP alterato"),
    ] {
        let mut file = archive("");
        file.seek(SeekFrom::Start(8)).unwrap();
        let mut size = [0; 8];
        file.read_exact(&mut size).unwrap();
        file.seek(SeekFrom::Start(28 + u64::from_be_bytes(size) + offset))
            .unwrap();
        let mut byte = [0];
        file.read_exact(&mut byte).unwrap();
        file.seek(SeekFrom::Current(-1)).unwrap();
        file.write_all(&[byte[0] ^ 1]).unwrap();
        file.rewind().unwrap();
        let err = unpack(dir.path(), false, file, &AtomicBool::new(false), &|_| {}).unwrap_err();
        assert_eq!(err.to_string(), message);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}

#[test]
fn ddi_catalog_identifies_renamed_archives_and_apple_variants() {
    let mut sizes = std::collections::HashMap::new();
    for r in ARCHIVES.iter() {
        assert!(r.version.starts_with("26.") || r.version.starts_with("27."));
        assert!(r.build.chars().all(|c| c.is_ascii_alphanumeric()));
        assert_eq!(hex::decode(r.sha1).unwrap().len(), 20);
        assert!(
            r.path.ends_with(".xip") && r.path.split('/').count() == 2 && !r.path.contains("..")
        );
        if let Some(previous) = sizes.insert(r.size, (r.build, r.sha1)) {
            assert_eq!(previous, (r.build, r.sha1));
        }
    }
    assert!(
        XCODE
            .iter()
            .any(|r| r.version == "26.0" && r.path.contains("Universal"))
    );
    assert_eq!(XCODE[0].build, "27C47");
}

#[test]
fn xip_shared_cache_reuses_verified_renamed_download_and_rejects_corruption() {
    let tmp = tempfile::tempdir().unwrap();
    let folders = [tmp.path().join("cache"), tmp.path().join("downloads")];
    for dir in &folders {
        fs::create_dir(dir).unwrap();
    }
    let bytes = b"test archive";
    let release = Xcode {
        size: bytes.len() as u64,
        sha1: "c191114f1b0b5e8ea830494c6e897f2e7b2f216c",
        ..*XCODE.iter().find(|r| r.version == "27.1").unwrap()
    };
    let older = Xcode {
        size: 2,
        ..*XCODE.iter().find(|r| r.version == "26.6").unwrap()
    };
    let old = folders[0].join("old.XIP");
    fs::write(&old, b"26").unwrap();
    let path = folders[1].join("renamed.xip");
    fs::write(&path, bytes).unwrap();
    let candidates = [release, older];
    assert_eq!(
        find_archive(&folders, &[older]).unwrap(),
        Some((old, older))
    );
    assert_eq!(
        find_archive(&folders, &candidates).unwrap(),
        Some((path.clone(), release))
    );
    let cancel = AtomicBool::new(false);
    let cached = folders[0].join(release.filename());
    fs::write(&path, b"bad archive!").unwrap();
    assert!(verified_archive(&folders[0], &path, release, &cancel, &|_| {}).is_err());
    assert!(!cached.exists());
    fs::write(&path, bytes).unwrap();
    verified_archive(&folders[0], &path, release, &cancel, &|_| {}).unwrap();
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(fs::read(&cached).unwrap(), bytes);
    assert_eq!(
        find_archive(&folders, &[release]).unwrap(),
        Some((cached, release))
    );
}

#[test]
fn xip_sdk_supports_26_and_preserves_27_installations() {
    let dir = tempfile::tempdir().unwrap();
    for version in ["27.3", "26.6"] {
        let sdk = unpack(
            dir.path(),
            false,
            archive_for("", version),
            &false.into(),
            &|_| {},
        )
        .unwrap();
        assert_eq!(sdk.version, version);
    }
    assert!(dir.path().join("iPhoneOS-27.3/Developer").is_dir());
}

#[test]
fn xcode_catalog_offers_final_versions_and_preserves_architecture_variants() {
    let labels: Vec<_> = XCODE
        .iter()
        .filter(|x| x.series() == "27")
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        labels,
        [
            "Xcode 27.3 (27C47)",
            "Xcode 27.2 (27B52)",
            "Xcode 27.1 (27A9275)",
            "Xcode 27 (27A266a)"
        ]
    );
    for version in [
        "26.0", "26.0.1", "26.1", "26.1.1", "26.2", "26.3", "26.4", "26.4.1", "26.5", "26.6",
    ] {
        let variants: Vec<_> = XCODE.iter().filter(|x| x.version == version).collect();
        assert_eq!(variants.len(), 2, "{version}");
        assert!(
            variants
                .iter()
                .any(|x| x.filename().ends_with("_Universal.xip"))
        );
        assert!(
            variants
                .iter()
                .any(|x| x.filename().ends_with("_Apple_silicon.xip"))
        );
    }
    assert_eq!(XCODE.len(), 24);
}

# iOS resource compilers on Windows

Use [xactool](../crates/xactool/README.md) for asset catalogs and
[xapp-ibtool](../crates/xibtool/README.md) for Interface Builder documents.
The executables use Rust and run offline. The rest of the iOS build still
needs the SDK and the build tools for the application language.

## Coverage

| Previous implementation | Current Rust implementation | Full Apple compatibility |
| --- | --- | --- |
| PNG, JPEG, HEIF, SVG, single-page PDF | Adds TIFF and rendering intent at set and image level. Selects PDF and SVG sources per scale. Explicit bitmaps take priority. See [vector storage and library integration](../crates/xactool/README.md#library-integration). | Partial. PNG and TIFF support ICC conversion, alignment and slicing. Locale and hardware keys are available. 184 device configurations select variants by memory class, scale, gamut and GPU. Other models use family filtering. |
| Chunked LZFSE | Linked BOM leaves and branches. Optional Deepmap2 lossless and indexed BGRA. | Partial. Opaque images can use a direct palette, one legacy Deepmap tile or reversible Deepmap2 prediction. Encoder choices can differ from Xcode. |
| Single-row SpriteKit pages | Multiple shelves, edge extrusion and deterministic ordering by device, scale and name | Partial. APPL by default. Space optimization writes CoreUI sheets and links. Verify SpriteKit playback on iOS. |
| Embedded packs and explicit output specifications | Adds initial-install and prefetch priorities, HTTP(S) URL prefixes and reproducible embedded pack dates | Partial. Test remote delivery and NSBundleResourceRequest on iOS. |
| Swift AssetKit skips texture and AR sets with warnings | Read tags, filter devices and generate supported symbols in mixed catalogs. Reject selected unsupported sets by default. Use [Swift compatibility mode](../crates/xactool/README.md#swift-assetkit-compatibility) to skip them. | Partial. Metal 2D and cube textures with automatic or explicit formats, standalone mipmaps, AR reference images and version 1 tracking maps. Apple runtime checks remain open. |
| Icon Composer layers, glyphs and sticker packs | Adds localized sticker labels, hidden group metadata and Regular-M bitmap caches | Partial. Material defaults and rasterized effects can differ. Matching master paths can supply Regular-M. Space optimization groups glyph bitmaps by scale. The flattened icon uses approximate glass lighting, refraction and blur. |
| Basic XIB controls and fixed launch or Flutter storyboards | Shared scene and XIB graphs. Navigation, tabs, splits, lists, forms, web views, transitions, actions, guides, traits, strings export and storyboard linking | Partial. See comparison below. No legacy NSKeyedArchiver writer, complete Apple CLI or device verification. |
| Existing Xcode, xtool and .NET resource dispatch | Same compiler entry points. Tests inspect the localized storyboard and ODR priority in an IPA. The package check exercises the installed NIB compiler. | Partial. Full installer, CI runners, live GUI, .NET device builds and runtime behavior require separate checks. |

## Reference comparison

The [compiler instructions](../crates/xibtool/README.md) describe directory
compilation and linking. The linker accepted the 47 top-level storyboard
packages in the reference set together. This check covers the named and
initial controller references from Controllers to Pickers and Effects.
It does not exercise other bundles or load the screens in UIKit.

Source and compiled files came from the [Paron StoryboardSample fixtures](https://github.com/matinzd/paron/tree/156add9923a96571c189013853c0119b779c4a3c/fixtures/StoryboardSample).
The [format notes](https://github.com/matinzd/paron/blob/156add9923a96571c189013853c0119b779c4a3c/docs/STORYBOARDS.md)
describe the Apple compiler invocation. The compiler shares upstream code
with the project that collected the fixtures. This limits the independence
of the comparison. A separate reader decoded the NIB tables and references.
The tests in this repository need no downloads.

Compile the 70 top-level documents with target 17.0. Repeat for the 28
documents with Base.lproj references and 45 with iOS16 references. Use
16.0 for the latter. Pass both iPhone and iPad and the SceneApp module for
Scenes, Segues, TextInputs and the localized set. Compare the Main index
and NIBs to the files at the root of compiled. Compare the Labels and
Constraints views to their respective -view.nib files. No separate oracle
was assigned to their two indexes and two controller NIBs.

| Configuration | NIB files identical / compared | Equal plist values / compared |
| --- | ---: | ---: |
| 17.0 | 349 / 352 | 46 / 46 |
| 17.0 Base.lproj | 160 / 160 | 18 / 18 |
| 16.0 | 267 / 269 | 30 / 30 |
| Total | 776 / 781 | 94 / 94 |

The previous build matched 757 NIBs. The additional 19 matches cover
nine key tables, six nested collection cell archives, two controller guide
scenes and two nested size-class scenes. The table growth thresholds
follow the [Core Foundation tables](https://github.com/apple-oss-distributions/CF/blob/main/CFBasicHash.c).
Navigation items defer the bar back-reference during key traversal.

Five archives still differ. In the 17.0 SizeClasses XIB, sets 69 and 72
enumerate two constraints in reverse order. Both deployment targets
differ in SizeClasses/lay (sets 105 and 108) and Variations/var (set 62).
The independent reader compared keys, classes, field types, references
and values. Only the enumeration of those eight NSSet records differs.
All members match. Ordering by object index reproduces most sets, but
the reference rotates some sequences by different offsets. No stable
rule was identified. The plist encodings differ in all 94 cases.
Neither this comparison nor a matching binary tests UIKit on a device.

## Deepmap2 validation

The [car-parser](https://github.com/skytoup/car-parser/tree/main/deepmap2)
test catalog contained 4,964 renditions. We inspected the CSI headers,
lengths, pixel formats and MLEC payloads. Of the BGRA palette samples,
434 used type 4 with flags zero and a bvx2 stream. Nine used type 3
with separate alpha. We also found 77 unchunked lossless examples
with a first block covering exactly four bytes per pixel. The Rust
decoder from that project read the three synthetic outputs on Windows.
All premultiplied RGBA pixels matched. The decoder is not a dependency.

| Synthetic input | Default LZFSE bytes | Space optimization bytes |
| --- | ---: | ---: |
| 301 × 201, 16 colors | 64,387 | 49,576 |
| 301 × 201, variable alpha | 137,735 | 111,867 |
| 301 × 200, lossless BGRA | 150,717 | 146,735 |

These are complete single-image catalogs. Space optimization tries an
additional encode and can use more CPU and memory. The default path
does not allocate the palette. These samples do not predict savings
for a whole app.

## Device data and GPU compression

The [simulator profiles](https://github.com/x86sim/x86sim/tree/90137e930d406f1f7c6452cbeea3671ddb0019be/cli/lib)
supply 59 base profiles. The other configurations come from snapshots
of the Xcode device traits database published by blacktop/ipsw.
We used the [legacy snapshot](https://github.com/blacktop/ipsw/blob/c20f90b9b75cf574ee524865802a667ca2429633/pkg/xcode/data/device_traits.gz)
first. We added missing identifiers from
[the next snapshot](https://github.com/blacktop/ipsw/blob/1bd17fa8118942fa36b0743deb5bf8e0e1de4c45/pkg/xcode/data/device_traits.gz),
[the March snapshot](https://github.com/blacktop/ipsw/blob/d060ba9725d25a010c2f4d5d3a2bb43a7ae34e1e/pkg/xcode/data/device_traits.gz)
and [the latest snapshot used here](https://github.com/blacktop/ipsw/blob/e71a0103822ca762cb8e4bde3afafff729648827/pkg/xcode/data/device_traits.gz).
Some rows repeat the traits of an unrelated iPad. We excluded those
rows. Use the complete configuration suffix where available. The
performance class can differ from installed RAM.

[Apple's Metal feature tables](https://developer.apple.com/metal/Metal-Feature-Set-Tables.pdf)
list ASTC from Apple GPU family 2. Image sets use compression ID 7 with
a version and two sizes as described by the
[ipsw texture reader](https://github.com/blacktop/ipsw/blob/e71a0103822ca762cb8e4bde3afafff729648827/pkg/car/texture/texture.go).
The Rust encoder uses 4×4 blocks for quality and 8×8 for size. Tests
decode the raw and LZFSE-wrapped payloads with an independent ASTC
decoder. Xcode can choose different compression parameters.

## Incremental writes

Set `ENABLE_INCREMENTAL_DISTILL = YES` to request incremental writes.
The Rust compiler compares generated data with the destination in 16 KiB
blocks. The direct CLI can reuse unchanged files in an existing output
directory. XAppStudio creates a fresh catalog directory for its build.
The compiler caches compiled PNG, TIFF and GPU JPEG image records in
`.xactool-cache` beside the output directory. Keys include the executable
digest, source bytes, filename, scale, intent, color gamut, compression
and geometry. The compiler verifies the record checksum before reuse
and rebuilds damaged records. It always regenerates catalog keys and
the BOM. Separate temporary build roots do not share these records.

## Catalog reference comparison

We compiled the public [Paron AssetsSample](https://github.com/matinzd/paron/tree/aac3ec4d8b4862f3747270d1fc4bf6e663450cc8/fixtures/AssetsSample) on Windows.
The rendition key for Sample uses identifier 8264. KEYFORMAT and the
rendition key match the reference. The facet, appearance and bitmap
key-value pairs match too. The CSI header and attributes match except
for the payload length. The complete rendition occupies 387 bytes in
Rust and 357 bytes in the reference. Compression and container metadata
differ. This comparison covers one image.

## Simulator reference checks

The [public catalogs and expected results](https://github.com/apple-cross-toolchain/rules_applecross/tree/5dccd7e3705ec975fbf290852fe3e15d886368e4/tests)
include two texture cases under `actool_vector`. Compile `texture` and
`texture-kinds` with `--platform iphonesimulator`. Compare the SHA-256 of
each texture descriptor and the four fields of each `drawn~` record with
the corresponding simulator expectations. The 12 descriptor hashes and
the metadata for 72 levels match. These checks exclude mip pixel data.

For `actool_catalog/cases/symbols-second-atlas/Cat.xcassets`, use
`--optimization space`. Match records by key with deployment attribute 5.
All 81 link records match byte for byte. The dimensions of all eight
GA8 sheets match. All eight use Deepmap2 mode 2 in both outputs.
All 352,224 decoded gray samples match. Alpha differs at 18,005 pixels.
Compressed bytes differ on every sheet. Rust compares predictive gray
residuals with raw gray and alpha samples on eligible sheets. Short strips
can use raw LZVN. A strip can also store uncompressed gray and alpha pairs. See the [Deepmap2 format measurements](https://github.com/apple-cross-toolchain/rules_applecross/blob/5dccd7e3705ec975fbf290852fe3e15d886368e4/docs/clean-room/actool.md#dmp2).
The glyph SVG payloads and the packing of ordinary image sets also differ.
The [Liquid Composer material reference](https://github.com/frontedu/liquid-composer/blob/main/src/engine/glassContract.ts)
provides the scale for the preview effects. It cannot establish pixel parity.

The [Xcode device fixtures](https://github.com/apple-cross-toolchain/rules_applecross/tree/f018cf0d173e64767579417074a48a715589d288/tests/actool_catalog)
cover three other cases. Compile with `--platform iphoneos --app-icon AppIcon`,
both iPhone and iPad targets and `--optimization space`. In `icon-gray-small`,
the 40 px CSI record matches byte for byte. Its 1024 px image and both
images in `device-icon-gray-text` match all 1,086,080 decoded GA8 pixels.
Their LZFSE streams differ. The explicit App Store icon uses idiom 6.
In `gray-two-chunks`, Xcode packs two icons into one sheet. Rust emits
two separate bitmaps.

## Binary format limits

The [Apple cube texture specification](https://developer.apple.com/library/archive/documentation/Xcode/Reference/xcode_ref-Asset_Catalog_Format/3DTextureType.html)
defines the six source slots. The [CoreUI measurements](https://github.com/apple-cross-toolchain/rules_applecross/blob/d9c74c6b61570f725231518b42c4c3af99c6a025/docs/clean-room/actool.md)
describe 2D texture layouts 1007 and 1008. The [texture descriptor](https://github.com/EthanArbuckle/iPhone17-1_18.2_22C152_Restore/blob/e26ed4563f78871c59d2d96856756a65d62517e5/System/Library/PrivateFrameworks/CoreUI.framework/CSIGenerator.m)
uses type 5 for a cube. Each mip level has a [bitmap offset table](https://github.com/EthanArbuckle/iPhone17-1_18.2_22C152_Restore/blob/e26ed4563f78871c59d2d96856756a65d62517e5/System/Library/PrivateFrameworks/CoreUI.framework/_CUIThemeTextureImageRendition.m)
and six streams. Tests check the slice order and the device, memory and graphics keys.

For [AR resource groups](https://developer.apple.com/library/archive/documentation/Xcode/Reference/xcode_ref-Asset_Catalog_Format/AR_Resource_Group.html),
the compiler writes a [list of names](https://github.com/EthanArbuckle/iPhone17-1_18.2_22C152_Restore/blob/e26ed4563f78871c59d2d96856756a65d62517e5/System/Library/PrivateFrameworks/CoreUI.framework/_CUINameContentRendition.m)
under layout 1013. It stores [physical dimensions](https://github.com/EthanArbuckle/iPhone17-1_18.2_22C152_Restore/blob/e26ed4563f78871c59d2d96856756a65d62517e5/System/Library/PrivateFrameworks/CoreUI.framework/CUIThemeRendition.m)
in meters. Layout 1014 stores the [version and reference transform](https://github.com/EthanArbuckle/iPhone17-1_18.2_22C152_Restore/blob/e26ed4563f78871c59d2d96856756a65d62517e5/System/Library/PrivateFrameworks/CoreUI.framework/_CUIRecognitionObjectRendition.m)
with the tracking data. See the [FlowerShop object directory](https://github.com/brianadvent/3DObjectScanningAndDetection/tree/master/FlowerShop/Assets.xcassets/FlowerObjects.arresourcegroup/MyPot.arobject)
and [Unity archive](https://github.com/Unity-Technologies/arfoundation-samples/blob/main/Assets/Scenes/ObjectTracking/Cube.arobject).
The tests read the generated records. We have no matching Xcode CAR for these
inputs. The tests cannot establish runtime compatibility or visual parity.

## Memory measurement

Three Windows optimized runs per version compiled a 3072 × 3072 RGBA
PNG with repeating bytes from 0 to 255. The earlier writer allocated a
full padded BGRA buffer. The current writer reuses a buffer for each of
three chunks when the height is divisible by three. Median sampled peak
working set fell from 81,371,136 to 56,254,464 bytes. Both outputs were
39,604 bytes and had the same SHA-256 digest
`ff9afb7ccc894a88a1b212db16dc9651f707383e5acb04d07d8a0ebff7fbe552`.
The measurement covers one input and includes process startup.

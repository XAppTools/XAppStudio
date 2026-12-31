# Sign Apple application bundles

[← XAppStudio](../README.md)

[Signing methods](#signing-methods-in-the-gui) · [Personal Team](#personal-team-in-the-gui) · [Sign-in and privacy](#sign-in-and-installation) · [Automatic renewal](#optional-usb-renewal) · [Diagnostics](#diagnostics)

Use [App Store Connect team keys](developer-tools.md#app-store-connect) to check API access, manage profiles or sign an IPA from the CLI with an automatically issued development certificate or an existing PEM identity. API signing can register devices and bundle IDs even during export. Use `account teams --json` to inspect teams for the selected Apple ID.

## Sign a macOS application

Choose the signing mode during the macOS project build. Use `--mac-signing unsigned`, `--mac-signing ad-hoc` or `--mac-signing identity`. The build signs the staged desktop bundle after all architecture slices are assembled. It verifies the Mach-O signatures and sealed resources before publishing the app or ZIP.

```sh
xapp-signer build Desktop.xcodeproj --triple universal-apple-macosx13.0 --sdk /path/to/MacOSX.sdk --mac-signing ad-hoc --mac-entitlements Desktop.entitlements --mac-hardened-runtime --output Desktop.app
xapp-signer build Desktop.xcodeproj --triple arm64-apple-macosx13.0 --sdk /path/to/MacOSX.sdk --mac-signing identity --mac-identity DeveloperID.p12 --mac-entitlements Desktop.entitlements --mac-hardened-runtime --output Desktop.zip
```

Use a compatible Apple Development or Developer ID Application certificate with its private key in the PKCS#12 file. Set the password in the `XAPP_MAC_P12_PASSWORD` environment variable when required. For keychain access groups and registered `group.*` application groups, select an authorized macOS provisioning profile with `--mac-provision`. Unprovisioned team-qualified application groups must match the verified Apple team prefix in the signing certificate. The build uses the target's entitlements when you omit `--mac-entitlements`. It applies entitlement plists from embedded executable targets in the project. The project analysis preserves team-qualified groups and reports desktop sandbox and keychain capability requests. Run `xapp-signer tools verify-macos Desktop.app` for local verification. Set `--mac-timestamp` to request a secure timestamp using the Apple timestamp service. The signer validates the timestamp signature, message imprint and Apple timestamp certificate chain. Gatekeeper and notarization require separate verification on macOS. Verify a distributed app with `codesign --verify --deep --strict --verbose=2` and test launch on macOS.

## First installation

1. Open **XAppStudio**.
2. On Home, drag in an IPA, select **Browse IPAs…** or press **Ctrl+O**. To start from source, select **Build project** or drag a [supported project](projects.md) onto Home. Review the project and select **Build** to replace the current preview. Check the version, build, identifier and path. The preview shows the SHA-256 prefix. XAppStudio compares the full hash before signing. Select **Change** to replace the IPA. If reading fails, the previous IPA and its options remain selected.
3. Choose a [signing method](#signing-methods-in-the-gui). For Apple ID, select **Sign in**. Before enabling the optional remote Mac, review [what data the service receives](#sign-in-and-installation). Enter your Apple ID and password only in the local window. Never append the code to your password. When Apple requests verification, enter the six digits displayed on your device or received by SMS. You can choose one of the trusted numbers Apple provides.
4. To install over USB, connect your devices, unlock them and trust the PC. On Windows, install Apple Devices if necessary. Select **Refresh** or press **F5** and choose the device next to **Signing**. The app automatically selects a single connected device. Skip this step when exporting an IPA.
5. Under **Signing**, check the permissions the IPA requests. To modify the app, select **Advanced options**. Choose **Sign and install** for USB installation or **Export signed IPA** to save a new file. **No Modify** disables advanced options. Use **Install IPA** or **Copy IPA**.
6. Verify the method, credentials and destination before confirming. XAppStudio automatically selects a single Apple team. If Apple lists several, choose one. Wait for the result before closing the window.

During USB transfer, a light moves along the bar while the iPhone prepares the package. The bar advances gradually to the percentage reported by the device. It reaches 100% after installation confirmation.

In narrow windows, **Method…** opens the signing method dialog. USB controls show only icons. Hover over an icon to see its function. Scroll in the center to see all details. Export and installation controls stay at the bottom.

## Signing methods in the GUI

In **Signing**, select **Signing method…**. Choose a method and select **Apply**. **Cancel** keeps your previous choice. For PEM and P12, scroll through the file list. The methods and the **Cancel** and **Apply** buttons remain visible.

| Method | Requirements |
| --- | --- |
| Apple ID (default) | Sign in from Home. XAppStudio manages the certificate and profiles through Apple. |
| PEM | Select a PEM certificate and private key. If one file contains both, select it in both fields. |
| P12 | Select a .p12 or .pfx file with a single identity and its private key. Enter the password at confirmation. Leave the field blank for a file without a password. XAppStudio never saves this password. |
| Adhoc | Sign without an Apple certificate. The signature does not guarantee the original permissions or allow installation on a standard iPhone. |
| No Modify | Copy the original IPA or install it without re-signing. Installation requires a valid signature for the device. |

For PEM and P12, select **Profiles…**. In one selection, choose one .mobileprovision file for the app and one per extension. For USB installation, use profiles that authorize the iPhone. Only Apple ID registers the device.

## Advanced options

After opening an IPA, select **Advanced options**. Changes apply to both export and installation. The original IPA stays intact.

- Enter the app name and version. Use one to three numbers separated by periods. The version also updates the main app’s build number. Leave fields blank to keep the original values.
- Select **Enable file sharing** to share the app’s Documents folder.
- Select **Choose icon** and choose a PNG or JPEG image. Use a square image to avoid cropping.
- To add tweaks, select **.dylib** files or **.framework** folders containing dynamic ARM64 libraries for iOS. Use only trusted code. XAppStudio also includes ElleKit. Signing with capability preservation disallows tweaks.

Select **Apply** and review the changes before signing. **Cancel** discards pending changes. To clear options, select **Reset** then **Apply**. Opening another IPA resets the options.

The GUI reads HealthKit, App Groups, multicast, aps-environment and other com.apple.developer.* requests from the app and its extensions. With Apple ID, PEM or P12, if any of these capabilities are requested, signing checks that each executable retains its requests. Select **Allow signing without multicast** only if you accept limited network discovery. XAppStudio cannot grant permissions missing from the Apple profile.

Use only trusted packages. Back up your data. A different identifier may create a second app with separate storage. With Apple ID, XAppStudio appends the Team ID to the base bundle ID and updates extension identifiers.

## Active development certificates

Select **Apple ID** as the signing method and sign in. Under **Signing**, select **Certificates**. Choose a team if Apple offers several. No iPhone connection is required. The panel lists issued, unexpired development certificates in expiration order. Select **Refresh** to reload data from Apple.

Before freeing a slot, check with your team which apps use the certificate. Verify the machine, serial number and UTC expiration. Select **Revoke…** to open the summary. **Cancel** returns to the list. **Confirm revocation** sends the request to Apple and refreshes the list. Revocation is irreversible and may prevent apps signed with that certificate from launching. If so, sign and install them again.

## Personal Team in the GUI

Follow [First installation](#first-installation) with **Apple ID**. Use **Sign and install** to register the iPhone if necessary. Exporting an IPA does not register devices. If prompted for a team, choose **Free Personal Team**. This label appears only when Apple’s data identifies the free team. `doctor --apple-auth` reports whether it detected one without displaying names or IDs. If the team is missing, check your [Xcode setup](https://developer.apple.com/help/account/basics/about-your-developer-account/).

Open **Personal Team** from Home. Select **←** in the upper-left corner to return. For a free account, plan for 10 App IDs and 3 devices with 7-day registrations. You can install up to 3 apps per device. Profiles last 7 days from issue.

1. Select a paired iPhone and choose **Read iPhone**. Alternatively, select **Open profiles…** to read local files. Each read replaces the previous results.
2. Check the team, App IDs, distinct devices in active profiles, UTC expiration dates and certificate SHA-256 fingerprint prefixes. USB reads match installed apps by bundle ID. An extension may have a separate App ID. Expired profiles can remain on the iPhone. If multiple profiles share an App ID, the panel lists all expirations chronologically. USB reads cannot identify which profile is in use.
3. To delete one USB profile, select **Delete…** next to its expiration. Check the iPhone, identifier, UUID and expiration. Select **Confirm deletion** or **Cancel**. Removal may prevent the app from launching. The app remains installed. XAppStudio verifies removal and refreshes the list.

The panel also reads local metadata for paid teams. It checks neither Apple’s profile signatures nor remaining server quotas. Reading sends no credentials, registers no devices and issues no certificates.

### Renew an app manually

1. On Home, [configure signing](#signing-methods-in-the-gui) and select the iPhone. For PEM or P12, supply updated profiles. To import them from **Personal Team**, select **Use with P12…** or **Use with PEM…**.
2. Use the open IPA, choose one with **Ctrl+O** or select **Build project**. With Apple ID, you can use the original IPA if its ID followed by a period and the Team ID matches the installed ID. With PEM or P12, use the installed ID.
3. Open **Personal Team** and choose the source for renewal.
   - **Installed app** — Select **Read iPhone**, then **Renew…** next to the app.
   - **Local profiles** — Select **Check signing profiles**. Each profile must match its IPA bundle ID exactly and include the selected iPhone.
4. Select **Sign and reinstall…**. Check the app, team and iPhone before confirming. With multiple Apple ID teams, select the indicated team.

## Optional USB renewal

Automatic renewal runs in Rust. On Windows, use Task Scheduler. On Linux, use a systemd user session. Launch the GUI from the AppImage, a `make install` installation or the platform directory in the source tree (`dist/windows` or `dist/linux`). Keep the program at the same path. Remove renewals before moving it.

1. On Home, sign in with **Apple ID**, select the iPhone and open a local IPA. You can also build a project that generates an IPA. Keep the file at a stable path.
2. Select the gear in the upper-right corner of Home. In **Settings**, below **Language**, go to **Automatic renewal** and select **Enable…**. Check the path and iPhone. Renewal uses the Apple session selected at signing time.
3. For background checks, enable the check at login on Windows or at session startup on Linux. This option is off by default. Select **Confirm activation**.
4. Select **Show renewals** or **Refresh list** to see tasks for this copy. To stop a renewal, select **Delete…** and confirm. The app and IPA remain intact.

Connect the iPhone over USB. The standard schedule renews every six days from registration at 19:00. With login checks enabled, the system checks the date in the background without opening the GUI. Starting six days after activation or the last successful automatic renewal, it retries at every login and daily at 19:00 until successful. The schedule determines the date. The check does not read profile expirations on the phone. Sign in again or select a team manually if Apple requests it.

On Linux, session startup checks run when the systemd user manager starts. A second login does not restart a manager that stayed active between sessions. To list AppImage renewals, use `./XApp-Signer-linux-x86_64.AppImage --cli renewal list`.

Before upgrading from script-based renewals, remove the old schedules in Settings. Create them again after the update. The new scheduler lists only native jobs for this installation.

For the CLI, run these commands from the Windows source tree. Use `--at-logon` for login checks. Add `--allow-missing-multicast` only if you accept a profile without multicast.

~~~text
.\dist\windows\xapp-signer.exe devices --show-udid
.\dist\windows\xapp-signer.exe renewal add .\App.ipa --at-logon --udid 00000000-0000000000000000 --dry-run
.\dist\windows\xapp-signer.exe renewal list
~~~

Replace the placeholder with the actual UDID. Omit `--dry-run` to register the renewal. Use `renewal remove "XApp Signer - 0123456789AB"` with the name from `renewal list` to remove it. Keep the original IPA at a trusted path. The schedule uses the file at that path at run time.

## Sign-in and installation

On Windows and Linux, XAppStudio runs Anisette on your PC by default. At first local sign-in, it downloads the [Apple Music package](https://apps.mzstatic.com/content/android-apple-music-apk/applemusic.apk) from Apple if libraries are missing. It verifies the SHA-256 hashes of `libCoreADI.so` and `libstoreservicescore.so` for the program architecture before loading them. If verification fails, update XAppStudio. The program never switches providers automatically.

**Optional remote Mac**. If you agree to use an external service, select **Use Anisette on a remote Mac** in the sign-in window or run the following command.

```powershell
.\dist\windows\xapp-signer.exe account login --remote-mac
```

The `mac-ani.jkcoxson.com` service receives an Anisette identifier and ADI provisioning data. Only Apple receives sign-in requests, two-factor verification and team signing requests. The IPA and private key stay on your PC during signing. This method requires no local Apple Music libraries.

XAppStudio saves your choice with the session after obtaining the token and reading at least one team. The GUI, CLI and scheduled renewals reuse the selected session’s provider and Anisette data. To return to local mode, sign out and sign in again with the box unchecked or without `--remote-mac`.

To prepare local Anisette before signing in, run one of these commands. The second reads the package from disk. The third also checks renewal after 35 seconds without displaying authentication data. These commands require no password. Initial provisioning, sign-in and profile registration require a connection to Apple.

```powershell
.\dist\windows\xapp-signer.exe anisette
.\dist\windows\xapp-signer.exe anisette --apk .\applemusic.apk
.\dist\windows\xapp-signer.exe anisette --check-rotation
```

The local provider identifies the Apple Music libraries for Android even when loaded on Windows. For TLS connections, XApp includes [Apple Root CA and Apple Root CA G3](https://www.apple.com/certificateauthority/). It leaves Windows certificates unchanged. Checking renewal does not confirm Apple ID access or signing permissions.

If Apple responds to provisioning confirmation with HTTP 401 and code `-29003`, the local provider is not ready. The `doctor` library check may still pass. XAppStudio has yet to send the password or 2FA code. If you have a valid certificate, private key and profiles, use PEM or P12.

### Session storage and sign-out

The GUI and CLI share the session and signing key. XAppStudio never saves your password. Select **Sign out** or run `account logout` to remove the selected session and keep the key. Never share the data directory, signed IPAs or personal logs.

**Windows** — DPAPI protects the session and private key for the current user. New sign-ins use `adi-v2\identifier.dpapi` for the local provider and `mac-omnisette\adi-v2\state.dpapi` for the remote Mac. Both paths are relative to the [Windows data directory](installation.md#windows-x64-and-arm64). Existing sessions continue using `identifier.dpapi` or `mac-omnisette\state.dpapi` until you sign in again. Local libraries stay in `lib`.

The local provider migrates `identifier` to `identifier.dpapi`. The client validates the data and writes the DPAPI-encrypted file before removing the original. If the encrypted file is unreadable, the operation stops. Restore a valid copy with the same Windows account. The local provider ignores the old remote `state.dpapi`.

**Linux** — See [data directory permissions and backup precautions](installation.md#linux). New sign-ins use `adi-v2/identifier` for the local provider and `mac-omnisette/adi-v2/state.plist` for the remote Mac. Restoring older sessions reuses `state.plist` in the original directory if `identifier` is missing. If both files exist there, restoration uses the local provider. To choose the remote Mac, sign in again with `--remote-mac`. If you see an incomplete Apple session message, sign in again before signing. First and last names are optional.

### Sign from the command line

[Set up your terminal](installation.md#run-the-cli-examples) before running these commands.

~~~console
xapp-signer.exe account login
xapp-signer.exe sign --preserve-capabilities --apple-id -p .\App.ipa --register-and-install
~~~

Registration may create a certificate and register the device, App IDs and groups with Apple. The CLI stops if certificates need revocation. For an already registered device, you can export without installing.

~~~console
xapp-signer.exe sign --preserve-capabilities --apple-id -p .\App.ipa -o .\App-signed.ipa
xapp-signer.exe verify .\App-signed.ipa --original .\App.ipa
~~~

With --preserve-capabilities, XAppStudio requires a profile for each app and extension. It checks HealthKit, background delivery, original group identifiers, multicast and additional values requested by each executable. It excludes the team identifier when comparing original and re-signed entitlements. Add --allow-missing-multicast to sign and verify only if you accept losing multicast. For local certificates, replace --apple-id with --pem cert.pem key.pem and repeat --provision for each profile.

The verify command compares Mach-O XML entitlements with profiles, identifiers, team and expiration dates. With --original, it also checks whether signing preserved the original package’s entitlements. It does not check the CMS trust chain, device authorization or app functionality.

## Diagnostics

For errors reported by your iPhone, see [If iOS rejects the installation](iphone.md#if-ios-rejects-the-installation).

~~~console
xapp-signer.exe devices
xapp-signer.exe inspect .\App.ipa
xapp-signer.exe doctor
xapp-signer.exe doctor --apple-routing
~~~

The inspect command reads executable entitlements. On Windows and Linux, doctor checks local Anisette libraries and contacts Apple without credentials.

Use `doctor --apple-routing` to query only `https://gsa.apple.com/grandslam/GsService2/lookup`. The command sends the public local client description without device identifiers, Anisette data or credentials. If Apple returns a valid map, the command displays `gsService` for sign-in and the two-factor verification addresses. This result applies to the anonymous request. Sign-in makes a new request with data from the selected provider.

With `account login`, the CLI first sends your Apple ID to Apple. It prompts for the password only after receiving sign-in parameters. If the initial request fails, the CLI exits before asking for the password.

On Windows and Linux, `xapp-signer doctor --apple-auth` starts a **real sign-in** with the existing local provider. To use the [external Mac service](#sign-in-and-installation), run `xapp-signer.exe doctor --apple-auth --remote-mac`. Diagnostics may save Anisette state and trigger two-factor verification. Enter details only in the terminal. The command requests a development token and reads teams from Apple Developer. It neither saves the Apple session nor creates certificates, devices or profiles. It displays the stage, method, domain, path, recognized MIME types, HTTP status, redirect presence and available numeric Apple codes. It does not follow redirects. Use it separately from `--apple-routing`.

For POST requests to `gsService`, XAppStudio preserves the path returned by `gsa.apple.com`, with or without a trailing slash. For `gsd.apple.com` it uses a single trailing slash. It sends a single `Content-Type: text/xml` header. Lookup and 2FA addresses remain unchanged. The `init`, `complete` and `apptokens` requests identify the app as `XAppStudio` in `cpd.capp`.

If Apple reports `-29004`, open the updated XAppStudio and sign in again with the same provider. At first sign-in, the new version prepares separate Anisette data. During provisioning and sign-in, XAppStudio automatically sets `X-Apple-I-SRL-NO` to the conventional value. Apple may request two-factor verification. If the problem persists, record the stage and code. Avoid repeated attempts and keep your Anisette data.

If you see `-80046`, check the reported stage. Code verification, sign-in resumption and development token requests are separate operations. If rejection occurs during the token request, Apple has already confirmed sign-in. XAppStudio stops without saving the new session. Avoid repeated attempts.

With local Anisette, provisioning, sign-in and verification use the Apple Music library description for Android. Only for the `com.apple.gs.xcode.auth` development token does XAppStudio use the macOS AuthKit desktop client description. Anisette data still comes from your PC. This request goes to Apple without activating the remote Mac. If you choose the remote Mac, XAppStudio keeps the provider description for the token too.

If Apple Developer returns no teams, check your [Apple Developer registration and agreement](https://developer.apple.com/help/account/basics/about-your-developer-account/). Reading teams does not verify permission to create a certificate or profile for a specific app.

After code verification, XAppStudio discards the provisional session and repeats `init` and `complete` once. If Apple requires another step, the client stops sign-in. Only a confirmed session can request `apptokens`. Diagnostics distinguish HTTP status from Apple’s numeric `hsc` and `ec` fields when present.

If Apple returns `-20970`, check the rejection stage. The initial request precedes password verification. The code alone cannot identify the cause. XAppStudio uses the authentication method Apple selects (`s2k` or `s2k_fo`).

Sign-in, token and two-factor verification requests also send `X-Apple-Client-App-Name` with the name `XAppStudio`. For a remote Mac, XAppStudio changes `macOS` to `Mac OS X` before sending the description to Apple. It keeps the model, version and build.

If Apple reports an incorrect code (`-21669`), the GUI and CLI prompt for the code again without sending another SMS. In the CLI, type `sms` when prompted with that option. If Apple suspends verification, wait before retrying. If Apple offers multiple numbers and requires SMS, select the recipient before entering the code. XApp accepts only trusted numbers listed by Apple.

A 401 or 403 response to doctor HEAD requests confirms receipt of an HTTP response. It does not establish that sign-in works. During sign-in, HTTP 403 means Apple denied the request. Check the stage and any Apple code. An HTML or empty response does not identify the cause.

After looking up Apple addresses, XAppStudio refreshes local Anisette data for each sign-in request and checks that the identity remains stable. It uses the same local User-Agent in sign-in headers, XML data and two-factor verification requests. Enter the six-digit code only when the verification screen appears. If credential confirmation returns HTTP 503 with an HTML page, the response does not indicate whether Apple accepted the password. Wait before retrying.

At the start of sign-in, XApp reads authentication, token and two-factor verification addresses from Apple. It accepts only the expected HTTPS addresses on `gsa.apple.com` and `gsd.apple.com`. Different stages may use different services. Keep your Anisette data. If the problem persists, check the indicated service, proxy and firewall before retrying. An intermediary may also return 503.

With local Anisette, XAppStudio makes up to four attempts in total to start sign-in. Address lookup and the first `init` request share three retries after 1, 2 and 4 seconds. The client retries connection errors, timeouts and HTTP 502, 503 or 504 responses. For `init`, the HTTP error body must be empty or HTML. The client retains the same Anisette identity. An Apple rejection such as `-29004` stops sign-in. This retry rule excludes the remote Mac, credential confirmation, two-factor verification, subsequent resumption and the token request.
